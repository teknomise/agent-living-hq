//! E05 Batch 5.1.1: logouts the server has taken and the database has not, kept where a restart of
//! the Control Plane does not lose them. A small file beside the database: the database is the very
//! thing that fails when this is needed. It holds hashes of tokens, never a token.
//!
//! A request is written down before the database is asked anything, and is in force only once the
//! caller says so; after a restart everything written down is in force. When the list is full, every
//! login issued until then is refused instead of one being forgotten.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// Logouts waiting for the database at most, of each kind: of logins this process has accepted,
/// and of cookies it has not seen.
pub const CAP: usize = 4096;

#[derive(Clone, Copy)]
struct Held {
    /// Until when it matters.
    until: u64,
    /// Refused already.
    on: bool,
    /// For a login this process has accepted. Anybody can make up a cookie and ask to log it out:
    /// those are kept apart, so that they never close anybody else.
    known: bool,
}

#[derive(Default)]
struct State {
    /// Token hash -> the logout of it.
    ended: HashMap<String, Held>,
    /// Logins this process has accepted: token hash -> when they run out.
    seen: HashMap<String, u64>,
    /// Every login issued until this moment is refused.
    cutoff_ms: Option<u64>,
}

pub struct LogoutHold {
    file: Option<PathBuf>,
    /// The longest a login lives: nothing is kept longer than that.
    ttl_ms: u64,
    state: Mutex<State>,
    /// One write of the file at a time; who only asks does not wait for the disk.
    writing: Mutex<()>,
}

impl LogoutHold {
    /// Without a folder, or with one that cannot be made, what is held is held in memory only.
    /// A record that is there and cannot be read is an error: it must not be started without.
    pub fn open(folder: Option<&Path>, name: &str, ttl_ms: u64, now: u64) -> Result<Self, String> {
        let file = folder.and_then(|dir| match private_dir(dir) {
            Ok(()) => Some(dir.join(name)),
            Err(e) => {
                eprintln!(
                    "[agent-hq-server] logouts cannot be kept in {}: {e}",
                    dir.display()
                );
                None
            }
        });
        let mut state = State::default();
        let mut rewrite = false;
        if let Some(file) = &file {
            match std::fs::read_to_string(file) {
                Ok(text) => match parse(&text) {
                    Some(read) => state = read,
                    // Whose logouts it held is not known: all of them, then.
                    None => {
                        eprintln!("[agent-hq-server] the record of logouts is damaged: every earlier login is refused");
                        state.cutoff_ms = Some(now);
                        rewrite = true;
                    }
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("{}: {e}", file.display())),
            }
        }
        let hold = Self {
            file,
            ttl_ms,
            state: Mutex::new(state),
            writing: Mutex::new(()),
        };
        if rewrite {
            hold.save();
        }
        Ok(hold)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("logout hold mutex poisoned")
    }

    /// A login was accepted.
    pub fn seen(&self, hash: &str, expires_ms: u64, now: u64) {
        let mut state = self.lock();
        if !state.seen.contains_key(hash) {
            state.seen.retain(|_, expires| *expires > now);
            state.seen.insert(hash.to_string(), expires_ms);
        }
    }

    /// Room for the logout of `hash`, made if need be. False: there is none, and nothing changed.
    fn admit(&self, state: &mut State, hash: &str, now: u64) -> bool {
        state.ended.retain(|_, held| held.until > now);
        let known = state.seen.contains_key(hash);
        if let Some(held) = state.ended.get_mut(hash) {
            // A cookie nobody had seen may have shown to be a login since.
            held.known |= known;
            return true;
        }
        if state.ended.values().filter(|h| h.known == known).count() >= CAP {
            if !known {
                return false;
            }
            state.cutoff_ms = Some(now);
            state.ended.retain(|_, held| !held.known);
        }
        let held = Held {
            until: now + self.ttl_ms,
            on: false,
            known,
        };
        state.ended.insert(hash.to_string(), held);
        true
    }

    /// Write down a logout that was asked for. True: a restart will not lose it.
    pub fn record(&self, hash: &str, now: u64) -> bool {
        if !self.admit(&mut self.lock(), hash, now) {
            return false;
        }
        self.save()
    }

    /// From now on the login is refused. True: also after a restart.
    pub fn enforce(&self, hash: &str, now: u64) -> bool {
        {
            let mut state = self.lock();
            if !self.admit(&mut state, hash, now) {
                return false;
            }
            if let Some(held) = state.ended.get_mut(hash) {
                held.on = true;
            }
        }
        // Written again: what was recorded may have been withdrawn by another request.
        self.save()
    }

    /// The request turned out to end nothing. What is in force already stays.
    pub fn withdraw(&self, hash: &str) {
        {
            let mut state = self.lock();
            if state.ended.get(hash).is_none_or(|held| held.on) {
                return;
            }
            state.ended.remove(hash);
        }
        self.save();
    }

