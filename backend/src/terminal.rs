//! E05 Batch 5.2: what the read-only terminal is made of. Output of a runtime is data nobody
//! vouches for: it is reduced to text with colours, credentials that can be recognised are taken
//! out, and what is kept is bounded.

use serde_json::{json, Map, Value};
use std::io::{self, Write};
use std::ops::Range;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// Output kept for one attempt; the oldest goes first.
pub const ATTEMPT_BYTES: u64 = 2 * 1024 * 1024;
/// Output kept for all attempts together, and for how long.
pub const TOTAL_BYTES: u64 = 64 * 1024 * 1024;
pub const KEPT_FOR_MS: u64 = 7 * 24 * 60 * 60 * 1000;
/// Segments an attempt's share is cut into: dropping one drops an eighth.
const SEGMENTS: u64 = 8;
/// Records in one answer.
pub const PAGE_BYTES: usize = 128 * 1024;
/// Text in one record.
pub const RECORD_TEXT: usize = 8 * 1024;
/// How much of a line without an end is held back before it goes out anyway.
const HELD_LINE: usize = 4096;
/// A longer line that says something telling is not cut at all: it is held until it ends, and
/// beyond this its rest is not shown.
pub(crate) const LONGEST_LINE: usize = 512 * 1024;
/// A control string that never ends swallows no more than this.
const CONTROL_STRING: usize = 4096;
const HIDDEN: &str = "\u{2039}disensor\u{203a}";

#[derive(Default, Clone, Copy, PartialEq)]
enum State {
    #[default]
    Text,
    Escape,
    Intermediate,
    Control,
    /// OSC, DCS, APC, PM, SOS: swallowed whole.
    String,
    StringEscape,
}

/// Keeps text, newlines, tabs and colours (SGR). Every other control sequence is dropped, also
/// when it arrives in pieces.
#[derive(Default)]
pub struct Sanitizer {
    state: State,
    params: String,
    plain_params: bool,
    swallowed: usize,
}

impl Sanitizer {
    pub fn push(&mut self, input: &str) -> String {
        let mut out = String::with_capacity(input.len());
        for c in input.chars() {
            self.take(c, &mut out);
        }
        out
    }

    fn begin(&mut self, state: State) {
        self.state = state;
        self.params.clear();
        self.plain_params = true;
        self.swallowed = 0;
    }

    fn take(&mut self, c: char, out: &mut String) {
        match self.state {
            State::Text => match c {
                '\u{1b}' => self.begin(State::Escape),
                '\u{9b}' => self.begin(State::Control),
                '\u{90}' | '\u{98}' | '\u{9d}' | '\u{9e}' | '\u{9f}' => self.begin(State::String),
                '\n' | '\r' | '\t' | '\u{8}' => out.push(c),
                // Also the marks that reorder text on screen.
                '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {}
                c if c.is_control() => {}
                c => out.push(c),
            },
            State::Escape => match c {
                '[' => self.begin(State::Control),
                ']' | 'P' | 'X' | '^' | '_' => self.begin(State::String),
                ' '..='/' => self.state = State::Intermediate,
                _ => self.state = State::Text,
            },
            State::Intermediate => {
                if !(' '..='/').contains(&c) {
                    self.state = State::Text;
                }
            }
            State::Control => match c {
                '0'..='?' => {
                    self.plain_params &= matches!(c, '0'..='9' | ';' | ':');
                    if self.params.len() < 32 {
                        self.params.push(c);
                    } else {
                        self.plain_params = false;
                    }
                }
                ' '..='/' => self.plain_params = false,
                '@'..='~' => {
                    if c == 'm' && self.plain_params {
                        out.push_str("\u{1b}[");
                        out.push_str(&self.params);
                        out.push('m');
                    }
                    self.state = State::Text;
                }
                _ => {
                    self.state = State::Text;
                    self.take(c, out);
                }
            },
            State::String => {
                self.swallowed += 1;
                if c == '\u{7}' || c == '\u{9c}' || self.swallowed > CONTROL_STRING {
                    self.state = State::Text;
                } else if c == '\u{1b}' {
                    self.state = State::StringEscape;
                }
            }
            State::StringEscape => {
                if c == '\\' {
                    self.state = State::Text;
                } else {
                    self.begin(State::Escape);
                    self.take(c, out);
                }
            }
        }
    }
}

/// Output that is not text: mostly control bytes or bytes that are no UTF-8.
pub fn is_binary(chunk: &str) -> bool {
    let (mut all, mut odd) = (0usize, 0usize);
    for c in chunk.chars() {
        all += 1;
        let usual = matches!(c, '\n' | '\r' | '\t' | '\u{8}' | '\u{1b}' | '\u{7}');
        odd += usize::from(c == '\u{fffd}' || (c.is_control() && !usual));
    }
    odd > 8 && odd * 10 > all
}

/// Names under which a value is a credential.
const KEYWORDS: [&str; 16] = [
    "password",
    "passwd",
    "secret",
    "token",
    "api_key",
    "apikey",
    "api-key",
    "access_key",
    "access-key",
    "private_key",
    "authorization",
    "credential",
    "_pass",
    "_pwd",
    "cookie",
    "passphrase",
];

/// Prefixes under which services issue keys, with the shortest length that is taken for one.
const PREFIXES: [(&str, usize); 18] = [
    ("sk-", 16),
    ("sk_live_", 16),
    ("rk_live_", 16),
    ("ghp_", 20),
    ("gho_", 20),
    ("ghu_", 20),
    ("ghs_", 20),
    ("ghr_", 20),
    ("github_pat_", 20),
    ("glpat-", 16),
    ("xoxa-", 16),
    ("xoxb-", 16),
    ("xoxp-", 16),
    ("npm_", 24),
    ("hf_", 20),
    ("AKIA", 16),
    ("ASIA", 16),
    ("AIza", 30),
];

