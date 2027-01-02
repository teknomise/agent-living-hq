//! E05 Batch 5.2: the one reader of the shells of an execution. The Executor tells it what the
//! runtime reported; it pages the output by cursor, reduces it (`terminal`) and keeps it. It
//! never starts or sends anything, and nothing it fails at changes the execution.

use crate::oc_api::Api;
use crate::terminal::{self, is_binary, pieces, Sanitizer, Scrubber, Spool};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};

const PAUSE: Duration = Duration::from_millis(500);
const ASK_LIMIT: Duration = Duration::from_secs(3);
/// What one request asks for, and the most requests for one shell before the others have theirs.
const CHUNK: u64 = 64 * 1024;
const REQUESTS: usize = 4;
/// Further behind than this, the middle is skipped and said to be missing.
const BACKLOG: u64 = 1024 * 1024;
/// Looks without anything new after which a line without an end is shown.
const IDLE_LOOKS: u32 = 4;
const FAILURES: u32 = 6;
/// The last look at the shells may take this long; the execution ends either way.
const LAST_LOOK: Duration = Duration::from_millis(1500);
const COMMAND_CHARS: usize = 2000;

pub enum Signal {
    /// An event of the runtime about a shell or a tool.
    Event(Value),
    /// Events were lost: ask which shells run.
    Resync,
    /// No more will come. Read what is left and say so.
    Finish(Option<oneshot::Sender<()>>),
}

/// The executions whose shells are being read.
pub type Reading = Arc<Mutex<HashSet<String>>>;

pub struct Setup {
    pub root: PathBuf,
    pub execution: String,
    pub instance: String,
    pub share: u64,
    pub api: Api,
    pub native: String,
    pub directory: String,
    /// Values that must never be shown, whatever their shape.
    pub known_secrets: Vec<String>,
}

struct Shell {
    call: String,
    cursor: u64,
    sanitizer: Sanitizer,
    scrubber: Scrubber,
    quiet: u32,
    failures: u32,
    /// How much the runtime said there is.
    size: u64,
}

#[derive(Default)]
struct Call {
    tool: String,
    /// Its output was read from a shell: the final result would only repeat it.
    read: bool,
}

struct Collector {
    api: Api,
    native: String,
    location: String,
    spool: Spool,
    known: Vec<String>,
    shells: BTreeMap<String, Shell>,
    calls: HashMap<String, Call>,
    lost: bool,
    broken: bool,
}

fn encoded(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'/' => {
                (b as char).to_string()
            }
            b => format!("%{b:02X}"),
        })
        .collect()
}

/// An id as it may be kept; one that is not plain is not kept.
fn plain(id: Option<&str>) -> String {
    id.filter(|id| plain_id(id)).unwrap_or("").to_string()
}

fn status_of(status: &Value) -> &'static str {
    match status.as_str() {
        Some("exited") => "exited",
        Some("timeout") => "timeout",
        Some("killed") => "killed",
        _ => "unknown",
    }
}

/// Ids of the runtime go into paths of requests to it.
fn plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Takes the execution out of those being read, however its reader ends.
struct Done(Reading, String);

impl Drop for Done {
    fn drop(&mut self) {
        if let Ok(mut set) = self.0.lock() {
            set.remove(&self.1);
        }
    }
}

pub fn start(setup: Setup, reading: Reading) -> Option<mpsc::UnboundedSender<Signal>> {
    let names = reading.clone();
    terminal::prune(
        &setup.root,
        terminal::TOTAL_BYTES,
        terminal::KEPT_FOR_MS,
        &|name| {
            names.lock().expect("reading set").iter().any(|e| {
                terminal::folder(&setup.root, e).file_name() == Some(std::ffi::OsStr::new(name))
            })
        },
    );
    let dir = terminal::folder(&setup.root, &setup.execution);
    let spool = match Spool::create(dir, setup.share, &setup.instance) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[terminal] {}: output is not kept: {e}", setup.execution);
            return None;
        }
    };
    let (tx, rx) = mpsc::unbounded_channel();
    let collector = Collector {
        location: format!("location%5Bdirectory%5D={}", encoded(&setup.directory)),
        api: setup.api,
        native: setup.native,
        spool,
        known: setup.known_secrets,
        shells: BTreeMap::new(),
        calls: HashMap::new(),
        lost: false,
        broken: false,
    };
    reading
        .lock()
        .expect("reading set")
        .insert(setup.execution.clone());
    let done = Done(reading, setup.execution);
    tokio::spawn(async move {
        let _done = done;
        collector.run(rx).await;
    });
    Some(tx)
}

