//! E05 Batch 5.4: what leaves the Control Plane for a browser of what a runtime, a tool or a shell
//! printed. The records stay as they were kept; they are cleaned each time they are read, so older
//! ones are too. One reduction serves the stored transcript, the execution stream and the plain
//! answers: control sequences go, credentials that can be recognised are replaced. Not every
//! credential can be recognised.

use crate::terminal::{a_secret_field, without_colours, Sanitizer, Scrubber, LONGEST_LINE};
use serde_json::{json, Value};
use std::panic::{catch_unwind, AssertUnwindSafe};

const HIDDEN: &str = "\u{2039}disensor\u{203a}";
/// A line of a process without an end is not held longer than this.
const LINE: usize = 512 * 1024;
/// A word of the conversation that does not end is not held longer than this, and of it this
/// much stays back: no key of a known shape is longer.
const WORD: usize = 4096;
const WORD_TAIL: usize = 512;

/// Nothing raw comes out of a reduction that failed.
fn guarded<T>(reduce: impl FnOnce() -> T, otherwise: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(reduce)).unwrap_or_else(|_| otherwise())
}

/// Text without any control sequence: these views are not terminals.
fn plain(sanitizer: &mut Sanitizer, s: &str) -> String {
    without_colours(&sanitizer.push(s))
}

fn whole(s: &str) -> String {
    Scrubber::new(Vec::new()).last(&plain(&mut Sanitizer::default(), s))
}

fn said_whole(s: &str) -> String {
    Scrubber::prose().last(&plain(&mut Sanitizer::default(), s))
}

/// A whole text, such as one field of an answer.
pub fn text(s: &str) -> String {
    guarded(|| whole(s), || HIDDEN.to_string())
}

fn walk(v: &mut Value) {
    match v {
        Value::String(s) => *s = whole(s),
        Value::Array(all) => all.iter_mut().for_each(walk),
        Value::Object(map) => {
            for (name, v) in map.iter_mut() {
                match v {
                    Value::String(s) if !s.is_empty() && a_secret_field(name) => {
                        *s = HIDDEN.to_string()
                    }
                    v => walk(v),
                }
            }
        }
        _ => {}
    }
}

/// Every string of a value; a value named like a credential is replaced whatever it looks like.
pub fn value(v: &mut Value) {
    if catch_unwind(AssertUnwindSafe(|| walk(v))).is_err() {
        *v = Value::Null;
    }
}

/// Text of one message that arrives in pieces: words go out when they are whole.
struct Said {
    of: (String, i64),
    event: Value,
    held: String,
    /// The word being held says something telling: it is not cut.
    kept: bool,
    sanitizer: Sanitizer,
    scrubber: Scrubber,
}

impl Said {
    fn take(&mut self, piece: &str) -> String {
        self.held.push_str(&plain(&mut self.sanitizer, piece));
        let line = self.held.rfind(['\n', '\r']).map_or(0, |i| i + 1);
        let last = &self.held[line..];
        // The marks around a key block are read as a whole line.
        let end = line
            + last.find("-----").unwrap_or_else(|| {
                last.char_indices()
                    .rev()
                    .find(|(_, c)| c.is_whitespace())
                    .map_or(0, |(i, c)| i + c.len_utf8())
            });
        self.kept &= end == 0;
        let rest = self.held.split_off(end);
        let ready = std::mem::replace(&mut self.held, rest);
        // First what is whole: it may mark the word that is still held.
        let mut out = self.scrubber.lines(&ready);
        if self.held.len() > WORD {
            self.kept = self.kept || self.scrubber.tells(&self.held);
            if !self.kept {
                let mut end = self.held.len() - WORD_TAIL;
                while !self.held.is_char_boundary(end) {
                    end -= 1;
                }
                let rest = self.held.split_off(end);
                let ready = std::mem::replace(&mut self.held, rest);
                out.push_str(&self.scrubber.lines(&ready));
            } else if self.held.len() > LONGEST_LINE {
                self.held.clear();
                self.kept = false;
                out.push_str(&self.scrubber.hide_the_rest());
            }
        }
        out
    }

    fn with(&self, text: String) -> Value {
        let mut event = self.event.clone();
        event["data"]["delta"] = json!(text);
        event
    }
}

