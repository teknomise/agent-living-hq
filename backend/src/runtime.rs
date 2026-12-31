//! The OpenCode runtime Agent HQ was verified with, which binary is started, and what decides the
//! model a new session gets. Used by the Executor.

use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Every runtime behaviour in `docs/verification/` was measured with this version.
pub const REFERENCE_VERSION: &str = "2.5.1";

/// The version in what a runtime printed or answered: the last word, without the `v` that
/// `opencode --version` puts before it.
pub fn version_of(said: &str) -> Option<String> {
    let last = said.split_whitespace().last()?.trim_start_matches('v');
    (!last.is_empty()).then(|| last.chars().take(40).collect())
}

/// `verified` for the reference version only; anything else, or not known, is `unverified`.
pub fn compatibility(version: Option<&str>) -> &'static str {
    match version {
        Some(REFERENCE_VERSION) => "verified",
        _ => "unverified",
    }
}

/// The binary named in configuration. `AHQ_OPENCODE_BIN` wins over the older name. A name that is
/// not a full path is refused: nothing is looked up in PATH.
pub fn binary(named: Option<String>, older: Option<String>) -> Option<PathBuf> {
    let chosen = named.filter(|v| !v.is_empty()).or(older)?;
    Some(PathBuf::from(chosen)).filter(|p| p.is_absolute())
}

/// A digest of the configuration that decides the model of a new session in `workspace`, as
/// measured with the reference version: the global `opencode.json(c)`, those of the workspace and
/// of the folders above it, `OPENCODE_CONFIG` and `OPENCODE_CONFIG_CONTENT`. Equal configuration
/// gives an equal digest wherever it is. A change made by the provider or by connecting an account
/// is not seen.
pub fn route_fingerprint(env: impl Fn(&str) -> Option<String>, workspace: &Path) -> String {
    let mut hash = Sha256::new();
    for (kind, path, content) in configurations(&env, workspace) {
        hash.update(kind.as_bytes());
        match content {
            Some(content) => {
                hash.update((content.len() as u64).to_le_bytes());
                hash.update(content);
            }
            // Not read: a change still shows in its size or its time.
            None => {
                let about = path.and_then(|p| std::fs::metadata(p).ok());
                let size = about.as_ref().map_or(u64::MAX, |m| m.len());
                let time = about
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |t| t.as_nanos());
                hash.update(size.to_le_bytes());
                hash.update(time.to_le_bytes());
            }
        }
    }
    format!("{:x}", hash.finalize())
}

/// The model the configuration names for a session that has none, where that can be said: one
/// model by the precedence of the reference version, and no agent with a model of its own, which
/// would come first. `None`: it cannot be said.
pub fn named_model(env: impl Fn(&str) -> Option<String>, workspace: &Path) -> Option<String> {
    let found = configurations(&env, workspace);
    let mut named: Option<((u8, usize, usize), String)> = None;
    for (order, (kind, path, content)) in found.iter().enumerate() {
        let text = std::str::from_utf8(content.as_deref()?).ok()?;
        if *kind == "agent" {
            if text.lines().any(names_a_model) {
                return None;
            }
            continue;
        }
        let doc = jsonc(text)?;
        let own = |key: &str| {
            doc[key]
                .as_object()
                .is_some_and(|all| all.values().any(|a| !a["model"].is_null()))
        };
        if own("agent") || own("mode") {
            return None;
        }
        let Some(model) = doc["model"].as_str() else {
            continue;
        };
        let dir = path.as_deref().and_then(Path::parent);
        let hidden = dir.is_some_and(|d| d.ends_with(".opencode"));
        let depth = dir.map_or(0, |d| d.components().count()) - usize::from(hidden);
        // global < OPENCODE_CONFIG < project, outer to inner < .opencode < content.
        let rank = match *kind {
            "global" => (0, 0, order),
            "file" => (1, 0, order),
            "project" => (if hidden { 3 } else { 2 }, depth, order),
            _ => (4, 0, order),
        };
        if named.as_ref().is_none_or(|(best, _)| rank > *best) {
            named = Some((rank, model.to_string()));
        }
    }
    named
        .map(|(_, model)| model)
        .filter(|m| m.contains('/') && !m.contains('{'))
}

