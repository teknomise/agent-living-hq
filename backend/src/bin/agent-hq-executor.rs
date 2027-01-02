//! agent-hq-executor (POC01.1): authenticated-IPC execution agent.
//!
//! Reuses the proven A09 Option B boundary (Unix domain socket,
//! length-prefixed JSON framing, SO_PEERCRED + uid + pid/starttime
//! pinned peer authentication re-read per connection, durable
//! idempotency ledger with DISPATCH_ATTEMPTED before spawn, never
//! exactly-once) and the A08 session-owned process-tree + PTY stack
//! (spawn_pty, census by SID, pidfd-verified cancellation). Option A
//! cgroup anchoring is NOT used (deferred to E02); recovery is
//! fail-closed UNKNOWN (Option B).
//!
//! Workloads are synthetic fixtures only (echo/hold/descendant/sleep
//! modes of the poc-fixture binary), spawned through a PTY as a
//! session-owned process tree.

use agent_hq_backend::a09_procfs;
use agent_hq_backend::cancellation::{cancel_tree, CancellationReport, TerminalStatus};
use agent_hq_backend::cgroup::{self, Cgroups, Group};
use agent_hq_backend::containment::{self, Containment, Means};
use agent_hq_backend::events::{EventEnvelope, DURABLE, NATIVE, PTY};
use agent_hq_backend::framing::{read_frame, write_frame};
use agent_hq_backend::identity;
use agent_hq_backend::ledger::{ClaimOutcome, DispatchOutcome, Ledger, LedgerRecord, RecordState};
use agent_hq_backend::oc_api::Api;
use agent_hq_backend::pidfd;
use agent_hq_backend::procfs::{self, ProcInfo};
use agent_hq_backend::resources::{self, Amounts, Capacity, Held, Policy, Report, Roots, Settings};
use agent_hq_backend::session::{is_never_created, DirectExit, OwnedSession, Progress};
use agent_hq_backend::session_state::{
    CAPACITY_INSUFFICIENT, COMMAND_VOID, EXECUTOR_CLOSING, LEDGER_CHANGED, LIMIT_NOT_APPLIED,
    NOT_SPAWNED, POLICY_CHANGED, RUNTIME_BUSY,
};
use agent_hq_backend::terminal;
use agent_hq_backend::terminal_collect::{self, Reading, Signal};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{UnixListener, UnixStream};
use tokio::signal::unix::{signal, SignalKind};

#[derive(Debug, Clone)]
struct Config {
    socket_dir: PathBuf,
    socket_path: PathBuf,
    ledger_path: PathBuf,
    epoch_path: PathBuf,
    cp_identity_file: PathBuf,
    fixture_bin: PathBuf,
    ready_file: Option<PathBuf>,
    spawn_count_file: PathBuf,
    allow_unverified_cgroup: bool,
    /// For tests with harmless runtimes only: see `Shared::native_open`.
    unsafe_concurrent_native: bool,
    /// Native executions somebody asked for at a time; how many are allowed: `allowed_slots`.
    slots: usize,
    /// How old a measurement of an execution may get while somebody asks about it.
    sample_every: Duration,
    // POC03 additions: native OpenCode integration.
    /// `None`: not named in configuration, so no native execution is started.
    opencode_bin: Option<PathBuf>,
    opencode_model: Option<String>,
    /// E03.02: true (default) memakai API server resmi `opencode serve`;
    /// AHQ_OPENCODE_TRANSPORT=cli mempertahankan jalur PTY `opencode run` POC03
    /// (uji dengan runtime palsu dan fallback DEGRADED yang eksplisit).
    opencode_server: bool,
    /// Kebijakan izin HQ yang diberikan ke runtime native saat sesi dibuat.
    opencode_rules: Value,
    workspace_root: PathBuf,
    // POC07 additions: per-session event spool.
    spool_dir: PathBuf,
    spool_retention_events: usize,
    /// E05.5.2: what the read-only terminal may keep of one execution.
    terminal_bytes: u64,
}

fn env_path(name: &str, fallback: PathBuf) -> PathBuf {
    std::env::var(name).map(PathBuf::from).unwrap_or(fallback)
}

fn parse_ms(name: &str, fallback: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(fallback)
}

impl Config {
    fn from_env() -> Result<Self, String> {
        let socket_dir = env_path("POC01_SOCKET_DIR", PathBuf::from("/tmp/agent-hq-poc01-ipc"));
        let socket_path = socket_dir.join("executor.sock");
        Ok(Config {
            socket_dir,
            socket_path,
            ledger_path: env_path(
                "POC01_LEDGER_PATH",
                PathBuf::from("/tmp/agent-hq-poc01-ledger.jsonl"),
            ),
            epoch_path: env_path(
                "POC01_EXTERNAL_EPOCH_PATH",
                PathBuf::from("/tmp/agent-hq-poc01-epoch.txt"),
            ),
            cp_identity_file: env_path(
                "POC01_CP_IDENTITY_FILE",
                PathBuf::from("/tmp/agent-hq-poc01-cp.identity"),
            ),
            fixture_bin: env_path(
                "POC01_FIXTURE_BIN",
                PathBuf::from("/workspace/target/debug/poc-fixture"),
            ),
            ready_file: std::env::var("POC01_READY_FILE").ok().map(PathBuf::from),
            spawn_count_file: env_path(
                "POC01_SPAWN_COUNT_FILE",
                PathBuf::from("/tmp/agent-hq-poc01-spawn-count.txt"),
            ),
            allow_unverified_cgroup: std::env::var("POC01_ALLOW_UNVERIFIED_CGROUP")
                .map(|v| v == "1")
                .unwrap_or(false),
            unsafe_concurrent_native: concurrency_switch(
                std::env::var("AHQ_UNSAFE_CONCURRENT_NATIVE")
                    .ok()
                    .as_deref(),
                cfg!(feature = "test-support"),
            )?,
            slots: parse_ms("AHQ_MAX_CONCURRENT_EXECUTIONS", 1) as usize,
            sample_every: Duration::from_millis(
                parse_ms("AHQ_RESOURCE_SAMPLE_MS", 5000).clamp(1000, 60_000),
            ),
            opencode_bin: agent_hq_backend::runtime::binary(
                std::env::var("AHQ_OPENCODE_BIN").ok(),
                std::env::var("POC03_OPENCODE_BIN").ok(),
            ),
            opencode_model: std::env::var("POC03_MODEL")
                .ok()
                .filter(|v| !v.trim().is_empty()),
            opencode_server: std::env::var("AHQ_OPENCODE_TRANSPORT")
                .map(|v| v != "cli")
                .unwrap_or(true),
            opencode_rules: std::env::var("AHQ_OC_PERMISSION_RULES")
                .ok()
                .and_then(|v| serde_json::from_str::<Value>(&v).ok())
                .filter(|v| v.is_array())
                .unwrap_or_else(|| {
                    json!([
                        {"action": "edit", "resource": "*", "effect": "ask"},
                        {"action": "shell", "resource": "*", "effect": "ask"}
                    ])
                }),
            workspace_root: env_path(
                "POC03_WORKSPACE_ROOT",
                PathBuf::from("/workspace/poc03run/workspaces"),
            ),
            spool_dir: env_path(
                "POC07_SPOOL_DIR",
                PathBuf::from("/tmp/agent-hq-poc07-spool"),
            ),
            spool_retention_events: parse_ms("POC07_SPOOL_RETENTION_EVENTS", 10000) as usize,
            terminal_bytes: parse_ms("AHQ_TERMINAL_MAX_BYTES", terminal::ATTEMPT_BYTES)
                .clamp(64 * 1024, 16 * 1024 * 1024),
        })
    }
}

struct SessionEntry {
    ledger_key: String,
    principal: String,
    stream_id: String,
    is_opencode: bool,
    session: OwnedSession,
    terminal_recorded: bool,
    cached_phase: Option<String>,
    cached_exit: Option<DirectExit>,
    cached_report: Option<CancellationReport>,
    /// R4: the runtime ended on its own, but processes of the execution may still run. The outcome
    /// is held back until a later look proves they are gone.
    unsettled: Option<End>,
    /// What ended the execution; part of the report.
    ended_by: &'static str,
    next_seq: u64,
    last_output_chars: usize,
    /// E03: hanya ada untuk sesi yang digerakkan lewat API server resmi.
    driver: Option<DriverState>,
    /// What it was given, and the cgroup that holds it to that (`None`: nothing does).
    limits: Option<Amounts>,
    group: Option<Group>,
    usage: Option<Usage>,
    /// The last word on what it used.
    final_usage: Value,
}

/// How an execution ends.
#[derive(Clone)]
struct End {
    success: bool,
    /// `runtime_exit`: the runtime process ended. `native_outcome`: the runtime reported its result.
    /// `cancel`: somebody asked for it. `executor_shutdown`: this Executor is being stopped.
    by: &'static str,
    outcome: String,
    native: Value,
}

impl End {
    fn stop(by: &'static str) -> Self {
        End {
            success: false,
            by,
            outcome: by.to_string(),
            native: Value::Null,
        }
    }

    fn stopped(&self) -> bool {
        matches!(self.by, "cancel" | "executor_shutdown")
    }
}

/// How long a runtime may take to end by itself after SIGTERM.
const GRACE: Duration = Duration::from_millis(2000);

#[derive(Default)]
struct DriverState {
    api: Option<Api>,
    native_id: Option<String>,
    lines: Vec<String>,
    lines_chars: usize,
    model: Option<String>,
    pending: Vec<Value>,
    cancelling: bool,
    /// The runtime accepted the instruction.
    prompted: bool,
    /// What the runtime last said about its provider (E04.10); null = nothing.
    provider: Value,
    /// The configuration that chose the model of this execution, as a digest.
    route: String,
    /// The key and endpoint each provider was used with, where the configuration names one.
    sources: std::collections::BTreeMap<String, agent_hq_backend::runtime::Source>,
    /// E05.03: the calls of tools that have not ended, oldest first, and the last one that did.
    tools: Vec<ToolCall>,
    ended_tool: Option<ToolCall>,
    /// E05.5.2: the reader of the shells of this execution, until it is told to finish.
    terminal: Option<tokio::sync::mpsc::UnboundedSender<Signal>>,
    /// The outcome the runtime reported, from the moment it is known.
    succeeded: Option<bool>,
}

/// A call of a tool: only the kind of work, never the command, the file or what came back.
struct ToolCall {
    id: String,
    kind: &'static str,
    since_ms: u64,
    ended_ms: Option<u64>,
    /// The runtime called it. Before that the model is only writing what it will be given.
    called: bool,
}

/// How long a call that succeeded is still told of.
const RECENT_MS: u64 = 4_000;

/// The parts of a command that run one after another. What stands in quotes is not split off.
fn command_parts(command: &str) -> Vec<&str> {
    let (mut parts, mut start, mut quote, mut escaped) = (Vec::new(), 0, None, false);
    for (i, c) in command.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' && quote != Some('\'') {
            escaped = true;
        } else if let Some(q) = quote {
            if c == q {
                quote = None;
            }
        } else if c == '"' || c == '\'' {
            quote = Some(c);
        } else if matches!(c, '&' | ';' | '|' | '\n') {
            parts.push(&command[start..i]);
            start = i + 1;
        }
    }
    parts.push(&command[start..]);
    parts
}

/// Whether a command is known to run tests. When in doubt it is just a command.
fn runs_tests(command: &str) -> bool {
    const RUNNERS: [&str; 14] = [
        "cargo test",
        "cargo nextest",
        "npm test",
        "npm run test",
        "pnpm test",
        "yarn test",
        "bun test",
        "node --test",
        "go test",
        "pytest",
        "python -m pytest",
        "vitest",
        "jest",
        "make test",
    ];
    // Lines of a text block are data, not commands.
    if command.contains("<<") {
        return false;
    }
    command_parts(command).into_iter().any(|part| {
        let part = part.trim_start();
        let part = part.strip_prefix("npx ").unwrap_or(part);
        let only_looks = part.split_whitespace().any(|w| {
            matches!(
                w,
                "--no-run" | "--list" | "--listTests" | "--version" | "--help" | "--collect-only"
            )
        });
        !only_looks
            && RUNNERS
                .iter()
                .any(|r| part == *r || part.strip_prefix(r).is_some_and(|x| x.starts_with(' ')))
    })
}

/// The kind of work of a tool, by its name. A name that is not known claims nothing more than work.
fn tool_kind(name: &str) -> &'static str {
    match name {
        "read" | "grep" | "glob" | "list" | "ls" | "search" => "reading",
        "write" | "edit" | "multiedit" | "patch" | "apply_patch" => "writing",
        "bash" | "shell" => "command",
        _ => "working",
    }
}

impl DriverState {
    /// E05.03: follow the calls of tools in the events of the runtime.
    fn track_tool(&mut self, ty: &str, ev: &Value) {
        let text = |at: &str| ev.pointer(at).and_then(Value::as_str);
        let id = text("/data/id").unwrap_or("");
        match ty {
            "session.tool.input.started" => {
                self.tools.retain(|t| t.id != id);
                self.tools.push(ToolCall {
                    id: id.to_string(),
                    kind: tool_kind(text("/data/name").unwrap_or("")),
                    since_ms: now_ms(),
                    ended_ms: None,
                    called: false,
                });
            }
            "session.tool.called" => {
                if let Some(t) = self.tools.iter_mut().find(|t| t.id == id) {
                    t.called = true;
                    t.since_ms = now_ms();
                    if t.kind == "command" && text("/data/input/command").is_some_and(runs_tests) {
                        t.kind = "test";
                    }
                }
            }
            "session.tool.success" | "session.tool.failed" | "session.tool.error" => {
                if let Some(i) = self.tools.iter().position(|t| t.id == id) {
                    let mut t = self.tools.remove(i);
                    // Only a call that was made and succeeded is said to have been done.
                    if t.called && ty == "session.tool.success" {
                        t.ended_ms = Some(now_ms());
                        self.ended_tool = Some(t);
                    }
                }
            }
            _ => {}
        }
    }

    fn activity(&self) -> Value {
        let now = now_ms();
        let recent = |t: &&ToolCall| {
            t.ended_ms
                .is_some_and(|e| now.saturating_sub(e) < RECENT_MS)
        };
        self.tools
            .iter()
            .rev()
            .find(|t| t.called)
            .or(self.ended_tool.as_ref().filter(recent))
            .map_or(
                Value::Null,
                |t| json!({"kind": t.kind, "since_ms": t.since_ms, "ended_ms": t.ended_ms}),
            )
    }
}

fn spool_path_for(shared: &Shared, stream_id: &str) -> PathBuf {
    let sanitized: String = stream_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    shared.config.spool_dir.join(format!("{sanitized}.jsonl"))
}

impl SessionEntry {
    /// Append one envelope to this session's spool (POC07). Durable
    /// events are fsynced; PTY chunk events are flushed. Retention
    /// truncation keeps the newest `spool_retention_events` lines and
    /// never reuses sequence numbers.
    fn append_event(
        &mut self,
        shared: &Shared,
        event_type: &str,
        durability: &str,
        source_seq: Option<u64>,
        payload: Value,
    ) -> Result<EventEnvelope, String> {
        let seq = self.next_seq;
        let envelope = EventEnvelope::new(
            &self.stream_id,
            1,
            seq,
            source_seq,
            1,
            event_type,
            durability,
            payload,
        );
        envelope.validate()?;
        let path = spool_path_for(shared, &self.stream_id);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let line = serde_json::to_string(&envelope).map_err(|e| e.to_string())?;
        {
            use std::io::Write as _;
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .map_err(|e| e.to_string())?;
            writeln!(file, "{line}").map_err(|e| e.to_string())?;
            file.flush().map_err(|e| e.to_string())?;
            if durability == DURABLE {
                file.sync_all().map_err(|e| e.to_string())?;
            }
        }
        self.next_seq += 1;
        let retention = shared.config.spool_retention_events;
        if retention > 0 {
            if let Ok(text) = std::fs::read_to_string(&path) {
                let lines: Vec<&str> = text.lines().collect();
                if lines.len() > retention {
                    let keep = &lines[lines.len() - retention..];
                    let tmp = path.with_extension("jsonl.tmp");
                    if std::fs::write(&tmp, format!("{}\n", keep.join("\n"))).is_ok() {
                        let _ = std::fs::rename(&tmp, &path);
                    }
                }
            }
        }
        Ok(envelope)
    }

    fn native_view(&self) -> Option<String> {
        match &self.driver {
            Some(d) => d.native_id.clone(),
            None => find_native_session_id(&self.session.stdout_text()),
        }
    }

    fn tail_view(&self) -> String {
        match &self.driver {
            Some(d) => {
                let mut taken: Vec<&str> = Vec::new();
                let mut chars = 0usize;
                for line in d.lines.iter().rev() {
                    chars += line.len() + 1;
                    taken.push(line);
                    if chars >= 16384 {
                        break;
                    }
                }
                taken.reverse();
                // Baris utuh + newline penutup: event live yang menyusul tidak menempel.
                if taken.is_empty() {
                    String::new()
                } else {
                    format!("{}\n", taken.join("\n"))
                }
            }
            None => tail_text(&self.session.stdout_text(), 16384),
        }
    }

    /// What the runtime is doing, as seen now. An observation for people; the phase decides.
    fn runtime_json(&self) -> Value {
        let settled = self.terminal_recorded && self.unsettled.is_none();
        let clean = self
            .cached_report
            .as_ref()
            .is_some_and(|r| r.status == TerminalStatus::VerifiedCleanWithinSession);
        let state = match (&self.driver, self.session.progress().ending()) {
            _ if settled && clean => "ended",
            _ if self.terminal_recorded => "unverified",
            (_, Some(ending)) => ending,
            (Some(d), None) if d.api.is_none() => "initializing",
            (Some(d), None) if !d.prompted => "starting",
            (Some(d), None) if !d.pending.is_empty() => "waiting_permission",
            _ => "running",
        };
        let alive = match state {
            "ended" => "stopped",
            "unverified" => "unverifiable",
            _ => "alive",
        };
        json!({
            "activity": self.driver.as_ref().map_or(Value::Null, DriverState::activity),
            "state": state,
            "alive": alive,
            "pid": self.session.root_pid,
            "starttime": self.session.root_starttime,
            "resources": if self.terminal_recorded {
                self.final_usage.clone()
            } else {
                self.usage.as_ref().map_or(Value::Null, |u| u.view.clone())
            },
        })
    }

