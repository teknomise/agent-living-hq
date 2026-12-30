//! The OpenCode runtime Agent HQ was verified with, which binary is started, and what decides the
//! model a new session gets. Used by the Executor.

use sha2::{Digest, Sha256};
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
    const NAMES: [&str; 2] = ["opencode.json", "opencode.jsonc"];
    let set = |name: &str| env(name).filter(|v| !v.is_empty());
    let global = set("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| set("HOME").map(|h| Path::new(&h).join(".config")))
        .map(|d| d.join("opencode"));
    let mut files: Vec<(&str, PathBuf)> = Vec::new();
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
    let mut hash = Sha256::new();
    let mut take = |kind: &str, content: &[u8]| {
        hash.update(kind.as_bytes());
        hash.update((content.len() as u64).to_le_bytes());
        hash.update(content);
    };
    for (kind, path) in files {
        if let Ok(content) = std::fs::read(path) {
            take(kind, &content);
        }
    }
    if let Some(content) = set("OPENCODE_CONFIG_CONTENT") {
        take("content", content.as_bytes());
    }
    format!("{:x}", hash.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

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