impl Collector {
    async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Signal>) {
        let mut look = tokio::time::Instant::now() + PAUSE;
        loop {
            let signal = tokio::select! {
                signal = rx.recv() => signal,
                () = tokio::time::sleep_until(look), if !self.shells.is_empty() => {
                    for id in self.shells.keys().cloned().collect::<Vec<_>>() {
                        self.read(&id).await;
                    }
                    look = tokio::time::Instant::now() + PAUSE;
                    continue;
                }
            };
            match signal {
                Some(Signal::Event(event)) => {
                    if self.shells.is_empty() {
                        look = tokio::time::Instant::now() + PAUSE;
                    }
                    self.event(&event).await;
                }
                Some(Signal::Resync) => self.resync().await,
                Some(Signal::Finish(reply)) => {
                    self.finish().await;
                    if let Some(reply) = reply {
                        let _ = reply.send(());
                    }
                    return;
                }
                None => {
                    self.finish().await;
                    return;
                }
            }
        }
    }

    fn keep(&mut self, kind: &str, fields: Value) {
        if let Err(e) = self.spool.append(kind, fields) {
            if !std::mem::replace(&mut self.broken, true) {
                eprintln!("[terminal] output is not kept: {e}");
            }
        }
    }

    fn gap(&mut self, reason: &str, shell: &str) {
        self.keep("gap", json!({"reason": reason, "shell_id": shell}));
    }

    fn output(&mut self, shell: &str, call: &str, cursor: u64, text: &str) {
        for piece in pieces(text) {
            self.keep(
                "output",
                json!({"shell_id": shell, "call_id": call, "cursor": cursor, "text": piece}),
            );
        }
    }

    /// Text of the runtime that is not read from a shell: a command line, a final result.
    fn reduced(&self, text: &str) -> String {
        let mut scrubber = Scrubber::new(self.known.clone());
        scrubber.last(&Sanitizer::default().push(text))
    }

    async fn event(&mut self, event: &Value) {
        let text = |at: &str| event.pointer(at).and_then(Value::as_str);
        match event["type"].as_str().unwrap_or("") {
            "shell.created" => {
                let info = event["data"]["info"].clone();
                self.begin(&info);
            }
            "shell.exited" => {
                if let Some(id) = text("/data/id").map(String::from) {
                    let status = status_of(&event["data"]["status"]);
                    let exit = event["data"]["exit"].clone();
                    self.end(&id, status, exit, None).await;
                }
            }
            "session.tool.input.started" => {
                let name = self.reduced(text("/data/name").unwrap_or(""));
                let call = self.calls.entry(plain(text("/data/id")));
                call.or_default().tool = name.chars().take(64).collect();
            }
            "session.tool.called" => {
                let id = plain(text("/data/id"));
                let tool = self.calls.entry(id.clone()).or_default().tool.clone();
                self.keep("tool", json!({"call_id": id, "tool": tool}));
            }
            ty @ ("session.tool.success" | "session.tool.failed" | "session.tool.error") => {
                let id = plain(text("/data/id"));
                let call = self.calls.remove(&id).unwrap_or_default();
                // A shell still open ends first, so that its output stands before its tool's end.
                let open: Vec<String> = self
                    .shells
                    .iter()
                    .filter(|(_, s)| s.call == id)
                    .map(|(k, _)| k.clone())
                    .collect();
                for shell in open {
                    self.read(&shell).await;
                }
                let read = call.read || self.calls.remove(&id).is_some_and(|c| c.read);
                if !read && matches!(call.tool.as_str(), "bash" | "shell") {
                    let all: String = event["data"]["content"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|c| c["text"].as_str())
                        .collect();
                    let all = self.reduced(&all);
                    for piece in pieces(&all) {
                        self.keep(
                            "output",
                            json!({"call_id": id, "source": "final_result", "text": piece}),
                        );
                    }
                }
                let meta = &event["data"]["metadata"];
                let status = if ty == "session.tool.success" {
                    "success"
                } else {
                    "failed"
                };
                self.keep(
                    "tool_end",
                    json!({"call_id": id, "status": status, "exit": meta["exit"].as_i64(),
                           "truncated": meta["truncated"] == true}),
                );
            }
            _ => {}
        }
    }

    fn begin(&mut self, info: &Value) {
        let id = info["id"].as_str().unwrap_or("");
        let of_us = info["metadata"]["sessionID"].as_str() == Some(self.native.as_str());
        if !of_us || !plain_id(id) || self.shells.contains_key(id) {
            return;
        }
        let call = plain(info["metadata"]["callID"].as_str());
        let command: String = self
            .reduced(info["command"].as_str().unwrap_or(""))
            .chars()
            .take(COMMAND_CHARS)
            .collect();
        self.keep(
            "shell_start",
            json!({"shell_id": id, "call_id": call, "command": command}),
        );
        self.shells.insert(
            id.to_string(),
            Shell {
                call,
                cursor: 0,
                sanitizer: Sanitizer::default(),
                scrubber: Scrubber::new(self.known.clone()),
                quiet: 0,
                failures: 0,
                size: 0,
            },
        );
    }

    async fn ask(&self, path: &str) -> Option<(u16, Value)> {
        let sep = if path.contains('?') { '&' } else { '?' };
        let path = format!("{path}{sep}{}", self.location);
        self.api.request("GET", &path, None, ASK_LIMIT).await.ok()
    }

    /// Reads what is new. `false`: it could not be read.
    async fn read(&mut self, id: &str) -> bool {
        let mut new = false;
        for _ in 0..REQUESTS {
            let Some(shell) = self.shells.get(id) else {
                return true;
            };
            if shell.failures >= FAILURES {
                return false;
            }
            let from = shell.cursor;
            let path = format!("/api/shell/{id}/output?cursor={from}&limit={CHUNK}");
            let answer = self.ask(&path).await;
            let page = match &answer {
                Some((200, v)) => v["data"]["output"]
                    .as_str()
                    .zip(v["data"]["cursor"].as_u64().zip(v["data"]["size"].as_u64())),
                _ => None,
            };
            let shell = self.shells.get_mut(id).expect("shell");
            let Some((text, (cursor, size))) = page else {
                shell.failures += 1;
                if shell.failures == 1 {
                    self.lost = true;
                    let reason = match answer {
                        Some((404, _)) => "output_gone",
                        _ => "output_unreadable",
                    };
                    self.gap(reason, id);
                }
                return false;
            };
            shell.failures = 0;
            if cursor <= from {
                break;
            }
            new = true;
            shell.quiet = 0;
            shell.cursor = cursor;
            shell.size = size;
            let call = shell.call.clone();
            let binary = is_binary(text);
            let ready = if binary {
                shell.sanitizer = Sanitizer::default();
                shell.scrubber.broken_off()
            } else {
                let clean = shell.sanitizer.push(text);
                shell.scrubber.push(&clean)
            };
            // Far behind: the head is kept, the middle is skipped, the tail follows.
            let skip = size.saturating_sub(cursor) > BACKLOG;
            if skip {
                shell.cursor = size - CHUNK;
                shell.sanitizer = Sanitizer::default();
            }
            let cut = if skip {
                let cut = shell.scrubber.broken_off();
                shell.scrubber.skipped();
                cut
            } else {
                String::new()
            };
            self.calls.entry(call.clone()).or_default().read = true;
            self.output(id, &call, cursor, &ready);
            if binary {
                self.gap("binary_output", id);
            }
            if skip {
                self.output(id, &call, cursor, &cut);
                self.gap("output_too_large", id);
            }
            if cursor >= size {
                break;
            }
        }
        if !new {
            if let Some(shell) = self.shells.get_mut(id) {
                shell.quiet += 1;
                if shell.quiet == IDLE_LOOKS {
                    let (ready, call, at) =
                        (shell.scrubber.idle(), shell.call.clone(), shell.cursor);
                    self.output(id, &call, at, &ready);
                }
            }
        }
        true
    }

    /// Reads to the end and closes the shell. `why`: it did not end by itself.
    async fn end(&mut self, id: &str, status: &str, exit: Value, why: Option<&str>) {
        if !self.shells.contains_key(id) {
            return;
        }
        let since = Instant::now();
        loop {
            let before = self.shells[id].cursor;
            let read = self.read(id).await;
            if !read || self.shells[id].cursor == before || since.elapsed() > LAST_LOOK {
                break;
            }
        }
        let mut shell = self.shells.remove(id).expect("shell");
        let short = shell.failures == 0 && shell.cursor < shell.size;
        let rest = shell.scrubber.finish();
        self.output(id, &shell.call, shell.cursor, &rest);
        if short {
            self.lost = true;
            self.gap("output_incomplete", id);
        }
        if let Some(why) = why {
            self.lost = true;
            self.gap(why, id);
        }
        self.keep(
            "shell_end",
            json!({"shell_id": id, "call_id": shell.call, "status": status, "exit": exit.as_i64()}),
        );
    }

    async fn resync(&mut self) {
        let listed = self.ask("/api/shell").await;
        self.lost = true;
        self.gap("event_stream_lost", "");
        let Some((200, v)) = listed else {
            return;
        };
        let running: Vec<&Value> = v["data"].as_array().into_iter().flatten().collect();
        let ended: Vec<String> = self
            .shells
            .keys()
            .filter(|id| !running.iter().any(|i| i["id"] == id.as_str()))
            .cloned()
            .collect();
        for id in ended {
            self.close_as_the_runtime_says(&id).await;
        }
        for info in running {
            self.begin(info);
        }
    }

    /// Closes a shell with the status the runtime gives for it now.
    async fn close_as_the_runtime_says(&mut self, id: &str) {
        match self.ask(&format!("/api/shell/{id}")).await {
            Some((200, v)) if v["data"]["status"] != "running" => {
                let status = status_of(&v["data"]["status"]);
                let exit = v["data"]["exit"].clone();
                self.end(id, status, exit, None).await;
            }
            Some((200, _)) => {
                self.end(id, "unknown", Value::Null, Some("ended_while_running"))
                    .await
            }
            _ => {
                self.end(id, "unknown", Value::Null, Some("runtime_unavailable"))
                    .await
            }
        }
    }

    async fn finish(&mut self) {
        let since = Instant::now();
        for id in self.shells.keys().cloned().collect::<Vec<_>>() {
            if since.elapsed() < LAST_LOOK {
                self.close_as_the_runtime_says(&id).await;
            } else {
                self.end(&id, "unknown", Value::Null, Some("runtime_unavailable"))
                    .await;
            }
        }
        let complete = !self.lost && !self.broken;
        self.keep("end", json!({"complete": complete}));
    }
}
