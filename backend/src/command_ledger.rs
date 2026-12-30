//! Command ledger, Control Plane half (E04.06).
//!
//! Every command with an effect on a runtime is one row of `command_intent`, written before anything
//! is sent. This side is the authority on *what was asked and whether it was sent*; the Executor's
//! ledger file is the authority on *what was received and what it did*. Both use the same
//! `command_id`. There is no third ledger.
//!
//! The one rule that prevents a second effect: only the write `ACCEPTED -> DISPATCHED` gives the
//! right to send, the database lets exactly one caller win it, and no state leads back to
//! `ACCEPTED`. Whatever happens after that write, a command is asked about, never sent again.
//!
//! This is at-most-once delivery with reconciliation, not exactly-once execution.

use crate::db::{retrying, DbError, Run, MIGRATION_DEADLINE};
use crate::journal::Journal;
use crate::session_state::{AttemptPhase, RegistryError};
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fmt;
use surrealdb::types::SurrealValue;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandState {
    /// The intent is stored and certainly not sent.
    Accepted,
    /// It is being sent, or was: from here on an effect is possible.
    Dispatched,
    /// The Executor has it in its ledger; whether it took effect is not known yet.
    Acknowledged,
    /// It took effect (a process exists). Acknowledgement and effect are not completion.
    Applied,
    /// It is finished and its result is recorded.
    Completed,
    /// It certainly had no effect.
    Rejected,
    /// It took effect and ended in failure.
    Failed,
    /// It cannot be told whether it had an effect. Never sent again; only evidence moves it.
    Uncertain,
}

pub const COMMAND_STATES: [CommandState; 8] = [
    CommandState::Accepted,
    CommandState::Dispatched,
    CommandState::Acknowledged,
    CommandState::Applied,
    CommandState::Completed,
    CommandState::Rejected,
    CommandState::Failed,
    CommandState::Uncertain,
];

impl CommandState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "ACCEPTED",
            Self::Dispatched => "DISPATCHED",
            Self::Acknowledged => "ACKNOWLEDGED",
            Self::Applied => "APPLIED",
            Self::Completed => "COMPLETED",
            Self::Rejected => "REJECTED",
            Self::Failed => "FAILED",
            Self::Uncertain => "UNCERTAIN",
        }
    }

    /// Anything unrecognised is `UNCERTAIN`, never "not sent" and never "finished".
    pub fn parse(s: &str) -> Self {
        COMMAND_STATES
            .into_iter()
            .find(|c| c.as_str() == s)
            .unwrap_or(Self::Uncertain)
    }

    pub fn is_final(self) -> bool {
        matches!(self, Self::Completed | Self::Rejected | Self::Failed)
    }

    pub fn can_become(self, to: Self) -> bool {
        use CommandState::*;
        match self {
            Accepted => matches!(to, Dispatched | Rejected),
            Dispatched => !matches!(to, Accepted | Dispatched),
            Acknowledged => !matches!(to, Accepted | Dispatched | Acknowledged),
            // Also to itself: a better reason may become known.
            Uncertain => !matches!(to, Accepted | Dispatched),
            Applied => matches!(to, Completed | Failed | Uncertain),
            Completed | Rejected | Failed => false,
        }
    }

    /// The command that started an attempt, when the attempt has moved to `to`. `None`: that says
    /// nothing new about the command.
    pub fn for_attempt(to: AttemptPhase, never_ran: bool, sent_unanswered: bool) -> Option<Self> {
        match to {
            _ if to.is_ended() && never_ran => Some(Self::Rejected),
            AttemptPhase::Completed | AttemptPhase::Cancelled => Some(Self::Completed),
            AttemptPhase::Failed => Some(Self::Failed),
            AttemptPhase::Unknown if sent_unanswered => Some(Self::Uncertain),
            _ => None,
        }
    }

    /// SQL list of the states that may become `to`.
    fn sources(to: Self) -> String {
        COMMAND_STATES
            .into_iter()
            .filter(|from| from.can_become(to))
            .map(|from| format!("'{from}'"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

impl fmt::Display for CommandState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandKind {
    /// Create a session and dispatch its first instruction.
    SessionCreate,
    /// Send a further instruction to the same native session.
    SessionMessage,
    /// Answer a permission request of the runtime.
    SessionPermission,
    SessionStop,
    /// The E02 `/executions` routes (synthetic workloads).
    ExecutionStart,
    ExecutionInput,
    ExecutionStop,
}

impl CommandKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SessionCreate => "session.create",
            Self::SessionMessage => "session.message",
            Self::SessionPermission => "session.permission",
            Self::SessionStop => "session.stop",
            Self::ExecutionStart => "execution.start",
            Self::ExecutionInput => "execution.input",
            Self::ExecutionStop => "execution.stop",
        }
    }
}

