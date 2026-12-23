//! What makes two registration requests "the same request" (R2C F6). Pure, no I/O.
//!
//! A `client_request_id` belongs to its owner (the registry looks it up by owner, always). Within
//! one owner it may only return an earlier session when the whole semantic payload is the same:
//! workspace, prompt, task scope and acceptance criteria. Nothing else in the request affects the
//! execution: runtime, model and agent profile are chosen by the server. The profile revision may
//! have moved on between a request and its retry, so it is recorded but not compared.
//!
//! Text is compared exactly as it is executed / recorded: surrounding whitespace is not part of
//! it, an empty scope is no scope, everything inside counts. Case, inner whitespace, Unicode
//! form and line endings are NOT normalised: two instructions that differ there are different.

use sha2::{Digest, Sha256};

/// Scope / acceptance text kept in the work context (characters). The digest covers the full text.
pub const TASK_TEXT_CHARS: usize = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestPayload<'a> {
    pub workspace_id: &'a str,
    pub prompt: &'a str,
    pub scope: Option<&'a str>,
    pub acceptance: Option<&'a str>,
}

/// What an earlier registration left behind.
#[derive(Debug, Clone, Copy)]
pub struct RecordedRequest<'a> {
    /// Empty for sessions registered before schema v7.
    pub digest: &'a str,
    pub workspace_id: &'a str,
    /// Prompt of attempt 1 (`None`: the session has no attempt 1).
    pub prompt: Option<&'a str>,
    pub work_context_json: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestMatch {
    Same,
    Different,
    /// Historical record that does not contain enough to tell.
    Unknown(&'static str),
}

/// Trimmed text, or `None` when there is none.
pub fn task_text(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim).filter(|t| !t.is_empty())
}

/// The part of a scope / acceptance text that is kept in the work context.
pub fn clip(text: &str) -> String {
    text.chars().take(TASK_TEXT_CHARS).collect()
}