    fn driver_json(&self) -> Value {
        match &self.driver {
            Some(d) => {
                json!({"model": d.model, "pending_permissions": d.pending, "transport": "server",
                       "provider": d.provider, "route": d.route,
                       "sources": sources_used(&d.sources, d.model.as_deref().unwrap_or(""))})
            }
            None => json!({"transport": "cli"}),
        }
    }

    fn capture_pty_chunk(&mut self, shared: &Shared) {
        // Sesi server tidak pernah menyalin PTY ke spool: PTY memuat banner
        // kata sandi server. Event mereka berasal dari API native.
        if self.driver.is_some() {
            return;
        }
        let text = self.session.stdout_text();
        let total_chars = text.chars().count();
        if total_chars > self.last_output_chars {
            let chunk: String = text.chars().skip(self.last_output_chars).collect();
            let source_seq = self.last_output_chars as u64;
            self.last_output_chars = total_chars;
            let _ = self.append_event(
                shared,
                "pty.output",
                PTY,
                Some(source_seq),
                json!({"text": chunk}),
            );
        }
    }
}

/// Whether two executions are kept from writing into the same workspace. They are not: E04.04.
const WORKSPACES_PROTECTED: bool = false;

/// `AHQ_UNSAFE_CONCURRENT_NATIVE` lifts the one-at-a-time rule for fake runtimes in tests. A normal
/// build does not have it and refuses to start when it is asked for, rather than go on quietly.
fn concurrency_switch(asked: Option<&str>, test_build: bool) -> Result<bool, String> {
    match (asked == Some("1"), test_build) {
        (true, false) => {
            Err("AHQ_UNSAFE_CONCURRENT_NATIVE is only for test builds; unset it".into())
        }
        (asked, _) => Ok(asked),
    }
}

/// Native executions share a user and the host. More than one at a time needs a boundary that is
/// proven, and workspaces that are kept apart; without either the answer is one, whatever was asked.
fn allowed_slots(asked: usize, level: Containment, workspaces_protected: bool) -> usize {
    if level == Containment::Verified && workspaces_protected {
        asked
    } else {
        asked.min(1)
    }
}

struct Shared {
    config: Config,
    /// E05.5.2: executions whose shell output is being read right now.
    reading: Reading,
    /// R2B F2: identity of THIS Executor process, drawn at random on every boot and constant until
    /// it exits. Not derived from pid, time or the ledger epoch (the epoch only marks a ledger
    /// rollback and is normally identical across restarts).
    instance_id: String,
    ledger: std::sync::Mutex<Ledger>,
    sessions: std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<SessionEntry>>>>,
    spawn_count: std::sync::Mutex<u64>,
    /// Ids of the commands this process is carrying out right now. A ledger record that says
    /// "attempted" and is not in here was interrupted: its outcome is unknown.
    in_progress: std::sync::Mutex<HashSet<String>>,
    /// Native executions that are not proven ended.
    native_open: std::sync::Mutex<BTreeSet<String>>,
    /// Held while a native execution is admitted and started.
    native_gate: tokio::sync::Mutex<()>,
    /// What the configured runtime says it is; `None` until it was asked.
    runtime_version: std::sync::Mutex<Option<String>>,
    progress: std::sync::Mutex<HashMap<String, Progress>>,
    /// Tokens of the executions that have an entry here.
    tracked: std::sync::Mutex<HashSet<String>>,
    /// Start of every token given out on this ledger, and of every token of this instance.
    ledger_scope: String,
    token_scope: String,
    /// Set once this Executor is being stopped: nothing new is started.
    closing: std::sync::atomic::AtomicBool,
    means: Means,
    /// How many native executions may be open at a time; `None` = any number (tests only).
    slots: Option<usize>,
    /// Fixed at the start: a reservation names its revision.
    policy: Policy,
    /// Limits the kernel enforces, or why there are none.
    cgroups: Result<Cgroups, Vec<String>>,
    /// CPU time of this environment at the last look.
    cpu_seen: std::sync::Mutex<Option<(std::time::Instant, u64)>>,
}

/// Tests of what follows a refusal: while the file named by `AHQ_TEST_REFUSE_FILE` exists, every
/// spawn is refused with the code in it, before anything is recorded.
#[cfg(feature = "test-support")]
fn injected_refusal(request_id: &str) -> Option<Value> {
    use std::io::Write;
    let file = PathBuf::from(std::env::var_os("AHQ_TEST_REFUSE_FILE")?);
    let code = std::fs::read_to_string(&file).ok()?;
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file.with_extension("log"));
    if let Ok(mut log) = log {
        let _ = writeln!(log, "{}", code.trim());
    }
    Some(err_response(request_id, code.trim(), "refused by a test"))
}

/// The executions that take the native slots, when all of them are taken.
fn native_busy(shared: &Shared) -> Option<Value> {
    let slots = shared.slots?;
    let open = shared.native_open.lock().expect("native mutex poisoned");
    let open = open.len();
    let owner = if open >= slots {
        Some("this_executor")
    } else {
        match containment::by_token() {
            Err(_) => Some("unknown"),
            Ok(seen) => {
                let records = shared.ledger.lock().expect("ledger mutex poisoned");
                let records = records.records();
                let tracked = shared.tracked.lock().expect("tracked mutex poisoned");
                let strays = strays(&Marks::of(shared), &seen, &records, &tracked);
                (open + strays.len() >= slots)
                    .then(|| strays.values().next().copied().unwrap_or("this_executor"))
            }
        }
    };
    owner.map(|owner| json!({"owner": owner}))
}

/// What tells the executions of this Executor from those of others.
struct Marks<'a> {
    instance: &'a str,
    /// Start of every token given out on this ledger, and of every token of this instance.
    ledger: &'a str,
    own: &'a str,
}

impl<'a> Marks<'a> {
    fn of(shared: &'a Shared) -> Self {
        Self {
            instance: &shared.instance_id,
            ledger: &shared.ledger_scope,
            own: &shared.token_scope,
        }
    }
}

/// Executions that are alive and in nobody's charge, each with whose it was: left by an earlier
/// Executor on this ledger, or by a start of this one that went wrong. Read from the processes
/// themselves, because a start that was interrupted may not have reached the ledger; and from the
/// ledger, because an Executor before E04.02 marked its processes differently.
fn strays(
    marks: &Marks<'_>,
    seen: &HashMap<String, Vec<ProcInfo>>,
    records: &[LedgerRecord],
    tracked: &HashSet<String>,
) -> BTreeMap<String, &'static str> {
    let by_token = seen
        .keys()
        .filter(|t| t.starts_with(marks.ledger) && !tracked.contains(*t))
        .map(|t| {
            let own = t.starts_with(marks.own);
            (
                t.clone(),
                if own {
                    "this_executor"
                } else {
                    "earlier_executor"
                },
            )
        });
    let by_record = records
        .iter()
        .filter(|r| {
            r.executor_instance_id.as_deref() != Some(marks.instance)
                && !survivors(r, seen).is_empty()
        })
        .map(|r| {
            (
                r.anchor_id.clone().unwrap_or_else(|| r.key.clone()),
                "earlier_executor",
            )
        });
    by_token.chain(by_record).collect()
}

/// Whether nothing is left of an execution that is not in this Executor's charge. Two clear looks:
/// a process may be forked while `/proc` is being read. It frees the slot, never the attempt.
async fn nothing_left(shared: &Shared, record: &LedgerRecord) -> bool {
    for look in 0..2 {
        if look > 0 {
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        let Ok(seen) = containment::by_token() else {
            return false;
        };
        // A start that was cut off left no name to look for: then any stray may be it.
        let unnamed = record.anchor_id.is_none() && {
            let tracked = shared.tracked.lock().expect("tracked mutex poisoned");
            !strays(&Marks::of(shared), &seen, &[], &tracked).is_empty()
        };
        if unnamed || !survivors(record, &seen).is_empty() {
            return false;
        }
    }
    true
}

/// Watches over what an execution leaves behind after its end was recorded.
#[derive(Default)]
struct Leftovers {
    clear_looks: u8,
}

impl Leftovers {
    /// `Some(true)`: just now found gone. `look` reads all of `/proc`, so it is not asked while the
    /// execution runs or when its slot is free already. Two clear looks in a row are needed.
    fn check(
        &mut self,
        ended: bool,
        holds_slot: bool,
        look: impl FnOnce() -> bool,
    ) -> Option<bool> {
        if !ended || !holds_slot {
            return None;
        }
        self.clear_looks = if look() { self.clear_looks + 1 } else { 0 };
        Some(self.clear_looks >= 2)
    }
}

/// The way into a start. `None`: this Executor is being stopped. It is looked at twice: `close`
/// keeps the gate, so whoever only waited for it would never get an answer.
async fn enter_gate<'a>(
    closing: &std::sync::atomic::AtomicBool,
    gate: &'a tokio::sync::Mutex<()>,
) -> Option<tokio::sync::MutexGuard<'a, ()>> {
    let open = || !closing.load(std::sync::atomic::Ordering::SeqCst);
    if !open() {
        return None;
    }
    let held = gate.lock().await;
    open().then_some(held)
}

/// Living processes of an execution another Executor instance started: its root, if that is still
/// the very same process, and everything that carries its token. For telling, never for signalling.
fn survivors(record: &LedgerRecord, seen: &HashMap<String, Vec<ProcInfo>>) -> Vec<u32> {
    let mut pids: Vec<u32> = record
        .anchor_id
        .as_ref()
        .and_then(|token| seen.get(token))
        .map(|all| all.iter().map(|p| p.pid).collect())
        .unwrap_or_default();
    if let (Some(pid), Some(start)) = (record.pid, record.starttime) {
        let same = a09_procfs::read_stat_optional(pid)
            .ok()
            .flatten()
            .is_some_and(|p| p.starttime == start && p.is_active());
        if same && !pids.contains(&pid) {
            pids.push(pid);
        }
    }
    pids.sort_unstable();
    pids
}

/// The places that must not run full: where runtimes write, and where this Executor keeps its state.
fn disks(config: &Config) -> [(&'static str, &std::path::Path); 2] {
    let state = config.ledger_path.parent();
    [
        ("workspaces", &config.workspace_root),
        ("executor_state", state.unwrap_or(std::path::Path::new("/"))),
    ]
}

/// What one execution uses, as last measured.
struct Usage {
    at: std::time::Instant,
    view: Value,
    /// CPU time per process while it was seen, and that of those that are gone.
    seen: HashMap<(u32, u64), u64>,
    gone_us: u64,
    cpu_us: u64,
    memory_highest: u64,
}

/// CPU time (microseconds), memory in RAM (bytes) and threads of one process.
fn process_usage(pid: u32) -> Option<(u64, u64, u64)> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let fields: Vec<&str> = text.rsplit_once(')')?.1.split_whitespace().collect();
    // The first of these is field 3 of `man 5 proc`.
    let n = |i: usize| fields.get(i - 3)?.parse::<u64>().ok();
    // SAFETY: plain queries of constants.
    let (hz, page) = unsafe {
        (
            libc::sysconf(libc::_SC_CLK_TCK),
            libc::sysconf(libc::_SC_PAGESIZE),
        )
    };
    let cpu = (n(14)? + n(15)?) * 1_000_000 / u64::try_from(hz).ok()?.max(1);
    Some((cpu, n(24)? * u64::try_from(page).ok()?, n(20)?))
}

impl SessionEntry {
    /// Nothing of this execution is left: not in what was found of it, and not in its cgroup.
    fn is_clear(&self) -> bool {
        self.session.survey().is_ok_and(|s| s.is_clear())
            && !self.group.as_ref().is_some_and(Group::populated)
    }

    /// Measure, unless that was done a moment ago. Only this execution's own processes count.
    fn measure(&mut self, every: Duration) {
        if self.usage.as_ref().is_some_and(|u| u.at.elapsed() < every) || self.terminal_recorded {
            return;
        }
        let now = std::time::Instant::now();
        let before = self.usage.take();
        let mut u = Usage {
            at: now,
            view: Value::Null,
            seen: HashMap::new(),
            gone_us: before.as_ref().map_or(0, |b| b.gone_us),
            cpu_us: 0,
            memory_highest: before.as_ref().map_or(0, |b| b.memory_highest),
        };
        let owned = match self.session.survey() {
            Ok(s) => s.owned,
            Err(e) => {
                u.view = json!({"source": null, "error": e.to_string(), "measured_ms": now_ms()});
                self.usage = Some(u);
                return;
            }
        };
        let (mut memory, mut pids, mut processes) = (0, 0, 0);
        for p in owned.iter().filter(|p| p.is_active()) {
            if let Some((cpu, rss, threads)) = process_usage(p.pid) {
                u.seen.insert((p.pid, p.starttime), cpu);
                memory += rss;
                pids += threads;
                processes += 1;
            }
        }
        if let Some(b) = &before {
            let gone = b.seen.iter().filter(|(id, _)| !u.seen.contains_key(id));
            u.gone_us += gone.map(|(_, cpu)| cpu).sum::<u64>();
        }
        let mut view = match &self.group {
            Some(g) => g.usage(),
            None => json!({
                "source": "proc",
                // What a process used after the last look before it ended is not in here.
                "cpu_time_us": u.gone_us + u.seen.values().sum::<u64>(),
                "memory_bytes": memory,
                "memory_peak_bytes": null,
                "pids": pids,
                "oom_kills": null,
                "pids_refused": null,
                "pressure": null,
            }),
        };
        u.cpu_us = view["cpu_time_us"].as_u64().unwrap_or(0);
        u.memory_highest = u
            .memory_highest
            .max(view["memory_bytes"].as_u64().unwrap_or(0));
        let rate = before.filter(|b| b.cpu_us > 0).and_then(|b| {
            let wall = u64::try_from(now.duration_since(b.at).as_micros()).ok()?;
            Some(u.cpu_us.saturating_sub(b.cpu_us) * 1000 / wall.max(1))
        });
        view["cpu_milli"] = json!(rate);
        view["memory_highest_seen_bytes"] = json!(u.memory_highest);
        view["processes"] = json!(processes);
        view["measured_ms"] = json!(now_ms());
        view["limits"] = resources::amounts_json(self.limits);
        view["limits_enforced"] = json!(self.group.is_some());
        u.view = view;
        self.usage = Some(u);
    }

    /// The last measurement; when a cgroup counted, what it says in the end.
    fn usage_view(&self) -> Value {
        let mut view = self.usage.as_ref().map_or(Value::Null, |u| u.view.clone());
        if let (Some(group), true) = (&self.group, view.is_object()) {
            for (k, v) in group.usage().as_object().into_iter().flatten() {
                if !v.is_null() {
                    view[k] = v.clone();
                }
            }
        }
        view
    }

    fn report_view(&self, report: &CancellationReport, by: &str) -> Value {
        let mut v = report_json(report, by);
        v["resources"] = self.final_usage.clone();
        v
    }
}

fn now_ms() -> u64 {
    agent_hq_backend::events::now_ms()
}

impl Shared {
    /// What there is right now, and what may be had of it.
    fn resources(&self) -> Report {
        let capacity = Capacity::probe(&Roots::real(), &disks(&self.config));
        let cpu_used_milli = capacity.cpu_total_us.and_then(|total| {
            let now = std::time::Instant::now();
            let mut seen = self.cpu_seen.lock().expect("cpu mutex poisoned");
            let before = seen.replace((now, total))?;
            let wall = u64::try_from(now.duration_since(before.0).as_micros()).ok()?;
            (wall > 0).then(|| total.saturating_sub(before.1) * 1000 / wall)
        });
        Report {
            measured_ms: now_ms(),
            capacity,
            cpu_used_milli,
            policy: self.policy.clone(),
            containment: self.means.level().as_str().to_string(),
            enforceable: self.cgroups.is_ok(),
            enforcement_missing: self.cgroups.as_ref().err().cloned().unwrap_or_default(),
        }
    }

    /// The share of one more execution, or the refusal. The Control Plane has decided already, with
    /// what is reserved; this looks once more at what is really there, and at the policy the
    /// reservation was made under.
    fn admit(&self, parsed: &Parsed) -> Result<Amounts, Value> {
        let given = parsed.payload["resources"]["policy_revision"].as_str();
        if given.is_some_and(|r| r != self.policy.revision) {
            return Err(err_response(
                &parsed.request_id,
                POLICY_CHANGED,
                "the reservation was made under a resource policy that is not in force any more",
            ));
        }
        let reasons = resources::decide(&self.resources(), &Held::default());
        match (reasons.first(), self.policy.share()) {
            (None, Some(share)) => Ok(share),
            (first, _) => {
                let mut v = err_response(
                    &parsed.request_id,
                    CAPACITY_INSUFFICIENT,
                    "this host has no room for another execution",
                );
                v["reason"] = json!(first.map_or("CAPACITY_UNKNOWN", |r| r.code));
                v["admission"] = json!({"decision": "refused", "reasons": reasons});
                Err(v)
            }
        }
    }

    fn is_native_open(&self, sid: &str) -> bool {
        let open = self.native_open.lock().expect("native mutex poisoned");
        open.contains(sid)
    }

    fn native_ended(&self, sid: &str) {
        let mut open = self.native_open.lock().expect("native mutex poisoned");
        open.remove(sid);
    }

    fn track(&self, sid: &str, session: &OwnedSession) {
        let mut tokens = self.tracked.lock().expect("tracked mutex poisoned");
        tokens.insert(session.token().to_string());
        let mut all = self.progress.lock().expect("progress mutex poisoned");
        all.insert(sid.to_string(), session.progress());
    }

    fn is_closing(&self) -> bool {
        self.closing.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn ledger_facts(&self) -> Value {
        self.ledger.lock().expect("ledger mutex poisoned").facts()
    }

    fn is_in_progress(&self, id: &str) -> bool {
        self.in_progress
            .lock()
            .expect("in_progress mutex poisoned")
            .contains(id)
    }

    /// `None`: another request for this command is already being carried out.
    fn start_command(&self, id: &str) -> Option<InProgress<'_>> {
        self.in_progress
            .lock()
            .expect("in_progress mutex poisoned")
            .insert(id.to_string())
            .then(|| InProgress(self, id.to_string()))
    }