/// What is there: the kind of a configuration file, where it is, and its content if it can be read.
type Found = Vec<(&'static str, Option<PathBuf>, Option<Vec<u8>>)>;

/// More than any configuration or agent file; larger is not read.
const CONFIG_LIMIT: u64 = 1024 * 1024;
/// How many entries of agent folders are looked at before it is given up.
const AGENT_ENTRIES: usize = 500;

/// A file of a folder that anybody with a workspace may write: only a plain file is read, never
/// more than `limit`, and a pipe is not waited for. `Ok(None)`: there is none. `Err`: there is
/// something, and it cannot be said what is in it.
fn read_bounded(path: &Path, limit: u64) -> Result<Option<Vec<u8>>, ()> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let file = match std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
    {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => return Ok(None),
        Err(_) => return Err(()),
    };
    if !file.metadata().map_err(|_| ())?.is_file() {
        return Err(());
    }
    let mut content = Vec::new();
    // The size a file claims is not trusted: some claim none and never end.
    file.take(limit + 1)
        .read_to_end(&mut content)
        .map_err(|_| ())?;
    if content.len() as u64 > limit {
        return Err(());
    }
    Ok(Some(content))
}

/// A line of front matter that sets `model`, quoted or not.
fn names_a_model(line: &str) -> bool {
    let quote = ['"', '\''];
    line.trim_start()
        .trim_start_matches(quote)
        .strip_prefix("model")
        .is_some_and(|rest| rest.trim_start_matches(quote).trim_start().starts_with(':'))
}

/// What is there of the configuration files of `workspace`, in the order of the reference version.
fn configurations(env: &impl Fn(&str) -> Option<String>, workspace: &Path) -> Found {
    const NAMES: [&str; 2] = ["opencode.json", "opencode.jsonc"];
    let set = |name: &str| env(name).filter(|v| !v.is_empty());
    let global = set("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| set("HOME").map(|h| Path::new(&h).join(".config")))
        .map(|d| d.join("opencode"));
    let mut files: Vec<(&str, PathBuf)> = Vec::new();
    let mut agent_roots: Vec<PathBuf> = global.iter().cloned().collect();
    agent_roots.extend(workspace.ancestors().map(|d| d.join(".opencode")));
    if let Some(dir) = global {
        files.extend(NAMES.map(|n| ("global", dir.join(n))));
    }
    for dir in workspace.ancestors() {
        for n in NAMES {
            files.push(("project", dir.join(n)));
            files.push(("project", dir.join(".opencode").join(n)));
        }
    }
    if let Some(file) = set("OPENCODE_CONFIG") {
        files.push(("file", PathBuf::from(file)));
    }
    // `None` as content: something is there that cannot be read within bounds.
    let mut found: Found = files
        .into_iter()
        .filter_map(|(kind, path)| match read_bounded(&path, CONFIG_LIMIT) {
            Ok(None) => None,
            Ok(content) => Some((kind, Some(path), content)),
            Err(()) => Some((kind, Some(path), None)),
        })
        .collect();
    if let Some(content) = set("OPENCODE_CONFIG_CONTENT") {
        found.push(("content", None, Some(content.into_bytes())));
    }
    let mut left = AGENT_ENTRIES;
    for root in agent_roots {
        for sub in ["agent", "agents", "mode", "modes"] {
            agent_files(&root.join(sub), 0, &mut left, &mut found);
        }
    }
    found
}

/// The agents and modes written as files, which may name a model of their own.
fn agent_files(dir: &Path, depth: usize, left: &mut usize, found: &mut Found) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths = Vec::new();
    for entry in entries {
        match entry {
            Ok(entry) if *left > 0 => {
                *left -= 1;
                paths.push(entry.path());
            }
            _ => {
                found.push(("agent", Some(dir.to_path_buf()), None));
                break;
            }
        }
    }
    paths.sort();
    for path in paths {
        if path.is_dir() {
            if depth < 4 {
                agent_files(&path, depth + 1, left, found);
            } else {
                found.push(("agent", Some(path), None));
            }
        } else if path.extension().is_some_and(|e| e == "md") {
            match read_bounded(&path, KEY_FILE_LIMIT) {
                Ok(None) => {}
                Ok(content) => found.push(("agent", Some(path), content)),
                Err(()) => found.push(("agent", Some(path), None)),
            }
        }
    }
}