/// Fingerprint of what a command does. The content itself (an instruction, terminal input) is not
/// copied into the ledger.
pub fn command_digest(kind: CommandKind, parts: &[&str]) -> String {
    let canonical = json!([kind.as_str(), parts]).to_string();
    let hex: String = Sha256::digest(canonical.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("c1:{hex}")
}

/// Fingerprint of terminal input. It may be a password, and a short one could be guessed from a plain
/// hash. So it is keyed (HMAC-SHA-256) with a random key that exists only in this process: what is
/// stored can be compared by this Control Plane and tells anybody else nothing. After a restart it
/// cannot be compared any more (`input_comparable`), which refuses a repetition and never
/// carries it out again.
pub fn input_digest(execution: &str, data: &str) -> String {
    let (boot, key) = input_secret();
    let mut mac =
        <Hmac<Sha256> as Mac>::new_from_slice(key).expect("HMAC takes keys of any length");
    mac.update(json!([execution, data]).to_string().as_bytes());
    let hex: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("i1:{boot}:{hex}")
}

/// Whether a stored input fingerprint can be compared with one made now.
pub fn input_comparable(stored: &str) -> bool {
    stored.starts_with(&format!("i1:{}:", input_secret().0))
}

fn input_secret() -> &'static (String, [u8; 32]) {
    static SECRET: std::sync::OnceLock<(String, [u8; 32])> = std::sync::OnceLock::new();
    SECRET.get_or_init(|| {
        use argon2::password_hash::rand_core::{OsRng, RngCore};
        let (mut key, mut boot) = ([0u8; 32], [0u8; 8]);
        OsRng.fill_bytes(&mut key);
        OsRng.fill_bytes(&mut boot);
        (boot.iter().map(|b| format!("{b:02x}")).collect(), key)
    })
}

pub fn permission_digest(request: &str, decision: &str) -> String {
    command_digest(CommandKind::SessionPermission, &[request, decision])
}

/// Which decision a permission command carries, from its fingerprint (there are only two).
pub fn permission_decision(c: &CommandOut) -> Option<&'static str> {
    PERMISSION_DECISIONS
        .into_iter()
        .find(|d| permission_digest(&c.target, d) == c.payload_hash)
}

/// A permission reply was sent, its answer was lost, and the runtime still asks. The same decision
/// may be made again; the opposite one may not, because the first could still take effect.
pub const STILL_PENDING: &str = "STILL_PENDING";

pub const PERMISSION_DECISIONS: [&str; 2] = ["once", "reject"];

/// Whether the Executor's "I have no record of this command" proves that it never arrived: it is
/// the ledger the command was bound to, it still starts with everything it held then (an older copy
/// that was put back does not, also after it has grown), and nothing as old as this command was ever
/// purged from it. An unknown binding proves nothing.
///
/// `ledger` must come from an answer to a query that carried `ledger_mark(command)`.
pub fn absence_is_proof(command: &CommandOut, ledger: &Value) -> bool {
    let number = |name: &str| ledger[name].as_i64();
    !command.ledger_ref.is_empty()
        && ledger["ref"].as_str() == Some(command.ledger_ref.as_str())
        && number("entries").is_some_and(|n| n >= command.ledger_entries)
        && ledger["continues"] == true
        && number("purged_until_ms").is_some_and(|t| t < command.created_ms)
}

/// What the Executor compares its ledger with, for `absence_is_proof`.
pub fn ledger_mark(command: &CommandOut) -> Value {
    json!({"entries": command.ledger_entries, "head": command.ledger_head})
}