    fn spawn_count(&self) -> u64 {
        *self.spawn_count.lock().expect("spawn count mutex poisoned")
    }
    fn bump_spawn_count(&self) -> u64 {
        let mut guard = self.spawn_count.lock().expect("spawn count mutex poisoned");
        *guard += 1;
        let value = *guard;
        drop(guard);
        if let Some(parent) = self.config.spawn_count_file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp = self.config.spawn_count_file.with_extension("tmp");
        if std::fs::write(&tmp, format!("{value}\n")).is_ok() {
            let _ = std::fs::rename(&tmp, &self.config.spawn_count_file);
        }
        value
    }
    fn write_spawn_count_file(&self) {
        if let Some(parent) = self.config.spawn_count_file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(
            &self.config.spawn_count_file,
            format!("{}\n", self.spawn_count()),
        );
    }
}

/// A free loopback port for a runtime that binds it a moment later. Not one the kernel gives to
/// outgoing connections: any of those could take it meanwhile, and the runtime would fail to start.
fn pick_port() -> std::io::Result<u16> {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    // Drawn, not computed: two Executors that start together must not walk the same row of ports.
    static START: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    let range = std::fs::read_to_string("/proc/sys/net/ipv4/ip_local_port_range");
    let above = range
        .ok()
        .and_then(|t| t.split_whitespace().next()?.parse::<u32>().ok())
        .unwrap_or(32768);
    let free = |port: u16| std::net::TcpListener::bind(("127.0.0.1", port))?.local_addr();
    let span = above.saturating_sub(10_000);
    let start = match START.get() {
        Some(start) => *start,
        None => {
            use std::io::Read as _;
            let mut buf = [0u8; 4];
            std::fs::File::open("/dev/urandom")?.read_exact(&mut buf)?;
            *START.get_or_init(|| u32::from_ne_bytes(buf) >> 1)
        }
    };
    for _ in 0..span.min(200) {
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let port = 10_000 + start.wrapping_add(n.wrapping_mul(61)) % span;
        if let Some(addr) = u16::try_from(port).ok().and_then(|p| free(p).ok()) {
            return Ok(addr.port());
        }
    }
    // Every port may go to outgoing connections here, or all of these are taken.
    Ok(free(0)?.port())
}

/// Fresh 128-bit Executor instance identity. Fails closed: without entropy the Executor does not
/// start, rather than running under a guessable or repeated identity.
fn new_instance_id() -> std::io::Result<String> {
    use std::io::Read as _;
    let mut buf = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut buf)?;
    let hex: String = buf.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("exi-{hex}"))
}

fn err_response(request_id: &str, code: &str, message: &str) -> Value {
    json!({
        "protocol_version": 1,
        "type": "Error",
        "request_id": request_id,
        "error_code": code,
        "error": message,
    })
}

/// The command id was closed before this command arrived: nothing runs, now or later (E04.06).
fn closing_response(request_id: &str) -> Value {
    err_response(
        request_id,
        EXECUTOR_CLOSING,
        "this Executor is being stopped and starts nothing any more",
    )
}

fn void_response(request_id: &str) -> Value {
    err_response(
        request_id,
        COMMAND_VOID,
        "this command was closed before it arrived; it is never executed",
    )
}

/// Add what an input / cancel command did: `applied`, `refused` (certainly no effect) or
/// `uncertain`. It is stored in the ledger and tells the Control Plane more than an error code.
fn with_effect(mut response: Value, effect: &str) -> Value {
    response["effect"] = json!(effect);
    response
}

/// Claim an input / cancel command in the ledger, before anything happens. `Err` is the answer to a
/// command that must not run (again).
fn claim_command(shared: &Shared, principal: &str, parsed: &Parsed) -> Result<(), Value> {
    let refuse = |code: &str, message: &str| {
        with_effect(err_response(&parsed.request_id, code, message), "refused")
    };
    let id = &parsed.idempotency_key;
    if id.is_empty() {
        return Err(refuse(
            "INVALID_REQUEST",
            &format!("{} requires idempotency_key", parsed.msg_type),
        ));
    }
    // Input may be a password typed into a terminal: nothing derived from it is written down. That an
    // id is not used for other input is checked by the Control Plane, which also sends it only once.
    let content = if parsed.msg_type == "InputRequest" {
        &Value::Null
    } else {
        &parsed.payload
    };
    let hash = agent_hq_backend::ledger::payload_hash(
        &json!([parsed.msg_type, parsed.session_id, content]).to_string(),
    );
    let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
    let record = match ledger.prepare(principal, id, &hash) {
        Ok(ClaimOutcome::New(_)) => match ledger.mark_dispatch_attempted(principal, id, None, None)
        {
            Ok(DispatchOutcome::Won(_)) => return Ok(()),
            Ok(DispatchOutcome::Already(r)) => r,
            Ok(DispatchOutcome::Conflict) => {
                return Err(refuse("IDEMPOTENCY_CONFLICT", "command id already used"))
            }
            Err(m) => return Err(refuse("LEDGER_ERROR", &m)),
        },
        Ok(ClaimOutcome::Existing(r)) => r,
        Ok(ClaimOutcome::Conflict) => {
            return Err(refuse(
                "IDEMPOTENCY_CONFLICT",
                "command id already used with a different payload",
            ))
        }
        Err(m) => return Err(refuse("LEDGER_ERROR", &m)),
    };
    drop(ledger);
    if record.state == RecordState::Voided {
        return Err(with_effect(void_response(&parsed.request_id), "refused"));
    }
    Err(json!({
        "protocol_version": 1,
        "type": "CommandReplay",
        "request_id": parsed.request_id,
        "ok": true,
        "replayed": true,
        "idempotency_key": id,
        "ledger_phase": record.state.as_str(),
        "outcome": record.outcome,
    }))
}

/// Run an input / cancel command at most once and keep its outcome in the ledger.
async fn handle_once(shared: &Arc<Shared>, principal: &str, parsed: &Parsed) -> Value {
    if let Err(answer) = claim_command(shared, principal, parsed) {
        return answer;
    }
    let response = if parsed.msg_type == "CancelRequest" {
        handle_cancel(shared, parsed).await
    } else {
        handle_input(shared, parsed).await
    };
    let effect = response["effect"].as_str().unwrap_or("uncertain");
    let detail = response["error_code"]
        .as_str()
        .or(response["phase"].as_str())
        .or(response["decision"].as_str())
        .unwrap_or("done");
    record_terminal_quiet(
        shared,
        principal,
        &parsed.idempotency_key,
        effect != "uncertain",
        &format!("{effect}:{detail}"),
    );
    response
}

/// Marks a command as being carried out by this process, until dropped.
struct InProgress<'a>(&'a Shared, String);

impl Drop for InProgress<'_> {
    fn drop(&mut self) {
        self.0
            .in_progress
            .lock()
            .expect("in_progress mutex poisoned")
            .remove(&self.1);
    }
}

fn tail_text(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        text.to_string()
    } else {
        text.chars().skip(count - max_chars).collect()
    }
}

struct Parsed {
    msg_type: String,
    request_id: String,
    idempotency_key: String,
    session_id: String,
    /// The ledger the Control Plane bound this command to (empty = not stated).
    ledger_ref: String,
    payload: Value,
}

fn req_str(obj: &Map<String, Value>, field: &str) -> Result<String, String> {
    obj.get(field)
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .ok_or_else(|| format!("missing or empty field {field}"))
}

fn validate_message(value: &Value) -> Result<Parsed, String> {
    let obj = value
        .as_object()
        .ok_or_else(|| "message is not an object".to_string())?;
    let allowed_top = [
        "protocol_version",
        "type",
        "request_id",
        "idempotency_key",
        "session_id",
        "workspace_id",
        "execution_generation",
        "deadline_ms",
        "ledger_ref",
        "payload",
    ];
    for key in obj.keys() {
        if !allowed_top.contains(&key.as_str()) {
            return Err(format!("unknown top-level field {key}"));
        }
    }
    if obj.get("protocol_version").and_then(|v| v.as_u64()) != Some(1) {
        return Err("protocol_version must be 1".to_string());
    }
    let msg_type = req_str(obj, "type")?;
    match msg_type.as_str() {
        "SpawnRequest" | "CancelRequest" | "QueryState" | "InputRequest" | "Ping" | "EventFeed"
        | "RouteQuery" | "TerminalRead" => {}
        other => return Err(format!("unknown message type {other}")),
    }
    let request_id = req_str(obj, "request_id")?;
    let idempotency_key = obj
        .get("idempotency_key")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let session_id = obj
        .get("session_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let payload = obj
        .get("payload")
        .cloned()
        .unwrap_or(Value::Object(Map::new()));
    let payload_obj = payload
        .as_object()
        .ok_or_else(|| "payload must be an object".to_string())?;
    let allowed_payload: &[&str] = match msg_type.as_str() {
        "SpawnRequest" => &[
            "fixture_mode",
            "prompt",
            "model",
            "native_session_id",
            "workdir",
            "resources",
        ],
        "CancelRequest" => &["grace_ms", "leftovers"],
        "QueryState" => &[
            "idempotency_key",
            "void_if_absent",
            "fresh_permissions",
            "ledger_mark",
            "may_be_busy",
        ],
        "InputRequest" => &["data"],
        "EventFeed" => &["after_seq", "limit"],
        "Ping" => &["admission"],
        "RouteQuery" => &["workdir"],
        "TerminalRead" => &["after"],
        _ => &[],
    };
    for key in payload_obj.keys() {
        if !allowed_payload.contains(&key.as_str()) {
            return Err(format!("unknown payload field {key} for {msg_type}"));
        }
    }
    match msg_type.as_str() {
        "SpawnRequest" => {
            if idempotency_key.is_empty() {
                return Err("SpawnRequest requires idempotency_key".to_string());
            }
            if session_id.is_empty() {
                return Err("SpawnRequest requires session_id".to_string());
            }
            let mode = payload_obj
                .get("fixture_mode")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "SpawnRequest requires payload.fixture_mode".to_string())?;
            if ![
                "echo",
                "hold",
                "descendant",
                "sleep",
                "ticker",
                "ticker-fast",
                "silent",
                "opencode",
            ]
            .contains(&mode)
            {
                return Err(format!("fixture_mode {mode} is not allowed"));
            }
            if mode == "opencode" {
                let prompt = payload_obj
                    .get("prompt")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "opencode mode requires payload.prompt".to_string())?;
                if prompt.trim().is_empty() {
                    return Err("opencode prompt must be non-empty".to_string());
                }
                if let Some(nid) = payload_obj.get("native_session_id") {
                    if !nid.is_null() {
                        let nid = nid
                            .as_str()
                            .ok_or_else(|| "native_session_id must be a string".to_string())?;
                        if nid.is_empty()
                            || !nid
                                .chars()
                                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                        {
                            return Err("native_session_id has invalid characters".to_string());
                        }
                    }
                }
                if let Some(wd) = payload_obj.get("workdir").filter(|v| !v.is_null()) {
                    let wd = wd
                        .as_str()
                        .ok_or_else(|| "workdir must be a string".to_string())?;
                    let mut comps = std::path::Path::new(wd).components();
                    let valid = matches!(comps.next(), Some(std::path::Component::Normal(_)))
                        && comps.next().is_none();
                    if !valid {
                        return Err("workdir must be a single directory name".to_string());
                    }
                }
            }
        }
        "CancelRequest" | "InputRequest" | "EventFeed" | "TerminalRead" => {
            if session_id.is_empty() {
                return Err(format!("{msg_type} requires session_id"));
            }
        }
        "QueryState" => {
            let key_ok = payload_obj
                .get("idempotency_key")
                .and_then(|v| v.as_str())
                .map(|s| !s.is_empty())
                .unwrap_or(false);
            if session_id.is_empty() && !key_ok {
                return Err("QueryState requires session_id or payload.idempotency_key".to_string());
            }
        }
        _ => {}
    }
    if msg_type == "InputRequest" {
        let _ = req_str(payload_obj, "data")
            .map_err(|_| "InputRequest requires payload.data (non-empty)".to_string())?;
    }
    Ok(Parsed {
        msg_type,
        request_id,
        idempotency_key,
        session_id,
        ledger_ref: obj
            .get("ledger_ref")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        payload,
    })
}

fn record_terminal_quiet(
    shared: &Shared,
    principal: &str,
    key: &str,
    completed: bool,
    outcome: &str,
) {
    let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
    if let Err(err) = ledger.record_terminal(principal, key, completed, outcome) {
        eprintln!("[poc01-executor] record_terminal failed: {err}");
    }
}

/// POC03: extract the native OpenCode session id from JSON event
/// lines in captured output (keys `sessionID`/`sessionId`/`session_id`
/// or nested `session.id`). Returns the first observed id.
fn find_native_session_id(text: &str) -> Option<String> {
    fn search(value: &Value) -> Option<String> {
        match value {
            Value::Object(map) => {
                for key in ["sessionID", "sessionId", "session_id"] {
                    if let Some(v) = map.get(key).and_then(|v| v.as_str()) {
                        if !v.is_empty() {
                            return Some(v.to_string());
                        }
                    }
                }
                if let Some(inner) = map.get("session") {
                    if let Some(v) = inner.get("id").and_then(|v| v.as_str()) {
                        if !v.is_empty() {
                            return Some(v.to_string());
                        }
                    }
                }
                for v in map.values() {
                    if let Some(found) = search(v) {
                        return Some(found);
                    }
                }
                None
            }
            Value::Array(items) => {
                for item in items {
                    if let Some(found) = search(item) {
                        return Some(found);
                    }
                }
                None
            }
            _ => None,
        }
    }
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('{') {
            if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
                if let Some(found) = search(&value) {
                    return Some(found);
                }
            }
        }
    }
    None
}

/// `NOT_SPAWNED` proves that no process was created; `SPAWN_FAILED` does not.
fn spawn_error_code(err: &std::io::Error) -> &'static str {
    if is_never_created(err) {
        NOT_SPAWNED
    } else {
        "SPAWN_FAILED"
    }
}

/// A process was started, and the ledger refused to note it. Nobody could ever find or stop it
/// again, so it is ended now. The command stays "attempted": what it did meanwhile is unknown.
async fn end_unrecorded(parsed: &Parsed, mut session: OwnedSession, message: &str) -> Value {
    let report = cancel_tree(&mut session, GRACE).await;
    eprintln!(
        "[poc01-executor] {}: not recorded ({message}); ended again: {:?}",
        parsed.session_id, report.status
    );
    // Whatever is left of it carries a token nobody tracks: `native_busy` finds it.
    err_response(&parsed.request_id, "LEDGER_ERROR", message)
}

