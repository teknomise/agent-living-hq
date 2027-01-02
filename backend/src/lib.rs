//! POC03 OpenCode-core library (basis: POC01.1 integrated core).
//!
//! Reused proven modules (copied from A08/A09 POC sources, see
//! AHQ-E01-POC01.1-SOURCE-REPORT.md for the file-level provenance map):
//! - A08 process-tree stack: `session`, `cancellation`, `io`, `pidfd`, `procfs`
//! - A09 IPC stack: `framing`, `identity`, `ledger`, plus its own
//!   `a09_pidfd` / `a09_procfs` pair (kept separate from the A08 pair).

pub mod a09_pidfd;
pub mod a09_procfs;
pub mod attention;
pub mod cancellation;
pub mod cgroup;
pub mod checkpoint;
pub mod command_ledger;
pub mod containment;
pub mod db;
pub mod events;
pub mod framing;
pub mod identity;
pub mod io;
pub mod journal;
pub mod ledger;
pub mod liveness;
pub mod logout_hold;
pub mod oc_api;
pub mod pidfd;
pub mod procfs;
pub mod queue_store;
pub mod quota;
pub mod recovery;
pub mod redact;
pub mod request_identity;
pub mod resources;
pub mod revocation;
pub mod runtime;
pub mod session;
mod session_migrations;
pub mod session_state;
pub mod session_store;
pub mod terminal;
pub mod terminal_collect;
pub mod workspace;