/// One command as recorded. Times are 0 and texts are empty when unknown.
#[derive(Debug, Clone, SurrealValue)]
pub struct CommandOut {
    pub command_id: String,
    pub command_type: String,
    pub principal: String,
    pub request_id: String,
    pub hq_session_id: String,
    pub attempt_id: String,
    pub workspace_id: String,
    /// What the command is about: a permission request id, or an execution.
    pub target: String,
    pub seq: i64,
    pub payload_hash: String,
    pub state: String,
    /// Why it is in this state (error code or observation).
    pub reason: String,
    pub result_json: String,
    /// How often it was sent: 0 or 1.
    pub send_count: i64,
    pub ledger_ref: String,
    pub ledger_entries: i64,
    pub ledger_head: String,
    /// Executor session of an execution this command started.
    pub session_id: String,
    pub executor_instance_id: String,
    pub created_ms: i64,
    pub dispatched_ms: i64,
    pub updated_ms: i64,
    pub permission_revision: i64,
}

impl CommandOut {
    pub fn command_state(&self) -> CommandState {
        CommandState::parse(&self.state)
    }

    pub fn result(&self) -> Value {
        serde_json::from_str(&self.result_json).unwrap_or(Value::Null)
    }

    pub fn is_session_command(&self) -> bool {
        self.command_type.starts_with("session.")
    }
}

pub(crate) const COLS: &str = "command_id, command_type ?? '' AS command_type, principal, \
    request_id ?? '' AS request_id, hq_session_id ?? '' AS hq_session_id, \
    attempt_id ?? '' AS attempt_id, workspace_id ?? '' AS workspace_id, target ?? '' AS target, \
    seq ?? 0 AS seq, payload_hash, state, reason ?? '' AS reason, result_json ?? '' AS result_json, \
    send_count ?? 0 AS send_count, ledger_ref ?? '' AS ledger_ref, \
    ledger_entries ?? 0 AS ledger_entries, ledger_head ?? '' AS ledger_head, session_id, \
    executor_instance_id ?? '' AS executor_instance_id, created_ms ?? 0 AS created_ms, \
    dispatched_ms ?? 0 AS dispatched_ms, updated_ms ?? 0 AS updated_ms, permission_revision";

#[derive(Debug, Clone, Copy)]
pub struct NewCommand<'a> {
    pub command_id: &'a str,
    pub kind: CommandKind,
    pub principal: &'a str,
    /// Client request id; empty when the client stated none.
    pub request_id: &'a str,
    pub hq_session_id: &'a str,
    pub attempt_id: &'a str,
    pub workspace_id: &'a str,
    pub target: &'a str,
    pub seq: i64,
    pub digest: &'a str,
}

/// Values for `CREATE_COMMAND`; named apart from the registry's own parameters.
#[derive(Debug, Clone, SurrealValue)]
pub(crate) struct CommandVars {
    c_id: String,
    c_kind: String,
    c_owner: String,
    c_crid: String,
    c_sid: String,
    c_aid: String,
    c_wid: String,
    c_target: String,
    c_seq: i64,
    c_hash: String,
    c_now: i64,
}

impl NewCommand<'_> {
    pub(crate) fn vars(&self) -> CommandVars {
        CommandVars {
            c_id: self.command_id.to_string(),
            c_kind: self.kind.as_str().to_string(),
            c_owner: self.principal.to_string(),
            c_crid: self.request_id.to_string(),
            c_sid: self.hq_session_id.to_string(),
            c_aid: self.attempt_id.to_string(),
            c_wid: self.workspace_id.to_string(),
            c_target: self.target.to_string(),
            c_seq: self.seq,
            c_hash: self.digest.to_string(),
            c_now: crate::events::now_ms() as i64,
        }
    }
}

/// Store an intent. Also used inside the registry transactions that create an attempt, so an
/// attempt never exists without the command that starts it.
pub(crate) const CREATE_COMMAND: &str = "CREATE command_intent SET command_id=$c_id, \
    command_type=$c_kind, principal=$c_owner, request_id=$c_crid, hq_session_id=$c_sid, \
    attempt_id=$c_aid, workspace_id=$c_wid, target=$c_target, seq=$c_seq, payload_hash=$c_hash, \
    state='ACCEPTED', session_id='', send_count=0, created_ms=$c_now, updated_ms=$c_now, \
    permission_revision=1, revoked=false;";