async fn handle_spawn_opencode(shared: &Arc<Shared>, principal: &str, parsed: &Parsed) -> Value {
    // Model selection: payload.model, else POC03_MODEL env, else None
    // meaning "OpenCode built-in default model" (no --model flag is
    // passed). Per administrator instruction 2026-12-15 the built-in
    // default is the authorized free route for this POC; when a model
    // is pinned it is recorded verbatim in the spawn response.
    let model: Option<String> = parsed
        .payload
        .get("model")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
        .or_else(|| shared.config.opencode_model.clone());
    let prompt = parsed
        .payload
        .get("prompt")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let native_session_id = parsed
        .payload
        .get("native_session_id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let workdir_name = parsed
        .payload
        .get("workdir")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("workspace")
        .to_string();
    let workspace_path = shared.config.workspace_root.join(&workdir_name);
    if !workspace_path.is_dir() {
        return err_response(
            &parsed.request_id,
            "WORKSPACE_NOT_FOUND",
            &format!(
                "workspace directory {} does not exist",
                workspace_path.display()
            ),
        );
    }
    // The workspace was reserved by its real place. A name that leads somewhere else by now would
    // start the runtime in a place nobody reserved (E04.04).
    let real = |p: &std::path::Path| std::fs::canonicalize(p).ok();
    let expected = real(&shared.config.workspace_root).map(|r| r.join(&workdir_name));
    if expected.is_none() || real(&workspace_path) != expected {
        return err_response(
            &parsed.request_id,
            "WORKSPACE_NOT_FOUND",
            "the workspace directory is a link to another place",
        );
    }
    let workspace_str = match workspace_path.to_str() {
        Some(s) => s.to_string(),
        None => {
            return err_response(
                &parsed.request_id,
                "INVALID_REQUEST",
                "workspace path is not valid UTF-8",
            )
        }
    };

    let canonical = serde_json::to_string(&parsed.payload).unwrap_or_default();
    let hash = agent_hq_backend::ledger::payload_hash(&canonical);
    let Some(_gate) = enter_gate(&shared.closing, &shared.native_gate).await else {
        return closing_response(&parsed.request_id);
    };
    let known = {
        let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
        ledger.get(principal, &parsed.idempotency_key).is_some()
    };
    #[cfg(feature = "test-support")]
    if let Some(refused) = injected_refusal(&parsed.request_id) {
        return refused;
    }
    // Before anything is recorded: a refused instruction leaves no trace and may be given again.
    if !known {
        if let Some(by) = native_busy(shared) {
            let mut answer = err_response(
                &parsed.request_id,
                RUNTIME_BUSY,
                "another native execution is not proven ended; they do not run side by side",
            );
            answer["busy"] = by;
            return answer;
        }
    }
    let limits = match shared.admit(parsed) {
        _ if known => None,
        Ok(share) => Some(share),
        Err(answer) => return answer,
    };
    let claim = {
        let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
        ledger.prepare(principal, &parsed.idempotency_key, &hash)
    };
    match claim {
        Ok(ClaimOutcome::New(_)) => {}
        Ok(ClaimOutcome::Existing(record)) => {
            if record.state == RecordState::Voided {
                return void_response(&parsed.request_id);
            }
            return json!({
                "protocol_version": 1,
                "type": "SpawnResponse",
                "request_id": parsed.request_id,
                "ok": true,
                "replayed": true,
                "idempotency_key": record.key,
                "session_id": record.session_id,
                "spawn_instance_id": record.executor_instance_id,
                "phase": record.state.as_str(),
                "pid": record.pid,
                "sid": record.sid,
                "opencode_session_id": native_session_id,
                "model": model,
                "spawn_count": shared.spawn_count(),
            });
        }
        Ok(ClaimOutcome::Conflict) => {
            return err_response(
                &parsed.request_id,
                "IDEMPOTENCY_CONFLICT",
                "idempotency key already used with a different payload",
            );
        }
        Err(message) => {
            return err_response(&parsed.request_id, "LEDGER_ERROR", &message);
        }
    }
    let dispatched = {
        let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
        ledger.mark_dispatch_attempted(principal, &parsed.idempotency_key, None, None)
    };
    match dispatched {
        Ok(DispatchOutcome::Won(_)) => {}
        Ok(DispatchOutcome::Already(record)) => {
            if record.state == RecordState::Voided {
                return void_response(&parsed.request_id);
            }
            return json!({
                "protocol_version": 1,
                "type": "SpawnResponse",
                "request_id": parsed.request_id,
                "ok": true,
                "replayed": true,
                "idempotency_key": record.key,
                "session_id": record.session_id,
                "spawn_instance_id": record.executor_instance_id,
                "phase": record.state.as_str(),
                "pid": record.pid,
                "sid": record.sid,
                "opencode_session_id": native_session_id,
                "model": model,
                "spawn_count": shared.spawn_count(),
            });
        }
        Ok(DispatchOutcome::Conflict) => {
            return err_response(
                &parsed.request_id,
                "IDEMPOTENCY_CONFLICT",
                "dispatch already attempted for this key with a different payload",
            );
        }
        Err(message) => {
            return err_response(&parsed.request_id, "LEDGER_ERROR", &message);
        }
    }

    let server_mode = shared.config.opencode_server;
    let mut server_port: u16 = 0;
    let mut args: Vec<String> = Vec::new();
    if server_mode {
        // E03.02: server resmi, hanya loopback, satu server per eksekusi yang
        // dimiliki sesi (A06–A08). Tidak ada model/--auto: kebijakan izin
        // diberikan lewat aturan sesi native, model = default OpenCode.
        server_port = match pick_port() {
            Ok(port) => port,
            Err(err) => {
                record_terminal_quiet(
                    shared,
                    principal,
                    &parsed.idempotency_key,
                    false,
                    &format!("{NOT_SPAWNED}:port_alloc_failed:{err}"),
                );
                return err_response(
                    &parsed.request_id,
                    NOT_SPAWNED,
                    &format!("no loopback port: {err}"),
                );
            }
        };
        args.extend(["serve", "--hostname", "127.0.0.1", "--port"].map(String::from));
        args.push(server_port.to_string());
    } else {
        args.extend(["run", "--standalone", "--format", "json", "--auto"].map(String::from));
        if let Some(m) = &model {
            args.push("--model".to_string());
            args.push(m.clone());
        }
        if let Some(nid) = &native_session_id {
            args.push("--session".to_string());
            args.push(nid.clone());
        }
        args.push(prompt.clone());
    }
    let not_applied = |why: &str| {
        record_terminal_quiet(
            shared,
            principal,
            &parsed.idempotency_key,
            false,
            &format!("{NOT_SPAWNED}:{LIMIT_NOT_APPLIED}:{why}"),
        );
        err_response(&parsed.request_id, LIMIT_NOT_APPLIED, why)
    };
    let Some(mut exe) = shared.config.opencode_bin.clone() else {
        let why = "no OpenCode binary is named (AHQ_OPENCODE_BIN, a full path)";
        record_terminal_quiet(
            shared,
            principal,
            &parsed.idempotency_key,
            false,
            &format!("{NOT_SPAWNED}:{why}"),
        );
        return err_response(&parsed.request_id, NOT_SPAWNED, why);
    };
    // Limits that can be enforced are never quietly left out.
    let mut group = None;
    if let (Ok(cgroups), Some(limits)) = (&shared.cgroups, &limits) {
        let made = std::env::current_exe()
            .map_err(|e| e.to_string())
            .and_then(|me| Ok((me, cgroups.create(&parsed.session_id, limits)?)));
        match made {
            Ok((me, made)) => {
                let plain: Vec<&str> = args.iter().map(String::as_str).collect();
                args = cgroup::entering(&made, &exe.to_string_lossy(), &plain);
                exe = me;
                group = Some(made);
            }
            Err(why) => return not_applied(&why),
        }
    }
    let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let mut session =
        match OwnedSession::spawn_pty_cwd(exe.as_os_str(), &arg_refs, 24, 120, &workspace_str) {
            Ok(session) => session,
            Err(err) => {
                if let Some(group) = &group {
                    group.remove();
                }
                record_terminal_quiet(
                    shared,
                    principal,
                    &parsed.idempotency_key,
                    false,
                    &format!("{}:{err}", spawn_error_code(&err)),
                );
                return err_response(
                    &parsed.request_id,
                    spawn_error_code(&err),
                    &format!("opencode spawn failed: {err}"),
                );
            }
        };
    if let Some(made) = group.clone() {
        // The runtime only starts after its process has joined. As long as it has not, or when it
        // ended with that code, there never was a runtime.
        if !made.wait_for(session.root_pid, Duration::from_secs(2)) {
            let report = cancel_tree(&mut session, GRACE).await;
            let code = report.direct_exit.as_ref().and_then(|e| e.code);
            let never = code.is_none() || code == Some(cgroup::NOT_ENTERED);
            if never && report.status == TerminalStatus::VerifiedCleanWithinSession {
                made.remove();
                return not_applied("the runtime's process did not get into its cgroup");
            }
            let why = "the runtime ended before its cgroup membership was seen";
            return end_unrecorded(parsed, session, why).await;
        }
    }
    let mut unrecorded = None;
    let (pid, starttime, sid, pgid) = (
        session.root_pid,
        session.root_starttime,
        session.sid,
        session.pgid,
    );
    {
        let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
        if let Err(message) = ledger.record_executing(
            principal,
            &parsed.idempotency_key,
            &parsed.session_id,
            1,
            &shared.instance_id,
            pid,
            starttime,
            sid,
            pgid,
            Some("token"),
            Some(session.token()),
        ) {
            unrecorded = Some(message);
        }
    }
    if let Some(message) = unrecorded {
        return end_unrecorded(parsed, session, &message).await;
    }
    shared.track(&parsed.session_id, &session);
    shared
        .native_open
        .lock()
        .expect("native mutex poisoned")
        .insert(parsed.session_id.clone());
    let spawn_count = shared.bump_spawn_count();
    eprintln!(
        "[poc03-executor] spawned opencode session={} pid={pid} sid={sid} model={model:?} native={:?} spawn_count={spawn_count}",
        parsed.session_id, native_session_id
    );
    let entry = Arc::new(tokio::sync::Mutex::new(SessionEntry {
        ledger_key: parsed.idempotency_key.clone(),
        principal: principal.to_string(),
        stream_id: parsed.session_id.clone(),
        is_opencode: true,
        session,
        terminal_recorded: false,
        cached_phase: None,
        cached_exit: None,
        cached_report: None,
        unsettled: None,
        ended_by: "",
        next_seq: 1,
        last_output_chars: 0,
        driver: if server_mode {
            Some(DriverState {
                route: route_of(shared, Some(&workdir_name)),
                sources: sources_of(shared, Some(&workdir_name)),
                ..DriverState::default()
            })
        } else {
            None
        },
        limits,
        group,
        usage: None,
        final_usage: Value::Null,
    }));
    let entry_for_event = Arc::clone(&entry);
    shared
        .sessions
        .lock()
        .expect("sessions mutex poisoned")
        .insert(parsed.session_id.clone(), entry);
    {
        let mut e = entry_for_event.lock().await;
        let _ = e.append_event(
            shared,
            "execution.executing",
            DURABLE,
            None,
            json!({"root_pid": pid, "sid": sid, "pgid": pgid, "mode": "opencode", "model": model}),
        );
    }
    spawn_poller(Arc::clone(shared), parsed.session_id.clone());
    if server_mode {
        spawn_driver(
            Arc::clone(shared),
            parsed.session_id.clone(),
            server_port,
            workspace_str.clone(),
            prompt.clone(),
            native_session_id.clone(),
        );
    }
    json!({
        "protocol_version": 1,
        "type": "SpawnResponse",
        "request_id": parsed.request_id,
        "ok": true,
        "replayed": false,
        "idempotency_key": parsed.idempotency_key,
        "session_id": parsed.session_id,
        "phase": "EXECUTING",
        "pid": pid,
        "sid": sid,
        "pgid": pgid,
        "starttime": starttime,
        "opencode_session_id": native_session_id,
        "model": model,
        "spawn_count": spawn_count,
        // Ledger rollback marker only; the process that spawned is `spawn_instance_id` (R2B F2).
        "spawn_instance_id": shared.instance_id,
        "ledger_epoch": shared.ledger.lock().expect("ledger mutex poisoned").epoch(),
    })
}

async fn handle_spawn(shared: &Arc<Shared>, principal: &str, parsed: &Parsed) -> Value {
    let mode = parsed
        .payload
        .get("fixture_mode")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if mode == "opencode" {
        return handle_spawn_opencode(shared, principal, parsed).await;
    }
    let Some(_gate) = enter_gate(&shared.closing, &shared.native_gate).await else {
        return closing_response(&parsed.request_id);
    };
    let canonical = serde_json::to_string(&parsed.payload).unwrap_or_default();
    let hash = agent_hq_backend::ledger::payload_hash(&canonical);

    // Durable claim first (A09 Option B): PREPARED is fsynced before any
    // dispatch decision; DISPATCH_ATTEMPTED is fsynced before spawn.
    let claim = {
        let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
        ledger.prepare(principal, &parsed.idempotency_key, &hash)
    };
    let record = match claim {
        Ok(ClaimOutcome::New(record)) => record,
        Ok(ClaimOutcome::Existing(record)) => {
            if record.state == RecordState::Voided {
                return void_response(&parsed.request_id);
            }
            return json!({
                "protocol_version": 1,
                "type": "SpawnResponse",
                "request_id": parsed.request_id,
                "ok": true,
                "replayed": true,
                "idempotency_key": record.key,
                "session_id": record.session_id,
                "spawn_instance_id": record.executor_instance_id,
                "phase": record.state.as_str(),
                "pid": record.pid,
                "sid": record.sid,
                "spawn_count": shared.spawn_count(),
            });
        }
        Ok(ClaimOutcome::Conflict) => {
            return err_response(
                &parsed.request_id,
                "IDEMPOTENCY_CONFLICT",
                "idempotency key already used with a different payload",
            );
        }
        Err(message) => {
            return err_response(&parsed.request_id, "LEDGER_ERROR", &message);
        }
    };
    let dispatched = {
        let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
        ledger.mark_dispatch_attempted(principal, &parsed.idempotency_key, None, None)
    };
    match dispatched {
        Ok(DispatchOutcome::Won(_)) => {}
        Ok(DispatchOutcome::Already(record)) => {
            if record.state == RecordState::Voided {
                return void_response(&parsed.request_id);
            }
            return json!({
                "protocol_version": 1,
                "type": "SpawnResponse",
                "request_id": parsed.request_id,
                "ok": true,
                "replayed": true,
                "idempotency_key": record.key,
                "session_id": record.session_id,
                "spawn_instance_id": record.executor_instance_id,
                "phase": record.state.as_str(),
                "pid": record.pid,
                "sid": record.sid,
                "spawn_count": shared.spawn_count(),
            });
        }
        Ok(DispatchOutcome::Conflict) => {
            return err_response(
                &parsed.request_id,
                "IDEMPOTENCY_CONFLICT",
                "dispatch already attempted for this key with a different payload",
            );
        }
        Err(message) => {
            return err_response(&parsed.request_id, "LEDGER_ERROR", &message);
        }
    }

    // Spawn only after DISPATCH_ATTEMPTED is durable (at-most-once).
    // Silent mode additionally receives a ready-file path (argv[2])
    // the fixture creates after disabling PTY echo (T16 barrier).
    let ready_path = spool_path_for(shared, &parsed.session_id).with_extension("jsonl.ready");
    let fixture_args: Vec<String> = if mode == "silent" {
        vec![mode.clone(), ready_path.to_string_lossy().into_owned()]
    } else {
        vec![mode.clone()]
    };
    let fixture_arg_refs: Vec<&str> = fixture_args.iter().map(|s| s.as_str()).collect();
    let session = match OwnedSession::spawn_pty(
        shared.config.fixture_bin.as_os_str(),
        &fixture_arg_refs,
        24,
        80,
    ) {
        Ok(session) => session,
        Err(err) => {
            record_terminal_quiet(
                shared,
                principal,
                &parsed.idempotency_key,
                false,
                &format!("{}:{err}", spawn_error_code(&err)),
            );
            return err_response(
                &parsed.request_id,
                spawn_error_code(&err),
                &format!("pty spawn failed: {err}"),
            );
        }
    };
    let mut unrecorded = None;
    let (pid, starttime, sid, pgid) = (
        session.root_pid,
        session.root_starttime,
        session.sid,
        session.pgid,
    );
    {
        let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
        if let Err(message) = ledger.record_executing(
            principal,
            &parsed.idempotency_key,
            &parsed.session_id,
            1,
            &shared.instance_id,
            pid,
            starttime,
            sid,
            pgid,
            Some("token"),
            Some(session.token()),
        ) {
            unrecorded = Some(message);
        }
    }
    if let Some(message) = unrecorded {
        return end_unrecorded(parsed, session, &message).await;
    }
    shared.track(&parsed.session_id, &session);
    let spawn_count = shared.bump_spawn_count();
    eprintln!(
        "[poc01-executor] spawned session={} pid={pid} sid={sid} spawn_count={spawn_count}",
        parsed.session_id
    );
    let entry = Arc::new(tokio::sync::Mutex::new(SessionEntry {
        ledger_key: parsed.idempotency_key.clone(),
        principal: principal.to_string(),
        stream_id: parsed.session_id.clone(),
        is_opencode: false,
        session,
        terminal_recorded: false,
        cached_phase: None,
        cached_exit: None,
        cached_report: None,
        unsettled: None,
        ended_by: "",
        next_seq: 1,
        last_output_chars: 0,
        driver: None,
        limits: None,
        group: None,
        usage: None,
        final_usage: Value::Null,
    }));
    let entry_for_event = Arc::clone(&entry);
    shared
        .sessions
        .lock()
        .expect("sessions mutex poisoned")
        .insert(parsed.session_id.clone(), entry);
    {
        let mut e = entry_for_event.lock().await;
        let _ = e.append_event(
            shared,
            "execution.executing",
            DURABLE,
            None,
            json!({"root_pid": pid, "sid": sid, "pgid": pgid, "mode": mode.as_str()}),
        );
    }
    spawn_poller(Arc::clone(shared), parsed.session_id.clone());
    let _ = record;
    json!({
        "protocol_version": 1,
        "type": "SpawnResponse",
        "request_id": parsed.request_id,
        "ok": true,
        "replayed": false,
        "idempotency_key": parsed.idempotency_key,
        "session_id": parsed.session_id,
        "phase": "EXECUTING",
        "pid": pid,
        "sid": sid,
        "pgid": pgid,
        "starttime": starttime,
        "spawn_count": spawn_count,
        // Ledger rollback marker only; the process that spawned is `spawn_instance_id` (R2B F2).
        "spawn_instance_id": shared.instance_id,
        "ledger_epoch": shared.ledger.lock().expect("ledger mutex poisoned").epoch(),
    })
}

/// The one way an execution ends, on every transport and whoever caused or noticed it (R4, E04.02).
/// What the runtime says or how it exited is not the end of its tools: its processes are ended first
/// (`cancel_tree`: bounded, SIGTERM, then SIGKILL), and "ended" is only claimed when nothing of the
/// execution is left. Otherwise:
///
/// * after an end of its own the phase is `UNKNOWN`, no terminal event is written, and the poller
///   keeps looking;
/// * after a stop the phase names what was found, and only another stop can improve on it.
async fn finalize(shared: &Shared, entry: &mut SessionEntry, end: End, grace: Duration) {
    entry.measure(Duration::ZERO);
    let mut report = cancel_tree(&mut entry.session, grace).await;
    if let Some(group) = entry.group.clone().filter(Group::populated) {
        // The kernel still counts somebody in, and only processes of this execution are in there.
        if let Err(e) = group.kill() {
            eprintln!("[poc01-executor] {}: {e}", entry.stream_id);
        }
        let t0 = std::time::Instant::now();
        while group.populated() && t0.elapsed() < Duration::from_secs(2) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        report = entry.session.refresh_outcome().await;
        report.forced = true;
        if group.populated() && report.status == TerminalStatus::VerifiedCleanWithinSession {
            report.status = TerminalStatus::CleanupIncomplete;
            report.failure_detail = Some("its cgroup still holds a process".into());
        }
    }
    entry.session.drain_pty();
    entry.capture_pty_chunk(shared);
    publish_end(shared, entry, end, report);
}

fn publish_end(shared: &Shared, entry: &mut SessionEntry, end: End, report: CancellationReport) {
    let clean = report.status == TerminalStatus::VerifiedCleanWithinSession;
    let stopped = end.stopped();
    let first = !entry.terminal_recorded;
    if first {
        entry.final_usage = entry.usage_view();
    }
    if clean {
        if let Some(group) = entry.group.take() {
            group.remove();
        }
    }
    // A stop takes over an end that was not proven yet.
    let undecided = first || entry.unsettled.take().is_some();
    entry.terminal_recorded = true;
    entry.ended_by = end.by;
    if let Some(d) = entry.driver.as_mut() {
        d.pending.clear();
        if let Some(terminal) = d.terminal.take() {
            let _ = terminal.send(Signal::Finish(None));
        }
    }
    let phase = match (clean, stopped, end.success) {
        (true, true, _) => "CANCELLED".to_string(),
        (true, false, true) => "COMPLETED".to_string(),
        (true, false, false) => "FAILED".to_string(),
        (false, true, _) => format!("{:?}", report.status),
        (false, false, _) => "UNKNOWN".to_string(),
    };
    let exit = report.direct_exit.as_ref().map(exit_json);
    let payload = json!({
        "exit": exit,
        "root_pid": entry.session.root_pid,
        "native": end.native,
        "server_cleanup": entry.report_view(&report, end.by),
        "report": stopped.then(|| entry.report_view(&report, end.by)),
    });
    if clean {
        shared.native_ended(&entry.stream_id);
    }
    if (clean || stopped) && (undecided || (clean && stopped)) {
        let outcome = if stopped {
            format!("cancelled:{:?}", report.status)
        } else {
            format!("{}; cleanup {:?}", end.outcome, report.status)
        };
        let recorded = json!({
            "phase": phase,
            "report": entry.report_view(&report, end.by),
            "direct_exit": exit,
            "native_session_id": entry.native_view(),
        });
        let mut ledger = shared.ledger.lock().expect("ledger mutex poisoned");
        let done = end.success && !stopped;
        let (who, key) = (&entry.principal, &entry.ledger_key);
        if let Err(err) = ledger.record_end(who, key, done, &outcome, recorded) {
            eprintln!("[poc01-executor] end of {key} not recorded: {err}");
        }
    }
    if undecided && (clean || stopped) {
        let event = match (stopped, end.success) {
            (true, _) => "execution.cancelled",
            (false, true) => "execution.completed",
            (false, false) => "execution.failed",
        };
        let _ = entry.append_event(shared, event, DURABLE, None, payload);
    } else if !clean && !stopped {
        if first {
            eprintln!(
                "[poc01-executor] {}: ended ({}), but not proven stopped: {:?} escaped={:?} unattributed={:?}",
                entry.stream_id, end.outcome, report.status, report.escaped, report.unattributed
            );
            let _ = entry.append_event(shared, "execution.unverified_end", DURABLE, None, payload);
        }
        entry.unsettled = Some(end);
    }
    entry.cached_phase = Some(phase);
    entry.cached_exit = report.direct_exit.clone();
    entry.cached_report = Some(report);
}

fn runtime_exit(entry: &SessionEntry, exit: &DirectExit) -> End {
    End {
        // A server never ends by itself before its result was seen.
        success: match &entry.driver {
            Some(d) => d.succeeded == Some(true),
            None => exit.success,
        },
        by: "runtime_exit",
        outcome: format!(
            "exit success={} code={:?} signal={:?}",
            exit.success, exit.code, exit.signal
        ),
        native: Value::Null,
    }
}

/// POC07: per-session spool poller. Lives in the Executor, so PTY
/// chunks and terminal transitions keep spooling while the CP is
/// down (T06). Exactly one terminal durable event is appended: the
/// first of poller/query/cancel to observe the exit records it.
fn spawn_poller(shared: Arc<Shared>, session_id: String) {
    tokio::spawn(async move {
        let mut leftovers = Leftovers::default();
        loop {
            let Some(entry_arc) = get_entry(&shared, &session_id) else {
                return;
            };
            let pause = {
                let mut entry = entry_arc.lock().await;
                entry.session.drain_pty();
                entry.capture_pty_chunk(&shared);
                if !entry.terminal_recorded {
                    if let Ok(Some(exit)) = entry.session.try_wait_direct() {
                        let end = runtime_exit(&entry, &exit);
                        finalize(&shared, &mut entry, end, GRACE).await;
                    }
                }
                if let Some(end) = entry.unsettled.clone() {
                    // Survivors are not signalled: they are waited for.
                    if entry.is_clear() {
                        let report = entry.session.refresh_outcome().await;
                        entry.session.drain_pty();
                        entry.capture_pty_chunk(&shared);
                        publish_end(&shared, &mut entry, end, report);
                    }
                }
                // After an unverified stop the verdict only changes with another stop. But what it
                // left behind is watched: it keeps everybody else waiting only while it is there.
                let ended = entry.terminal_recorded && entry.unsettled.is_none();
                let gone = leftovers.check(ended, shared.is_native_open(&session_id), || {
                    entry.is_clear()
                });
                if gone == Some(true) {
                    shared.native_ended(&session_id);
                }
                let left = gone == Some(false);
                match (&entry.unsettled, entry.terminal_recorded) {
                    (Some(_), _) => 1000,
                    (None, true) if left => 1000,
                    (None, true) => return,
                    (None, false) => 50,
                }
            };
            tokio::time::sleep(Duration::from_millis(pause)).await;
        }
    });
}

// ---------------------------------------------------------------------------
// E03.02–E03.05: adaptor runtime native lewat API server resmi OpenCode.
// Executor tetap satu-satunya pengawas proses (server = pohon proses milik
// sesi, A06–A08); adaptor hanya berbicara HTTP/SSE loopback dengan anaknya
// sendiri dan menaruh event native ke spool POC07 yang sama.
// ---------------------------------------------------------------------------

fn tell_terminal(entry: &SessionEntry, signal: Signal) {
    if let Some(terminal) = entry.driver.as_ref().and_then(|d| d.terminal.as_ref()) {
        let _ = terminal.send(signal);
    }
}

/// E05.5.2: the server of the runtime is about to be stopped, and its output goes with it. Read
/// what is left, but do not wait for a reader that takes too long.
async fn drain_terminal(entry_arc: &Arc<tokio::sync::Mutex<SessionEntry>>) {
    let terminal = entry_arc
        .lock()
        .await
        .driver
        .as_mut()
        .and_then(|d| d.terminal.take());
    if let Some(terminal) = terminal {
        let (done, wait) = tokio::sync::oneshot::channel();
        if terminal.send(Signal::Finish(Some(done))).is_ok() {
            let _ = tokio::time::timeout(Duration::from_secs(3), wait).await;
        }
    }
}

fn native_event_kept(t: &str) -> bool {
    // `input.started` names the tool; the rest of `input.` is the same input in pieces (E05.07).
    t == "session.text.delta"
        || t == "session.tool.input.started"
        || (t.starts_with("session.tool.") && !t.starts_with("session.tool.input."))
        || t == "session.step.ended"
        || t == "session.step.failed"
        || t == "session.usage.updated"
        || t == "session.retry.scheduled"
        || t.starts_with("session.execution.")
        || t.starts_with("permission.")
}

async fn native_append(
    shared: &Arc<Shared>,
    entry_arc: &Arc<tokio::sync::Mutex<SessionEntry>>,
    ev: &Value,
) {
    let ty = ev.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let native_seq = ev.pointer("/durable/seq").and_then(|v| v.as_u64());
    let durability = if ty.starts_with("session.execution.") || ty.starts_with("permission.") {
        DURABLE
    } else {
        NATIVE
    };
    let mut e = entry_arc.lock().await;
    let _ = e.append_event(
        shared,
        "opencode.event",
        durability,
        native_seq,
        json!({"native_type": ty, "native_seq": native_seq, "event": ev}),
    );
    if let Some(d) = e.driver.as_mut() {
        let line = ev.to_string();
        d.lines_chars += line.len() + 1;
        d.lines.push(line);
        while d.lines_chars > 524_288 && d.lines.len() > 1 {
            let removed = d.lines.remove(0);
            d.lines_chars -= removed.len() + 1;
        }
    }
}

async fn refresh_pending(
    entry_arc: &Arc<tokio::sync::Mutex<SessionEntry>>,
    api: &Api,
    native: &str,
) -> bool {
    if let Ok((200, v)) = api
        .request(
            "GET",
            &format!("/api/session/{native}/permission"),
            None,
            Duration::from_secs(5),
        )
        .await
    {
        let list = v
            .get("data")
            .and_then(|d| d.as_array())
            .cloned()
            .unwrap_or_default();
        let mut e = entry_arc.lock().await;
        if let Some(d) = e.driver.as_mut() {
            d.pending = list;
            return true;
        }
    }
    false
}

async fn is_terminal(entry_arc: &Arc<tokio::sync::Mutex<SessionEntry>>) -> bool {
    entry_arc.lock().await.terminal_recorded
}

/// Sesi native sudah selesai bila server mencatat idle sesudah busy yang
/// dimulai oleh prompt ini (outcome lama dari eksekusi sebelumnya diabaikan).
async fn poll_outcome(api: &Api, native: &str, prompt_ms: u64) -> Option<(bool, String)> {
    let (status, v) = api
        .request(
            "GET",
            &format!("/api/session/{native}"),
            None,
            Duration::from_secs(5),
        )
        .await
        .ok()?;
    if status != 200 {
        return None;
    }
    let busy = v.pointer("/data/time/busy").and_then(|x| x.as_u64())?;
    let idle = v.pointer("/data/time/idle").and_then(|x| x.as_u64())?;
    if busy + 2000 < prompt_ms || idle < busy {
        return None;
    }
    let outcome = v
        .pointer("/data/outcome")
        .and_then(|x| x.as_str())
        .unwrap_or("unknown")
        .to_string();
    Some((outcome == "succeeded", outcome))
}

async fn fetch_model(api: &Api, native: &str) -> Option<String> {
    let (status, v) = api
        .request(
            "GET",
            &format!("/api/session/{native}/message"),
            None,
            Duration::from_secs(5),
        )
        .await
        .ok()?;
    if status != 200 {
        return None;
    }
    v.get("data")?.as_array()?.iter().find_map(|m| {
        if m.get("type").and_then(|t| t.as_str()) != Some("assistant") {
            return None;
        }
        let id = m.pointer("/model/id")?.as_str()?;
        let provider = m.pointer("/model/providerID")?.as_str()?;
        Some(format!("{provider}/{id}"))
    })
}

/// What one runtime event says about the provider (E04.10): an answer, or a failure whose type the
/// runtime itself names as the provider's, with the time it gave if it gave one.
/// What decides the model a new session gets in the workspace `name`; empty without a name.
fn route_of(shared: &Shared, name: Option<&str>) -> String {
    let Some(name) = name.filter(|n| !n.is_empty()) else {
        return String::new();
    };
    agent_hq_backend::runtime::route_fingerprint(
        |key| std::env::var(key).ok(),
        &shared.config.workspace_root.join(name),
    )
}

/// The model the configuration of the workspace `name` names for a new session; empty where that
/// cannot be said.
fn model_of(shared: &Shared, name: Option<&str>) -> String {
    let Some(name) = name.filter(|n| !n.is_empty()) else {
        return String::new();
    };
    agent_hq_backend::runtime::named_model(
        |key| std::env::var(key).ok(),
        &shared.config.workspace_root.join(name),
    )
    .unwrap_or_default()
}

/// Only the source of the provider that answered: how many a folder names must not decide the
/// size of an answer about its instruction.
fn sources_used(
    sources: &std::collections::BTreeMap<String, agent_hq_backend::runtime::Source>,
    model: &str,
) -> Value {
    let provider = model.split('/').next().unwrap_or("");
    json!(sources
        .get_key_value(provider)
        .into_iter()
        .collect::<std::collections::BTreeMap<_, _>>())
}

/// Which provider keys and endpoints the workspace `name` uses instead of the Executor's own.
fn sources_of(
    shared: &Shared,
    name: Option<&str>,
) -> std::collections::BTreeMap<String, agent_hq_backend::runtime::Source> {
    let Some(name) = name.filter(|n| !n.is_empty()) else {
        return Default::default();
    };
    // Folders the operator says have keys that are their own allowance; none unless said.
    let vouched = std::env::var("AHQ_INDEPENDENT_WORKSPACES")
        .is_ok_and(|all| all.split(',').any(|w| w.trim() == name));
    agent_hq_backend::runtime::provider_sources(
        |key| std::env::var(key).ok(),
        &shared.config.workspace_root.join(name),
        vouched,
        &std::env::vars().map(|(_, value)| value).collect(),
    )
}

/// Ask the configured runtime what it is. Nothing else is started and nothing is sent.
async fn ask_version(shared: Arc<Shared>) {
    let Some(bin) = shared.config.opencode_bin.clone() else {
        eprintln!("[poc03-executor] no OpenCode binary is configured (AHQ_OPENCODE_BIN)");
        return;
    };
    let mut command = tokio::process::Command::new(&bin);
    command
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    let said = tokio::time::timeout(Duration::from_secs(20), command.output()).await;
    let version = match said {
        Ok(Ok(out)) if out.status.success() => {
            agent_hq_backend::runtime::version_of(&String::from_utf8_lossy(&out.stdout))
        }
        _ => None,
    };
    eprintln!(
        "[poc03-executor] opencode {} version={} compatibility={}",
        bin.display(),
        version.as_deref().unwrap_or("unknown"),
        agent_hq_backend::runtime::compatibility(version.as_deref())
    );
    *shared.runtime_version.lock().expect("version mutex") = version;
}

fn provider_report(ty: &str, ev: &Value) -> Option<Value> {
    let event_id = ev.get("id").and_then(Value::as_str).unwrap_or("");
    let observed_ms = now_ms() as i64;
    if ty == "session.execution.succeeded" {
        return Some(json!({"ok": true, "event_id": event_id, "observed_ms": observed_ms}));
    }
    let retry = ty == "session.retry.scheduled";
    if !retry && ty != "session.step.failed" && ty != "session.execution.failed" {
        return None;
    }
    let kind = ev.pointer("/data/error/type").and_then(Value::as_str)?;
    if !kind.starts_with("provider.") {
        return None;
    }
    let message = ev.pointer("/data/error/message").and_then(Value::as_str);
    Some(json!({
        "event_id": event_id,
        "observed_ms": observed_ms,
        "type": kind,
        "message": message.unwrap_or("").chars().take(300).collect::<String>(),
        "retry_after_ms": ev.pointer("/data/error/retryAfterMs").and_then(Value::as_i64),
        "next_retry_ms": retry.then(|| ev.pointer("/data/at").and_then(Value::as_i64)).flatten(),
    }))
}

async fn driver_terminal(shared: &Arc<Shared>, sid: &str, success: bool, outcome: &str) {
    let Some(entry_arc) = get_entry(shared, sid) else {
        return;
    };
    let (api, native, cancelling) = {
        let e = entry_arc.lock().await;
        match e.driver.as_ref() {
            Some(d) => (d.api.clone(), d.native_id.clone(), d.cancelling),
            None => return,
        }
    };
    if cancelling {
        return; // handle_cancel merekam akhir eksekusi
    }
    // A server that ends while its output is read does not change what it reported.
    if let Some(d) = entry_arc.lock().await.driver.as_mut() {
        d.succeeded = Some(success);
    }
    drain_terminal(&entry_arc).await;
    // Also after a failure: what is said about a provider is said about a model.
    let model = match (&api, &native) {
        (Some(api), Some(n)) => fetch_model(api, n).await,
        _ => None,
    };
    let mut e = entry_arc.lock().await;
    if e.terminal_recorded {
        return;
    }
    if let Some(d) = e.driver.as_mut() {
        d.model = model.clone().or(d.model.take());
        d.pending.clear();
    }
    // Server hanya dipakai untuk eksekusi ini: tutup pohon prosesnya dan
    // verifikasi bersih (sama dengan jalur cancel A08).
    let end = End {
        success,
        by: "native_outcome",
        outcome: format!("native {outcome}"),
        native: json!({"outcome": outcome, "session_id": native, "model": model}),
    };
    finalize(shared, &mut e, end, GRACE).await;
}

fn spawn_driver(
    shared: Arc<Shared>,
    sid: String,
    port: u16,
    workspace: String,
    prompt: String,
    resume: Option<String>,
) {
    tokio::spawn(async move {
        if let Err(msg) = run_driver(&shared, &sid, port, &workspace, &prompt, resume).await {
            eprintln!("[e03-driver] {sid}: {msg}");
            if let Some(entry_arc) = get_entry(&shared, &sid) {
                let _ = native_append(
                    &shared,
                    &entry_arc,
                    &json!({"type": "session.execution.adapter_error", "data": {"message": msg}}),
                )
                .await;
            }
            driver_terminal(&shared, &sid, false, &format!("adapter_error: {msg}")).await;
        }
    });
}

async fn run_driver(
    shared: &Arc<Shared>,
    sid: &str,
    port: u16,
    workspace: &str,
    prompt: &str,
    resume: Option<String>,
) -> Result<(), String> {
    let entry_arc = get_entry(shared, sid).ok_or("session entry vanished")?;
    // 1) kata sandi server: dibaca dari PTY anak sendiri, tidak pernah disalin ke spool.
    let mut password: Option<String> = None;
    for _ in 0..240 {
        {
            let mut e = entry_arc.lock().await;
            if e.terminal_recorded {
                return Ok(());
            }
            e.session.drain_pty();
            let text = e.session.stdout_text();
            if let Some(i) = text.find("server password ") {
                let pw: String = text[i + 16..]
                    .chars()
                    .take_while(|c| !c.is_whitespace() && !c.is_control())
                    .collect();
                if pw.len() >= 8 {
                    password = Some(pw);
                }
            }
            if password.is_none() {
                if let Ok(Some(_)) = e.session.try_wait_direct() {
                    return Err("opencode server exited before it was ready".to_string());
                }
            }
        }
        if password.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let password = password.ok_or("server password was not observed")?;
    let api = Api::new(port, &password);
    // 2) kesiapan
    let mut ready = false;
    for _ in 0..160 {
        if is_terminal(&entry_arc).await {
            return Ok(());
        }
        if let Ok((200, info)) = api
            .request("GET", "/api/info", None, Duration::from_secs(2))
            .await
        {
            // The server that runs says it better than the question at start.
            if let Some(v) = info["version"]
                .as_str()
                .and_then(agent_hq_backend::runtime::version_of)
            {
                *shared.runtime_version.lock().expect("version mutex") = Some(v);
            }
            ready = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    if !ready {
        return Err("opencode server did not become ready".to_string());
    }
    {
        let mut e = entry_arc.lock().await;
        if let Some(d) = e.driver.as_mut() {
            d.api = Some(api.clone());
        }
    }
    // 3) sesi native: dibuat server (id dari runtime) atau dilanjutkan (id sudah ada)
    let resumed = resume.is_some();
    let native = if let Some(id) = resume {
        let (status, _) = api
            .request(
                "GET",
                &format!("/api/session/{id}"),
                None,
                Duration::from_secs(5),
            )
            .await?;
        if status != 200 {
            return Err(format!("native session {id} not found (HTTP {status})"));
        }
        id
    } else {
        let body = json!({
            "location": {"directory": workspace},
            "title": sid,
            "permissions": shared.config.opencode_rules,
        });
        let (status, v) = api
            .request("POST", "/api/session", Some(&body), Duration::from_secs(10))
            .await?;
        if status != 200 {
            return Err(format!("session create failed: HTTP {status} {v}"));
        }
        v.pointer("/data/id")
            .and_then(|x| x.as_str())
            .ok_or("session create returned no id")?
            .to_string()
    };
    {
        let mut e = entry_arc.lock().await;
        if let Some(d) = e.driver.as_mut() {
            d.native_id = Some(native.clone());
        }
        let _ = e.append_event(
            shared,
            "opencode.session",
            DURABLE,
            None,
            json!({"native_session_id": native, "resumed": resumed}),
        );
    }
    {
        let mut e = entry_arc.lock().await;
        let setup = terminal_collect::Setup {
            root: shared.config.spool_dir.join("terminal"),
            execution: sid.to_string(),
            instance: shared.instance_id.clone(),
            share: shared.config.terminal_bytes,
            api: api.clone(),
            native: native.clone(),
            directory: workspace.to_string(),
            known_secrets: vec![api.basic_credential().to_string(), password],
        };
        if let (false, Some(d)) = (e.terminal_recorded, e.driver.as_mut()) {
            d.terminal = terminal_collect::start(setup, shared.reading.clone());
        }
    }
    // 4) langganan event SEBELUM prompt dikirim, supaya tidak ada event terlewat
    let mut es = api.open_events().await?;
    loop {
        match tokio::time::timeout(Duration::from_secs(10), es.next_event()).await {
            Ok(Ok(Some(ev)))
                if ev.get("type").and_then(|v| v.as_str()) == Some("server.connected") =>
            {
                break
            }
            Ok(Ok(Some(_))) => continue,
            _ => return Err("event stream did not connect".to_string()),
        }
    }
    // 5) prompt
    let prompt_ms = agent_hq_backend::events::now_ms();
    let (status, v) = api
        .request(
            "POST",
            &format!("/api/session/{native}/prompt"),
            Some(&json!({"text": prompt})),
            Duration::from_secs(10),
        )
        .await?;
    if status != 200 {
        return Err(format!("prompt rejected: HTTP {status} {v}"));
    }
    {
        let mut e = entry_arc.lock().await;
        if let Some(d) = e.driver.as_mut() {
            d.prompted = true;
        }
        let _ = e.append_event(
            shared,
            "opencode.prompt_accepted",
            DURABLE,
            None,
            json!({"message_id": v.pointer("/data/id"), "native_session_id": native}),
        );
    }
    // 6) event native → spool POC07
    let mut reconnects = 0u32;
    loop {
        if is_terminal(&entry_arc).await {
            return Ok(());
        }
        match tokio::time::timeout(Duration::from_secs(15), es.next_event()).await {
            Err(_) => {
                if let Some((ok, outcome)) = poll_outcome(&api, &native, prompt_ms).await {
                    driver_terminal(shared, sid, ok, &outcome).await;
                    return Ok(());
                }
                // E0407-R3: a request the runtime gave up on may come without any event.
                let asking = entry_arc
                    .lock()
                    .await
                    .driver
                    .as_ref()
                    .is_some_and(|d| !d.pending.is_empty());
                if asking {
                    refresh_pending(&entry_arc, &api, &native).await;
                }
            }
            Ok(Ok(Some(ev))) => {
                let ty = ev
                    .get("type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                // A shell names its session in its own words; the reader sorts them out.
                if ty.starts_with("shell.") {
                    tell_terminal(&*entry_arc.lock().await, Signal::Event(ev));
                    continue;
                }
                if ev.pointer("/data/sessionID").and_then(|v| v.as_str()) != Some(native.as_str()) {
                    continue;
                }
                if ty.starts_with("session.tool.") {
                    let mut e = entry_arc.lock().await;
                    if let Some(d) = e.driver.as_mut() {
                        d.track_tool(&ty, &ev);
                    }
                    if matches!(
                        ty.as_str(),
                        "session.tool.input.started"
                            | "session.tool.called"
                            | "session.tool.success"
                            | "session.tool.failed"
                            | "session.tool.error"
                    ) {
                        tell_terminal(&e, Signal::Event(ev.clone()));
                    }
                }
                if native_event_kept(&ty) {
                    native_append(shared, &entry_arc, &ev).await;
                }
                if ty.starts_with("permission.") {
                    refresh_pending(&entry_arc, &api, &native).await;
                }
                if let Some(report) = provider_report(&ty, &ev) {
                    let model = fetch_model(&api, &native).await;
                    if let Some(d) = entry_arc.lock().await.driver.as_mut() {
                        d.model = model.or(d.model.take());
                        d.provider = report;
                    }
                }
                if ty == "session.execution.succeeded" {
                    driver_terminal(shared, sid, true, "succeeded").await;
                    return Ok(());
                }
                if ty.starts_with("session.execution.") && ty != "session.execution.started" {
                    let outcome = ty.trim_start_matches("session.execution.").to_string();
                    driver_terminal(shared, sid, false, &outcome).await;
                    return Ok(());
                }
            }
            Ok(Ok(None)) | Ok(Err(_)) => {
                reconnects += 1;
                if reconnects > 5 {
                    return Err("native event stream lost".to_string());
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
                if let Some((ok, outcome)) = poll_outcome(&api, &native, prompt_ms).await {
                    driver_terminal(shared, sid, ok, &outcome).await;
                    return Ok(());
                }
                // E05.03: events were lost, so which call is still open is no longer known.
                if let Some(d) = entry_arc.lock().await.driver.as_mut() {
                    d.tools.clear();
                    d.ended_tool = None;
                }
                if let Ok(next) = api.open_events().await {
                    es = next;
                    tell_terminal(&*entry_arc.lock().await, Signal::Resync);
                }
            }
        }
    }
}

async fn handle_permission_reply(
    parsed: &Parsed,
    api: Option<Api>,
    native: Option<String>,
    pending: Vec<Value>,
    data: &str,
) -> Value {
    let refused = |id: &str, code: &str, message: &str| {
        with_effect(err_response(id, code, message), "refused")
    };
    let (Some(api), Some(native)) = (api, native) else {
        return refused(
            &parsed.request_id,
            "INPUT_FAILED",
            "native runtime is not ready for a reply",
        );
    };
    let Ok(req) = serde_json::from_str::<Value>(data) else {
        return refused(
            &parsed.request_id,
            "INVALID_REQUEST",
            "InputRequest data must be JSON",
        );
    };
    if req.get("kind").and_then(|v| v.as_str()) != Some("permission_reply") {
        return refused(
            &parsed.request_id,
            "INPUT_UNSUPPORTED",
            "only permission_reply input is supported for opencode sessions",
        );
    }
    let rid = req.get("request_id").and_then(|v| v.as_str()).unwrap_or("");
    let decision = req.get("decision").and_then(|v| v.as_str()).unwrap_or("");
    if rid.is_empty()
        || !rid
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return refused(
            &parsed.request_id,
            "INVALID_REQUEST",
            "request_id has invalid characters",
        );
    }
    if !["once", "reject"].contains(&decision) {
        return refused(
            &parsed.request_id,
            "INVALID_REQUEST",
            "decision must be once or reject",
        );
    }
    if !pending
        .iter()
        .any(|p| p.get("id").and_then(|v| v.as_str()) == Some(rid))
    {
        return refused(
            &parsed.request_id,
            "NOT_FOUND",
            "no such pending permission request",
        );
    }
    match api
        .request(
            "POST",
            &format!("/api/session/{native}/permission/{rid}/reply"),
            Some(&json!({"decision": decision})),
            Duration::from_secs(10),
        )
        .await
    {
        Ok((status, _)) if (200..300).contains(&status) => json!({
            "protocol_version": 1,
            "type": "InputResponse",
            "request_id": parsed.request_id,
            "ok": true,
            "session_id": parsed.session_id,
            "decision": decision,
            "request": rid,
            "effect": "applied",
        }),
        // A definite answer of the runtime: this reply changed nothing.
        Ok((status, v)) if (400..500).contains(&status) => refused(
            &parsed.request_id,
            "INPUT_FAILED",
            &format!("native reply refused: HTTP {status} {v}"),
        ),
        // The runtime may or may not have taken it.
        Ok((status, v)) => with_effect(
            err_response(
                &parsed.request_id,
                "INPUT_FAILED",
                &format!("native reply unclear: HTTP {status} {v}"),
            ),
            "uncertain",
        ),
        Err(e) => with_effect(
            err_response(&parsed.request_id, "INPUT_FAILED", &e),
            "uncertain",
        ),
    }
}

fn get_entry(shared: &Shared, session_id: &str) -> Option<Arc<tokio::sync::Mutex<SessionEntry>>> {
    shared
        .sessions
        .lock()
        .expect("sessions mutex poisoned")
        .get(session_id)
        .cloned()
}

fn exit_json(exit: &DirectExit) -> Value {
    json!({
        "success": exit.success,
        "code": exit.code,
        "signal": exit.signal,
    })
}

fn report_json(report: &CancellationReport, ended_by: &str) -> Value {
    json!({
        // What "clean" covers: the runtime's session plus every process below the Executor that
        // belongs to this execution, or might (`containment`). It does not cover work handed to a
        // process outside the Executor: that needs a kernel boundary (E04.05).
        "boundary": "session+ancestry",
        "tracking": "child_subreaper",
        "forced": report.forced,
        "ended_by": ended_by,
        "status": format!("{:?}", report.status),
        "direct_child_reaped": report.direct_child_reaped,
        "session_empty": report.session_empty,
        "subtree_verified": report.subtree_verified,
        "io_end_observed": report.io_end_observed,
        "io_workers_joined": report.io_workers_joined,
        "escaped": report.escaped,
        "unattributed": report.unattributed,
        "zombies": report.zombies,
        "elapsed_ms": report.elapsed.as_millis() as u64,
        "failure_detail": report.failure_detail,
    })
}

/// Read a ledger record together with whether this process is working on it, as one observation:
/// both under the ledger lock. A command is marked before its first record and unmarked after its
/// last one, and records change only under that lock, so "prepared and nobody working on it" is then
/// true, whichever of the two is read first (E04.06 F2, N1).
fn observe<L, R>(
    ledger: &std::sync::Mutex<L>,
    record: impl FnOnce(&mut L) -> R,
    in_progress: impl FnOnce() -> bool,
) -> (R, bool) {
    let mut held = ledger.lock().expect("ledger mutex poisoned");
    let found = record(&mut held);
    (found, in_progress())
}

/// Proof that this command started nothing and never will: its id was closed; it was interrupted
/// before anything was started (a later request with this id is only answered from the record); or
/// the operating system refused.
fn never_spawned(state: RecordState, outcome: Option<&str>, in_progress: bool) -> bool {
    state == RecordState::Voided
        || (state == RecordState::Prepared && !in_progress)
        || outcome.is_some_and(|o| o.starts_with(NOT_SPAWNED))
}

async fn handle_query(shared: &Arc<Shared>, principal: &str, parsed: &Parsed) -> Value {
    // Whoever only wants to know how it is going does not wait for a stop that is under way.
    let patient = parsed.payload["may_be_busy"] != true;
    if !patient {
        if let Some(entry_arc) = get_entry(shared, &parsed.session_id) {
            let wait = Duration::from_millis(300);
            if tokio::time::timeout(wait, entry_arc.lock()).await.is_err() {
                let progress = shared.progress.lock().expect("progress mutex poisoned");
                let ending = progress.get(&parsed.session_id).and_then(Progress::ending);
                return json!({
                    "protocol_version": 1,
                    "type": "QueryResponse",
                    "request_id": parsed.request_id,
                    "ok": true,
                    "session_id": parsed.session_id,
                    "busy": true,
                    "runtime": {"state": ending.unwrap_or("running"), "alive": "alive"},
                    "spawn_instance_id": shared.instance_id,
                });
            }
        }
    }
    // The list kept here follows the runtime's events; after a lost answer only the runtime itself
    // can say what it still waits for.
    if parsed.payload["fresh_permissions"] == true {
        if let Some(entry_arc) = get_entry(shared, &parsed.session_id) {
            let driver = {
                let e = entry_arc.lock().await;
                let d = e.driver.as_ref();
                d.and_then(|d| Some((d.api.clone()?, d.native_id.clone()?)))
            };
            let fresh = match driver {
                Some((api, native)) => refresh_pending(&entry_arc, &api, &native).await,
                None => false,
            };
            if !fresh {
                return err_response(
                    &parsed.request_id,
                    "RUNTIME_SILENT",
                    "the runtime did not give its list of permission requests",
                );
            }
        }
    }
    if let Some(entry_arc) = get_entry(shared, &parsed.session_id) {
        let mut entry = entry_arc.lock().await;
        if !entry.terminal_recorded && patient {
            if let Ok(Some(exit)) = entry.session.try_wait_direct() {
                let end = runtime_exit(&entry, &exit);
                finalize(shared, &mut entry, end, GRACE).await;
            }
        }
        entry.session.drain_pty();
        entry.measure(shared.config.sample_every);
        // R1 consistency: spool any newly drained PTY chunk BEFORE
        // capturing head_seq/output_tail, so the snapshot tail can
        // never contain text whose spool event is still unappended
        // (which the poller would then deliver again as live).
        entry.capture_pty_chunk(shared);
        let native_session_id = entry.native_view();
        // R1: head_seq is captured under the same entry lock as the
        // snapshot state below, so (phase, output_tail, head_seq) are
        // a consistent as-of-head snapshot.
        let head_seq = entry.next_seq.saturating_sub(1);
        if let Some(report) = entry.cached_report.clone() {
            let mut runtime = entry.runtime_json();
            runtime["slot_free"] = json!(!shared.is_native_open(&parsed.session_id));
            return json!({
                "protocol_version": 1,
                "type": "QueryResponse",
                "request_id": parsed.request_id,
                "ok": true,
                "session_id": parsed.session_id,
                "phase": entry.cached_phase.clone().unwrap_or_else(|| "TERMINATED".to_string()),
                "opencode_session_id": native_session_id,
                "runtime": runtime,
                "head_seq": head_seq,
                "root_pid": entry.session.root_pid,
                "sid": entry.session.sid,
                "output_tail": entry.tail_view(),
                "driver": entry.driver_json(),
                "spawn_instance_id": shared.instance_id,
                "spawn_count": shared.spawn_count(),
                "report": entry.report_view(&report, entry.ended_by),
                "direct_exit": entry.cached_exit.as_ref().map(exit_json),
            });
        }
        match entry.session.try_wait_direct() {
            // Unreachable in practice: an exit is settled above and leaves a report. Never call it
            // an end without one.
            Ok(Some(_)) => err_response(
                &parsed.request_id,
                "QUERY_FAILED",
                "the runtime ended and its cleanup is not finished",
            ),
            Ok(None) => {
                let census_pids: Vec<u32> = entry
                    .session
                    .census()
                    .map(|members| members.iter().map(|m| m.pid).collect())
                    .unwrap_or_default();
                json!({
                    "protocol_version": 1,
                    "type": "QueryResponse",
                    "request_id": parsed.request_id,
                    "ok": true,
                    "session_id": parsed.session_id,
                    "phase": "RUNNING",
                    "opencode_session_id": native_session_id,
                    "runtime": entry.runtime_json(),
                    "head_seq": head_seq,
                    "root_pid": entry.session.root_pid,
                    "sid": entry.session.sid,
                    "pgid": entry.session.pgid,
                    "output_tail": entry.tail_view(),
                "driver": entry.driver_json(),
                "spawn_instance_id": shared.instance_id,
                    "spawn_count": shared.spawn_count(),
                    "census_pids": census_pids,
                    "direct_reaped": false,
                })
            }
            Err(err) => err_response(
                &parsed.request_id,
                "QUERY_FAILED",
                &format!("try_wait failed: {err}"),
            ),
        }
    } else {
        // Ledger-only recovery (Option B, fail-closed): never respawn.
        let key = parsed
            .payload
            .get("idempotency_key")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .or_else(|| {
                shared
                    .ledger
                    .lock()
                    .expect("ledger mutex poisoned")
                    .records()
                    .into_iter()
                    .find(|r| r.session_id.as_deref() == Some(parsed.session_id.as_str()))
                    .map(|r| r.key)
            });
        let Some(key) = key else {
            return err_response(
                &parsed.request_id,
                "NOT_FOUND",
                "unknown session_id and no ledger record",
            );
        };
        let (found, in_progress) = observe(
            &shared.ledger,
            |ledger| match ledger.get(principal, &key) {
                None if parsed.payload["void_if_absent"] == true => {
                    ledger.void_if_absent(principal, &key).map(Some)
                }
                found => Ok(found),
            },
            || shared.is_in_progress(&key),
        );
        let record = match found {
            Ok(r) => r,
            Err(m) => return err_response(&parsed.request_id, "LEDGER_ERROR", &m),
        };
        let Some(record) = record else {
            return err_response(&parsed.request_id, "NOT_FOUND", "no ledger record for key");
        };
        // How it ended, if the Executor that owned it saw that and wrote it down.
        let end = &record.end;
        let ended = end["phase"].as_str().filter(|_| end["report"].is_object());
        let left = match containment::by_token() {
            _ if ended.is_some() || record.session_id.is_none() => Ok(Vec::new()),
            Ok(seen) => Ok(survivors(&record, &seen)),
            Err(err) => Err(err.to_string()),
        };
        let slot_free = !in_progress && nothing_left(shared, &record).await;
        let root_alive = record
            .pid
            .is_some_and(|pid| left.as_ref().is_ok_and(|l| l.contains(&pid)));
        let reconciled = record.state == RecordState::Executing && root_alive;
        let phase = match ended {
            Some(phase) => phase,
            None if reconciled => "RECONCILED_RUNNING",
            None if record.state == RecordState::Completed => "COMPLETED",
            None => "UNKNOWN",
        };
        let runtime = json!({
            "state": if ended == Some("CANCELLED") || ended == Some("COMPLETED") || ended == Some("FAILED") {
                "ended"
            } else {
                "unverified"
            },
            // Finding none proves nothing: this Executor was not there when they were started.
            "alive": match &left {
                Ok(l) if !l.is_empty() => "alive",
                _ if ended.is_some_and(|p| ["CANCELLED", "COMPLETED", "FAILED"].contains(&p)) => "stopped",
                _ => "unverifiable",
            },
            "slot_free": slot_free,
            "survivors": left.as_ref().ok(),
            "survey_error": left.as_ref().err(),
        });
        let head_seq = spool_head_seq(shared, &parsed.session_id);
        json!({
            "protocol_version": 1,
            "type": "QueryResponse",
            "request_id": parsed.request_id,
            "ok": true,
            "session_id": record.session_id,
            "spawn_instance_id": record.executor_instance_id,
            "idempotency_key": record.key,
            "ledger_phase": record.state.as_str(),
            "phase": phase,
            "reconciled": reconciled,
            "runtime": runtime,
            "recorded_end": ended.is_some(),
            "report": end["report"],
            "direct_exit": end["direct_exit"],
            "opencode_session_id": end["native_session_id"],
            "pid": record.pid,
            "sid": record.sid,
            "pgid": record.pgid,
            "never_spawned": never_spawned(record.state, record.outcome.as_deref(), in_progress),
            "in_progress": in_progress,
            "outcome": record.outcome,
            "head_seq": head_seq,
            "spawn_count": shared.spawn_count(),
        })
    }
}

/// Whether an end is beyond the reach of a later stop: it was not a stop itself, and it was proven.
/// An unproven one (possible while this Executor shuts down) still needs somebody to stop it.
fn stands(ended_by: &str, status: TerminalStatus) -> bool {
    ended_by != "cancel" && status == TerminalStatus::VerifiedCleanWithinSession
}

/// A stop that arrives after the execution ended, proven, on its own changes nothing: that outcome
/// stands and is what the answer reports (E04.06).
fn already_ended(shared: &Shared, parsed: &Parsed, entry: &SessionEntry) -> Option<Value> {
    let ended = entry.terminal_recorded && entry.unsettled.is_none();
    let report = entry
        .cached_report
        .as_ref()
        .filter(|r| ended && stands(entry.ended_by, r.status))?;
    Some(json!({
        "protocol_version": 1,
        "type": "QueryResponse",
        "request_id": parsed.request_id,
        "ok": true,
        "session_id": parsed.session_id,
        "phase": entry.cached_phase,
        "already_ended": true,
        "opencode_session_id": entry.native_view(),
        "root_pid": entry.session.root_pid,
        "sid": entry.session.sid,
        "output_tail": entry.tail_view(),
        "driver": entry.driver_json(),
        "spawn_instance_id": shared.instance_id,
        "spawn_count": shared.spawn_count(),
        "report": entry.report_view(report, entry.ended_by),
        "direct_exit": entry.cached_exit.as_ref().map(exit_json),
        "effect": "refused",
    }))
}

/// Which boot of this host is running. A process of another boot is certainly gone, whatever
/// boundary there was or was not. Empty when the kernel does not say.
fn host_boot_id() -> String {
    #[cfg(feature = "test-support")]
    if let Some(said) = std::env::var_os("AHQ_TEST_BOOT_ID_FILE")
        .and_then(|file| std::fs::read_to_string(file).ok())
    {
        return said.trim().to_string();
    }
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// E04.09 (E0402-R2): end what an earlier Executor left running. A process is signalled only when it
/// still carries the random token the ledger recorded for this execution, or is its very root (same
/// start time), and it is checked again right before the signal. Ending them frees the slot; it
/// proves nothing about processes that shed the token, so the attempt stays unresolved.
async fn stop_leftovers(shared: &Arc<Shared>, parsed: &Parsed) -> Value {
    let record = {
        let ledger = shared.ledger.lock().expect("ledger mutex poisoned");
        ledger
            .records()
            .into_iter()
            .find(|r| r.session_id.as_deref() == Some(&parsed.session_id))
    };
    let Some(record) = record else {
        return with_effect(
            err_response(&parsed.request_id, "NOT_FOUND", "unknown session_id"),
            "refused",
        );
    };
    // The processes as they were seen carrying the token: a signal checks that very identity
    // again, so a pid that was given to somebody else meanwhile is left alone.
    let living = || -> Result<Vec<ProcInfo>, String> {
        let seen = containment::by_token().map_err(|e| e.to_string())?;
        let mut all = record
            .anchor_id
            .as_ref()
            .and_then(|token| seen.get(token))
            .cloned()
            .unwrap_or_default();
        if let (Some(pid), Some(start)) = (record.pid, record.starttime) {
            let root = procfs::read_stat_optional(pid).ok().flatten();
            if let Some(root) = root.filter(|p| p.starttime == start) {
                if !all.iter().any(|p| p.pid == pid) {
                    all.push(root);
                }
            }
        }
        all.retain(ProcInfo::is_active);
        Ok(all)
    };
    // Test builds can play a process that will not go.
    let stays =
        cfg!(feature = "test-support") && std::env::var_os("AHQ_TEST_LEFTOVERS_STAY").is_some();
    let mut signalled = std::collections::BTreeSet::new();
    for signal in [libc::SIGTERM, libc::SIGKILL] {
        let left = match living() {
            Ok(left) => left,
            Err(m) => {
                return with_effect(
                    err_response(&parsed.request_id, "SURVEY_FAILED", &m),
                    "refused",
                )
            }
        };
        for process in left.iter().filter(|_| !stays) {
            if pidfd::signal_verified(process, signal).is_ok() {
                signalled.insert(process.pid);
            }
        }
        for _ in 0..40 {
            if living().is_ok_and(|l| l.is_empty()) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    let left: Vec<u32> = match living() {
        Ok(l) => l.iter().map(|p| p.pid).collect(),
        Err(m) => {
            return with_effect(
                err_response(&parsed.request_id, "SURVEY_FAILED", &m),
                "uncertain",
            )
        }
    };
    with_effect(
        json!({
            "protocol_version": 1,
            "type": "QueryResponse",
            "request_id": parsed.request_id,
            "ok": true,
            "session_id": parsed.session_id,
            "leftovers": {"signalled": signalled, "left": left},
        }),
        "applied",
    )
}

async fn handle_cancel(shared: &Arc<Shared>, parsed: &Parsed) -> Value {
    let Some(entry_arc) = get_entry(shared, &parsed.session_id) else {
        let started_before = {
            let ledger = shared.ledger.lock().expect("ledger mutex poisoned");
            let of = |r: &LedgerRecord| r.session_id.as_deref() == Some(&parsed.session_id);
            ledger.records().iter().any(of)
        };
        if started_before {
            if parsed.payload["leftovers"] == true {
                return stop_leftovers(shared, parsed).await;
            }
            return with_effect(
                err_response(
                    &parsed.request_id,
                    "RUNTIME_NOT_OWNED",
                    "an earlier Executor started this execution; this one cannot prove whose its \
                     processes are, so nothing was signalled",
                ),
                "refused",
            );
        }
        return with_effect(
            err_response(
                &parsed.request_id,
                "NOT_FOUND",
                "unknown session_id (no live session entry; nothing cancelled)",
            ),
            "refused",
        );
    };
    // E03: minta runtime native berhenti lewat API resmi (best effort); pohon
    // proses tetap ditutup dan diverifikasi di bawah.
    let interrupt_target = {
        let mut e = entry_arc.lock().await;
        if let Some(answer) = already_ended(shared, parsed, &e) {
            return answer;
        }
        match e.driver.as_mut() {
            Some(d) => {
                d.cancelling = true;
                d.api.clone().zip(d.native_id.clone())
            }
            None => None,
        }
    };
    if let Some((api, native)) = interrupt_target {
        let _ = api
            .request(
                "POST",
                &format!("/api/session/{native}/interrupt"),
                Some(&json!({})),
                Duration::from_secs(2),
            )
            .await;
    }
    drain_terminal(&entry_arc).await;
    let grace_ms = parsed
        .payload
        .get("grace_ms")
        .and_then(|v| v.as_u64())
        .unwrap_or(2000)
        .min(10_000);
    let mut entry = entry_arc.lock().await;
    if let Some(answer) = already_ended(shared, parsed, &entry) {
        return answer;
    }
    let grace = Duration::from_millis(grace_ms);
    finalize(shared, &mut entry, End::stop("cancel"), grace).await;
    let report = entry
        .cached_report
        .as_ref()
        .map(|r| entry.report_view(r, "cancel"));
    json!({
        "protocol_version": 1,
        "type": "QueryResponse",
        "request_id": parsed.request_id,
        "ok": true,
        "session_id": parsed.session_id,
        "phase": entry.cached_phase.clone().unwrap_or_default(),
        "opencode_session_id": entry.native_view(),
        "root_pid": entry.session.root_pid,
        "sid": entry.session.sid,
        "output_tail": entry.tail_view(),
                "driver": entry.driver_json(),
                "spawn_instance_id": shared.instance_id,
        "spawn_count": shared.spawn_count(),
        "report": report,
        "direct_exit": entry.cached_exit.as_ref().map(exit_json),
        "effect": "applied",
    })
}

async fn handle_input(shared: &Arc<Shared>, parsed: &Parsed) -> Value {
    let Some(entry_arc) = get_entry(shared, &parsed.session_id) else {
        return with_effect(
            err_response(&parsed.request_id, "NOT_FOUND", "unknown session_id"),
            "refused",
        );
    };
    let data = parsed
        .payload
        .get("data")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let driver_target = {
        let e = entry_arc.lock().await;
        e.driver
            .as_ref()
            .map(|d| (d.api.clone(), d.native_id.clone(), d.pending.clone()))
    };
    if let Some((api, native, pending)) = driver_target {
        let response = handle_permission_reply(parsed, api, native, pending, &data).await;
        if response["effect"] == "applied" {
            // Answered: do not offer it again before the runtime is asked for its list.
            if let Some(d) = entry_arc.lock().await.driver.as_mut() {
                d.pending.retain(|p| p["id"] != response["request"]);
            }
        }
        return response;
    }
    let entry = entry_arc.lock().await;
    if entry.is_opencode {
        return with_effect(
            err_response(
                &parsed.request_id,
                "INPUT_UNSUPPORTED",
                "opencode run sessions take their prompt at spawn; resume via a new SpawnRequest with native_session_id",
            ),
            "refused",
        );
    }
    match entry
        .session
        .pty_write_bounded(data.as_bytes(), Duration::from_secs(5))
    {
        Ok(()) => json!({
            "protocol_version": 1,
            "type": "InputResponse",
            "request_id": parsed.request_id,
            "ok": true,
            "session_id": parsed.session_id,
            "written": data.len(),
            "effect": "applied",
        }),
        // Part of it may have been written.
        Err(message) => with_effect(
            err_response(&parsed.request_id, "INPUT_FAILED", &message),
            "uncertain",
        ),
    }
}

fn spool_head_seq(shared: &Shared, stream_id: &str) -> u64 {
    let path = spool_path_for(shared, stream_id);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return 0;
    };
    let mut head = 0u64;
    for line in text.lines() {
        if let Ok(value) = serde_json::from_str::<Value>(line.trim()) {
            if let Some(seq) = value.get("stream_seq").and_then(|v| v.as_u64()) {
                if seq > head {
                    head = seq;
                }
            }
        }
    }
    head
}

/// POC07: serve spool events after a cursor. Works even when the
/// live session entry is gone (executor restart), as long as the
/// spool file persists — the file is the feed's durable source.
/// Events in one answer, well under the frame limit of the IPC.
const FEED_BYTES: usize = 600 * 1024;

fn handle_event_feed(shared: &Arc<Shared>, parsed: &Parsed) -> Value {
    let after_seq = parsed
        .payload
        .get("after_seq")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let limit = parsed
        .payload
        .get("limit")
        .and_then(|v| v.as_u64())
        .unwrap_or(200)
        .min(1000);
    let path = spool_path_for(shared, &parsed.session_id);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(_) => {
            return err_response(
                &parsed.request_id,
                "NOT_FOUND",
                "no event spool for session_id",
            )
        }
    };
    let mut events: Vec<Value> = Vec::new();
    let mut head_seq: u64 = 0;
    let mut oldest_seq: u64 = 0;
    let (mut size, mut full) = (0, false);
    for (index, line) in text.lines().enumerate() {
        let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let seq = value
            .get("stream_seq")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        if index == 0 {
            oldest_seq = seq;
        }
        if seq > head_seq {
            head_seq = seq;
        }
        // One answer has to fit into a frame of the IPC: the reader asks for the rest.
        if seq > after_seq && !full && (events.len() as u64) < limit {
            full = !events.is_empty() && size + line.len() > FEED_BYTES;
            if !full {
                size += line.len();
                events.push(value);
            }
        }
    }
    json!({
        "protocol_version": 1,
        "type": "EventFeedResponse",
        "request_id": parsed.request_id,
        "ok": true,
        "session_id": parsed.session_id,
        "generation": 1,
        "head_seq": head_seq,
        "oldest_seq": oldest_seq,
        "events": events,
        "spawn_count": shared.spawn_count(),
    })
}

/// E05.5.2: what is kept of the shells of an execution. Read only; it stays readable after the
/// execution and after a restart of the Executor.
async fn handle_terminal_read(shared: &Arc<Shared>, parsed: &Parsed) -> Value {
    let after = parsed.payload["after"].as_u64().unwrap_or(0);
    let execution = &parsed.session_id;
    let reading = shared
        .reading
        .lock()
        .expect("reading set")
        .contains(execution);
    let entry = get_entry(shared, execution);
    // The reader starts once the runtime is up.
    // Not asked while it is read: a stop holds the entry until it is done.
    let starting = match entry.filter(|_| !reading) {
        Some(e) => !e.lock().await.terminal_recorded,
        None => false,
    };
    let dir = terminal::folder(&shared.config.spool_dir.join("terminal"), execution);
    let page = terminal::read(&dir, after, terminal::PAGE_BYTES);
    let found = page.is_some();
    let page = page.unwrap_or_default();
    json!({
        "protocol_version": 1,
        "type": "TerminalReadResponse",
        "request_id": parsed.request_id,
        "ok": true,
        "found": found,
        "live": page.end.is_none() && (reading || starting),
        "complete": page.end.as_ref().is_some_and(|e| e["complete"] == true),
        "gathered_by": page.instance,
        "records": page.records,
        "first_seq": page.first_seq,
        "last_seq": page.last_seq,
        "has_more": page.has_more,
    })
}

async fn handle_conn(mut stream: UnixStream, shared: Arc<Shared>) {
    let peer = match identity::verify_peer(
        &stream,
        &shared.config.cp_identity_file,
        shared.config.allow_unverified_cgroup,
    ) {
        Ok(peer) => peer,
        Err(err) => {
            eprintln!("[poc01-executor] peer rejected: {err}");
            return;
        }
    };
    loop {
        let frame = match read_frame(&mut stream).await {
            Ok(Some(value)) => value,
            Ok(None) => return,
            Err(err) => {
                eprintln!("[poc01-executor] read_frame ended: {err}");
                return;
            }
        };
        let parsed = match validate_message(&frame) {
            Ok(parsed) => parsed,
            Err(message) => {
                let request_id = frame
                    .get("request_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let _ = write_frame(
                    &mut stream,
                    &err_response(&request_id, "INVALID_REQUEST", &message),
                )
                .await;
                continue;
            }
        };
        let effectful = matches!(
            parsed.msg_type.as_str(),
            "SpawnRequest" | "CancelRequest" | "InputRequest"
        );
        let bound_elsewhere = effectful
            && !parsed.ledger_ref.is_empty()
            && shared.ledger_facts()["ref"] != parsed.ledger_ref;
        let _running = effectful
            .then(|| shared.start_command(&parsed.idempotency_key))
            .flatten();
        let mut response = match parsed.msg_type.as_str() {
            // E04.06: a command belongs to the ledger it was bound to. Any other ledger does not
            // know it, so executing it there could be the second time.
            _ if bound_elsewhere => with_effect(
                err_response(
                    &parsed.request_id,
                    LEDGER_CHANGED,
                    "the Executor ledger is not the one this command was bound to",
                ),
                "refused",
            ),
            "SpawnRequest" => handle_spawn(&shared, &peer.principal, &parsed).await,
            "CancelRequest" | "InputRequest" => {
                handle_once(&shared, &peer.principal, &parsed).await
            }
            "QueryState" => handle_query(&shared, &peer.principal, &parsed).await,
            "EventFeed" => handle_event_feed(&shared, &parsed),
            "TerminalRead" => handle_terminal_read(&shared, &parsed).await,
            "RouteQuery" => {
                let name = parsed.payload["workdir"].as_str();
                json!({
                    "route": route_of(&shared, name),
                    "model": model_of(&shared, name),
                    "sources": sources_of(&shared, name),
                })
            }
            "Ping" => json!({
                "protocol_version": 1,
                "type": "PingResponse",
                "request_id": parsed.request_id,
                "ok": true,
                "pong": true,
                "native_busy": (parsed.payload["admission"] == true)
                    .then(|| native_busy(&shared))
                    .flatten(),
                "closing": shared.is_closing(),
                "resources": (parsed.payload["admission"] == true).then(|| shared.resources()),
                "slots": {"limited": shared.slots.is_some(), "count": shared.slots},
                "containment": {
                    "level": shared.means.level().as_str(),
                    "missing": shared.means.missing(),
                    "tracking": "child_subreaper",
                    "cgroup_v2": shared.means.cgroup_v2,
                    "cgroup_delegated": shared.means.cgroup_delegated,
                },
                "principal": peer.principal,
                "spawn_count": shared.spawn_count(),
                "ledger_epoch": shared.ledger.lock().expect("ledger mutex poisoned").epoch(),
            }),
            _ => err_response(&parsed.request_id, "INVALID_REQUEST", "unhandled type"),
        };
        // R2B F2: every answer (Spawn, Ping, QueryState, Cancel, EventFeed, errors) says which
        // Executor instance is speaking. `spawn_instance_id`, where present, says which instance
        // created the process the answer is about.
        if let Some(obj) = response.as_object_mut() {
            obj.insert("executor_instance_id".into(), json!(shared.instance_id));
            obj.insert("host_boot_id".into(), json!(host_boot_id()));
            let version = shared
                .runtime_version
                .lock()
                .expect("version mutex")
                .clone();
            // Not `runtime`: that key says how the process of an attempt is doing.
            obj.insert(
                "opencode".into(),
                json!({
                    "name": "opencode",
                    "version": version,
                    "reference": agent_hq_backend::runtime::REFERENCE_VERSION,
                    "compatibility": agent_hq_backend::runtime::compatibility(version.as_deref()),
                }),
            );
            let mut facts = shared.ledger_facts();
            if let Some(mark) = parsed.payload.get("ledger_mark") {
                let ledger = shared.ledger.lock().expect("ledger mutex poisoned");
                facts["continues"] = json!(ledger.continues(
                    mark["entries"].as_u64().unwrap_or(0),
                    mark["head"].as_str().unwrap_or(""),
                ));
            }
            obj.insert("ledger".into(), facts);
        }
        if write_frame(&mut stream, &response).await.is_err() {
            return;
        }
    }
}

fn provision_socket(config: &Config) -> std::io::Result<UnixListener> {
    std::fs::create_dir_all(&config.socket_dir)?;
    {
        let mut perms = std::fs::metadata(&config.socket_dir)?.permissions();
        perms.set_mode(0o710);
        std::fs::set_permissions(&config.socket_dir, perms)?;
    }
    match std::fs::symlink_metadata(&config.socket_path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "socket path is a symlink; refusing to bind",
                ));
            }
            if meta.file_type().is_socket() {
                std::fs::remove_file(&config.socket_path)?;
            } else {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "socket path exists and is not a socket; refusing to bind",
                ));
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    let listener = UnixListener::bind(&config.socket_path)?;
    {
        let mut perms = std::fs::metadata(&config.socket_path)?.permissions();
        perms.set_mode(0o660);
        std::fs::set_permissions(&config.socket_path, perms)?;
    }
    let meta = std::fs::metadata(&config.socket_path)?;
    if !meta.file_type().is_socket() || meta.permissions().mode() & 0o777 != 0o660 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "socket post-bind verification failed",
        ));
    }
    Ok(listener)
}