/// A transcript as it arrives: one runtime event per line, or what a process printed.
#[derive(Default)]
pub struct Stream {
    said: Option<Said>,
    sanitizer: Sanitizer,
    line: String,
    printed: Scrubber,
    /// Text of the conversation was lost: the next of it may begin in the middle of a value.
    gap: bool,
}

/// Whether nothing of the text of the conversation follows directly after an event.
fn ends_the_text(kind: &str) -> bool {
    [
        "session.step.ended",
        "session.step.failed",
        "session.execution.",
        "session.tool.",
        "permission.",
    ]
    .iter()
    .any(|k| kind.starts_with(k))
}

impl Stream {
    fn release(&mut self) -> Option<Value> {
        let mut said = self.said.take()?;
        let rest = std::mem::take(&mut said.held);
        let out = said.scrubber.lines(&rest);
        (!out.is_empty()).then(|| said.with(out))
    }

    fn cleaned(&mut self, event: &Value) -> Vec<Value> {
        let kind = event["type"].as_str().unwrap_or("");
        let mut out = Vec::new();
        let mut clean = event.clone();
        match event["data"]["delta"].as_str() {
            Some(piece) if kind == "session.text.delta" => {
                let of = (
                    event["data"]["assistantMessageID"]
                        .as_str()
                        .unwrap_or("")
                        .to_string(),
                    event["data"]["ordinal"].as_i64().unwrap_or(0),
                );
                if self.said.as_ref().is_some_and(|s| s.of != of) {
                    out.extend(self.release());
                }
                clean["data"]["delta"] = Value::Null;
                walk(&mut clean);
                let gap = &mut self.gap;
                let said = self.said.get_or_insert_with(|| {
                    let mut scrubber = Scrubber::prose();
                    if std::mem::take(gap) {
                        scrubber.skipped();
                    }
                    Said {
                        of,
                        event: Value::Null,
                        held: String::new(),
                        kept: false,
                        sanitizer: Sanitizer::default(),
                        scrubber,
                    }
                });
                said.event = clean;
                let text = said.take(piece);
                out.push(said.with(text));
            }
            _ => {
                if ends_the_text(kind) {
                    out.extend(self.release());
                }
                // The CLI transport gives each text of the conversation whole.
                let spoken = clean["part"]["text"]
                    .as_str()
                    .filter(|_| kind == "text")
                    .map(said_whole);
                if spoken.is_some() {
                    clean["part"]["text"] = Value::Null;
                }
                walk(&mut clean);
                if let Some(text) = spoken {
                    clean["part"]["text"] = json!(text);
                }
                out.push(clean);
            }
        }
        out
    }

    /// One event of the runtime. Text of the conversation that was held back is given first, as an
    /// event of its own.
    pub fn event(&mut self, event: &Value) -> Vec<Value> {
        catch_unwind(AssertUnwindSafe(|| self.cleaned(event))).unwrap_or_else(|_| {
            self.skipped();
            Vec::new()
        })
    }

    /// The text of the conversation that is still held back.
    pub fn flush(&mut self) -> Vec<Value> {
        catch_unwind(AssertUnwindSafe(|| self.release().into_iter().collect())).unwrap_or_else(
            |_| {
                self.skipped();
                Vec::new()
            },
        )
    }

    /// `whole`: the line is all there, not the beginning of one that goes on.
    fn one_line(&mut self, line: &str, whole: bool, out: &mut String) {
        let body = line.trim();
        let event = body
            .starts_with('{')
            .then(|| serde_json::from_str::<Value>(body).ok())
            .flatten();
        match event {
            Some(event) => {
                for e in self.cleaned(&event) {
                    out.push_str(&format!("{e}\n"));
                }
            }
            None if whole => out.push_str(&self.printed.last(line)),
            None => out.push_str(&self.printed.push(line)),
        }
    }

    /// A piece of what a process printed; only whole lines go out.
    pub fn raw(&mut self, chunk: &str) -> String {
        guarded(
            || {
                let piece = plain(&mut self.sanitizer, chunk);
                self.line.push_str(&piece);
                let end = match self.line.rfind(['\n', '\r']) {
                    Some(i) => i + 1,
                    None if self.line.len() > LINE => self.line.len(),
                    None => return String::new(),
                };
                let rest = self.line.split_off(end);
                let ready = std::mem::replace(&mut self.line, rest);
                let mut out = String::new();
                for line in ready.split_inclusive(['\n', '\r']) {
                    self.one_line(line, line.ends_with(['\n', '\r']), &mut out);
                }
                out
            },
            || format!("{HIDDEN}\n"),
        )
    }

