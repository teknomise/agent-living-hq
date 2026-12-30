//! The queue (E04.03) and the workspace reservation (E04.04) in the registry.
//!
//! An instruction that is accepted but not let go yet is an attempt in the phase `QUEUED`, with its
//! command stored as not sent and one row of `work_queue` that says since when and why it waits.
//! `admit_queued` is the only way out of there towards a runtime: in ONE transaction the attempt
//! becomes `REQUESTED`, gets its share of the host and the workspace, and leaves the queue. So an
//! attempt never holds one of them while it waits for the other. `cancel_queued` is the only other
//! way out. Both write the same rows, so exactly one of them happens.
//!
//! `workspace_writer` has one row per attempt that ever got a workspace. `generation` only grows.
//! A row is released in the transaction that ends its own attempt, by the attempt's id: a late report
//! about an older attempt cannot release what a newer one holds, and no lapse of time releases anything.

use crate::command_ledger::CommandState;
use crate::db::{retrying, DbError, Run, MIGRATION_DEADLINE};
use crate::journal::Journal;
use crate::resources::{Amounts, Reason};
use crate::session_state::{AttemptPhase, ExecutionState, RegistryError};
use crate::session_store::{
    Holder, Reservation, SessionFacts, ENDED_PHASES, ROOM_GUARD, ROOM_SET, SESSION_GUARD,
};
use crate::workspace::Place;
use surrealdb::types::SurrealValue;

/// What a new entry carries besides the attempt it stands for.
#[derive(Debug, Clone, Copy, Default)]
pub struct Enqueue {
    /// Higher goes first. Everything gets 0 now: nobody has the authority to ask for more yet.
    pub priority: i64,
    /// What one execution gets under the policy known now; zeros = not known. The share that counts is
    /// cut when the entry is admitted.
    pub need: Amounts,
}

/// Runs in the transaction that creates the attempt.
pub(crate) const ENQUEUE: &str = "\
    LET $q_seq = (UPDATE resource_guard SET rev += 1 WHERE name='queue' RETURN VALUE rev); \
    CREATE work_queue SET entry_id=string::concat('q-', $aid), seq=$q_seq[0], attempt_id=$aid, \
      hq_session_id=$sid, command_id=$cmd, workspace_id=$q_wid, principal=$q_owner, \
      profile_principal=$q_pp, profile_revision=$q_pr, priority=$q_prio, enqueued_ms=$now, \
      state='WAITING', reasons_json='', checked_ms=0, decided_ms=0, cancelled_by='', \
      cancel_request_id='', need_cpu_milli=$q_cpu, need_memory_bytes=$q_mem, need_pids=$q_pids;";

#[derive(SurrealValue)]
pub(crate) struct EnqueueVars {
    pub(crate) q_wid: String,
    pub(crate) q_owner: String,
    pub(crate) q_pp: String,
    pub(crate) q_pr: i64,
    q_prio: i64,
    q_cpu: i64,
    q_mem: i64,
    q_pids: i64,
}

impl Enqueue {
    pub(crate) fn vars(&self, wid: &str, owner: &str, pp: &str, pr: i64) -> EnqueueVars {
        let int = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
        EnqueueVars {
            q_wid: wid.into(),
            q_owner: owner.into(),
            q_pp: pp.into(),
            q_pr: pr,
            q_prio: self.priority,
            q_cpu: int(self.need.cpu_milli),
            q_mem: int(self.need.memory_bytes),
            q_pids: int(self.need.pids),
        }
    }
}

/// Runs in the transaction that ends attempt `$aid`.
pub(crate) const RELEASE_WRITER: &str = "UPDATE workspace_writer SET state='RELEASED', \
    held_key=string::concat('released:', attempt_id), released_ms=$now, release_reason=$phase \
    WHERE $ended = true AND attempt_id=$aid AND state='HELD';";