/// This Executor is asked to stop. Its runtimes cannot go on without it (it holds their terminals),
/// so they are ended the same way as by a stop, and how that went is kept in the ledger: the next
/// Executor can hand it on. Bounded; what is not proven in time stays unproven.
async fn close(shared: &Arc<Shared>) {
    shared
        .closing
        .store(true, std::sync::atomic::Ordering::SeqCst);
    // A start that is under way is either recorded by now or waited for.
    // Held until the process is gone: nothing starts any more. A start that takes even longer is left
    // to the next Executor, which finds its processes.
    let _gate = tokio::time::timeout(START_BOUND, shared.native_gate.lock()).await;
    let all: Vec<_> = {
        let sessions = shared.sessions.lock().expect("sessions mutex poisoned");
        sessions.values().cloned().collect()
    };
    let mut work = tokio::task::JoinSet::new();
    for entry_arc in all {
        let shared = Arc::clone(shared);
        work.spawn(async move {
            let mut entry = entry_arc.lock().await;
            let clean = entry
                .cached_report
                .as_ref()
                .is_some_and(|r| r.status == TerminalStatus::VerifiedCleanWithinSession);
            // Also after a stop that was not proven: this is the last chance to see it through.
            if !clean {
                let asked = entry.ended_by == "cancel";
                let end = End::stop(if asked { "cancel" } else { "executor_shutdown" });
                finalize(&shared, &mut entry, end, GRACE).await;
            }
        });
    }
    let everything = async { while work.join_next().await.is_some() {} };
    let in_time = tokio::time::timeout(CLOSE_BOUND, everything).await.is_ok();
    eprintln!("[poc01-executor] stopped; everything ended in time: {in_time}");
    std::process::exit(0);
}