fn separates(c: char) -> bool {
    c.is_whitespace() || "\"'=:;,&()<>[]{}|`".contains(c)
}

/// What a key itself is made of; anything else ends it.
fn in_a_key(c: char) -> bool {
    c.is_ascii_alphanumeric() || "_-.".contains(c)
}

pub(crate) fn names_a_secret(word: &str) -> bool {
    let word = word.to_ascii_lowercase();
    KEYWORDS.iter().any(|k| word.contains(k))
}

/// Whether a field of this name holds a credential: the name ends in one of the words.
pub(crate) fn a_secret_field(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    KEYWORDS.iter().any(|k| name.ends_with(k))
}

/// After these names the rest of the line is the value, whatever it looks like.
fn takes_the_line(word: &str) -> bool {
    let word = word.to_ascii_lowercase();
    word.ends_with("authorization") || word.ends_with("cookie")
}

fn is_key(word: &str) -> bool {
    PREFIXES
        .iter()
        .any(|(p, least)| word.starts_with(p) && word.len() >= *least)
        || (word.starts_with("eyJ") && word.len() >= 30 && word.matches('.').count() == 2)
}

/// `scheme://user:password@host`, and `scheme://token@host`.
fn hide_in_addresses(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find("://") {
        let (head, tail) = rest.split_at(at + 3);
        out.push_str(head);
        let end = tail
            .find(|c: char| c.is_whitespace() || "/\"'".contains(c))
            .unwrap_or(tail.len());
        rest = tail;
        if let Some(host) = tail[..end].rfind('@') {
            let user = &tail[..host];
            match user.find(':') {
                Some(colon) => out.push_str(&user[..=colon]),
                // A short name alone is a user name, not a token.
                None if user.len() < 12 => continue,
                None => {}
            }
            out.push_str(HIDDEN);
            rest = &tail[host..];
        }
    }
    out.push_str(rest);
    out
}

/// What a line said before the piece at hand: it marks what follows. Kept while one line is
/// shown in pieces.
#[derive(Default)]
struct Context {
    before: String,
    between: String,
    /// The value being hidden goes on up to this mark.
    until: Option<char>,
    /// The rest of the line is hidden.
    all: bool,
    /// The text is what somebody says, not what a tool printed: "password: eight letters" is a
    /// sentence. Only values written as settings, and keys of a known shape, are hidden.
    prose: bool,
    /// What the second reading, of values given to options, carries on.
    options: Options,
}

/// An option that takes a credential, waiting for its value or in the middle of it.
#[derive(Default)]
struct Options {
    /// What was read between the option and here.
    after: Option<String>,
    /// The value goes on up to this mark.
    until: Option<char>,
}

/// What can be recognised as a credential, replaced. Not everything can. Two readings of the
/// line, and what either of them finds is hidden: the second can only hide more.
fn hide(line: &str, known: &[String], ctx: &mut Context) -> String {
    let mut line = line.to_string();
    for secret in known.iter().filter(|s| s.len() >= 6) {
        line = line.replace(secret.as_str(), HIDDEN);
    }
    let line = hide_in_addresses(&line);
    if ctx.all {
        return HIDDEN.to_string();
    }
    let mut found = marked_values(&line, ctx);
    found.extend(option_values(&line, &mut ctx.options));
    replaced(&line, found)
}

/// The line with these parts hidden; parts that overlap are one.
fn replaced(line: &str, mut found: Vec<Range<usize>>) -> String {
    found.sort_by_key(|r| (r.start, r.end));
    let mut out = String::with_capacity(line.len());
    let (mut at, mut last) = (0, None::<usize>);
    for part in found {
        // Inside, or from the same place as, what is already hidden.
        if part.start < at || last == Some(part.start) {
            at = at.max(part.end);
            continue;
        }
        out.push_str(&line[at..part.start]);
        out.push_str(HIDDEN);
        last = Some(part.start);
        at = part.end;
    }
    out.push_str(&line[at..]);
    out
}

/// Where the keys inside a word are: `//ghp_…@host` holds one.
fn keys_in(word: &str, from: usize, found: &mut Vec<Range<usize>>) {
    let mut at = 0;
    while at < word.len() {
        let rest = &word[at..];
        let end = rest.find(|c| !in_a_key(c)).unwrap_or(rest.len());
        if is_key(&rest[..end]) {
            found.push(from + at..from + at + end);
        }
        at += end + rest[end..].find(in_a_key).unwrap_or(rest.len() - end);
    }
}