#[derive(Debug, Clone, SurrealValue)]
pub struct QueueOut {
    pub entry_id: String,
    pub seq: i64,
    pub attempt_id: String,
    pub hq_session_id: String,
    pub command_id: String,
    pub workspace_id: String,
    pub principal: String,
    pub profile_principal: String,
    pub profile_revision: i64,
    pub priority: i64,
    pub enqueued_ms: i64,
    /// `WAITING`, `DISPATCHED` (let go; how it went stands on the attempt) or `CANCELLED`.
    pub state: String,
    /// Why it waits, as last found; empty = not looked at yet.
    pub reasons_json: String,
    pub checked_ms: i64,
    pub decided_ms: i64,
    pub cancelled_by: String,
    pub cancel_request_id: String,
    pub need_cpu_milli: i64,
    pub need_memory_bytes: i64,
    pub need_pids: i64,
    /// How often the Executor refused it for a while, and until when it is not tried again.
    pub tries: i64,
    pub not_before_ms: i64,
    pub refused_code: String,
}

pub(crate) const QUEUE_COLS: &str =
    "entry_id, seq, attempt_id, hq_session_id, command_id, workspace_id, \
    principal, profile_principal, profile_revision, priority, enqueued_ms, state, reasons_json, \
    checked_ms, decided_ms, cancelled_by, cancel_request_id, need_cpu_milli, need_memory_bytes, \
    need_pids, tries ?? 0 AS tries, not_before_ms ?? 0 AS not_before_ms, \
    refused_code ?? '' AS refused_code";

#[derive(Debug, Clone, SurrealValue)]
pub struct WriterOut {
    pub attempt_id: String,
    pub hq_session_id: String,
    pub workspace_id: String,
    pub path: String,
    pub chain_json: String,
    /// Fencing token: a later owner always has a higher one.
    pub generation: i64,
    pub executor_instance_id: String,
    pub acquired_ms: i64,
    /// `HELD` or `RELEASED`.
    pub state: String,
    pub released_ms: i64,
    pub release_reason: String,
}

pub(crate) const WRITER_COLS: &str =
    "attempt_id, hq_session_id, workspace_id, path, chain_json, generation, \
    executor_instance_id, acquired_ms, state, released_ms, release_reason";

impl WriterOut {
    pub fn place(&self) -> Place {
        Place {
            path: self.path.clone(),
            chain: serde_json::from_str(&self.chain_json).unwrap_or_default(),
        }
    }
}

/// Decides about one waiting entry next to everything that is open and every workspace that is
/// taken. It may be asked again, so it only looks.
pub type Decide<'a> =
    &'a (dyn Fn(&[Holder], &[WriterOut]) -> Result<Reservation, Vec<Reason>> + Send + Sync);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Admitted {
    /// The caller, and nobody else, may send its command now.
    Yes,
    No(Vec<Reason>),
    /// It does not wait any more.
    Gone,
}

impl Journal {
    /// E04.03 + E04.04.
    pub(crate) async fn migrate_v11(&self) -> Result<(), String> {
        let table = |name: &str, fields: &[(&str, &str)]| -> Vec<String> {
            let mut sql = vec![format!("DEFINE TABLE {name} SCHEMAFULL;")];
            let field = |(f, t): &(&str, &str)| format!("DEFINE FIELD {f} ON {name} TYPE {t};");
            sql.extend(fields.iter().map(field));
            sql
        };
        let mut sql = table(
            "work_queue",
            &[
                ("entry_id", "string"),
                ("seq", "int"),
                ("attempt_id", "string"),
                ("hq_session_id", "string"),
                ("command_id", "string"),
                ("workspace_id", "string"),
                ("principal", "string"),
                ("profile_principal", "string"),
                ("profile_revision", "int"),
                ("priority", "int"),
                ("enqueued_ms", "int"),
                (
                    "state",
                    "string ASSERT $value IN ['WAITING','DISPATCHED','CANCELLED']",
                ),
                ("reasons_json", "string"),
                ("checked_ms", "int"),
                ("decided_ms", "int"),
                ("cancelled_by", "string"),
                ("cancel_request_id", "string"),
                ("need_cpu_milli", "int"),
                ("need_memory_bytes", "int"),
                ("need_pids", "int"),
            ],
        );
        sql.extend(table(
            "workspace_writer",
            &[
                ("attempt_id", "string"),
                ("hq_session_id", "string"),
                ("workspace_id", "string"),
                ("path", "string"),
                ("chain_json", "string"),
                ("generation", "int"),
                ("executor_instance_id", "string"),
                ("acquired_ms", "int"),
                ("state", "string ASSERT $value IN ['HELD','RELEASED']"),
                ("released_ms", "int"),
                ("release_reason", "string"),
                // The database's own word against two holders of one path.
                ("held_key", "string"),
            ],
        ));
        let unique = [
            ("work_queue", "seq"),
            ("work_queue", "attempt_id"),
            ("workspace_writer", "attempt_id"),
            ("workspace_writer", "generation"),
            ("workspace_writer", "held_key"),
        ];
        for (t, f) in unique {
            sql.push(format!("DEFINE INDEX {t}_{f} ON {t} FIELDS {f} UNIQUE;"));
        }
        for name in ["queue", "writer"] {
            sql.push(format!(
                "IF array::len((SELECT VALUE rev FROM resource_guard WHERE name = '{name}')) = 0 \
                 {{ CREATE resource_guard SET name = '{name}', rev = 0; }};"
            ));
        }
        self.define(11, &sql).await?;
        self.reserve_for_open_attempts().await
    }