const CLOSE_BOUND: Duration = Duration::from_secs(40);
const START_BOUND: Duration = Duration::from_secs(20);

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Before any thread exists: this process may be a runtime on its way into its cgroup.
    cgroup::enter_if_asked();
    run()
}

#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env()?;
    let settings = Settings::from(|name| std::env::var(name).ok())?;
    let retention_ms = parse_ms("POC01_RETENTION_MS", 86_400_000);
    let tombstone_ms = parse_ms("POC01_TOMBSTONE_MS", 604_800_000);
    let ledger = Ledger::open(
        &config.ledger_path,
        &config.epoch_path,
        retention_ms,
        tombstone_ms,
    )
    .map_err(|message| -> Box<dyn std::error::Error> { message.into() })?;
    ledger
        .verify_lock_ancestry()
        .map_err(|message| -> Box<dyn std::error::Error> { message.into() })?;
    let initial_count: u64 = std::fs::read_to_string(&config.spawn_count_file)
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0);
    // R4: before the first execution, so that no orphan is ever missed.
    containment::start_sweeper()?;
    let means = Means::probe();
    let slots = (!config.unsafe_concurrent_native)
        .then(|| allowed_slots(config.slots, means.level(), WORKSPACES_PROTECTED));
    let instance_id = new_instance_id()?;
    let ledger_scope = format!("{}.", ledger.id());
    let token_scope = format!("{ledger_scope}{instance_id}.");
    containment::set_scope(&token_scope);
    // Measured before the Executor moves into a cgroup of its own.
    let capacity = Capacity::probe(&Roots::real(), &disks(&config));
    let policy = Policy::resolve(&settings, &capacity, slots.map(|s| s as u64));
    let cgroups = match resources::own_cgroup() {
        Ok(own) => tokio::task::spawn_blocking(move || Cgroups::take(&own)).await?,
        Err(why) => Err(vec![format!("NO_CGROUP_V2: {why}")]),
    };
    eprintln!(
        "[poc01-executor] resource policy {} attempt={:?} budget={:?} enforcement={}",
        policy.revision,
        policy.attempt,
        policy.budget,
        cgroups
            .as_ref()
            .map_or_else(|why| why.join(", "), |_| "cgroup v2".to_string())
    );
    let shared = Arc::new(Shared {
        config: config.clone(),
        instance_id,
        ledger_scope,
        token_scope,
        tracked: std::sync::Mutex::new(HashSet::new()),
        ledger: std::sync::Mutex::new(ledger),
        sessions: std::sync::Mutex::new(HashMap::new()),
        spawn_count: std::sync::Mutex::new(initial_count),
        in_progress: std::sync::Mutex::new(HashSet::new()),
        native_open: std::sync::Mutex::new(BTreeSet::new()),
        native_gate: tokio::sync::Mutex::new(()),
        runtime_version: std::sync::Mutex::new(None),
        reading: Default::default(),
        progress: std::sync::Mutex::new(HashMap::new()),
        closing: std::sync::atomic::AtomicBool::new(false),
        means,
        slots,
        policy,
        cgroups,
        cpu_seen: std::sync::Mutex::new(None),
    });
    eprintln!(
        "[poc01-executor] containment={} missing={:?}",
        means.level().as_str(),
        means.missing()
    );
    shared.write_spawn_count_file();
    if config.opencode_server {
        tokio::spawn(ask_version(Arc::clone(&shared)));
    }
    let listener = provision_socket(&config)?;
    if let Some(ready) = &config.ready_file {
        if let Some(parent) = ready.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(
            ready,
            format!(
                "ready socket={} pid={}\n",
                config.socket_path.display(),
                std::process::id()
            ),
        );
    }
    eprintln!(
        "[poc01-executor] listening socket={} instance={} ledger_epoch={}",
        config.socket_path.display(),
        shared.instance_id,
        shared.ledger.lock().expect("ledger mutex poisoned").epoch()
    );
    let mut term = signal(SignalKind::terminate())?;
    let mut int = signal(SignalKind::interrupt())?;
    let asked = Arc::clone(&shared);
    tokio::spawn(async move {
        tokio::select! { _ = term.recv() => {}, _ = int.recv() => {} }
        close(&asked).await;
    });
    loop {
        match listener.accept().await {
            Ok((stream, _addr)) => {
                let handler_shared = Arc::clone(&shared);
                tokio::spawn(async move {
                    handle_conn(stream, handler_shared).await;
                });
            }
            Err(err) => {
                eprintln!("[poc01-executor] accept error: {err}");
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    fn told(d: &mut super::DriverState, ty: &str, data: serde_json::Value) -> serde_json::Value {
        d.track_tool(ty, &serde_json::json!({ "data": data }));
        d.activity()
    }

    #[test]
    fn a_tool_is_named_once_called_and_done_only_when_it_succeeded() {
        let mut d = super::DriverState::default();
        let start = serde_json::json!({"id": "a", "name": "write"});
        let id = serde_json::json!({"id": "a"});
        // The model is still writing the arguments: nothing has been called.
        assert!(told(&mut d, "session.tool.input.started", start.clone()).is_null());
        assert_eq!(
            told(&mut d, "session.tool.called", id.clone())["kind"],
            "writing"
        );
        // A call that failed did nothing.
        assert!(told(&mut d, "session.tool.failed", id.clone()).is_null());
        told(&mut d, "session.tool.input.started", start.clone());
        assert!(told(&mut d, "session.tool.failed", id.clone()).is_null());
        told(&mut d, "session.tool.input.started", start);
        told(&mut d, "session.tool.called", id.clone());
        let done = told(&mut d, "session.tool.success", id);
        assert!(done["ended_ms"].is_number(), "{done}");
        // "Just now" does not stay.
        d.ended_tool.as_mut().unwrap().ended_ms = Some(super::now_ms() - super::RECENT_MS - 1);
        assert!(d.activity().is_null());
    }

    #[test]
    fn web_tools_are_not_said_to_read_files() {
        for name in ["webfetch", "websearch", "codesearch"] {
            assert_eq!(super::tool_kind(name), "working", "{name}");
        }
    }

    #[test]
    fn words_in_quotes_or_a_text_block_run_no_test() {
        for c in [
            "echo \"a; npm test now\"",
            "git commit -m 'fix\nnpm test passes'",
            "cat > R.md <<EOF\npytest -q\nEOF",
            "cargo test --no-run",
            "npx jest --listTests",
            "vitest --version",
        ] {
            assert!(!super::runs_tests(c), "{c}");
        }
        assert!(super::runs_tests("echo \"go; now\" && npm test"));
    }

    #[test]
    fn a_command_is_a_test_only_when_it_runs_one() {
        for c in [
            "npm test",
            "cd web && npx vitest run",
            "cargo test --locked",
            "pytest -q",
        ] {
            assert!(super::runs_tests(c), "{c}");
        }
        for c in [
            "ls -la",
            "echo \"npm test\"",
            "cat jest.config.js",
            "npm testing",
        ] {
            assert!(!super::runs_tests(c), "{c}");
        }
    }

    use super::*;
    use std::future::Future;

    /// The switch for side-by-side fake runtimes opens nothing outside a test build.
    #[test]
    fn a_normal_build_refuses_the_concurrency_switch() {
        assert!(concurrency_switch(Some("1"), false).is_err());
        assert_eq!(concurrency_switch(Some("1"), true), Ok(true));
        for unset in [None, Some("0"), Some("")] {
            assert_eq!(concurrency_switch(unset, false), Ok(false));
        }
    }

    /// F2 + N1: a spawn that begins or ends during a query. Its records can only change under the
    /// ledger lock, so the lock must be held over both reads.
    #[test]
    fn a_spawn_during_a_query_is_never_reported_as_never_spawned() {
        let ledger = std::sync::Mutex::new(RecordState::Prepared);
        let free = || ledger.try_lock().is_ok();
        let (free_at_first, free_at_second) = observe(&ledger, |_| free(), free);
        assert!(!free_at_first && !free_at_second);
        // The same with a real second thread that spawns over and over.
        let marked = std::sync::atomic::AtomicBool::new(false);
        let set = |v| marked.store(v, std::sync::atomic::Ordering::SeqCst);
        std::thread::scope(|s| {
            s.spawn(|| {
                for _ in 0..20_000 {
                    set(true);
                    *ledger.lock().unwrap() = RecordState::Prepared;
                    *ledger.lock().unwrap() = RecordState::Executing;
                    set(false);
                }
            });
            *ledger.lock().unwrap() = RecordState::Executing;
            for _ in 0..20_000 {
                let (state, working) = observe(
                    &ledger,
                    |r| r.clone(),
                    || marked.load(std::sync::atomic::Ordering::SeqCst),
                );
                assert!(!never_spawned(state, None, working));
            }
        });
    }

    #[test]
    fn more_than_one_slot_needs_a_proven_boundary_and_separate_workspaces() {
        use Containment::{Degraded, Unverified, Verified};
        assert_eq!(allowed_slots(4, Verified, true), 4);
        for (level, protected) in [(Verified, false), (Degraded, true), (Unverified, true)] {
            assert_eq!(allowed_slots(4, level, protected), 1);
            assert_eq!(allowed_slots(0, level, protected), 0);
        }
    }

    /// The T04 finding of E04.05: a port the kernel may hand to somebody's outgoing connection.
    #[test]
    fn a_runtime_gets_a_port_no_outgoing_connection_can_take() {
        let range = std::fs::read_to_string("/proc/sys/net/ipv4/ip_local_port_range").unwrap();
        let low: u16 = range.split_whitespace().next().unwrap().parse().unwrap();
        let ports: HashSet<u16> = (0..50).map(|_| pick_port().unwrap()).collect();
        assert_eq!(ports.len(), 50, "handed out twice");
        assert!(ports.iter().all(|p| *p < low), "{ports:?} {low}");
    }

    /// Review A: `/proc` is read only after the end, and only while the slot is taken.
    /// Review C: one clear look is not enough, and an unclear one starts over.
    #[test]
    fn a_slot_is_given_back_after_two_clear_looks_in_a_row() {
        let mut l = Leftovers::default();
        let never = || -> bool { panic!("looked for nothing") };
        assert_eq!(l.check(false, true, never), None);
        assert_eq!(l.check(true, false, never), None);
        let seen = [true, false, true, true].map(|clear| l.check(true, true, || clear));
        assert_eq!(seen, [Some(false), Some(false), Some(false), Some(true)]);
    }

    /// Review B: who asks for a start while this Executor closes gets an answer at once, although
    /// the gate is never opened again; and who was waiting for the gate is not let in.
    #[tokio::test]
    async fn a_closing_executor_answers_and_lets_nobody_in() {
        let closing = std::sync::atomic::AtomicBool::new(false);
        let gate = tokio::sync::Mutex::new(());
        assert!(enter_gate(&closing, &gate).await.is_some());
        let held = gate.lock().await;
        let mut waiting = std::pin::pin!(enter_gate(&closing, &gate));
        std::future::poll_fn(|cx| {
            assert!(waiting.as_mut().poll(cx).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
        closing.store(true, std::sync::atomic::Ordering::SeqCst);
        let mut late = std::pin::pin!(enter_gate(&closing, &gate));
        std::future::poll_fn(|cx| {
            let answer = late.as_mut().poll(cx);
            assert!(matches!(answer, std::task::Poll::Ready(None)));
            std::task::Poll::Ready(())
        })
        .await;
        drop(held);
        assert!(waiting.await.is_none());
    }

    /// A stop is refused as "already ended" only for a proven end that was not a stop.
    #[test]
    fn only_a_proven_end_stands_against_a_stop() {
        use TerminalStatus::{EscapeDetected, VerifiedCleanWithinSession};
        for by in ["runtime_exit", "native_outcome", "executor_shutdown"] {
            assert!(stands(by, VerifiedCleanWithinSession));
            assert!(!stands(by, EscapeDetected), "{by}");
        }
        assert!(!stands("cancel", VerifiedCleanWithinSession));
    }

    /// Review D: what an Executor before E04.02 left behind carries a token of another form. The
    /// ledger still names it, so it takes a slot.
    #[test]
    fn strays_are_found_by_mark_and_by_record() {
        let marks = Marks {
            instance: "exi-new",
            ledger: "led-1.",
            own: "led-1.exi-new.",
        };
        let me = || vec![proc_of(71)];
        let old = record_of("exi-old", "4711-aa-0");
        let none = HashSet::new();
        let mut seen = HashMap::from([
            ("4711-aa-0".to_string(), me()),
            ("led-2.exi-z.1".to_string(), me()),
        ]);
        let found = strays(&marks, &seen, &[], &none);
        assert!(found.is_empty(), "nothing says whose these are: {found:?}");
        let found = strays(&marks, &seen, std::slice::from_ref(&old), &none);
        assert_eq!(
            found,
            BTreeMap::from([("4711-aa-0".into(), "earlier_executor")])
        );
        // A record of this instance is looked after elsewhere; a found one is counted once.
        let own = record_of("exi-new", "4711-aa-0");
        assert!(strays(&marks, &seen, &[own], &none).is_empty());
        let marked = "led-1.exi-old.1".to_string();
        seen.insert(marked.clone(), me());
        seen.insert("led-1.exi-new.7".into(), me());
        seen.insert("led-1.exi-new.8".into(), me());
        let tracked = HashSet::from(["led-1.exi-new.8".to_string()]);
        let found = strays(&marks, &seen, &[record_of("exi-old", &marked)], &tracked);
        let want = [
            (marked, "earlier_executor"),
            ("led-1.exi-new.7".into(), "this_executor"),
        ];
        assert_eq!(found, BTreeMap::from(want));
    }

    fn proc_of(pid: u32) -> ProcInfo {
        ProcInfo {
            pid,
            state: 'S',
            ppid: 1,
            pgrp: 1,
            session: 1,
            starttime: 1,
        }
    }

    fn record_of(instance: &str, token: &str) -> LedgerRecord {
        LedgerRecord {
            principal: "p".into(),
            key: "k".into(),
            payload_hash: String::new(),
            state: RecordState::Executing,
            session_id: Some("exec-1".into()),
            generation: 1,
            pid: None,
            starttime: None,
            sid: None,
            pgid: None,
            anchor: None,
            anchor_id: Some(token.into()),
            outcome: None,
            end: Value::Null,
            executor_instance_id: Some(instance.into()),
            created_ms: 0,
            updated_ms: 0,
        }
    }

    #[test]
    fn what_proves_that_nothing_was_started() {
        assert!(never_spawned(RecordState::Prepared, None, false));
        assert!(!never_spawned(RecordState::Prepared, None, true));
        assert!(never_spawned(RecordState::Voided, None, true));
        assert!(!never_spawned(RecordState::Executing, None, false));
        assert!(!never_spawned(RecordState::DispatchAttempted, None, false));
    }

    /// T09: the pid of a recorded root now belongs to another process. It is not taken for the root;
    /// the same pid with the recorded start time is.
    #[test]
    fn a_reused_pid_is_not_a_survivor() {
        let me = std::process::id();
        let start = a09_procfs::read_stat_optional(me)
            .unwrap()
            .unwrap()
            .starttime;
        let mut record = record_of("exi-old", "token-1");
        (record.pid, record.starttime) = (Some(me), Some(start + 1));
        let mut seen = HashMap::new();
        assert!(survivors(&record, &seen).is_empty());
        record.starttime = Some(start);
        assert_eq!(survivors(&record, &seen), [me]);
        // What carries the token is found whatever its pid; what carries another is not.
        record.pid = None;
        seen.insert("token-2".to_string(), vec![proc_of(70)]);
        assert!(survivors(&record, &seen).is_empty());
        seen.insert("token-1".to_string(), vec![proc_of(71), proc_of(72)]);
        assert_eq!(survivors(&record, &seen), [71, 72]);
    }

    /// E05.07: the event that names a tool is part of what is kept; its input, piece by piece, is not.
    #[test]
    fn the_name_of_a_tool_is_kept() {
        assert!(native_event_kept("session.tool.input.started"));
        assert!(!native_event_kept("session.tool.input.delta"));
        assert!(!native_event_kept("session.tool.input.ended"));
    }
}