/// Part of the registry transaction that moves an attempt: the command that started it follows.
pub(crate) fn follow_attempt(to: Option<CommandState>) -> String {
    to.map_or(String::new(), |to| {
        format!(
            "UPDATE command_intent SET state='{to}', updated_ms=$now, reason=$c_reason, \
             result_json=$c_result WHERE command_id=$c_id AND state IN [{}];",
            CommandState::sources(to)
        )
    })
}

/// What became of a request to open a permission or stop command.
#[derive(Debug, Clone)]
pub enum Opened {
    New(CommandOut),
    /// The same command is already there: its result is the answer.
    Existing(CommandOut),
    /// Another decision was already made about the same permission request.
    Conflict(CommandOut),
    /// The permission request belongs to another attempt of this session.
    OtherAttempt,
    RequestIdReused,
    /// Nothing stands for it, and the attempt no longer accepts a new one.
    Absent,
}

impl Journal {
    // ------------------------------------------------------------------ reading

    async fn commands_where(&self, cond: &str, v: &str) -> Result<Vec<CommandOut>, DbError> {
        let mut resp = self
            .client
            .query(format!(
                "SELECT {COLS} FROM command_intent WHERE {cond} ORDER BY created_ms ASC, seq ASC;"
            ))
            .bind(("v", v.to_string()))
            .run()
            .await?;
        Ok(resp.take(0)?)
    }

    pub async fn command(&self, command_id: &str) -> Result<Option<CommandOut>, DbError> {
        let found = self.commands_where("command_id=$v", command_id).await?;
        Ok(found.into_iter().next())
    }

    /// The command that started an execution, by its Executor session.
    pub async fn command_of_execution(&self, sid: &str) -> Result<Option<CommandOut>, DbError> {
        let found = self
            .commands_where("session_id=$v AND session_id != ''", sid)
            .await?;
        Ok(found.into_iter().next())
    }

    /// What one owner asked for under this id of theirs (E0403-R2). Oldest first.
    pub async fn requests_of(
        &self,
        principal: &str,
        request_id: &str,
    ) -> Result<Vec<CommandOut>, DbError> {
        let all = self.commands_where("request_id=$v AND request_id != ''", request_id);
        let mut all = all.await?;
        all.retain(|c| c.principal == principal);
        Ok(all)
    }

    /// The command history of one HQ session, oldest first.
    pub async fn session_commands(&self, sid: &str) -> Result<Vec<CommandOut>, DbError> {
        self.commands_where("hq_session_id=$v AND hq_session_id != ''", sid)
            .await
    }

    /// Permission and stop commands that a stopped Control Plane left without a result. (Commands
    /// that start an attempt are settled with their attempt.)
    pub async fn unsettled_side_commands(&self) -> Result<Vec<CommandOut>, DbError> {
        self.commands_where(
            "(state IN ['ACCEPTED', 'DISPATCHED', 'ACKNOWLEDGED'] \
               OR (state = 'UNCERTAIN' AND reason = 'NO_ANSWER')) \
             AND command_type IN ['session.permission', 'session.stop', 'execution.input', $v]",
            CommandKind::ExecutionStop.as_str(),
        )
        .await
    }

    // ------------------------------------------------------------------ writing

    /// Store one intent on its own. `Err` with the earlier row when the id exists.
    pub async fn put_command(
        &self,
        n: &NewCommand<'_>,
    ) -> Result<Result<CommandOut, CommandOut>, RegistryError> {
        retrying(|| async {
            if let Some(earlier) = self.command(n.command_id).await? {
                return Ok(Err(earlier));
            }
            self.client
                .query(CREATE_COMMAND)
                .bind(n.vars())
                .run()
                .await?;
            let made = self.command(n.command_id).await?;
            made.map(Ok)
                .ok_or_else(|| RegistryError::NotFound(n.command_id.to_string()).into())
        })
        .await
    }