/// Which key and which endpoint a provider is used with, as far as the configuration says it.
/// Digests only. What is not named is the Executor's own login and the usual endpoint, which every
/// account shares. A key written into a folder keeps what it runs into to itself; only for a folder
/// the operator vouches for (`independent`) is it also an allowance apart from the shared one.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Source {
    pub credential: String,
    pub endpoint: String,
    /// What is held against the shared login does not concern this one.
    #[serde(default)]
    pub independent: bool,
}

pub const HOST_CREDENTIAL: &str = "host";
pub const USUAL_ENDPOINT: &str = "default";

impl Default for Source {
    fn default() -> Self {
        Self {
            credential: HOST_CREDENTIAL.into(),
            endpoint: USUAL_ENDPOINT.into(),
            independent: false,
        }
    }
}

/// JSON with comments and trailing commas, as `opencode.jsonc` may be written.
fn jsonc(text: &str) -> Option<serde_json::Value> {
    let mut out = String::with_capacity(text.len());
    let (mut in_string, mut escaped) = (false, false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            in_string = escaped || c != '"';
            escaped = !escaped && c == '\\';
            continue;
        }
        match (c, chars.peek()) {
            ('"', _) => {
                in_string = true;
                out.push(c);
            }
            ('/', Some('/')) => while chars.next_if(|n| *n != '\n').is_some() {},
            ('/', Some('*')) => {
                chars.next();
                let mut last = ' ';
                for n in chars.by_ref() {
                    if last == '*' && n == '/' {
                        break;
                    }
                    last = n;
                }
                out.push(' ');
            }
            ('}' | ']', _) => {
                let kept = out.trim_end().len();
                if out[..kept].ends_with(',') {
                    out.truncate(kept - 1);
                }
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    serde_json::from_str(&out).ok()
}

/// The keys and endpoints a workspace names for each provider in its own files: `apiKey` and the
/// authorization headers under `options`, and the base URL. All that it names counts, whichever
/// file wins, so that a folder which only repeats a key shares its allowance. What is configured
/// for every folder (global, `OPENCODE_CONFIG`, above the workspace) is the shared login and the
/// usual address, whatever it says and however it changes, as are the values the Executor itself
/// runs with. `{env:..}` and `{file:..}` are followed.
pub fn provider_sources(
    env: impl Fn(&str) -> Option<String>,
    workspace: &Path,
    vouched: bool,
    host_values: &BTreeSet<String>,
) -> BTreeMap<String, Source> {
    type Named = BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>;
    let (mut own, mut everybodys): (Named, Named) = Default::default();
    // Only digests are kept, and a file is read once however often it is named: a folder decides
    // neither how much memory this takes.
    let mut read = Read::new();
    for (kind, path, content) in configurations(&env, workspace) {
        let text = content.and_then(|c| String::from_utf8(c).ok());
        let Some(config) = text.and_then(|t| jsonc(&t)) else {
            continue;
        };
        let base = path.as_deref().and_then(Path::parent).unwrap_or(workspace);
        let mine = kind == "project" && base.starts_with(workspace);
        let named = if mine { &mut own } else { &mut everybodys };
        for section in ["provider", "providers"] {
            let Some(providers) = config.get(section).and_then(|p| p.as_object()) else {
                continue;
            };
            for (id, value) in providers {
                let entry = named.entry(id.clone()).or_default();
                for options in ["options", "settings"] {
                    collect(&value[options], &env, base, &mut read, entry);
                }
            }
        }
    }
    let hosts: BTreeSet<String> = host_values.iter().map(|v| digest_of(v)).collect();
    let named = own.into_iter().map(|(id, (mut keys, mut urls))| {
        if let Some((shared_keys, shared_urls)) = everybodys.get(&id) {
            keys.retain(|k| !shared_keys.contains(k));
            urls.retain(|u| !shared_urls.contains(u));
        }
        (id, (keys, urls))
    });
    named
        .map(|(id, (mut keys, urls))| {
            keys.retain(|k| !hosts.contains(k));
            let digest = |values: BTreeSet<String>, unnamed: &str| {
                if values.is_empty() {
                    return unnamed.to_string();
                }
                let mut hash = Sha256::new();
                for v in values {
                    hash.update((v.len() as u64).to_le_bytes());
                    hash.update(v.as_bytes());
                }
                format!("{:x}", hash.finalize())
            };
            // A key that cannot be resolved is nothing anybody can vouch for.
            let independent =
                vouched && !keys.is_empty() && !keys.iter().any(|k| k.starts_with(UNRESOLVED));
            let source = Source {
                credential: digest(keys, HOST_CREDENTIAL),
                endpoint: digest(urls, USUAL_ENDPOINT),
                independent,
            };
            (id, source)
        })
        // What is the usual is not said.
        .filter(|(_, source)| *source != Source::default())
        .collect()
}

type Read = std::collections::HashMap<PathBuf, Option<String>>;

/// Marks a key or address that is named but cannot be resolved.
const UNRESOLVED: char = '?';

fn digest_of(value: &str) -> String {
    format!("{:x}", Sha256::digest(value.as_bytes()))
}

fn collect(
    options: &serde_json::Value,
    env: &impl Fn(&str) -> Option<String>,
    base: &Path,
    read: &mut Read,
    found: &mut (BTreeSet<String>, BTreeSet<String>),
) {
    let plain = |name: &str| name.to_ascii_lowercase().replace(['_', '-'], "");
    // What cannot be followed is still something of the folder's own, not the shared login.
    let mut value = |v: &serde_json::Value| {
        let text = v.as_str().filter(|t| !t.is_empty())?;
        Some(follow(text, env, base, read).unwrap_or_else(|| {
            let mut unresolved = String::from(UNRESOLVED);
            unresolved.push_str(&digest_of(text));
            unresolved
        }))
    };
    for (name, v) in options.as_object().into_iter().flatten() {
        match plain(name).as_str() {
            "apikey" => found.0.extend(value(v)),
            "baseurl" | "url" | "endpoint" => found.1.extend(value(v)),
            "headers" => {
                for (header, v) in v.as_object().into_iter().flatten() {
                    if ["authorization", "xapikey", "apikey"].contains(&plain(header).as_str()) {
                        found.0.extend(value(v));
                    }
                }
            }
            _ => {}
        }
    }
}

/// Large enough for any key; more is not a key.
const KEY_FILE_LIMIT: u64 = 64 * 1024;

/// The digest of what `text` stands for.
fn follow(
    text: &str,
    env: &impl Fn(&str) -> Option<String>,
    base: &Path,
    read: &mut Read,
) -> Option<String> {
    let inside = |prefix: &str| text.strip_prefix(prefix).and_then(|t| t.strip_suffix('}'));
    if let Some(name) = inside("{env:") {
        return env(name).filter(|v| !v.is_empty()).map(|v| digest_of(&v));
    }
    if let Some(file) = inside("{file:") {
        let file = match file.strip_prefix("~/") {
            Some(rest) => Path::new(&env("HOME")?).join(rest),
            None => base.join(file),
        };
        return read
            .entry(file)
            .or_insert_with_key(|file| {
                let content = read_bounded(file, KEY_FILE_LIMIT).ok()??;
                let key = String::from_utf8(content).ok()?;
                Some(key.trim()).filter(|k| !k.is_empty()).map(digest_of)
            })
            .clone();
    }
    Some(digest_of(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_named_model_follows_the_precedence_of_the_reference_version() {
        let root = std::env::temp_dir().join(format!("ahq-model-{}", std::process::id()));
        let work = root.join("repo/ws");
        std::fs::create_dir_all(work.join(".opencode")).unwrap();
        std::fs::create_dir_all(root.join("home/.config/opencode")).unwrap();
        let home = root.join("home");
        let env = |content: Option<&'static str>| {
            let home = home.to_string_lossy().into_owned();
            move |key: &str| match key {
                "HOME" => Some(home.clone()),
                "OPENCODE_CONFIG_CONTENT" => content.map(String::from),
                _ => None,
            }
        };
        let put = |at: &str, text: &str| std::fs::write(root.join(at), text).unwrap();
        let is = |content, model: Option<&str>| {
            assert_eq!(named_model(env(content), &work).as_deref(), model);
        };
        is(None, None);
        put(
            "home/.config/opencode/opencode.json",
            r#"{"model":"p/global"}"#,
        );
        is(None, Some("p/global"));
        put("repo/opencode.json", r#"{"model":"p/outer"}"#);
        is(None, Some("p/outer"));
        put(
            "repo/ws/opencode.jsonc",
            "{/* c */ \"model\": \"p/inner\",}",
        );
        is(None, Some("p/inner"));
        put("repo/ws/.opencode/opencode.json", r#"{"model":"p/hidden"}"#);
        is(None, Some("p/hidden"));
        is(Some(r#"{"model":"p/content"}"#), Some("p/content"));
        is(Some(r#"{"agent":{"build":{"model":"p/a"}}}"#), None);
        is(Some(r#"{"model":"{env:M}"}"#), None);
        is(Some("not json"), None);
        std::fs::create_dir_all(work.join(".opencode/agent")).unwrap();
        put(
            "repo/ws/.opencode/agent/build.md",
            "---\nmodel: p/md\n---\n",
        );
        is(None, None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Review M4, M3, B1: nothing is read without end, an agent file is part of the configuration
    /// wherever it lies, and what the operator configures for everybody is the shared login.
    #[test]
    fn what_a_folder_holds_is_read_within_bounds() {
        let root = std::env::temp_dir().join(format!("ahq-bound-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = |d: &str| {
            std::fs::create_dir_all(root.join(d)).unwrap();
            root.join(d)
        };
        let put = |at: &str, text: &str| std::fs::write(root.join(at), text).unwrap();
        dir("home/.config/opencode");
        let home = root.join("home").to_string_lossy().into_owned();
        let env = |key: &str| (key == "HOME").then(|| home.clone());
        let source = |work: &Path| {
            provider_sources(env, work, false, &BTreeSet::new())
                .remove("p")
                .unwrap_or_default()
        };

        let (pipe, zero) = (dir("pipe"), dir("zero"));
        let fifo = pipe.join("opencode.json");
        // Not `mkfifo` the program: a child forked here would hold the locks of other tests.
        let name = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        std::os::unix::fs::symlink("/dev/zero", zero.join("opencode.json")).unwrap();
        for work in [&pipe, &zero] {
            assert_eq!(named_model(env, work), None);
            assert_eq!(source(work), Source::default());
            assert!(!route_fingerprint(env, work).is_empty());
        }
        let endless = dir("endless");
        put(
            "endless/opencode.json",
            r#"{"provider":{"p":{"options":{"apiKey":"{file:/proc/self/pagemap}"}}}}"#,
        );
        // Named and not readable: the folder's own, which nobody can vouch for.
        let unread = source(&endless);
        assert!(unread.credential != HOST_CREDENTIAL && !unread.independent);

        let agents = dir("agents");
        put("agents/opencode.json", r#"{"model":"p/free"}"#);
        assert_eq!(named_model(env, &agents).as_deref(), Some("p/free"));
        let before = route_fingerprint(env, &agents);
        dir("agents/.opencode/agents/deep");
        put(
            "agents/.opencode/agents/deep/build.md",
            "---\nmodel: p/held\n---\n",
        );
        assert_eq!(named_model(env, &agents), None);
        assert_ne!(route_fingerprint(env, &agents), before);

        put(
            "home/.config/opencode/opencode.json",
            r#"{"provider":{"p":{"options":{"apiKey":"everybodys","baseURL":"http://all"}}}}"#,
        );
        assert_eq!(source(&dir("plain")), Source::default());
        let junk = dir("junk");
        put(
            "junk/opencode.json",
            r#"{"provider":{"p":{"options":{"headers":{"x-api-key":"junk"}}}}}"#,
        );
        let own = source(&junk);
        assert!(own.credential != HOST_CREDENTIAL && !own.independent);
        assert_eq!(own.endpoint, USUAL_ENDPOINT);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Review M4, N4, M3: a key that cannot be resolved is still the folder's own, a quoted agent
    /// key counts, and many references to one large file cost one reading of it.
    #[test]
    fn what_cannot_be_resolved_is_the_folders_own() {
        let root = std::env::temp_dir().join(format!("ahq-own-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("ws/.opencode/agent")).unwrap();
        let work = root.join("ws");
        let env = |_: &str| None;
        let many: Vec<String> = (0..20_000)
            .map(|i| format!(r#""a{i}":{{"options":{{"apiKey":"{{file:k}}"}}}}"#))
            .collect();
        std::fs::write(work.join("k"), vec![b'k'; 60_000]).unwrap();
        std::fs::write(
            work.join("opencode.json"),
            format!(
                r#"{{"model":"p/free","provider":{{"p":{{"options":{{"apiKey":"{{env:UNSET}}"}}}},{}}}}}"#,
                many.join(",")
            ),
        )
        .unwrap();
        let t0 = std::time::Instant::now();
        let all = provider_sources(env, &work, true, &BTreeSet::new());
        assert!(t0.elapsed() < std::time::Duration::from_secs(10));
        let p = &all["p"];
        assert!(p.credential != HOST_CREDENTIAL && !p.independent, "{p:?}");
        assert!(all["a1"].independent);
        std::fs::write(
            work.join(".opencode/agent/build.md"),
            "---\n\"model\" : p/held\n---\n",
        )
        .unwrap();
        assert_eq!(named_model(env, &work), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_folder_shares_the_host_login_until_it_names_a_key() {
        let root = std::env::temp_dir().join(format!("ahq-src-{}", std::process::id()));
        let ws = |name: &str, config: &str| {
            let dir = root.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("opencode.jsonc"), config).unwrap();
            dir
        };
        let env = |name: &str| (name == "K").then(|| "key-1".to_string());
        let hosts = BTreeSet::from(["the-host-key".to_string()]);
        let vouched = |dir: &Path, vouched: bool| {
            provider_sources(env, dir, vouched, &hosts)
                .remove("p")
                .unwrap_or_default()
        };
        let of = |dir: &Path| vouched(dir, true);
        let plain = ws("plain", r#"{"model": "p/m"}"#);
        assert_eq!(of(&plain), Source::default());
        let typed = ws(
            "typed",
            "{ // mine\n \"provider\": {\"p\": {\"options\": {\"apiKey\": \"key-1\",},},}, /* x */ }",
        );
        let referred = ws(
            "env",
            r#"{"provider":{"p":{"options":{"apiKey":"{env:K}"}}}}"#,
        );
        assert_ne!(of(&typed).credential, HOST_CREDENTIAL);
        assert_eq!(of(&typed), of(&referred));
        std::fs::write(root.join("key"), "key-1\n").unwrap();
        let filed = ws(
            "file",
            r#"{"provider":{"p":{"options":{"apiKey":"{file:../key}"}}}}"#,
        );
        assert_eq!(of(&filed), of(&typed));
        // Another address with no key of its own is still the host's allowance.
        let moved = ws(
            "url",
            r#"{"provider":{"p":{"options":{"baseURL":"http://x"}}}}"#,
        );
        assert_eq!(of(&moved).credential, HOST_CREDENTIAL);
        assert_ne!(of(&moved).endpoint, USUAL_ENDPOINT);
        assert!(of(&typed).independent && !vouched(&typed, false).independent);
        let hosted = ws(
            "host",
            r#"{"provider":{"p":{"options":{"apiKey":"the-host-key"}}}}"#,
        );
        assert_eq!(of(&hosted), Source::default());
        let elsewhere = ws(
            "other",
            r#"{"provider":{"p":{"xToken":"1","options":{"token":"2"}}}}"#,
        );
        assert_eq!(of(&elsewhere), Source::default());
        let endless = ws(
            "big",
            r#"{"provider":{"p":{"options":{"apiKey":"{file:big}"}}}}"#,
        );
        std::fs::write(endless.join("big"), vec![b'k'; 70_000]).unwrap();
        assert!(of(&endless).credential != HOST_CREDENTIAL && !of(&endless).independent);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_the_reference_is_verified() {
        assert_eq!(compatibility(Some("2.5.1")), "verified");
        assert_eq!(compatibility(Some("2.7.0")), "unverified");
        assert_eq!(compatibility(None), "unverified");
    }

    #[test]
    fn a_binary_is_a_full_path_from_configuration() {
        let some = |s: &str| Some(s.to_string());
        assert_eq!(binary(some("/a"), some("/b")), Some("/a".into()));
        assert_eq!(binary(None, some("/b")), Some("/b".into()));
        assert_eq!(binary(some("opencode"), some("/b")), None);
        assert_eq!(binary(None, None), None);
    }
}