/// Values marked by a name before them, and keys of a known shape.
fn marked_values(line: &str, ctx: &mut Context) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut at = 0;
    if let Some(mark) = ctx.until {
        match line.find(mark) {
            Some(end) => {
                found.push(0..end);
                ctx.until = None;
                at = end;
            }
            None => {
                found.push(0..line.len());
                return found;
            }
        }
    }
    let scheme = |w: &str| w.eq_ignore_ascii_case("bearer") || w.eq_ignore_ascii_case("basic");
    while at < line.len() {
        let rest = &line[at..];
        let first = rest.chars().next().unwrap_or(' ');
        if separates(first) {
            ctx.between.push(first);
            at += first.len_utf8();
            continue;
        }
        let end = rest.find(separates).unwrap_or(rest.len());
        let word = &rest[..end];
        let next = rest[end..].chars().next();
        if !ctx.prose && takes_the_line(&ctx.before) && ctx.between.contains([':', '=']) {
            ctx.all = true;
            found.push(at..line.len());
            return found;
        }
        let lower = ctx.before.to_ascii_lowercase();
        let number = word.bytes().all(|b| b.is_ascii_digit());
        let mut marked = ctx.between.contains(['=', ':']) || ctx.before.starts_with("--");
        if ctx.prose {
            marked &= if ctx.before.starts_with("--") {
                // "Use --password to log in" is a sentence.
                ctx.between.contains('=')
                    || (word.len() >= 6
                        && word
                            .chars()
                            .skip(1)
                            .any(|c| c.is_ascii_digit() || c.is_ascii_uppercase()))
            } else {
                written_as_a_value(&ctx.before, &ctx.between, word, next)
            };
        }
        let assigned = names_a_secret(&ctx.before)
            && marked
            && !scheme(word)
            // Counts of tokens are no credential.
            && !(number && word.len() <= 12 && lower.contains("token"));
        if assigned {
            let from = at;
            // Quoted: up to the closing quote. Otherwise up to the next space.
            match ctx
                .between
                .chars()
                .last()
                .filter(|c| matches!(c, '"' | '\''))
            {
                Some(mark) => match rest.find(mark) {
                    Some(end) => at += end,
                    None => {
                        found.push(from..line.len());
                        ctx.until = Some(mark);
                        return found;
                    }
                },
                None => at += rest.find(char::is_whitespace).unwrap_or(rest.len()),
            }
            found.push(from..at);
        } else {
            let like_a_token = !ctx.prose
                || word
                    .chars()
                    .skip(1)
                    .any(|c| c.is_ascii_digit() || c.is_ascii_uppercase());
            if scheme(&ctx.before) && word.len() >= 8 && like_a_token {
                found.push(at..at + end);
            } else {
                keys_in(word, at, &mut found);
            }
            at += end;
        }
        ctx.before = word.to_string();
        ctx.between.clear();
    }
    found
}

/// Values given to an option whose name says they are credentials.
fn option_values(line: &str, options: &mut Options) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut at = 0;
    if let Some(mark) = options.until {
        match closing_of_option(line, mark) {
            Some(end) => {
                found.push(0..end);
                options.until = None;
                at = line.len() - line[end..].trim_start_matches(mark).len();
            }
            None => {
                found.push(0..line.len());
                return found;
            }
        }
    }
    while at < line.len() {
        let rest = &line[at..];
        let first = rest.chars().next().unwrap_or(' ');
        if separates(first) {
            let value = rest.trim_start_matches(first);
            let opens = matches!(first, '"' | '\'' | '`')
                && options.after.as_deref().is_some_and(opens_a_value)
                && !value.starts_with("--");
            if !opens {
                if let Some(between) = &mut options.after {
                    between.push(first);
                }
                at += first.len_utf8();
                continue;
            }
            // Whatever is in the quotes, up to their partner. A mark may be doubled.
            options.after = None;
            let run = rest.len() - value.len();
            at += run;
            // `""` with nothing after it is an empty value.
            let nothing = value
                .chars()
                .next()
                .is_none_or(|c| c.is_whitespace() || ",])}".contains(c));
            if run > 1 && nothing {
                continue;
            }
            match closing_of_option(value, first) {
                Some(end) => {
                    found.push(at..at + end);
                    at = line.len() - value[end..].trim_start_matches(first).len();
                }
                None => {
                    found.push(at..line.len());
                    options.until = Some(first);
                    break;
                }
            }
            continue;
        }
        let end = rest.find(separates).unwrap_or(rest.len());
        let word = &rest[..end];
        match options.after.take() {
            // The line goes on below.
            Some(between) if word == "\\" && rest[end..].trim().is_empty() => {
                options.after = Some(between);
                at += end;
                continue;
            }
            Some(between) if given_to_an_option(&between, word) => {
                let mut stop = rest.find(char::is_whitespace).unwrap_or(rest.len());
                // "synth\ word" is one value.
                while rest[..stop].ends_with('\\') && stop < rest.len() {
                    let next = rest[stop..].trim_start();
                    if next.starts_with('-') {
                        break;
                    }
                    stop = rest.len() - next.len()
                        + next.find(char::is_whitespace).unwrap_or(next.len());
                }
                found.push(at..at + stop);
                // Its rest is in the next piece.
                if rest[..stop].trim_end().ends_with('\\') && rest[stop..].trim().is_empty() {
                    options.after = Some(String::new());
                }
                at += stop;
                continue;
            }
            _ => {}
        }
        if takes_a_secret(word) {
            options.after = Some(String::new());
        }
        at += end;
    }
    found
}

/// Endings by which the name of an option says that it takes a credential, besides `pass` alone.
const SECRET_OPTIONS: [&str; 17] = [
    "password",
    "passwd",
    "passphrase",
    "pwd",
    "storepass",
    "keypass",
    "dbpass",
    "secret",
    "token",
    "apikey",
    "api-key",
    "api_key",
    "access-key",
    "access_key",
    "secret-key",
    "secret_key",
    "credential",
];

/// `--password`, `--dbPassword`, `-storepass`; not `--no-password`, `--password-stdin` or `--bypass`.
fn takes_a_secret(option: &str) -> bool {
    let name = option.trim_start_matches('-').to_ascii_lowercase();
    let name = name
        .strip_suffix("credentials")
        .map_or(name.clone(), |n| format!("{n}credential"));
    option.starts_with('-')
        && !name.starts_with("no-")
        && (SECRET_OPTIONS.iter().any(|end| name.ends_with(end))
            || name == "pass"
            || name.ends_with("-pass")
            || name.ends_with("_pass"))
}