    /// Take the right to send: exactly one caller ever gets `true` for a command. The command is
    /// bound to the Executor ledger it is about to be sent to.
    ///
    /// An error means it is unknown whether this caller got it. Then nothing may be sent either.
    pub async fn command_begin(
        &self,
        command_id: &str,
        ledger: &Value,
    ) -> Result<bool, RegistryError> {
        retrying(|| async {
            let mut resp = self
                .client
                .query(
                    "UPDATE command_intent SET state='DISPATCHED', send_count += 1, \
                     ledger_ref=$ref, ledger_entries=$n, ledger_head=$head, dispatched_ms=$now, updated_ms=$now \
                     WHERE command_id=$cid AND state='ACCEPTED' AND 'QUEUED' NOT IN (SELECT VALUE phase \
                       FROM execution_attempt WHERE attempt_id = $parent.attempt_id) \
                     RETURN VALUE command_id;",
                )
                .bind(("ref", ledger["ref"].as_str().unwrap_or("").to_string()))
                .bind(("n", ledger["entries"].as_i64().unwrap_or(0)))
                .bind(("head", ledger["head"].as_str().unwrap_or("").to_string()))
                .bind(("now", crate::events::now_ms() as i64))
                .bind(("cid", command_id.to_string()))
                .run()
                .await?;
            let won: Vec<String> = resp.take(0).map_err(DbError::from)?;
            Ok(!won.is_empty())
        })
        .await
    }

    /// Drop a command that was not sent: exactly one of this and `command_begin` succeeds. `false`:
    /// it was sent, or already dropped; nothing was written.
    pub async fn command_withdraw(&self, command_id: &str) -> Result<bool, RegistryError> {
        retrying(|| async {
            let mut resp = self
                .client
                .query(
                    "UPDATE command_intent SET state='REJECTED', reason='NOT_SENT', updated_ms=$now \
                     WHERE command_id=$cid AND state='ACCEPTED' RETURN VALUE command_id;",
                )
                .bind(("now", crate::events::now_ms() as i64))
                .bind(("cid", command_id.to_string()))
                .run()
                .await?;
            let done: Vec<String> = resp.take(0).map_err(DbError::from)?;
            Ok(!done.is_empty())
        })
        .await
    }

    /// Record what is known about a command. `false`: the state machine does not allow it from
    /// where the command is now (a late or repeated report); nothing was written.
    pub async fn command_settle(
        &self,
        command_id: &str,
        to: CommandState,
        reason: &str,
        result: &Value,
        executor_instance_id: &str,
        execution: &str,
    ) -> Result<bool, RegistryError> {
        let sources = CommandState::sources(to);
        retrying(|| async {
            let mut resp = self
                .client
                .query(format!(
                    "UPDATE command_intent SET state=$to, reason=$why, updated_ms=$now, \
                     result_json = IF $result != 'null' THEN $result ELSE result_json END, \
                     executor_instance_id = IF $inst != '' THEN $inst ELSE executor_instance_id END, \
                     session_id = IF $exec != '' THEN $exec ELSE session_id END \
                     WHERE command_id=$cid AND state IN [{sources}] RETURN VALUE command_id;"
                ))
                .bind(("to", to.as_str().to_string()))
                .bind(("why", reason.to_string()))
                .bind(("now", crate::events::now_ms() as i64))
                .bind(("result", result.to_string()))
                .bind(("inst", executor_instance_id.to_string()))
                .bind(("exec", execution.to_string()))
                .bind(("cid", command_id.to_string()))
                .run()
                .await?;
            let done: Vec<String> = resp.take(0).map_err(DbError::from)?;
            Ok(!done.is_empty())
        })
        .await
    }