    /// E0403-R1.
    pub(crate) async fn migrate_v12(&self) -> Result<(), String> {
        let sql = [
            "DEFINE FIELD tries ON work_queue TYPE int DEFAULT 0;",
            "DEFINE FIELD not_before_ms ON work_queue TYPE int DEFAULT 0;",
            "DEFINE FIELD refused_code ON work_queue TYPE string DEFAULT '';",
        ];
        self.define(12, &sql.map(String::from)).await?;
        self.migrate_attention().await
    }

    /// What was let go by a version without reservations holds its workspace like everything else.
    /// Looked at in every start, so an older version that ran in between is covered as well.
    async fn reserve_for_open_attempts(&self) -> Result<(), String> {
        for a in self.list_open_attempts().await? {
            if self.writer_of(&a.attempt_id).await?.is_some() {
                continue;
            }
            let session = self.get_agent_session(&a.sid).await?;
            let wid = session.map(|s| s.workspace_id).unwrap_or_default();
            let path = self.get_workspace(&wid).await?.map(|w| w.canonical_path);
            let place = match path {
                Some(p) => Place::of(std::path::Path::new(&p)).unwrap_or(Place {
                    path: p,
                    chain: Vec::new(),
                }),
                None => Place::anywhere(),
            };
            self.client
                .query(
                    "BEGIN TRANSACTION; \
                     LET $gen = (UPDATE resource_guard SET rev += 1 WHERE name='writer' RETURN VALUE rev); \
                     CREATE workspace_writer SET attempt_id=$aid, hq_session_id=$sid, \
                       workspace_id=$wid, path=$path, chain_json=$chain, generation=$gen[0], \
                       executor_instance_id=$inst, acquired_ms=$at, state='HELD', released_ms=0, \
                       release_reason='', held_key=string::concat('before-v11:', $aid); \
                     COMMIT TRANSACTION;",
                )
                .bind(("aid", a.attempt_id.clone()))
                .bind(("sid", a.sid.clone()))
                .bind(("wid", wid))
                .bind(("path", place.path))
                .bind(("chain", serde_json::json!(place.chain).to_string()))
                .bind(("inst", a.executor_instance_id.clone()))
                .bind(("at", a.started_ms))
                .run_within(MIGRATION_DEADLINE)
                .await
                .map_err(|e| format!("schema v11 backfill ({}): {e}", a.attempt_id))?;
        }
        Ok(())
    }

    /// Everything that waits, in the order in which it is looked at.
    pub async fn waiting(&self) -> Result<Vec<QueueOut>, DbError> {
        let mut resp = self
            .client
            .query(format!(
                "SELECT {QUEUE_COLS} FROM work_queue WHERE state='WAITING' \
                 ORDER BY priority DESC, seq ASC;"
            ))
            .run()
            .await?;
        Ok(resp.take(0)?)
    }

    pub async fn queue_entry(&self, attempt_id: &str) -> Result<Option<QueueOut>, DbError> {
        let mut resp = self
            .client
            .query(format!(
                "SELECT {QUEUE_COLS} FROM work_queue WHERE attempt_id=$aid;"
            ))
            .bind(("aid", attempt_id.to_string()))
            .run()
            .await?;
        let rows: Vec<QueueOut> = resp.take(0)?;
        Ok(rows.into_iter().next())
    }