/// Whether a text names such an option anywhere.
fn names_a_secret_option(text: &str) -> bool {
    text.split(|c: char| c != '-' && separates(c))
        .any(takes_a_secret)
}

/// Whether a quote that follows an option opens its value: after a gap or `=`, also with the mark
/// that closed a mention of the option, and in a list written as `"--password","…"`.
fn opens_a_value(between: &str) -> bool {
    let gap = |t: &str| !t.is_empty() && t.chars().all(|c| c.is_whitespace() || c == '=');
    let mut chars = between.chars();
    match chars.next() {
        Some('"' | '\'') => {
            let rest = chars.as_str();
            gap(rest) || rest.trim() == ","
        }
        Some('`') => gap(chars.as_str()),
        _ => gap(between),
    }
}

/// Whether nothing of a value can follow right here.
fn ends_a_value(after: &str) -> bool {
    let mut chars = after.chars();
    match chars.next() {
        None => true,
        Some('"' | '\'' | '`') => false,
        // The end of a sentence.
        Some('.' | '!' | '?') => chars.next().is_none_or(char::is_whitespace),
        Some(c) => separates(c),
    }
}

/// Where the marks that close a quoted value of an option begin. Only marks with nothing of the
/// value after them close it: where quoting is odd, more is hidden rather than less.
fn closing_of_option(text: &str, mark: char) -> Option<usize> {
    let mut escaped = false;
    text.char_indices().find_map(|(i, c)| {
        let found = c == mark && !escaped && ends_a_value(text[i..].trim_start_matches(mark));
        // Only between double quotes does a backslash keep a mark inside.
        escaped = mark == '"' && c == '\\' && !escaped;
        found.then_some(i)
    })
}

/// Words that go on with a sentence after it has named an option.
const GOES_ON: &str = "a accepts adalah agar akan also an and are argument argumen at atau be \
    bila boleh bisa bukan can dan dari dengan di expects flag for harus here if in ini instead is \
    it itu jadi jika juga kalau ke kemudian lalu lets may must nilai not of on only opsi option or \
    pada parameter requires saat sets should so specifies supaya switch takes that the then there \
    this tidak to untuk value was were when will with without works wajib yaitu yang \
    as before because by digunakan dipakai from has karena lewat needs perlu sebagai sudah via \
    - – —";

/// Whether the word after such an option is given to it: right after it, or in quotes. Punctuation
/// in between ("the `--password` option") only names the option.
fn given_to_an_option(between: &str, word: &str) -> bool {
    let apart = between.is_empty() || between.ends_with(char::is_whitespace);
    if between.contains('=') {
        return true;
    }
    // Another option (`--host`, `-h`) is not a value.
    if !apart || word.starts_with("--") || (word.len() == 2 && word.starts_with('-')) {
        return false;
    }
    let plain = word
        .trim_matches(['.', '!', '?', '*', '_'])
        .to_ascii_lowercase();
    between.chars().all(char::is_whitespace)
        // "ffmpeg -pass 1" numbers a pass.
        && !(plain.len() == 1 && plain.bytes().all(|b| b.is_ascii_digit()))
        && !GOES_ON.split_whitespace().any(|w| w == plain)
}

/// Whether a word of a conversation after a telling name is a value rather than code or prose:
/// a setting as a shell writes it, or something with digits in it that is long enough and is
/// not the name of a call.
fn written_as_a_value(name: &str, between: &str, word: &str, next: Option<char>) -> bool {
    let setting = between.contains('=')
        && between.chars().all(|c| "=\"'".contains(c))
        && name.contains('_')
        && name
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
    setting || (next != Some('(') && word.len() >= 6 && word.bytes().any(|b| b.is_ascii_digit()))
}

/// A line of the middle of an encoded key or token.
fn looks_encoded(line: &str) -> bool {
    line.len() >= 40
        && line
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b))
        && line.bytes().any(|b| b.is_ascii_uppercase())
        && line.bytes().any(|b| b.is_ascii_lowercase())
        && line.bytes().any(|b| b.is_ascii_digit())
}

pub(crate) fn without_colours(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            chars.by_ref().find(|c| *c == 'm');
        } else {
            out.push(c);
        }
    }
    out
}

/// What is held of a line that is cut without ending: no key or known secret is split by it.
const TAIL: usize = 512;

/// Where a line that does not end, and says nothing telling, may be cut: after a recent space,
/// else after another separator, else anywhere.
fn cut_at(head: &str) -> usize {
    let after = |(i, c): (usize, char)| i + c.len_utf8();
    let space = head
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace())
        .map(after);
    if let Some(cut) = space.filter(|cut| head.len() - cut < TAIL) {
        return cut;
    }
    head.char_indices()
        .rev()
        .find(|(_, c)| separates(*c))
        .map_or(head.len(), after)
}

/// Takes credentials out of text that arrives in pieces: only whole lines go out, and a line
/// still being written waits while it may be in the middle of one.
#[derive(Default)]
pub struct Scrubber {
    known: Vec<String>,
    held: String,
    ctx: Context,
    in_key_block: bool,
    /// After a jump: the rest of the line it landed in, then lines of an encoded block.
    cut_line: bool,
    encoded: bool,
    marked: bool,
    /// The line being held says something telling: it is not cut.
    kept: bool,
}

impl Scrubber {
    pub fn new(known: Vec<String>) -> Self {
        Scrubber {
            known,
            ..Default::default()
        }
    }

    /// For what is said in a conversation rather than printed by a tool.
    pub(crate) fn prose() -> Self {
        let mut s = Scrubber::default();
        s.ctx.prose = true;
        s
    }

    /// The reader jumped ahead in the output.
    pub fn skipped(&mut self) {
        self.held.clear();
        self.forget_the_line();
        self.cut_line = true;
        self.encoded = true;
        self.marked = false;
        self.kept = false;
    }