    /// Open a permission or stop command of an attempt, or find the one that already stands for it.
    ///
    /// * A permission request has one decision. A new command is possible only while every earlier
    ///   one certainly had no effect, or for the same decision after `STILL_PENDING`.
    /// * A stop in progress is joined. After it ended without proof, a new stop is a new command:
    ///   stopping twice is safe, and it is the only way an unverified stop is resolved.
    ///
    /// `n.command_id` is the base name; the unique id `<base>-<seq>` lets one of several concurrent
    /// callers create the command, the others find it.
    /// With `create = false` nothing new is opened (the attempt has ended).
    pub async fn open_command(
        &self,
        n: &NewCommand<'_>,
        create: bool,
    ) -> Result<Opened, RegistryError> {
        retrying(|| async {
            let all = self.session_commands(n.hq_session_id).await?;
            let same = |c: &CommandOut| {
                c.command_type == n.kind.as_str()
                    && c.attempt_id == n.attempt_id
                    && c.target == n.target
            };
            if !n.request_id.is_empty() {
                if let Some(c) = all.iter().find(|c| c.request_id == n.request_id) {
                    return Ok(if same(c) && c.payload_hash == n.digest {
                        Opened::Existing(c.clone())
                    } else {
                        Opened::RequestIdReused
                    });
                }
            }
            let permission = n.kind == CommandKind::SessionPermission;
            if permission
                && all.iter().any(|c| {
                    c.command_type == n.kind.as_str()
                        && c.target == n.target
                        && c.attempt_id != n.attempt_id
                })
            {
                return Ok(Opened::OtherAttempt);
            }
            let last = all.iter().filter(|c| same(c)).max_by_key(|c| c.seq);
            let standing = if permission {
                // Any earlier decision counts, not only the last one.
                let mut open = all
                    .iter()
                    .filter(|c| same(c) && c.command_state() != CommandState::Rejected);
                let other = open.clone().find(|c| c.payload_hash != n.digest);
                other.or_else(|| {
                    open.find(|c| {
                        c.command_state() != CommandState::Uncertain || c.reason != STILL_PENDING
                    })
                })
            } else {
                last.filter(|c| {
                    !c.command_state().is_final() && c.command_state() != CommandState::Uncertain
                })
            };
            if let Some(c) = standing {
                return Ok(if c.payload_hash == n.digest {
                    Opened::Existing(c.clone())
                } else {
                    Opened::Conflict(c.clone())
                });
            }
            if !create {
                return Ok(Opened::Absent);
            }
            let seq = last.map_or(1, |c| c.seq + 1);
            let id = format!("{}-{seq}", n.command_id);
            let new = NewCommand {
                command_id: &id,
                seq,
                ..*n
            };
            self.client
                .query(CREATE_COMMAND)
                .bind(new.vars())
                .run()
                .await?;
            let made = self.command(&id).await?;
            made.map(Opened::New)
                .ok_or_else(|| RegistryError::NotFound(id.clone()).into())
        })
        .await
    }

    // ------------------------------------------------------------------ schema v8

    /// Schema version 8 (E04.06). `command_intent` becomes the command ledger. Additive: rows from
    /// before keep their id and hash, get the attempt they started, and a state that never claims
    /// more than was known. The original state is kept in `legacy_state`.
    pub(crate) async fn migrate_v8(&self, first_time: bool) -> Result<(), String> {
        let text = [
            "command_type",
            "request_id",
            "hq_session_id",
            "attempt_id",
            "workspace_id",
            "target",
            "reason",
            "result_json",
            "ledger_ref",
            "ledger_head",
            "executor_instance_id",
            "legacy_state",
        ];
        let numbers = [
            "seq",
            "send_count",
            "ledger_entries",
            "created_ms",
            "dispatched_ms",
            "updated_ms",
        ];
        let field = |name: &&str, ty: &str| {
            format!("DEFINE FIELD {name} ON command_intent TYPE option<{ty}>;")
        };
        let mut sql: Vec<String> = text.iter().map(|n| field(n, "string")).collect();
        sql.extend(numbers.iter().map(|n| field(n, "int")));
        sql.push(
            "DEFINE INDEX command_intent_session ON command_intent FIELDS hq_session_id;".into(),
        );
        self.define(8, &sql).await?;
        if first_time {
            self.adopt_older_intents().await?;
        }
        let states: Vec<String> = COMMAND_STATES.iter().map(|s| format!("'{s}'")).collect();
        self.define(
            8,
            &[format!(
                "DEFINE FIELD OVERWRITE state ON command_intent TYPE string ASSERT $value IN [{}];",
                states.join(", ")
            )],
        )
        .await
    }

