//! POC07.1 event contract (mandate §3).
//!
//! Every event the Executor spools or the CP forwards carries this
//! envelope. Ordering is guaranteed only within a stream
//! (`stream_id` + `generation`), never globally. `event_id` is
//! deterministic per (stream, generation, seq), which is the
//! deduplication key clients apply on reconnect/replay overlap.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub const DURABLE: &str = "durable";
pub const NATIVE: &str = "native";
pub const PTY: &str = "pty";
pub const EPHEMERAL: &str = "ephemeral";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventEnvelope {
    pub event_id: String,
    pub stream_id: String,
    pub generation: u64,
    pub stream_seq: u64,
    pub source_seq: Option<u64>,
    pub resource_revision: u64,
    pub event_type: String,
    pub durability: String,
    pub source_time_ms: u64,
    pub received_at_ms: u64,
    pub payload: Value,
}

impl EventEnvelope {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        stream_id: &str,
        generation: u64,
        stream_seq: u64,
        source_seq: Option<u64>,
        resource_revision: u64,
        event_type: &str,
        durability: &str,
        payload: Value,
    ) -> Self {
        let now = now_ms();
        EventEnvelope {
            event_id: format!("{stream_id}:g{generation}:{stream_seq}"),
            stream_id: stream_id.to_string(),
            generation,
            stream_seq,
            source_seq,
            resource_revision,
            event_type: event_type.to_string(),
            durability: durability.to_string(),
            source_time_ms: now,
            received_at_ms: now,
            payload,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.event_id.trim().is_empty() {
            return Err("event_id must be non-empty".to_string());
        }
        if self.stream_id.trim().is_empty() {
            return Err("stream_id must be non-empty".to_string());
        }
        if self.generation == 0 {
            return Err("generation must be >= 1".to_string());
        }
        if self.stream_seq == 0 {
            return Err("stream_seq must be >= 1".to_string());
        }
        if self.event_type.trim().is_empty() {
            return Err("event_type must be non-empty".to_string());
        }
        if ![DURABLE, NATIVE, PTY, EPHEMERAL].contains(&self.durability.as_str()) {
            return Err(format!("unknown durability class {}", self.durability));
        }
        Ok(())
    }
}