    pub async fn writer_of(&self, attempt_id: &str) -> Result<Option<WriterOut>, DbError> {
        let mut resp = self
            .client
            .query(format!(
                "SELECT {WRITER_COLS} FROM workspace_writer WHERE attempt_id=$aid;"
            ))
            .bind(("aid", attempt_id.to_string()))
            .run()
            .await?;
        let rows: Vec<WriterOut> = resp.take(0)?;
        Ok(rows.into_iter().next())
    }

    /// Every workspace that is taken.
    pub async fn held_writers(&self) -> Result<Vec<WriterOut>, DbError> {
        let mut resp = self
            .client
            .query(format!(
                "SELECT {WRITER_COLS} FROM workspace_writer WHERE state='HELD';"
            ))
            .run()
            .await?;
        Ok(resp.take(0)?)
    }

    /// The queue entries of one session, oldest first.
    pub async fn session_queue(&self, sid: &str) -> Result<Vec<QueueOut>, DbError> {
        let mut resp = self
            .client
            .query(format!(
                "SELECT {QUEUE_COLS} FROM work_queue WHERE hq_session_id=$sid ORDER BY seq ASC;"
            ))
            .bind(("sid", sid.to_string()))
            .run()
            .await?;
        Ok(resp.take(0)?)
    }

    /// Say why an entry waits. Written when it changes, not at every look.
    pub async fn note_waiting(&self, e: &QueueOut, reasons: &str) -> Result<(), DbError> {
        if e.reasons_json == reasons {
            return Ok(());
        }
        self.client
            .query(
                "UPDATE work_queue SET reasons_json=$r, checked_ms=$now \
                 WHERE attempt_id=$aid AND state='WAITING' RETURN NONE;",
            )
            .bind(("r", reasons.to_string()))
            .bind(("now", crate::events::now_ms() as i64))
            .bind(("aid", e.attempt_id.clone()))
            .run()
            .await?;
        Ok(())
    }

    /// Let one waiting attempt go, if `decide` finds room next to everybody else: the share of the
    /// host, the workspace and the right to be sent, together or not at all.
    pub async fn admit_queued(
        &self,
        attempt_id: &str,
        place: &Place,
        decide: Decide<'_>,
    ) -> Result<Admitted, RegistryError> {
        retrying(|| async {
            let (agg, cur) = self.load_for_attempt(attempt_id).await?;
            if cur.attempt_phase() != AttemptPhase::Queued {
                return Ok(Admitted::Gone);
            }
            let mut resp = self
                .client
                .query(format!(
                    "BEGIN TRANSACTION; \
                     SELECT VALUE rev FROM resource_guard WHERE name = 'host'; \
                     SELECT attempt_id, phase, res_cpu_milli ?? 0 AS res_cpu_milli, \
                       res_memory_bytes ?? 0 AS res_memory_bytes, res_pids ?? 0 AS res_pids \
                       FROM execution_attempt WHERE phase NOT IN [{ENDED_PHASES}, 'QUEUED']; \
                     SELECT {WRITER_COLS} FROM workspace_writer WHERE state='HELD'; \
                     COMMIT TRANSACTION;"
                ))
                .run()
                .await?;
            let revs: Vec<i64> = resp.take(1).map_err(DbError::from)?;
            let open: Vec<Holder> = resp.take(2).map_err(DbError::from)?;
            let writers: Vec<WriterOut> = resp.take(3).map_err(DbError::from)?;
            let share = match decide(&open, &writers) {
                Ok(share) => share,
                Err(reasons) => return Ok(Admitted::No(reasons)),
            };
            let int = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
            self.client
                .query(format!(
                    "BEGIN TRANSACTION; {SESSION_GUARD} {ROOM_GUARD} \
                     LET $gen = (UPDATE resource_guard SET rev += 1 WHERE name='writer' RETURN VALUE rev); \
                     LET $went = (UPDATE execution_attempt SET phase='REQUESTED', started_ms=$now{ROOM_SET} \
                       WHERE attempt_id=$aid AND phase='QUEUED' RETURN VALUE attempt_id); \
                     LET $left = (UPDATE work_queue SET state='DISPATCHED', decided_ms=$now \
                       WHERE attempt_id=$aid AND state='WAITING' RETURN VALUE attempt_id); \
                     IF array::len($went) != 1 OR array::len($left) != 1 {{ THROW 'REGISTRY_REV_CONFLICT'; }}; \
                     DELETE workspace_writer WHERE attempt_id=$aid AND state='RELEASED'; \
                     CREATE workspace_writer SET attempt_id=$aid, hq_session_id=$sid, \
                       workspace_id=$w_wid, path=$w_path, chain_json=$w_chain, generation=$gen[0], \
                       executor_instance_id=$r_inst, acquired_ms=$now, state='HELD', \
                       released_ms=0, release_reason='', held_key=string::concat('path:', $w_path); \
                     COMMIT TRANSACTION;"
                ))
                .bind(agg.session_vars(Some(ExecutionState::Starting), &SessionFacts::NONE))
                .bind(("room_rev", revs.first().copied().unwrap_or(0)))
                .bind(("r_cpu", int(share.amounts.cpu_milli)))
                .bind(("r_mem", int(share.amounts.memory_bytes)))
                .bind(("r_pids", int(share.amounts.pids)))
                .bind(("r_rev", share.policy_revision))
                .bind(("r_inst", share.executor_instance_id))
                .bind(("w_wid", agg.session.workspace_id.clone()))
                .bind(("w_path", place.path.clone()))
                .bind(("w_chain", serde_json::json!(place.chain).to_string()))
                .bind(("aid", attempt_id.to_string()))
                .run()
                .await?;
            Ok(Admitted::Yes)
        })
        .await
    }