    pub fn push(&mut self, text: &str) -> String {
        self.held.push_str(text);
        let whole = self.held.rfind(['\n', '\r']).map_or(0, |i| i + 1);
        let rest = self.held.split_off(whole);
        let ready = std::mem::replace(&mut self.held, rest);
        let mut out = self.lines(&ready);
        self.kept &= whole == 0;
        if self.held.len() > HELD_LINE {
            self.kept = self.kept || self.tells(&self.held);
            if !self.kept {
                // A tail waits for what follows.
                let mut end = self.held.len() - TAIL;
                while !self.held.is_char_boundary(end) {
                    end -= 1;
                }
                let end = cut_at(&self.held[..end]);
                let rest = self.held.split_off(end);
                let ready = std::mem::replace(&mut self.held, rest);
                out.push_str(&self.lines(&ready));
            } else if self.held.len() > LONGEST_LINE {
                self.held.clear();
                out.push_str(&self.hide_the_rest());
            }
        }
        out
    }

    /// Whether a line holds anything by which a credential is recognised: cut in two, a part of
    /// it might not be recognised any more.
    pub(crate) fn tells(&self, held: &str) -> bool {
        let plain = without_colours(held);
        let lower = plain.to_ascii_lowercase();
        self.ctx.all
            || self.ctx.until.is_some()
            || names_a_secret(&self.ctx.before)
            || self.ctx.options.after.is_some()
            || self.ctx.options.until.is_some()
            || names_a_secret_option(&plain)
            || self.ctx.before.eq_ignore_ascii_case("bearer")
            || self.ctx.before.eq_ignore_ascii_case("basic")
            || names_a_secret(&lower)
            || ["://", "-----", "bearer", "basic", "authorization", "cookie"]
                .iter()
                .any(|m| lower.contains(m))
            || plain
                .split(|c| !in_a_key(c))
                .any(|w| w.starts_with("eyJ") || PREFIXES.iter().any(|(p, _)| w.starts_with(p)))
            || self.known.iter().any(|k| plain.contains(k.as_str()))
    }

    /// The line is not shown from here to its end.
    pub(crate) fn hide_the_rest(&mut self) -> String {
        self.cut_line = true;
        self.marked = true;
        self.kept = false;
        HIDDEN.to_string()
    }

    /// Whether the line being written may be in the middle of a credential.
    fn may_hold_one(&self) -> bool {
        let plain = without_colours(&self.held);
        let last = plain.rsplit(|c| !in_a_key(c)).next().unwrap_or("");
        let begun = !last.is_empty()
            && PREFIXES
                .iter()
                .any(|(p, _)| last.starts_with(p) || p.starts_with(last));
        let lower = plain.trim_end().to_ascii_lowercase();
        let open_address = plain
            .rsplit(char::is_whitespace)
            .next()
            .and_then(|w| w.split_once("://"))
            .is_some_and(|(_, rest)| !rest.contains('/'));
        let of_known = self
            .known
            .iter()
            .any(|k| (4..k.len()).any(|n| k.is_char_boundary(n) && plain.ends_with(&k[..n])));
        self.in_key_block
            || begun
            || last.starts_with("eyJ")
            || lower.ends_with("bearer")
            || lower.ends_with("basic")
            || open_address
            // "postgres:" may go on as an address.
            || plain.ends_with(':')
            || plain.ends_with(":/")
            || of_known
            || names_a_secret(&plain)
            || names_a_secret_option(&plain)
            // An option or a quote of an earlier line still waits for its value.
            || self.ctx.options.after.is_some()
            || self.ctx.options.until.is_some()
            || self.ctx.until.is_some()
    }

    /// Nothing came for a while: a line without an end goes out, unless it may hold a credential.
    pub fn idle(&mut self) -> String {
        if self.may_hold_one() {
            return String::new();
        }
        self.finish()
    }

    /// What comes next is not the continuation of what is held: a line that may hold a credential
    /// is not shown.
    pub fn broken_off(&mut self) -> String {
        let out = self.idle();
        self.held.clear();
        self.kept = false;
        self.forget_the_line();
        out
    }

    fn forget_the_line(&mut self) {
        self.ctx = Context {
            prose: self.ctx.prose,
            ..Default::default()
        };
    }

    pub fn finish(&mut self) -> String {
        let ready = std::mem::take(&mut self.held);
        self.kept = false;
        self.lines(&ready)
    }

    /// The end of a text that is all there: what is held and `text` are looked at together.
    pub(crate) fn last(&mut self, text: &str) -> String {
        self.held.push_str(text);
        self.finish()
    }

    /// Text whose words are whole, line by line; the last line may go on.
    pub(crate) fn lines(&mut self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        for line in text.split_inclusive(['\n', '\r']) {
            let body = line.trim_end_matches(['\n', '\r']);
            let ending = &line[body.len()..];
            let plain = without_colours(body);
            let ends = plain.contains("-----END") && plain.contains("PRIVATE KEY");
            let begins = plain.contains("-----BEGIN") && plain.contains("PRIVATE KEY");
            self.encoded &= self.cut_line || looks_encoded(&plain);
            if self.cut_line || self.encoded {
                // A conversation arrives word by word: one mark for the line.
                if !(self.ctx.prose && self.cut_line && self.marked) {
                    out.push_str(HIDDEN);
                }
                self.marked = self.cut_line && ending.is_empty();
                self.cut_line &= ending.is_empty();
            } else if self.in_key_block || begins {
                self.in_key_block = !ends;
                out.push_str(HIDDEN);
            } else {
                let hidden = hide(&plain, &self.known, &mut self.ctx);
                // A line with something to hide loses its colours: they may have split it.
                out.push_str(if hidden == plain { body } else { &hidden });
            }
            out.push_str(ending);
            if !ending.is_empty() {
                // After a backslash an option still waits for its value on the next line.
                let waiting = std::mem::take(&mut self.ctx.options);
                self.forget_the_line();
                if plain.trim_end().ends_with('\\') {
                    self.ctx.options = waiting;
                }
            }
        }
        out
    }
}