    async fn adopt_older_intents(&self) -> Result<(), String> {
        #[derive(SurrealValue)]
        struct Row {
            attempt_id: String,
            attempt_no: i64,
            sid: String,
            phase: String,
            command_id: String,
            client_request_id: String,
            executor_session_id: String,
            started_ms: i64,
        }
        #[derive(SurrealValue)]
        struct Owner {
            owner_principal: String,
            workspace_id: String,
        }
        // Every state an older version wrote. A stored intent without an execution may have been
        // sent: nothing recorded whether it was.
        self.client
            .query(
                "UPDATE command_intent SET legacy_state = state, \
                   command_type = 'execution.start', updated_ms = $now, \
                   send_count = IF session_id != '' THEN 1 ELSE 0 END, \
                   state = IF state IN ['COMPLETED', 'CANCELLED'] THEN 'COMPLETED' \
                     ELSE IF state = 'FAILED' THEN 'FAILED' \
                     ELSE IF session_id != '' THEN 'APPLIED' ELSE 'UNCERTAIN' END, \
                   reason = 'RECORDED_BEFORE_LEDGER' \
                 WHERE command_type = NONE;",
            )
            .bind(("now", crate::events::now_ms() as i64))
            .run_within(MIGRATION_DEADLINE)
            .await?;
        let mut resp = self
            .client
            .query(
                "SELECT attempt_id, attempt_no, sid, phase, command_id, client_request_id, \
                 executor_session_id, started_ms FROM execution_attempt;",
            )
            .run_within(MIGRATION_DEADLINE)
            .await?;
        let attempts: Vec<Row> = resp.take(0).map_err(DbError::from)?;
        for a in attempts {
            let mut resp = self
                .client
                .query("SELECT owner_principal, workspace_id FROM agent_session WHERE sid=$sid;")
                .bind(("sid", a.sid.clone()))
                .run()
                .await?;
            let owner: Vec<Owner> = resp.take(0).map_err(DbError::from)?;
            // An orphan attempt can neither be shown nor sent (R2C F7).
            let Some(owner) = owner
                .into_iter()
                .next()
                .filter(|_| !a.command_id.is_empty())
            else {
                continue;
            };
            let phase = AttemptPhase::from_executor(&a.phase);
            let kind = if a.attempt_no == 1 {
                CommandKind::SessionCreate
            } else {
                CommandKind::SessionMessage
            };
            // Older versions stored the intent before they sent it. No intent = never sent.
            if self.command(&a.command_id).await?.is_none() && !phase.is_ended() {
                let never_sent =
                    phase == AttemptPhase::Requested && a.executor_session_id.is_empty();
                self.put_command(&NewCommand {
                    command_id: &a.command_id,
                    kind,
                    principal: &owner.owner_principal,
                    request_id: &a.client_request_id,
                    hq_session_id: &a.sid,
                    attempt_id: &a.attempt_id,
                    workspace_id: &owner.workspace_id,
                    target: "",
                    seq: a.attempt_no,
                    digest: "unknown",
                })
                .await
                .map_err(|e| e.to_string())?
                .ok();
                if !never_sent {
                    self.client
                        .query("UPDATE command_intent SET state='UNCERTAIN', reason='RECORDED_BEFORE_LEDGER' WHERE command_id=$cid;")
                        .bind(("cid", a.command_id.clone()))
                        .run()
                        .await?;
                }
            }
            let ended = CommandState::for_attempt(phase, false, false).filter(|s| s.is_final());
            self.client
                .query(
                    "UPDATE command_intent SET command_type=$kind, request_id=$crid, \
                       hq_session_id=$sid, attempt_id=$aid, workspace_id=$wid, seq=$no, \
                       created_ms=$at, state = IF $ended != '' THEN $ended ELSE state END \
                     WHERE command_id=$cid;",
                )
                .bind(("kind", kind.as_str().to_string()))
                .bind(("crid", a.client_request_id))
                .bind(("sid", a.sid))
                .bind(("aid", a.attempt_id))
                .bind(("wid", owner.workspace_id))
                .bind(("no", a.attempt_no))
                .bind(("at", a.started_ms))
                .bind(("ended", ended.map_or(String::new(), |s| s.to_string())))
                .bind(("cid", a.command_id))
                .run()
                .await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use CommandState::*;

    #[test]
    fn nothing_leads_back_to_unsent_and_final_states_are_final() {
        for from in COMMAND_STATES {
            assert!(!from.can_become(Accepted), "{from}");
            assert_eq!(from.can_become(from), from == Uncertain, "{from}");
            assert_eq!(from.can_become(Dispatched), from == Accepted, "{from}");
            assert_eq!(CommandState::parse(from.as_str()), from);
            if from.is_final() {
                assert!(COMMAND_STATES.iter().all(|to| !from.can_become(*to)));
            } else {
                assert!(COMMAND_STATES.iter().any(|to| from.can_become(*to)));
            }
        }
        // A command that was never sent can only be sent or dropped.
        for to in [Acknowledged, Applied, Completed, Failed, Uncertain] {
            assert!(!Accepted.can_become(to), "{to}");
        }
        // Something that took effect is never called "without effect".
        assert!(!Applied.can_become(Rejected));
        for damaged in ["", "REQUESTED", "accepted", "anything"] {
            assert_eq!(CommandState::parse(damaged), Uncertain);
        }
    }

    #[test]
    fn an_attempt_settles_its_command_without_inventing_a_result() {
        use AttemptPhase as P;
        assert_eq!(
            CommandState::for_attempt(P::Failed, true, false),
            Some(Rejected)
        );
        assert_eq!(
            CommandState::for_attempt(P::Failed, false, false),
            Some(Failed)
        );
        assert_eq!(
            CommandState::for_attempt(P::Cancelled, false, false),
            Some(Completed)
        );
        assert_eq!(
            CommandState::for_attempt(P::Unknown, false, true),
            Some(Uncertain)
        );
        for open in [P::Unknown, P::Running, P::CancelUnverified, P::Executing] {
            assert_eq!(
                CommandState::for_attempt(open, false, false),
                None,
                "{open}"
            );
        }
    }

    #[test]
    fn the_digest_separates_kind_and_parts() {
        let k = CommandKind::SessionPermission;
        let mut all = vec![
            command_digest(k, &["per_1", "once"]),
            command_digest(k, &["per_1", "reject"]),
            command_digest(k, &["per_1once", ""]),
            command_digest(k, &["per_2", "once"]),
            command_digest(CommandKind::SessionStop, &["per_1", "once"]),
        ];
        all.sort();
        all.dedup();
        assert_eq!(all.len(), 5);
    }

    #[test]
    fn terminal_input_cannot_be_guessed_from_its_fingerprint() {
        let d = input_digest("exec-1", "1234");
        assert_eq!(d, input_digest("exec-1", "1234"));
        assert_ne!(d, input_digest("exec-1", "1235"));
        assert_ne!(d, input_digest("exec-2", "1234"));
        assert!(input_comparable(&d));
        assert!(!input_comparable("i1:0000000000000000:00"));
        // The way a finder of the ledger would try it.
        let (_, stored) = d.rsplit_once(':').unwrap();
        for guess in (0..10_000).map(|n| format!("{n:04}")) {
            for text in [guess.clone(), json!(["exec-1", guess]).to_string()] {
                let plain = format!("{:x}", Sha256::digest(text.as_bytes()));
                assert_ne!(plain, stored);
            }
        }
    }

    /// T15: "no record" counts only in the very ledger the command was bound to.
    #[test]
    fn absence_proves_nothing_in_another_an_older_or_a_purged_ledger() {
        let command = CommandOut {
            command_id: "c".into(),
            command_type: String::new(),
            principal: String::new(),
            request_id: String::new(),
            hq_session_id: String::new(),
            attempt_id: String::new(),
            workspace_id: String::new(),
            target: String::new(),
            seq: 0,
            payload_hash: String::new(),
            state: "DISPATCHED".into(),
            reason: String::new(),
            result_json: String::new(),
            send_count: 1,
            ledger_ref: "led-a/1".into(),
            ledger_entries: 10,
            ledger_head: "h".into(),
            session_id: String::new(),
            executor_instance_id: String::new(),
            created_ms: 1000,
            dispatched_ms: 0,
            updated_ms: 0,
            permission_revision: 1,
        };
        let good =
            json!({"ref": "led-a/1", "entries": 10, "purged_until_ms": 999, "continues": true});
        assert!(absence_is_proof(&command, &good));
        for (name, bad) in [
            ("ref", json!("led-b/1")),
            ("ref", json!("led-a/2")),
            ("entries", json!(9)),
            ("continues", json!(false)),
            ("continues", Value::Null),
            ("purged_until_ms", json!(1000)),
            ("ref", Value::Null),
            ("entries", Value::Null),
            ("purged_until_ms", Value::Null),
        ] {
            let mut ledger = good.clone();
            ledger[name] = bad;
            assert!(!absence_is_proof(&command, &ledger), "{ledger}");
        }
        let unbound = CommandOut {
            ledger_ref: String::new(),
            ..command
        };
        assert!(!absence_is_proof(
            &unbound,
            &json!({"ref": "", "entries": 99, "purged_until_ms": 0})
        ));
    }
}