    /// The database has it: nothing is left to keep.
    pub fn release(&self, hash: &str) {
        if self.lock().ended.remove(hash).is_some() {
            self.save();
        }
    }

    /// Whether this login is refused: by its own logout, or as one from before the list was full.
    /// `expires_ms` of a login says when it was issued.
    pub fn refuses(&self, hash: &str, expires_ms: Option<u64>, now: u64) -> bool {
        let state = self.lock();
        let its_own = state
            .ended
            .get(hash)
            .is_some_and(|held| held.on && held.until > now);
        let from_before = state
            .cutoff_ms
            .zip(expires_ms)
            .is_some_and(|(cut, expires)| expires <= cut + self.ttl_ms);
        its_own || from_before
    }

    /// What the database still has to be told: the logouts in force, and the latest expiry of the
    /// logins refused for being from before the list was full.
    pub fn waiting(&self, now: u64) -> (Vec<String>, Option<u64>) {
        let state = self.lock();
        let hashes = state
            .ended
            .iter()
            .filter(|(_, held)| held.on && held.until > now)
            .map(|(hash, _)| hash.clone())
            .collect();
        (hashes, state.cutoff_ms.map(|cut| cut + self.ttl_ms))
    }

    /// The database has ended every login up to `expires_ms`.
    pub fn cutoff_stored(&self, expires_ms: u64) {
        {
            let mut state = self.lock();
            if state.cutoff_ms.map(|cut| cut + self.ttl_ms) != Some(expires_ms) {
                return;
            }
            state.cutoff_ms = None;
        }
        self.save();
    }

    /// Whole, synced and renamed into place: a crash leaves the old record or the new one.
    fn save(&self) -> bool {
        let Some(file) = &self.file else {
            return false;
        };
        // The disk takes its time: the threads that serve others go on without this one.
        tokio::task::block_in_place(|| self.write(file))
    }

    fn write(&self, file: &Path) -> bool {
        let _writing = self.writing.lock().expect("logout record mutex poisoned");
        let text = {
            let state = self.lock();
            let of = |known: bool| -> HashMap<&str, u64> {
                state
                    .ended
                    .iter()
                    .filter(|(_, held)| held.known == known)
                    .map(|(hash, held)| (hash.as_str(), held.until))
                    .collect()
            };
            serde_json::json!({"cutoff_ms": state.cutoff_ms, "ended": of(true), "unknown": of(false)})
                .to_string()
        };
        let written = replace(file, text.as_bytes());
        if let Err(e) = &written {
            eprintln!("[agent-hq-server] logout record not written: {e}");
        }
        written.is_ok()
    }
}

fn parse(text: &str) -> Option<State> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let mut ended = HashMap::new();
    let mut read = |of: &serde_json::Value, known: bool| -> Option<()> {
        for (hash, until) in of.as_object()? {
            // Written down is in force: what the request turned out to be is not known any more.
            let until = until.as_u64()?;
            ended.insert(
                hash.clone(),
                Held {
                    until,
                    on: true,
                    known,
                },
            );
        }
        Some(())
    };
    read(v.get("ended")?, true)?;
    if let Some(unknown) = v.get("unknown") {
        read(unknown, false)?;
    }
    let cutoff_ms = match v.get("cutoff_ms")? {
        serde_json::Value::Null => None,
        at => Some(at.as_u64()?),
    };
    Some(State {
        ended,
        cutoff_ms,
        ..State::default()
    })
}

/// A folder only this user enters.
fn private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