impl RequestPayload<'_> {
    /// Deterministic: a JSON array has one order, and its quoting keeps field boundaries apart.
    pub fn digest(&self) -> String {
        let canonical = serde_json::json!([
            self.workspace_id,
            self.prompt,
            task_text(self.scope),
            task_text(self.acceptance),
        ])
        .to_string();
        let hex: String = Sha256::digest(canonical.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        format!("v1:{hex}")
    }

    pub fn compare(&self, old: &RecordedRequest<'_>) -> RequestMatch {
        if old.digest.starts_with("v1:") {
            return if old.digest == self.digest() {
                RequestMatch::Same
            } else {
                RequestMatch::Different
            };
        }
        // Older record: compare what was kept, and say so when that is not everything.
        if old.workspace_id != self.workspace_id || old.prompt.is_some_and(|p| p != self.prompt) {
            return RequestMatch::Different;
        }
        if old.prompt.is_none() {
            return RequestMatch::Unknown("the first instruction was not recorded");
        }
        let context = serde_json::from_str::<serde_json::Value>(old.work_context_json);
        let Some(context) = context.as_ref().ok().and_then(|c| c.as_object()) else {
            return RequestMatch::Unknown("scope and acceptance were not recorded");
        };
        let mut clipped = false;
        for (key, new) in [("scope", self.scope), ("acceptance", self.acceptance)] {
            let kept = match context.get(key) {
                Some(serde_json::Value::Null) => None,
                Some(serde_json::Value::String(s)) => Some(s.as_str()),
                _ => return RequestMatch::Unknown("scope and acceptance were not recorded"),
            };
            if task_text(new).map(clip).as_deref() != kept {
                return RequestMatch::Different;
            }
            clipped |= kept.is_some_and(|t| t.chars().count() >= TASK_TEXT_CHARS);
        }
        if clipped {
            return RequestMatch::Unknown("scope or acceptance was recorded shortened");
        }
        RequestMatch::Same
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: RequestPayload<'static> = RequestPayload {
        workspace_id: "ws-1",
        prompt: "Fix the bug",
        scope: Some("src/"),
        acceptance: None,
    };

    fn variants() -> Vec<RequestPayload<'static>> {
        vec![
            RequestPayload {
                workspace_id: "ws-2",
                ..BASE
            },
            RequestPayload {
                prompt: "Fix the  bug",
                ..BASE
            },
            RequestPayload {
                prompt: "fix the bug",
                ..BASE
            },
            RequestPayload {
                prompt: "Fix the bug\n1",
                ..BASE
            },
            RequestPayload {
                scope: None,
                ..BASE
            },
            RequestPayload {
                scope: Some("tests/"),
                ..BASE
            },
            RequestPayload {
                acceptance: Some("green"),
                ..BASE
            },
            // the same text in the other field
            RequestPayload {
                scope: None,
                acceptance: Some("src/"),
                ..BASE
            },
        ]
    }

    #[test]
    fn digest_separates_every_field_and_is_stable() {
        let mut seen: Vec<_> = variants().iter().map(|p| p.digest()).collect();
        seen.push(BASE.digest());
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), variants().len() + 1);
        // Stored in databases: must never change for the same payload.
        assert_eq!(
            BASE.digest(),
            RequestPayload {
                scope: Some("  src/\n"),
                acceptance: Some("  "),
                ..BASE
            }
            .digest()
        );
        assert_eq!(BASE.digest().len(), 3 + 64);
        let long = |tail: &str| "x".repeat(TASK_TEXT_CHARS) + tail;
        let (a, b) = (long("a"), long("b"));
        let with = |s| RequestPayload {
            scope: Some(s),
            ..BASE
        };
        assert_ne!(with(&a).digest(), with(&b).digest(), "beyond the clip");
    }

    #[test]
    fn new_records_compare_by_digest_only() {
        let digest = BASE.digest();
        let old = RecordedRequest {
            digest: &digest,
            workspace_id: "ws-1",
            prompt: None,
            work_context_json: "",
        };
        assert_eq!(BASE.compare(&old), RequestMatch::Same);
        for v in variants() {
            assert_eq!(v.compare(&old), RequestMatch::Different, "{v:?}");
        }
    }

    #[test]
    fn older_records_match_only_when_everything_was_kept() {
        let ctx = r#"{"scope":"src/","acceptance":null}"#;
        let old = RecordedRequest {
            digest: "",
            workspace_id: "ws-1",
            prompt: Some("Fix the bug"),
            work_context_json: ctx,
        };
        assert_eq!(BASE.compare(&old), RequestMatch::Same);
        for v in variants() {
            assert_eq!(v.compare(&old), RequestMatch::Different, "{v:?}");
        }
        let unknown = |old: RecordedRequest<'_>, p: RequestPayload<'_>| {
            assert!(
                matches!(p.compare(&old), RequestMatch::Unknown(_)),
                "{old:?}"
            );
        };
        for ctx in ["", "not json", "[]", "{}", r#"{"scope":1}"#] {
            unknown(
                RecordedRequest {
                    work_context_json: ctx,
                    ..old
                },
                BASE,
            );
        }
        unknown(
            RecordedRequest {
                prompt: None,
                ..old
            },
            BASE,
        );
        let long = "x".repeat(TASK_TEXT_CHARS + 5);
        let ctx = serde_json::json!({"scope": clip(&long), "acceptance": null}).to_string();
        unknown(
            RecordedRequest {
                work_context_json: &ctx,
                ..old
            },
            RequestPayload {
                scope: Some(&long),
                ..BASE
            },
        );
        // A known difference wins over missing parts.
        let other = RequestPayload {
            workspace_id: "ws-2",
            ..BASE
        };
        assert_eq!(
            other.compare(&RecordedRequest {
                work_context_json: "",
                ..old
            }),
            RequestMatch::Different
        );
    }
}