    /// Nothing more comes.
    pub fn finish(&mut self) -> String {
        guarded(
            || {
                let mut out = String::new();
                let rest = std::mem::take(&mut self.line);
                if !rest.is_empty() {
                    self.one_line(&rest, true, &mut out);
                }
                out.push_str(&self.printed.finish());
                if let Some(e) = self.release() {
                    out.push_str(&format!("{e}\n"));
                }
                out
            },
            || format!("{HIDDEN}\n"),
        )
    }

    /// Output was lost here.
    pub fn skipped(&mut self) {
        self.said = None;
        self.gap = true;
        self.line.clear();
        self.sanitizer = Sanitizer::default();
        self.printed.skipped();
    }
}

/// A stored transcript. `cut_front`: its beginning is missing, so its first line may be half one.
pub fn transcript(stored: &str, cut_front: bool) -> String {
    let mut stream = Stream::default();
    if cut_front {
        stream.skipped();
    }
    let mut out = stream.raw(stored);
    out.push_str(&stream.finish());
    out
}

/// The last lines of a cleaned transcript: at least `chars` of them, whole.
pub fn tail(text: &str, chars: usize) -> &str {
    let mut taken = 0;
    let mut from = text.len();
    for line in text.split_inclusive('\n').rev() {
        if taken >= chars {
            break;
        }
        taken += line.chars().count();
        from -= line.len();
    }
    &text[from..]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::Scrubber;

    fn delta(text: &str, message: &str) -> Value {
        json!({"type": "session.text.delta", "data": {"delta": text, "assistantMessageID": message}})
    }

    /// What the conversation reads as after these events.
    fn said(events: &[Value]) -> String {
        let mut stream = Stream::default();
        let mut out = String::new();
        for e in events {
            for line in stream.event(e) {
                if line["type"] == "session.text.delta" {
                    out.push_str(line["data"]["delta"].as_str().unwrap());
                }
            }
        }
        out
    }

    fn conversation(pieces: &[&str]) -> String {
        let mut all: Vec<Value> = pieces.iter().map(|p| delta(p, "m1")).collect();
        all.push(json!({"type": "session.step.ended", "data": {}}));
        said(&all)
    }

    #[test]
    fn a_credential_cut_between_two_pieces_of_text_is_hidden() {
        for pieces in [
            &["key ghp_SYNTH", "0123456789abcdefghij now"][..],
            &["key g", "hp_SYNTH0123456789abcdefghij now"],
            &["export API_TOKEN=SYN", "TH0123456789 ok"],
            &["pass", "word=SYNTH0123 ok"],
            &["see postgres://u:SYN", "TH0123@db/x ok"],
            &["Authorization: Bearer SYN", "TH.0123456789 ok"],
            &[
                "-----BEGIN PRIV",
                "ATE KEY-----\nSYNTHkey\n-----END PRIVATE KEY-----\nok",
            ],
        ] {
            let out = conversation(pieces);
            assert!(
                !out.contains("SYNTH") && !out.contains("0123456789abc"),
                "{pieces:?} -> {out}"
            );
            assert!(out.contains(HIDDEN), "{pieces:?} -> {out}");
        }
    }

    #[test]
    fn ordinary_conversation_reads_as_it_was_written() {
        for text in [
            "Saya sudah memperbaiki token dan password di berkas itu.\n",
            "Token: disimpan aman. Password: minimal delapan huruf.",
            "This needs a basic understanding of the bearer of the news.",
            "Cookie: sesi disimpan di peramban, HttpOnly.",
            "Lihat https://example.org/a?b=1 dan sha 9f8a7b6c5d4e3f2a1b0c.",
            "héllo 漢字 😀 — selesai",
            "a g s gh sk A",
        ] {
            let pieces: Vec<String> = text.chars().map(String::from).collect();
            let pieces: Vec<&str> = pieces.iter().map(String::as_str).collect();
            assert_eq!(conversation(&pieces), text);
            assert_eq!(conversation(&[text]), text);
        }
    }

    #[test]
    fn a_finished_word_of_text_does_not_wait() {
        let mut stream = Stream::default();
        let out = stream.event(&delta("Sedang membangun ", "m1"));
        assert_eq!(out[0]["data"]["delta"], "Sedang membangun ");
        // The next message releases what the last one still held, as its own event.
        stream.event(&delta("apli", "m1"));
        let out = stream.event(&delta("kasi. ", "m2"));
        assert_eq!(out.len(), 2, "{out:?}");
        assert_eq!(out[0]["data"]["delta"], "apli");
        assert_eq!(out[0]["data"]["assistantMessageID"], "m1");
    }

    #[test]
    fn a_tool_result_keeps_its_shape_and_loses_what_must_not_be_shown() {
        let event = json!({"type": "session.tool.success", "data": {"id": "c1", "sessionID": "ses_1",
            "input": {"command": "deploy --password SYNTH0123", "api_key": "SYNTH-PLAIN",
                      "max_tokens": 4096, "path": "src/token.rs"},
            "content": [{"type": "text",
                "text": "a\u{1b}]52;c;eHl6\u{7}b \u{1b}[31mred\u{1b}[0m\nDB_PASSWORD=SYNTH0123\nplain é\n"}]},
            "created": 12});
        let out = Stream::default().event(&event);
        assert_eq!(out.len(), 1);
        let v = &out[0];
        assert!(!v.to_string().contains("SYNTH"), "{v}");
        assert_eq!(v["type"], "session.tool.success");
        assert_eq!(v["data"]["id"], "c1");
        assert_eq!(v["data"]["sessionID"], "ses_1");
        assert_eq!(v["data"]["input"]["max_tokens"], 4096);
        assert_eq!(v["data"]["input"]["path"], "src/token.rs");
        assert_eq!(v["data"]["input"]["api_key"], HIDDEN);
        assert_eq!(
            v["data"]["content"][0]["text"],
            format!("ab red\nDB_PASSWORD={HIDDEN}\nplain é\n")
        );
    }

    #[test]
    fn what_a_process_printed_in_pieces_goes_out_by_whole_lines() {
        let mut stream = Stream::default();
        let mut out = String::new();
        for piece in [
            "one ghp_SYN", "TH0123456789abcdefghij\ntwo \u{1b}]52;c;", "eHl6\u{7}x\n",
            "-----BEGIN RSA PRIVATE KEY-----\n", "SYNTHbody\n-----END RSA PRIVATE KEY-----\n",
            "{\"type\":\"tool_use\",\"part\":{\"state\":{\"output\":\"password=SYNTH99\"}}}\nlast password=SYNTH",
        ] {
            let part = stream.raw(piece);
            assert!(part.is_empty() || part.ends_with('\n'), "{part:?}");
            out.push_str(&part);
        }
        out.push_str(&stream.finish());
        assert!(!out.contains("SYNTH") && !out.contains("eHl6"), "{out}");
        assert!(
            out.contains("two x\n") && out.contains("last password="),
            "{out}"
        );
        let line = out.lines().find(|l| l.starts_with('{')).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(line).unwrap()["type"],
            "tool_use"
        );
    }

    #[test]
    fn a_stored_transcript_is_cleaned_the_same_way_however_old() {
        let stored = format!(
            "{}\n{}\nplain password=SYNTH0\n",
            delta("key ghp_SYNTH", "m1"),
            delta("0123456789abcdefghij ok", "m1"),
        );
        let out = transcript(&stored, false);
        assert!(
            !out.contains("SYNTH") && !out.contains("0123456789abc"),
            "{out}"
        );
        // A beginning that was cut off may be the middle of a credential.
        let out = transcript("SYNTHtailOfAToken\nplain words\n", true);
        assert!(
            !out.contains("SYNTH") && out.contains("plain words"),
            "{out}"
        );
        assert_eq!(transcript("", false), "");
    }

    #[test]
    fn the_end_of_a_transcript_begins_at_a_line() {
        assert_eq!(tail("aaaa\nbbbb\ncccc\n", 7), "bbbb\ncccc\n");
        assert_eq!(tail("aaaa\n", 100), "aaaa\n");
        assert_eq!(tail("é\né\né\n", 3), "é\né\n");
    }

    #[test]
    fn text_is_reduced_also_alone() {
        assert_eq!(text("x\u{1b}[31my\u{202e}z"), "xyz");
        assert!(!text("token=SYNTH0123").contains("SYNTH"));
        let mut v = json!({"error": "bad \u{1b}]0;t\u{7}password=SYNTH1", "code": 3});
        value(&mut v);
        assert_eq!(
            v,
            json!({"error": format!("bad password={HIDDEN}"), "code": 3})
        );
    }

    // Review B2: a long last line is not cut inside an address.
    #[test]
    fn a_long_line_does_not_split_an_address() {
        for lead in [1990, 2000, 2036, 2048] {
            for trail in [200, 250, 256] {
                let line = format!(
                    "{}postgres://user:SYNTH0123456789@db/x{}",
                    "x ".repeat(lead),
                    " y".repeat(trail)
                );
                assert!(!text(&line).contains("SYNTH"), "{lead}/{trail}");
                assert!(
                    !transcript(&line, false).contains("SYNTH"),
                    "{lead}/{trail}"
                );
                let mut s = Scrubber::new(Vec::new());
                let mut out = s.push(&line);
                out.push_str(&s.finish());
                assert!(!out.contains("SYNTH"), "terminal {lead}/{trail}: {out}");
            }
        }
        // Without a space anywhere.
        for lead in [1000, 1795, 1800, 2000] {
            let line = format!(
                "{}\"postgres://user:SYNTH0123456789@db/x\"{}",
                "a,".repeat(lead),
                ",b".repeat(250)
            );
            let mut s = Scrubber::new(Vec::new());
            let mut out = s.push(&line);
            out.push_str(&s.finish());
            assert!(!out.contains("SYNTH"), "no space {lead}");
        }
        // And memory stays bounded when a line never offers a place to cut.
        let mut s = Scrubber::new(Vec::new());
        let mut out = s.push(&format!("https://{}", "a:".repeat(20_000)));
        out.push_str(&s.push("SYNTH@host/x\nafter\n"));
        assert!(
            !out.contains("SYNTH") && out.ends_with("after\n"),
            "{}",
            &out[out.len() - 60..]
        );
    }

    // Review B2 again, in the conversation.
    #[test]
    fn a_long_word_of_the_conversation_does_not_split_a_key() {
        for trail in (225..290).step_by(1) {
            let word = format!(
                "{}ghp_SYNTH0123456789abcdefghij{}",
                "a,".repeat(2000),
                ",b".repeat(trail)
            );
            let mut stream = Stream::default();
            let mut out = String::new();
            for e in stream.event(&delta(&word, "m1")) {
                out.push_str(e["data"]["delta"].as_str().unwrap());
            }
            for e in stream.event(&json!({"type": "session.step.ended", "data": {}})) {
                out.push_str(e["data"]["delta"].as_str().unwrap_or(""));
            }
            assert!(
                !out.contains("SYNTH") && !out.contains("0123456789abc"),
                "{trail}"
            );
        }
    }

    #[test]
    fn a_long_token_after_a_scheme_is_not_split() {
        let token = format!("{}SYNTHEND", "q".repeat(4600));
        for pieces in [
            vec!["Bearer ".to_string(), token.clone()],
            vec![format!("Bearer {token}")],
        ] {
            let mut stream = Stream::default();
            let mut out = String::new();
            for piece in &pieces {
                for e in stream.event(&delta(piece, "m1")) {
                    out.push_str(e["data"]["delta"].as_str().unwrap());
                }
            }
            for e in stream.event(&json!({"type": "session.step.ended", "data": {}})) {
                out.push_str(e["data"]["delta"].as_str().unwrap_or(""));
            }
            assert!(!out.contains("SYNTHEND"), "{}", pieces.len());
        }
    }

    // Review M3: settings in quotes are hidden, calls and words after an option are not.
    #[test]
    fn prose_hides_quoted_settings_and_leaves_code_and_options() {
        for secret in [
            "DB_PASSWORD=\"SuperSecretPass\"",
            "DB_PASSWORD='SuperSecretPass'",
            "run --password hunter2x now",
            "run --password SuperSecretPass now",
            "run --password=secretword now",
            "run --token SYNTHvalue now",
        ] {
            let out = said_whole(secret);
            assert!(out.contains(HIDDEN), "{secret} -> {out}");
        }
        for plain in [
            "const token = sha256(input);",
            "Use --password to log in",
            "Use the `--password` option to log in",
            "pass --token instead of a file",
        ] {
            assert_eq!(said_whole(plain), plain);
        }
    }

    // E05 batch 5.4.1: the name of an option says its value is a credential, whatever it looks like.
    const SECRET_OPTIONS: [(&str, &str); 14] = [
        ("run --password synthsandi now", "synthsandi"),
        ("run --password synth now", "synth"),
        ("run --password=synthsandi now", "synthsandi"),
        ("run --passwd synth!#%9 now", "synth!#%9"),
        ("run --db-password \"synth sandi\" now", "sandi"),
        ("run --password 'synthsandi' now", "synthsandi"),
        ("run --password=\"synth sandi\" now", "sandi"),
        ("run `--password` `synthsandi` now", "synthsandi"),
        ("run -password synthsandi now", "synthsandi"),
        ("run --pwd synthsandi.", "synthsandi"),
        ("run --passphrase basic now", "basic"),
        ("run --client-secret synthsandi now", "synthsandi"),
        ("run --api-key synthsandi now", "synthsandi"),
        ("PGOPT: mysql --user a --password synthsandi", "synthsandi"),
    ];

    const PLAIN_SENTENCES: [&str; 12] = [
        "Use --password to log in",
        "Use the `--password` option to log in",
        "the --password flag is required here",
        "pass --token instead of a file",
        "Gunakan opsi --password untuk masuk",
        "Jika --password tidak diisi, ia ditanyakan",
        "Set --password. Then run it",
        "--password, then the name",
        "either `--password` or `--token`",
        "run --no-password mydb",
        "run --password --host db",
        "run --password-stdin < notes",
    ];

    /// What the conversation reads as when a sentence arrives in these pieces, and stored.
    fn spoken(pieces: &[&str]) -> (String, String) {
        let mut stream = Stream::default();
        let (mut live, mut stored) = (String::new(), String::new());
        let mut events: Vec<Value> = pieces.iter().map(|p| delta(p, "m1")).collect();
        events.push(json!({"type": "session.step.ended", "data": {}}));
        for event in &events {
            stored.push_str(&format!("{event}\n"));
            for e in stream.event(event) {
                live.push_str(e["data"]["delta"].as_str().unwrap_or(""));
            }
        }
        let history = transcript(&stored, false)
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .map(|e| e["data"]["delta"].as_str().unwrap_or("").to_string())
            .collect();
        (live, history)
    }

    #[test]
    fn the_value_of_a_password_option_is_hidden_whatever_it_looks_like() {
        for (sentence, secret) in SECRET_OPTIONS {
            let out = said_whole(sentence);
            assert!(!out.contains(secret), "{sentence} -> {out}");
            assert!(out.contains(HIDDEN), "{sentence} -> {out}");
            // As a tool prints it.
            let out = whole(sentence);
            assert!(!out.contains(secret), "printed {sentence} -> {out}");
            // Cut at every place, and one character at a time.
            for cut in 0..sentence.len() {
                let (live, history) = spoken(&[&sentence[..cut], &sentence[cut..]]);
                assert!(!live.contains(secret), "{cut} {sentence} -> {live}");
                assert!(!history.contains(secret), "{cut} {sentence} -> {history}");
            }
            let one: Vec<String> = sentence.chars().map(String::from).collect();
            let (live, history) = spoken(&one.iter().map(String::as_str).collect::<Vec<_>>());
            assert!(
                !live.contains(secret) && !history.contains(secret),
                "{sentence} -> {live}"
            );
        }
    }

    #[test]
    fn a_sentence_that_only_names_an_option_stays_as_written() {
        for sentence in PLAIN_SENTENCES {
            assert_eq!(said_whole(sentence), sentence);
            for cut in 0..sentence.len() {
                let (live, history) = spoken(&[&sentence[..cut], &sentence[cut..]]);
                assert_eq!(live, sentence, "{cut}");
                assert_eq!(history, sentence, "{cut}");
            }
        }
    }

    // Review of batch 5.4.1: other names, quoting, lists, escapes and continued lines.
    const MORE_SECRET_OPTIONS: [(&str, &str); 18] = [
        ("run --api_key synthsandi now", "synthsandi"),
        ("run --access-key synthsandi now", "synthsandi"),
        ("aws --secret-access-key synthsandi now", "synthsandi"),
        ("run --credential synthsandi now", "synthsandi"),
        ("run --dbpassword synthsandi now", "synthsandi"),
        ("run --clientSecret synthsandi now", "synthsandi"),
        ("keytool -storepass synthsandi now", "synthsandi"),
        ("run --token 482913 now", "482913"),
        ("run --auth-token=12345678 now", "12345678"),
        ("run --password \"&synthsandi\" now", "synthsandi"),
        ("run --password \" synthsandi\" now", "synthsandi"),
        ("run --password '(synth sandi' now", "sandi"),
        ("run --password=\"(synth sandi\" now", "sandi"),
        (
            "CMD [\"mysql\",\"--password\",\"synthsandi\"]",
            "synthsandi",
        ),
        ("run --password \"synth\\\"sandi\" now", "sandi"),
        ("run --password synth\\ sandi now", "sandi"),
        ("run --password \\\n  synthsandi now", "synthsandi"),
        ("run --password `synth sandi` now", "sandi"),
    ];

    const MORE_PLAIN_SENTENCES: [&str; 9] = [
        "the CLI reads --password from stdin",
        "I dropped --password because it leaks",
        "opsi --password dipakai untuk masuk",
        "--password — wajib",
        "Supports `--user`, `--password`, `-h`",
        "| `--password` | `string` |",
        "- `--token`: `string`",
        "mysql --password -h localhost",
        "ffmpeg -pass 1 -i film",
    ];

    #[test]
    fn other_ways_of_giving_a_password_are_hidden_too() {
        for (sentence, secret) in MORE_SECRET_OPTIONS {
            let out = said_whole(sentence);
            assert!(!out.contains(secret), "{sentence} -> {out}");
            let out = whole(sentence);
            assert!(!out.contains(secret), "printed {sentence} -> {out}");
            for cut in 0..sentence.len() {
                let (live, history) = spoken(&[&sentence[..cut], &sentence[cut..]]);
                assert!(!live.contains(secret), "{cut} {sentence} -> {live}");
                assert!(!history.contains(secret), "{cut} {sentence} -> {history}");
            }
        }
    }

    #[test]
    fn more_sentences_stay_as_written() {
        for sentence in MORE_PLAIN_SENTENCES {
            assert_eq!(said_whole(sentence), sentence);
        }
    }

    // What was hidden before stays hidden: a value that has backticks inside.
    #[test]
    fn a_value_with_backticks_inside_is_hidden_whole() {
        let printed = whole("password=`ab`SYNTH1234 now");
        assert!(!printed.contains("SYNTH"), "{printed}");
        let sentence = "--password \"`ab`SYNTH12\" now";
        for out in [whole(sentence), said_whole(sentence)] {
            assert!(!out.contains("SYNTH"), "{sentence} -> {out}");
        }
    }

    // Second look of the review: doubled quotes, backslashes, text right after the closing mark.
    #[test]
    fn odd_quoting_around_a_password_hides_it_and_what_follows() {
        for sentence in [
            r#""x","run --password ""SYNTHv"" now""#,
            r#"run --password=""SYNTHv"" now"#,
            r#"run --password="""SYNTHv""" now"#,
            "run --password ''SYNTHv'' now",
            "run --password ```SYNTHv``` now",
            r"run --password 'ab\' --token 'SYNTHv' now",
            r#"run --password "C:\" --token "SYNTHv" now"#,
            "run --password `ab`SYNTHv now",
            "run --password=`ab`SYNTHv now",
            r#"run --password "ab"SYNTHv now"#,
            r#"run --password=""&SYNTHv"" now"#,
            r#"run --password "C:\" --token "&SYNTHv" now"#,
            r#"sh -c 'run --password "a"' --token "&SYNTHv" now"#,
            "run --password=`ab`,SYNTHv now",
            r"run --password C:\ --token SYNTHv now",
        ] {
            for out in [whole(sentence), said_whole(sentence)] {
                assert!(!out.contains("SYNTHv"), "{sentence} -> {out}");
            }
            for cut in 0..sentence.len() {
                let (live, history) = spoken(&[&sentence[..cut], &sentence[cut..]]);
                assert!(!live.contains("SYNTHv"), "{cut} {sentence} -> {live}");
                assert!(!history.contains("SYNTHv"), "{cut} {sentence} -> {history}");
            }
        }
        // What follows a quoted value is still read.
        for sentence in [
            "run --password 'SYNTHv'. Then wait",
            "run --password \"SYNTHv\", then wait",
            "run --password \"\" then wait",
        ] {
            let out = said_whole(sentence);
            assert!(!out.contains("SYNTHv") && out.ends_with("wait"), "{out}");
        }
    }

    #[test]
    fn a_pause_on_a_continued_line_shows_none_of_the_password() {
        let mut s = Scrubber::new(Vec::new());
        let mut out = s.push("run --pwd \\\n");
        out.push_str(&s.push("synt"));
        out.push_str(&s.idle());
        out.push_str(&s.push("hsandi now\n"));
        assert!(!out.contains("hsandi") && !out.contains("synt"), "{out}");
    }

    // A command that pauses in the middle of a password does not show its beginning.
    #[test]
    fn a_pause_inside_a_password_of_an_option_shows_none_of_it() {
        for option in ["--pwd", "--pass", "-storepass"] {
            let mut s = Scrubber::new(Vec::new());
            let mut out = s.push(&format!("run {option} synt"));
            out.push_str(&s.idle());
            out.push_str(&s.push("hsandi now\n"));
            assert!(!out.contains("hsandi") && !out.contains("synt"), "{out}");
            // And a value longer than a piece of the conversation.
            let word = format!("{option} {}SYNTHEND", "q".repeat(4600));
            let (live, _) = spoken(&[&word[..option.len() + 1], &word[option.len() + 1..]]);
            assert!(!live.contains("SYNTHEND"), "{option}");
        }
    }

    // Review M1: after a gap, what may be the rest of a credential is not shown.
    #[test]
    fn after_a_gap_the_rest_of_a_credential_in_the_conversation_is_not_shown() {
        let mut stream = Stream::default();
        stream.event(&delta("before ", "m1"));
        stream.skipped();
        let mut out = String::new();
        for piece in ["0123456789abcdefghij ok\n", "plain words after. "] {
            for e in stream.event(&delta(piece, "m1")) {
                out.push_str(e["data"]["delta"].as_str().unwrap());
            }
        }
        assert!(!out.contains("0123456789abc"), "{out}");
        assert!(out.ends_with("plain words after. "), "{out}");
        assert_eq!(out.matches(HIDDEN).count(), 1, "{out}");
        // A key block whose beginning is gone.
        let mut stream = Stream::default();
        stream.skipped();
        let mut out = String::new();
        for piece in [
            "tail of a line\nMIIEowIBAAKCAQEAsynth0Zx9SYNTHkeyBody/abc+DEF123\n",
            "QyNTUxOQAAACBzynth0Zx9SYNTHmoreBody/abc+DEF12345\nplain words\n",
        ] {
            for e in stream.event(&delta(piece, "m2")) {
                out.push_str(e["data"]["delta"].as_str().unwrap());
            }
        }
        assert!(
            !out.contains("SYNTH") && out.contains("plain words"),
            "{out}"
        );
        // Stored text that lost its beginning, also when it is made of events.
        let stored = format!("{}\n", delta("0123456789abcdefghij ok\nthen fine. ", "m1"));
        let out = transcript(&stored, true);
        assert!(
            !out.contains("0123456789abc") && out.contains("then fine."),
            "{out}"
        );
    }

    // Review M3, N1: code and prose in the conversation stay as written.
    #[test]
    fn code_in_the_conversation_is_not_damaged() {
        for text in [
            "const token = getToken();\n",
            "if (password === confirm) { return; }\n",
            "items.map((token) => verify(token));\n",
            "const secret = await loadSecret(userId);\n",
            "self.cookie = request.cookies.get(name)\n",
            "if token == \"expired\": refresh()\n",
        ] {
            assert_eq!(conversation(&[text]), text);
        }
        for text in [
            "set API_TOKEN=abcdefgh then",
            "const apiToken = \"SYNTH0123456789\";",
            "password = SYNTH0123 ok",
            "login --password SYNTHpass now",
        ] {
            assert!(
                !conversation(&[text]).contains("SYNTH") && conversation(&[text]).contains(HIDDEN),
                "{text} -> {}",
                conversation(&[text])
            );
        }
        let cli = json!({"type": "text", "part": {"text": "Password: minimal delapan huruf"}});
        assert_eq!(
            Stream::default().event(&cli)[0]["part"]["text"],
            "Password: minimal delapan huruf"
        );
    }
}