    /// Put back what was let go and certainly never sent (its command is still `ACCEPTED`), at its old
    /// place in the queue. It gives back everything it was given. False = it is not such an attempt.
    pub async fn requeue_unsent(&self, attempt_id: &str) -> Result<bool, RegistryError> {
        retrying(|| async {
            let (agg, cur) = self.load_for_attempt(attempt_id).await?;
            let entry = self.queue_entry(attempt_id).await?;
            let command = self.command(&cur.command_id).await?;
            let unsent = command.is_some_and(|c| {
                c.command_state() == CommandState::Accepted && c.send_count == 0
            });
            if cur.attempt_phase() != AttemptPhase::Requested || entry.is_none() || !unsent {
                return Ok(false);
            }
            self.client
                .query(format!(
                    "BEGIN TRANSACTION; {SESSION_GUARD} \
                     LET $kept = (UPDATE command_intent SET updated_ms=$now \
                       WHERE command_id=$cmd AND state='ACCEPTED' RETURN VALUE command_id); \
                     LET $back = (UPDATE execution_attempt SET phase='QUEUED', res_cpu_milli=0, \
                       res_memory_bytes=0, res_pids=0, res_policy_rev='', res_instance_id='' \
                       WHERE attempt_id=$aid AND phase='REQUESTED' RETURN VALUE attempt_id); \
                     IF array::len($kept) != 1 OR array::len($back) != 1 {{ THROW 'REGISTRY_REV_CONFLICT'; }}; \
                     UPDATE work_queue SET state='WAITING', decided_ms=0 WHERE attempt_id=$aid; \
                     UPDATE workspace_writer SET state='RELEASED', released_ms=$now, \
                       release_reason='NOT_SENT', held_key=string::concat('released:', attempt_id) \
                       WHERE attempt_id=$aid AND state='HELD'; \
                     COMMIT TRANSACTION;"
                ))
                .bind(agg.session_vars(Some(ExecutionState::Queued), &SessionFacts::NONE))
                .bind(("cmd", cur.command_id.clone()))
                .bind(("aid", attempt_id.to_string()))
                .run()
                .await?;
            Ok(true)
        })
        .await
    }