/// Pieces of at most `RECORD_TEXT` bytes, cut between characters.
pub fn pieces(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let mut end = rest.len().min(RECORD_TEXT);
        while !rest.is_char_boundary(end) {
            end -= 1;
        }
        let (piece, left) = rest.split_at(end);
        rest = left;
        Some(piece)
    })
}

/// The folder of an execution below the root: its name cannot leave the root.
pub fn folder(root: &Path, execution: &str) -> PathBuf {
    let name: String = execution
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    root.join(name)
}

fn segments(dir: &Path) -> Vec<(u64, PathBuf)> {
    let mut all: Vec<(u64, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let first = path.file_name()?.to_str()?.strip_suffix(".jsonl")?;
            Some((first.parse().ok()?, path))
        })
        .collect();
    all.sort();
    all
}

/// Records of one execution, numbered from 1, in files named by their first number.
pub struct Spool {
    dir: PathBuf,
    next: u64,
    segment: u64,
    written: u64,
    share: u64,
}

impl Spool {
    /// A new spool; `share` is what it may hold.
    pub fn create(dir: PathBuf, share: u64, instance: &str) -> io::Result<Spool> {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)?;
        write_file(&dir.join("owner"), instance.as_bytes(), false)?;
        Ok(Spool {
            dir,
            next: 1,
            segment: 1,
            written: 0,
            share,
        })
    }

    pub fn append(&mut self, kind: &str, fields: Value) -> io::Result<u64> {
        let seq = self.next;
        let mut record = match fields {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        record.insert("seq".into(), json!(seq));
        record.insert("at_ms".into(), json!(crate::events::now_ms()));
        record.insert("kind".into(), json!(kind));
        let mut line = Value::Object(record).to_string();
        line.push('\n');
        if self.written > 0 && self.written + line.len() as u64 > self.share / SEGMENTS {
            self.segment = seq;
            self.written = 0;
        }
        let path = self.dir.join(format!("{:020}.jsonl", self.segment));
        write_file(&path, line.as_bytes(), true)?;
        self.written += line.len() as u64;
        self.next += 1;
        let all = segments(&self.dir);
        let over = all.len().saturating_sub(SEGMENTS as usize);
        for (_, old) in &all[..over] {
            std::fs::remove_file(old)?;
        }
        Ok(seq)
    }
}

fn write_file(path: &Path, bytes: &[u8], append: bool) -> io::Result<()> {
    std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(append)
        .truncate(!append)
        .mode(0o600)
        .open(path)?
        .write_all(bytes)
}

#[derive(Debug, Default)]
pub struct Page {
    pub records: Vec<Value>,
    /// The oldest number still kept; above 1, the oldest output is gone.
    pub first_seq: u64,
    pub last_seq: u64,
    pub has_more: bool,
    /// The record that says no more will come, if it was written.
    pub end: Option<Value>,
    /// The Executor that gathered it.
    pub instance: String,
}

/// What is kept after record `after`, at most about `budget` bytes. `None`: nothing is kept.
pub fn read(dir: &Path, after: u64, budget: usize) -> Option<Page> {
    let all = segments(dir);
    let (first_seq, _) = *all.first()?;
    let mut page = Page {
        first_seq,
        instance: std::fs::read_to_string(dir.join("owner")).unwrap_or_default(),
        ..Default::default()
    };
    let seq_of = |v: &Value| v["seq"].as_u64().unwrap_or(0);
    let mut size = 0;
    for (i, (_, path)) in all.iter().enumerate() {
        let last = i + 1 == all.len();
        // Everything in it is before the next one begins.
        if !last && all[i + 1].0 <= after.saturating_add(1) {
            continue;
        }
        if page.has_more && !last {
            continue;
        }
        let text = std::fs::read_to_string(path).unwrap_or_default();
        // A line still being written has no end yet.
        let whole = text.rfind('\n').map_or("", |end| &text[..end]);
        for line in whole.lines() {
            let Ok(record) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let seq = seq_of(&record);
            page.last_seq = page.last_seq.max(seq);
            if record["kind"] == "end" {
                page.end = Some(record.clone());
            }
            if seq <= after || page.has_more {
                continue;
            }
            if !page.records.is_empty() && size + line.len() > budget {
                page.has_more = true;
                continue;
            }
            size += line.len();
            page.records.push(record);
        }
    }
    Some(page)
}