fn replace(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let next = file.with_extension("tmp");
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&next)?;
    out.write_all(bytes)?;
    out.sync_all()?;
    std::fs::rename(&next, file)?;
    match file.parent() {
        Some(dir) => std::fs::File::open(dir)?.sync_all(),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TTL: u64 = 1_000_000;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ahq-hold-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn open(dir: &Path, now: u64) -> LogoutHold {
        LogoutHold::open(Some(dir), "logouts.json", TTL, now).unwrap()
    }

    #[test]
    fn what_is_written_down_is_in_force_for_the_next_process() {
        let dir = folder("restart");
        let first = open(&dir, 10);
        assert!(first.record("a", 10));
        assert!(
            !first.refuses("a", None, 11),
            "not before the caller says so"
        );
        let next = open(&dir, 20);
        assert!(next.refuses("a", None, 20));
        assert!(!next.refuses("b", Some(TTL + 20), 20), "nobody else");
        next.release("a");
        assert!(!open(&dir, 30).refuses("a", None, 30));
    }

    #[test]
    fn a_request_that_ends_nothing_is_withdrawn_and_one_in_force_is_not() {
        let dir = folder("withdraw");
        let hold = open(&dir, 10);
        hold.record("a", 10);
        hold.withdraw("a");
        assert!(!open(&dir, 11).refuses("a", None, 11));
        hold.record("b", 10);
        hold.enforce("b", 10);
        hold.withdraw("b");
        assert!(hold.refuses("b", None, 11));
    }

    #[test]
    fn nothing_is_kept_longer_than_a_login_lives() {
        let dir = folder("ttl");
        let hold = open(&dir, 10);
        hold.record("a", 10);
        hold.enforce("a", 10);
        assert!(hold.refuses("a", None, 10 + TTL - 1));
        assert!(!hold.refuses("a", None, 10 + TTL));
        assert_eq!(hold.waiting(10 + TTL).0, Vec::<String>::new());
    }

    #[test]
    fn a_full_list_refuses_every_earlier_login_instead_of_forgetting_one() {
        let dir = folder("full");
        let hold = open(&dir, 10);
        hold.seen("first", 10 + TTL, 10);
        hold.record("first", 10);
        hold.enforce("first", 10);
        for i in 0..CAP {
            hold.seen(&format!("n{i}"), 20 + TTL, 20);
            hold.record(&format!("n{i}"), 20);
        }
        // Issued before (or at) the overflow: refused, the first one included.
        assert!(hold.refuses("first", Some(10 + TTL), 21));
        assert!(hold.refuses("another account", Some(20 + TTL), 21));
        // Issued after it: as usual.
        assert!(!hold.refuses("signed in again", Some(21 + TTL), 22));
        assert!(open(&dir, 30).refuses("first", Some(10 + TTL), 30));
        assert_eq!(hold.waiting(30).1, Some(20 + TTL));
        hold.cutoff_stored(20 + TTL);
        assert_eq!(open(&dir, 31).waiting(31).1, None);
    }

    #[test]
    fn a_damaged_record_refuses_every_earlier_login() {
        let dir = folder("damaged");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("logouts.json"), "{\"ended\":").unwrap();
        let hold = open(&dir, 50);
        assert!(hold.refuses("anything", Some(50 + TTL), 51));
        assert!(
            open(&dir, 60).refuses("anything", Some(50 + TTL), 60),
            "kept"
        );
    }

    /// Review B1: anybody can ask to log out with a made-up cookie. That must not close others.
    #[test]
    fn made_up_logouts_never_close_other_logins() {
        let dir = folder("junk");
        let hold = open(&dir, 10);
        hold.seen("real", 10 + TTL, 10);
        for i in 0..CAP + 10 {
            hold.record(&format!("junk{i}"), 20);
            hold.enforce(&format!("junk{i}"), 20);
        }
        assert!(!hold.refuses("anybody", Some(20 + TTL), 21));
        assert_eq!(hold.waiting(21).1, None, "nothing is closed");
        assert!(!hold.record("one more made up", 22), "and that is said");
        // A login this process has accepted is still kept.
        assert!(hold.record("real", 22));
        assert!(hold.enforce("real", 22));
        assert!(open(&dir, 30).refuses("real", None, 30));
    }

    /// Review note 1: a request that turned out to end nothing withdraws what another relies on.
    #[test]
    fn enforcing_after_a_withdrawal_writes_it_again() {
        let dir = folder("race");
        let hold = open(&dir, 10);
        hold.record("a", 10);
        hold.withdraw("a");
        assert!(hold.enforce("a", 10));
        assert!(open(&dir, 11).refuses("a", None, 11));
    }

    /// Review R1: a write that waits for the disk must not hold a thread that serves others.
    #[test]
    fn writing_the_record_does_not_hold_up_the_runtime() {
        let dir = folder("stall");
        let hold = std::sync::Arc::new(open(&dir, 10));
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .build()
            .unwrap();
        // The disk is slow: somebody is writing.
        let writing = hold.writing.lock().unwrap();
        let waiting = hold.clone();
        let recorded = runtime.spawn(async move { waiting.record("a", 10) });
        std::thread::sleep(std::time::Duration::from_millis(100));
        let (served, answer) = std::sync::mpsc::channel();
        runtime.spawn(async move { served.send(()).unwrap() });
        let other = answer.recv_timeout(std::time::Duration::from_secs(2));
        drop(writing);
        assert!(other.is_ok(), "the only worker was held by the write");
        assert!(runtime.block_on(recorded).unwrap());
    }

    #[test]
    fn a_folder_that_cannot_be_made_is_said() {
        let dir = folder("blocked");
        std::fs::write(&dir, "a file").unwrap();
        let hold = open(&dir.join("no"), 10);
        assert!(!hold.record("a", 10), "a restart would lose it");
        hold.enforce("a", 10);
        assert!(hold.refuses("a", None, 11), "refused while it runs");
        std::fs::remove_file(dir).unwrap();
    }

    #[test]
    fn a_record_that_cannot_be_read_stops_the_start() {
        let dir = folder("unreadable");
        std::fs::create_dir_all(dir.join("logouts.json")).unwrap();
        assert!(LogoutHold::open(Some(&dir), "logouts.json", TTL, 10).is_err());
    }
}
