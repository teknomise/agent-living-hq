//! What a workspace is to the scheduler (E04.04): a place that at most one execution may write to.
//!
//! A registration id is a name, not an identity: two ids, a symbolic link or a bind mount can mean
//! the same files, and one directory can lie inside another. So a place is known by its canonical
//! path and by the file system identity of the directory and of everything above it.
//!
//! Not covered: a part of a workspace that is mounted a second time elsewhere (only the mounted
//! directory itself is recognised, not what is above it), links *inside* a workspace that point into another one, and programs Agent HQ did
//! not start. A runtime has a shell and the user of the Executor; only a user of its own could stop
//! it from writing elsewhere.

use serde::{Deserialize, Serialize};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// Canonical, absolute.
    pub path: String,
    /// `device:inode` of the directory itself, then of each directory above it.
    pub chain: Vec<String>,
}

impl Place {
    pub fn of(dir: &Path) -> std::io::Result<Self> {
        let path = std::fs::canonicalize(dir)?;
        let mut chain = Vec::new();
        for d in path.ancestors() {
            let m = std::fs::metadata(d)?;
            chain.push(format!("{}:{}", m.dev(), m.ino()));
        }
        Ok(Self {
            path: path.to_string_lossy().into_owned(),
            chain,
        })
    }

    /// Something was written there and nobody can tell where: it overlaps with everything.
    pub fn anywhere() -> Self {
        Self {
            path: "/".into(),
            chain: Vec::new(),
        }
    }

    /// The same directory, or one inside the other: both could write the same file.
    pub fn overlaps(&self, other: &Self) -> bool {
        let within = |a: &Self, b: &Self| {
            Path::new(&a.path).starts_with(&b.path)
                || b.chain.first().is_some_and(|top| a.chain.contains(top))
        };
        within(self, other) || within(other, self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("ahq-place-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("a/inner")).unwrap();
        std::fs::create_dir_all(d.join("ab")).unwrap();
        std::os::unix::fs::symlink(d.join("a"), d.join("alias")).unwrap();
        d
    }

    /// T07, T08.
    #[test]
    fn the_same_files_are_one_place_whatever_they_are_called() {
        let d = dir("same");
        let at = |p: &str| Place::of(&d.join(p)).unwrap();
        let a = at("a");
        for same in ["alias", "a/../a", "alias/inner", "a/inner", "."] {
            assert!(a.overlaps(&at(same)) && at(same).overlaps(&a), "{same}");
        }
        assert!(!a.overlaps(&at("ab")), "a common beginning is no overlap");
        assert!(!at("ab").overlaps(&at("a/inner")));
        assert!(Place::anywhere().overlaps(&a) && a.overlaps(&Place::anywhere()));
        // Another path for the same directory, as a bind mount gives it.
        let mounted = Place {
            path: "/elsewhere/x".into(),
            chain: vec![a.chain[0].clone(), "9:9".into()],
        };
        assert!(mounted.overlaps(&a) && mounted.overlaps(&at("a/inner")));
        assert!(!mounted.overlaps(&at("ab")));
        assert!(Place::of(&d.join("nowhere")).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