    /// Put back what the Executor refused for a while (`TRANSIENT_REFUSALS`): the refusal proves that
    /// this delivery had no effect, so the command counts as not sent again. It gives back everything
    /// it was given, keeps its place, and is not tried before `not_before_ms`. False = it is not such
    /// an attempt.
    pub async fn requeue_refused(
        &self,
        attempt_id: &str,
        code: &str,
        not_before_ms: i64,
    ) -> Result<bool, RegistryError> {
        retrying(|| async {
            let (agg, cur) = self.load_for_attempt(attempt_id).await?;
            let entry = self.queue_entry(attempt_id).await?;
            let command = self.command(&cur.command_id).await?;
            let refused = command.is_some_and(|c| c.command_state() == CommandState::Dispatched);
            if cur.attempt_phase() != AttemptPhase::Requested || entry.is_none() || !refused {
                return Ok(false);
            }
            self.client
                .query(format!(
                    "BEGIN TRANSACTION; {SESSION_GUARD} \
                     LET $unsent = (UPDATE command_intent SET state='ACCEPTED', send_count=0, \
                       ledger_ref='', updated_ms=$now \
                       WHERE command_id=$cmd AND state='DISPATCHED' RETURN VALUE command_id); \
                     LET $back = (UPDATE execution_attempt SET phase='QUEUED', res_cpu_milli=0, \
                       res_memory_bytes=0, res_pids=0, res_policy_rev='', res_instance_id='' \
                       WHERE attempt_id=$aid AND phase='REQUESTED' RETURN VALUE attempt_id); \
                     IF array::len($unsent) != 1 OR array::len($back) != 1 {{ THROW 'REGISTRY_REV_CONFLICT'; }}; \
                     UPDATE work_queue SET state='WAITING', decided_ms=0, tries=(tries ?? 0) + 1, \
                       not_before_ms=$until, refused_code=$code, checked_ms=$now, \
                       reasons_json=$why WHERE attempt_id=$aid; \
                     UPDATE workspace_writer SET state='RELEASED', released_ms=$now, \
                       release_reason='NOT_SENT', held_key=string::concat('released:', attempt_id) \
                       WHERE attempt_id=$aid AND state='HELD'; \
                     COMMIT TRANSACTION;"
                ))
                .bind(agg.session_vars(Some(ExecutionState::Queued), &SessionFacts::NONE))
                .bind(("cmd", cur.command_id.clone()))
                .bind(("aid", attempt_id.to_string()))
                .bind(("until", not_before_ms))
                .bind(("code", code.to_string()))
                .bind((
                    "why",
                    serde_json::json!([{"code": code, "resource": "executor"}]).to_string(),
                ))
                .run()
                .await?;
            Ok(true)
        })
        .await
    }

    /// End an attempt that still waits. False = it does not wait (any more); nothing was changed.
    pub async fn cancel_queued(
        &self,
        attempt_id: &str,
        by: &str,
        request_id: &str,
    ) -> Result<bool, RegistryError> {
        retrying(|| async {
            let (agg, cur) = self.load_for_attempt(attempt_id).await?;
            if cur.attempt_phase() != AttemptPhase::Queued {
                return Ok(false);
            }
            let report = serde_json::json!({"terminal_evidence": {
                "source": "queue_cancelled",
                "reason": "never sent: cancelled while it waited in the queue",
                "command_id": cur.command_id,
            }})
            .to_string();
            let state = agg.projection_after(attempt_id, AttemptPhase::Cancelled);
            self.client
                .query(format!(
                    "BEGIN TRANSACTION; {SESSION_GUARD} \
                     LET $went = (UPDATE execution_attempt SET phase='CANCELLED', ended_ms=$now, \
                       report_json=$report WHERE attempt_id=$aid AND phase='QUEUED' RETURN VALUE attempt_id); \
                     LET $left = (UPDATE work_queue SET state='CANCELLED', decided_ms=$now, \
                       cancelled_by=$by, cancel_request_id=$crid \
                       WHERE attempt_id=$aid AND state='WAITING' RETURN VALUE attempt_id); \
                     LET $never = (UPDATE command_intent SET state='REJECTED', updated_ms=$now, \
                       reason='CANCELLED_IN_QUEUE' WHERE command_id=$cmd AND state='ACCEPTED' \
                       RETURN VALUE command_id); \
                     IF array::len($went) != 1 OR array::len($left) != 1 OR array::len($never) != 1 \
                       {{ THROW 'REGISTRY_REV_CONFLICT'; }}; \
                     DELETE session_active_attempt WHERE attempt_id=$aid AND sid=$sid; \
                     COMMIT TRANSACTION;"
                ))
                .bind(agg.session_vars(state, &SessionFacts::NONE))
                .bind(("report", report))
                .bind(("by", by.to_string()))
                .bind(("crid", request_id.to_string()))
                .bind(("cmd", cur.command_id.clone()))
                .bind(("aid", attempt_id.to_string()))
                .run()
                .await?;
            Ok(true)
        })
        .await
    }
}