/// Removes what is too old, then the oldest until all fits. What is still written stays.
pub fn prune(root: &Path, total: u64, kept_for_ms: u64, writing: &dyn Fn(&str) -> bool) {
    let now = std::time::SystemTime::now();
    let mut all: Vec<(std::time::SystemTime, u64, PathBuf, bool)> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| {
            let dir = e.path();
            let (mut newest, mut size) = (std::time::UNIX_EPOCH, 0);
            for file in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                if let Ok(m) = file.metadata() {
                    size += m.len();
                    newest = newest.max(m.modified().unwrap_or(now));
                }
            }
            let busy = writing(&e.file_name().to_string_lossy());
            (newest, size, dir, busy)
        })
        .collect();
    all.sort();
    let mut held: u64 = all.iter().map(|a| a.1).sum();
    for (newest, size, dir, busy) in all {
        let old = now
            .duration_since(newest)
            .is_ok_and(|age| age.as_millis() as u64 > kept_for_ms);
        if !busy && (old || held > total) && std::fs::remove_dir_all(&dir).is_ok() {
            held = held.saturating_sub(size);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(parts: &[&str]) -> String {
        let mut s = Sanitizer::default();
        parts.iter().map(|p| s.push(p)).collect()
    }

    #[test]
    fn only_text_and_colours_pass_also_in_pieces() {
        assert_eq!(
            clean(&["a\u{1b}[31mb\u{1b}[0m\tc\r\n"]),
            "a\u{1b}[31mb\u{1b}[0m\tc\r\n"
        );
        assert_eq!(clean(&["a\u{1b}]52;c;eHl6\u{7}b"]), "ab");
        assert_eq!(clean(&["a\u{1b}]5", "2;c;eH", "l6\u{1b}", "\\b"]), "ab");
        assert_eq!(
            clean(&["a\u{1b}[2J\u{1b}[H\u{1b}[?1049hb\u{1b}cc\u{1b}(Bd"]),
            "abcd"
        );
        assert_eq!(
            clean(&["a\u{9d}0;t\u{9c}b\u{1b}P1$r\u{1b}\\c\u{0}\u{7}\u{7f}\u{202e}d"]),
            "abcd"
        );
        // A string that never ends does not swallow everything.
        let long = format!("\u{1b}]0;{}", "x".repeat(CONTROL_STRING));
        let out = clean(&[&long, "after"]);
        assert!(out.ends_with("after") && out.len() < 10, "{out:?}");
    }

    fn scrubbed(parts: &[&str]) -> String {
        let mut s = Scrubber::new(vec!["the-runtime-password".into()]);
        let mut out: String = parts.iter().map(|p| s.push(p)).collect();
        out.push_str(&s.finish());
        out
    }

    #[test]
    fn known_shapes_of_credentials_are_hidden() {
        for text in [
            "OPENAI_API_KEY=sk-SYNTH0123456789abcdef\n",
            "key ghp_SYNTH0123456789abcdefghij.\n",
            "Authorization: Bearer SYNTH.0123456789\n",
            "postgres://user:SYNTH0123@db:5432/x\n",
            "{\"password\": \"SYNTH0123\"}\n",
            "login --password SYNTH0123 --now\n",
            "jwt eyJSYNTH0123456789.eyJzdWIiOiIxIn0.sigsigsig\n",
            "x the-runtime-password y\n",
            "AWS_SECRET_ACCESS_KEY=SYNTH/0123+abc=\n",
            "GH_TOKEN=\u{1b}[31mSYNTH\u{1b}[0m0123\n",
        ] {
            let out = scrubbed(&[text]);
            assert!(out.contains(HIDDEN), "{text} -> {out}");
            assert!(!out.contains("SYNTH"), "{text} -> {out}");
            assert!(!out.contains("runtime-password"), "{out}");
        }
        for text in [
            "token: 5 used, max_tokens: 4096\n",
            "the password was wrong\n",
            "see https://example.org/a@b and http://host:8080/x\n",
            "\u{1b}[32mok\u{1b}[0m sk-short\n",
        ] {
            assert_eq!(scrubbed(&[text]), text);
        }
        assert_eq!(
            scrubbed(&[
                "-----BEGIN RSA PRIVATE KEY-----\nSYNTHkey\n-----END RSA PRIVATE KEY-----\nok\n"
            ]),
            format!("{HIDDEN}\n{HIDDEN}\n{HIDDEN}\nok\n")
        );
    }

    #[test]
    fn a_credential_cut_in_two_does_not_slip_through() {
        let mut s = Scrubber::default();
        assert_eq!(s.push("a ghp_SYNTH"), "");
        assert_eq!(s.idle(), "", "it may be a key");
        assert_eq!(s.push("0123456789abcdefghij\n"), format!("a {HIDDEN}\n"));
        assert_eq!(s.push("password="), "");
        assert_eq!(s.idle(), "");
        assert_eq!(s.push("SYNTH\n"), format!("password={HIDDEN}\n"));
        assert_eq!(s.push("50% done"), "");
        assert_eq!(s.idle(), "50% done");
    }

    #[test]
    fn binary_is_told_from_text() {
        assert!(is_binary(&"\u{0}\u{1}\u{fffd}x".repeat(10)));
        assert!(!is_binary("plain \u{1b}[31m text\n\t\u{fffd}"));
    }

    #[test]
    fn a_spool_keeps_the_newest_and_numbers_on() {
        let dir = std::env::temp_dir().join(format!("ahq-term-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut spool = Spool::create(folder(&dir, "exec-1"), 8000, "exi-1").unwrap();
        for i in 0..200 {
            spool
                .append("output", json!({"text": format!("{i:040}")}))
                .unwrap();
        }
        let page = read(&folder(&dir, "exec-1"), 0, PAGE_BYTES).unwrap();
        assert!(page.first_seq > 1 && page.last_seq == 200, "{page:?}");
        assert_eq!(page.records[0]["seq"], page.first_seq);
        assert_eq!(page.instance, "exi-1");
        let small = read(&folder(&dir, "exec-1"), 190, 250).unwrap();
        assert!(
            small.has_more && small.records[0]["seq"] == 191,
            "{small:?}"
        );
        let size: u64 = std::fs::read_dir(folder(&dir, "exec-1"))
            .unwrap()
            .map(|e| e.unwrap().metadata().unwrap().len())
            .sum();
        assert!(size <= 8200, "{size}");
        assert!(folder(&dir, "../x").starts_with(&dir));

        prune(&dir, 0, u64::MAX, &|name| name == "exec-1");
        assert!(
            read(&folder(&dir, "exec-1"), 0, 100).is_some(),
            "still written"
        );
        prune(&dir, 0, u64::MAX, &|_| false);
        assert!(read(&folder(&dir, "exec-1"), 0, 100).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Review B1, S1, S2, S3, S6, N1, N5, N8.
    #[test]
    fn a_long_line_is_cut_between_characters_whatever_the_space() {
        for space in ['\u{a0}', '\u{3000}', '\u{2028}'] {
            let line = format!("{}{space}b", "a".repeat(4100));
            assert_eq!(scrubbed(&[&line]), line);
        }
    }

    #[test]
    fn keys_in_addresses_and_whole_values_are_hidden() {
        for text in [
            "https://ghp_SYNTH0123456789abcdefghij@github.com/x\n",
            "origin https://SYNTH0123456789@host/x (fetch)\n",
            "see /tmp/ghp_SYNTH0123456789abcdefghij/x\n",
            "PASSWORD=ab,SYNTH;x&SYNTH'y\n",
            "password=\"correct SYNTH battery\"\n",
            "Authorization: token SYNTH0123456789\n",
            "Authorization: ApiKey SYNTH0123456789\n",
            "Set-Cookie: sid=SYNTH0123456789; path=/\n",
            "DB_PASSWORD=12345678SYNTH\n",
            "DB_PASS=SYNTH0123 MYSQL_PWD=SYNTH0123\n",
            "k sk_live_SYNTH0123456789abc npm_SYNTH0123456789abcdefghij hf_SYNTH0123456789abcd\n",
        ] {
            let out = scrubbed(&[text]);
            assert!(!out.contains("SYNTH"), "{text} -> {out}");
        }
        assert!(!scrubbed(&["DB_PASSWORD=12345678\n"]).contains("1234"));
        assert_eq!(scrubbed(&["tokens: 4096\n"]), "tokens: 4096\n");
    }

    #[test]
    fn a_cut_line_keeps_what_marked_its_value() {
        for head in [
            "{\"password\": ",
            "Authorization: Bearer ",
            "password=\"two ",
        ] {
            let long = format!("{}{head}", "word ".repeat(900));
            let out = scrubbed(&[&long, "SYNTH0123456789\" done\n"]);
            assert!(
                !out.contains("SYNTH"),
                "{head} -> {}",
                &out[out.len() - 80..]
            );
        }
        // Without any space: a key across the cut is not shown in halves.
        let long = format!("{}\"ghp_SYNTH01234", "x,".repeat(2100));
        let out = scrubbed(&[&long, "56789abcdefghij\",\n"]);
        assert!(
            !out.contains("SYNTH") && !out.contains("56789abc"),
            "{}",
            &out[out.len() - 80..]
        );
        let long = format!("{}the-runtime-pa", "y".repeat(4200));
        let out = scrubbed(&[&long, "ssword\n"]);
        assert!(!out.contains("runtime-pa"), "{}", &out[out.len() - 80..]);
    }

    // Review B2 again: a line without spaces is never cut into a telling part and a rest.
    #[test]
    fn a_line_with_something_telling_is_not_cut_at_any_place() {
        let lead = "a,".repeat(2000);
        for (what, middle) in [
            ("address", "\"postgres://user:SYNTH0123456789@db/x\""),
            ("address alone", "postgres://user:SYNTH0123456789@db/x,"),
            ("key", "ghp_SYNTH0123456789abcdefghij"),
            ("value", "password=xxxxxxxxxxxxxxxx,SYNTH0123456789"),
        ] {
            for trail in (225..290).step_by(1) {
                let line = format!("{lead}{middle}{}", ",b".repeat(trail));
                let out = scrubbed(&[&line]);
                assert!(!out.contains("SYNTH"), "{what} {trail}");
            }
        }
        // A value longer than what is held for a line that says nothing telling.
        let line = format!("password={}SYNTH{}", "x".repeat(4000), "y".repeat(600));
        assert!(!scrubbed(&[&line]).contains("SYNTH"));
        let mut s = Scrubber::new(vec!["the-runtime,password".into()]);
        let mut out = s.push(&format!("{lead}the-runtime,password{}", ",b".repeat(255)));
        out.push_str(&s.finish());
        assert!(!out.contains("runtime"));
    }

    #[test]
    fn a_pause_shows_no_beginning_of_a_credential() {
        for part in [
            "a gh",
            "Authorization: Bearer ",
            "https://u:SYNTH",
            "x the-runtime-pass",
        ] {
            let mut s = Scrubber::new(vec!["the-runtime-password".into()]);
            assert_eq!(s.push(part), "");
            assert_eq!(s.idle(), "", "{part}");
        }
    }

    #[test]
    fn after_a_skip_the_middle_of_a_line_or_key_is_not_shown() {
        let mut s = Scrubber::default();
        s.skipped();
        let out = s.push(
            "SYNTHtailOfAToken\nMIIEowIBAAKCAQEAsynth0Zx9SYNTHkeyBody/abc+DEF123\nplain words\n",
        );
        assert!(!out.contains("SYNTH"), "{out}");
        assert!(out.ends_with("plain words\n"), "{out}");
    }

    #[test]
    fn the_largest_cursor_is_no_trouble() {
        let dir = std::env::temp_dir().join(format!("ahq-term-max-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut spool = Spool::create(dir.clone(), 800, "x").unwrap();
        for _ in 0..20 {
            spool
                .append("output", json!({"text": "y".repeat(60)}))
                .unwrap();
        }
        assert!(read(&dir, u64::MAX, 100).unwrap().records.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
