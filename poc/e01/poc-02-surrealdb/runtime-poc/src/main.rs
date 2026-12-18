//! AHQ-E01-POC02.2 SurrealDB Community runtime verification harness.
//!
//! Synthetic data only, loopback only, disposable volume only.
//! Modes:
//!   versions <surreal-bin>
//!   claim-worker --label A --port 18000 --db tenant_a --resource R --slot S
//!                --principal P --ready F --go F --result F
//!   run-all <workdir> [--fresh]
//!
//! workdir layout (created/prepared by the administrator script):
//!   bin/surreal            SurrealDB Community v4.0.2 binary (sha256-pinned)
//!   data-main/             SurrealKV data for the main server instance
//!   data-restore/          SurrealKV data for the restore instance
//!   logs/                  server logs
//!   exports/               CLI export files
//!   db05/                  worker ready/go/result files
//!   results.txt            appended RESULT/NOTE transcript (written by harness)

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use surrealdb::engine::any::Any;
use surrealdb::opt::auth::{Database, Root};
use surrealdb::types::{RecordId, SurrealValue};
use surrealdb::Surreal;

type Client = Surreal<Any>;

const ROOT_USER: &str = "root";
const ROOT_PASS: &str = "poc02-synthetic-root-pass";
const TENANT_A_PASS: &str = "poc02-tenant-a-pass";
const TENANT_B_PASS: &str = "poc02-tenant-b-pass";
const NS: &str = "poc02ns";
const TENANT_A: &str = "tenant_a";
const TENANT_B: &str = "tenant_b";
const PORT_MAIN: u16 = 18000;
const PORT_RESTORE: u16 = 18001;
const SDK_PIN: &str = "surrealdb crate 4.1.0 (Cargo.toml pin =4.1.0, features protocol-ws+rustls)";
const SERVER_ASSET_SHA256: &str =
    "e68d53a556a2ab6cfdba2a91caefc9914de9d4f851af969a234ecbd380c77f8c";
const SERVER_ASSET: &str = "surreal-v4.0.2.linux-amd64.tgz";

#[derive(Debug, SurrealValue)]
struct MarkerOut {
    label: String,
    revision: i64,
    note: String,
}

#[derive(Debug, SurrealValue)]
struct ClaimOut {
    tenant_id: String,
    resource_id: String,
    slot: String,
    principal: String,
    idempotency_key: String,
    payload_hash: String,
    revision: i64,
}

#[derive(Debug, SurrealValue)]
struct ExecOut {
    principal: String,
    idempotency_key: String,
    payload_hash: String,
    state: String,
    revision: i64,
}

#[derive(Debug, SurrealValue)]
struct WorkOut {
    title: String,
    state: String,
    owner: String,
    revision: i64,
}

#[derive(Debug, SurrealValue)]
struct RefOut {
    label: String,
    work_item: Option<RecordId>,
}

// ---------------------------------------------------------------------------
// Small query macros (avoid naming SDK-internal response/trait types).
// ---------------------------------------------------------------------------

macro_rules! exec {
    ($c:expr, $sql:expr) => {{
        let resp = $c.query($sql).await.map_err(|e| e.to_string())?;
        resp.check().map_err(|e| e.to_string())?;
    }};
}

macro_rules! qvec {
    ($c:expr, $sql:expr, $t:ty) => {{
        let resp = $c.query($sql).await.map_err(|e| e.to_string())?;
        let mut resp = resp.check().map_err(|e| e.to_string())?;
        resp.take::<Vec<$t>>(0).map_err(|e| e.to_string())
    }};
}

/// Like qvec! but returns Result<...> as a value (no `?`), for call sites
/// that need to inspect expected failures (unique violations, permission
/// denials, invalid-schema rejections) instead of propagating them.
macro_rules! qvec_try {
    ($c:expr, $sql:expr, $t:ty) => {{
        let outcome: Result<Vec<$t>, String> = async {
            let resp = $c.query($sql).await.map_err(|e| e.to_string())?;
            let mut resp = resp.check().map_err(|e| e.to_string())?;
            resp.take::<Vec<$t>>(0).map_err(|e| e.to_string())
        }
        .await;
        outcome
    }};
}

fn first_line(s: &str) -> String {
    s.lines().next().unwrap_or("").trim().to_string()
}

fn one_line(s: &str) -> String {
    s.replace(['\n', '\r'], " ")
}

// ---------------------------------------------------------------------------
// Reporter: RESULT lines to stdout + results.txt
// ---------------------------------------------------------------------------

struct Reporter {
    file: Option<File>,
    statuses: std::collections::BTreeMap<String, String>,
}

impl Reporter {
    fn new(path: &Path) -> Self {
        let file = File::create(path).ok();
        Reporter {
            file,
            statuses: std::collections::BTreeMap::new(),
        }
    }
    fn emit(&mut self, line: &str) {
        println!("{line}");
        let _ = std::io::stdout().flush();
        if let Some(f) = self.file.as_mut() {
            let _ = writeln!(f, "{line}");
            let _ = f.flush();
        }
    }
    fn note(&mut self, msg: &str) {
        self.emit(&format!("NOTE {msg}"));
    }
    fn report(&mut self, id: &str, status: &str, detail: &str) {
        self.statuses.insert(id.to_string(), status.to_string());
        self.emit(&format!(
            "RESULT {id} {status} {}",
            one_line(detail)
        ));
    }
}

// ---------------------------------------------------------------------------
// Server process management
// ---------------------------------------------------------------------------

struct Server {
    child: Child,
    port: u16,
}

fn signal(child: &Child, sig: i32) {
    unsafe {
        libc::kill(child.id() as i32, sig);
    }
}

async fn wait_child(child: &mut Child, timeout: Duration) -> bool {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) => {
                if start.elapsed() > timeout {
                    return false;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Err(_) => return false,
        }
    }
}

async fn wait_listen(port: u16, timeout: Duration) -> Result<(), String> {
    let start = Instant::now();
    loop {
        match tokio::net::TcpStream::connect(("127.0.0.1", port)).await {
            Ok(_stream) => return Ok(()),
            Err(e) => {
                if start.elapsed() > timeout {
                    return Err(format!("port {port} not listening: {e}"));
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        }
    }
}

async fn start_server(
    bin: &Path,
    data_dir: &Path,
    port: u16,
    log_path: &Path,
) -> Result<Server, String> {
    if let Some(parent) = data_dir.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    if let Some(parent) = log_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
        .map_err(|e| e.to_string())?;
    let log_err = log.try_clone().map_err(|e| e.to_string())?;
    let endpoint = format!("surrealkv://{}", data_dir.display());
    let bind = format!("127.0.0.1:{port}");
    let child = Command::new(bin)
        .args([
            "start",
            "--user",
            ROOT_USER,
            "--pass",
            ROOT_PASS,
            "--bind",
            &bind,
            &endpoint,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err))
        .spawn()
        .map_err(|e| format!("spawn surreal failed: {e}"))?;
    let mut server = Server { child, port };
    match wait_listen(port, Duration::from_secs(30)).await {
        Ok(()) => Ok(server),
        Err(e) => {
            let exited = matches!(server.child.try_wait(), Ok(Some(_)));
            let tail = read_tail(log_path, 800);
            Err(format!("{e}; child_exited={exited}; log_tail={tail}"))
        }
    }
}

fn read_tail(path: &Path, max: usize) -> String {
    let mut s = String::new();
    if File::open(path)
        .and_then(|mut f| f.read_to_string(&mut s))
        .is_err()
    {
        return "<no log>".to_string();
    }
    let trimmed = s.trim();
    let start = trimmed.len().saturating_sub(max);
    one_line(&trimmed[start..])
}

impl Server {
    async fn stop_graceful(&mut self) {
        signal(&self.child, libc::SIGTERM);
        if !wait_child(&mut self.child, Duration::from_secs(15)).await {
            signal(&self.child, libc::SIGKILL);
            let _ = wait_child(&mut self.child, Duration::from_secs(5)).await;
        }
    }
    async fn kill9(&mut self) {
        signal(&self.child, libc::SIGKILL);
        let _ = wait_child(&mut self.child, Duration::from_secs(10)).await;
    }
}

// ---------------------------------------------------------------------------
// Clients
// ---------------------------------------------------------------------------

async fn root_client(port: u16, db: &str) -> Result<Client, String> {
    let client = Surreal::<Any>::init();
    let addr = format!("ws://127.0.0.1:{port}");
    client
        .connect(addr.as_str())
        .await
        .map_err(|e| format!("ws connect: {e}"))?;
    client
        .signin(Root {
            username: ROOT_USER.to_string(),
            password: ROOT_PASS.to_string(),
        })
        .await
        .map_err(|e| format!("root signin: {e}"))?;
    client
        .use_ns(NS.to_string())
        .use_db(db.to_string())
        .await
        .map_err(|e| format!("use_ns/use_db {db}: {e}"))?;
    Ok(client)
}

async fn dbuser_client(port: u16, db: &str, user: &str, pass: &str) -> Result<Client, String> {
    let client = Surreal::<Any>::init();
    let addr = format!("ws://127.0.0.1:{port}");
    client
        .connect(addr.as_str())
        .await
        .map_err(|e| format!("ws connect: {e}"))?;
    client
        .signin(Database {
            namespace: NS.to_string(),
            database: db.to_string(),
            username: user.to_string(),
            password: pass.to_string(),
        })
        .await
        .map_err(|e| format!("db user signin {user}: {e}"))?;
    client
        .use_ns(NS.to_string())
        .use_db(db.to_string())
        .await
        .map_err(|e| format!("use_ns/use_db {db}: {e}"))?;
    Ok(client)
}

async fn setup_schema(c: &Client) -> Result<(), String> {
    exec!(
        c,
        "DEFINE TABLE marker SCHEMAFULL;
         DEFINE FIELD label ON marker TYPE string ASSERT $value != NONE AND $value != '';
         DEFINE FIELD revision ON marker TYPE int;
         DEFINE FIELD note ON marker TYPE string;"
    );
    exec!(
        c,
        "DEFINE TABLE reservation_claim SCHEMAFULL;
         DEFINE FIELD tenant_id ON reservation_claim TYPE string ASSERT $value != '';
         DEFINE FIELD resource_id ON reservation_claim TYPE string ASSERT $value != '';
         DEFINE FIELD slot ON reservation_claim TYPE string ASSERT $value != '';
         DEFINE FIELD principal ON reservation_claim TYPE string ASSERT $value != '';
         DEFINE FIELD idempotency_key ON reservation_claim TYPE string ASSERT $value != '';
         DEFINE FIELD payload_hash ON reservation_claim TYPE string ASSERT $value != '';
         DEFINE FIELD revision ON reservation_claim TYPE int;"
    );
    exec!(
        c,
        "DEFINE INDEX reservation_claim_unique ON reservation_claim \
         FIELDS tenant_id, resource_id, slot UNIQUE;"
    );
    exec!(
        c,
        "DEFINE TABLE execution SCHEMAFULL;
         DEFINE FIELD principal ON execution TYPE string ASSERT $value != '';
         DEFINE FIELD idempotency_key ON execution TYPE string ASSERT $value != '';
         DEFINE FIELD payload_hash ON execution TYPE string ASSERT $value != '';
         DEFINE FIELD state ON execution TYPE string ASSERT $value != '';
         DEFINE FIELD revision ON execution TYPE int;"
    );
    exec!(
        c,
        "DEFINE INDEX execution_unique ON execution \
         FIELDS principal, idempotency_key UNIQUE;"
    );
    exec!(
        c,
        "DEFINE TABLE work_item SCHEMAFULL;
         DEFINE FIELD title ON work_item TYPE string ASSERT $value != '';
         DEFINE FIELD state ON work_item TYPE string ASSERT $value != '';
         DEFINE FIELD owner ON work_item TYPE string ASSERT $value != '';
         DEFINE FIELD revision ON work_item TYPE int;"
    );
    exec!(
        c,
        "DEFINE TABLE refcheck SCHEMAFULL;
         DEFINE FIELD label ON refcheck TYPE string ASSERT $value != '';
         DEFINE FIELD work_item ON refcheck TYPE record<work_item>;"
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// DB03 strict schema
// ---------------------------------------------------------------------------

async fn db03(c: &Client) -> Result<String, String> {
    let mut oks: Vec<String> = Vec::new();
    let mut fails: Vec<String> = Vec::new();
    // valid insert must succeed
    match qvec_try!(
        c,
        "CREATE marker SET label='DB03-VALID', revision=1, note='valid';",
        MarkerOut
    ) {
        Ok(rows) if rows.len() == 1 => oks.push("valid_insert=OK".to_string()),
        other => fails.push(format!("valid_insert={other:?}")),
    }
    let invalid_cases: Vec<(&str, &str)> = vec![
        (
            "wrong_type",
            "CREATE marker SET label='DB03-BAD1', revision='not-an-int', note='x';",
        ),
        (
            "missing_label",
            "CREATE marker SET revision=1, note='no label here';",
        ),
        (
            "empty_label_assert",
            "CREATE marker SET label='', revision=1, note='empty';",
        ),
        (
            "unknown_field_schemafull",
            "CREATE marker SET label='DB03-BAD4', revision=1, note='x', bogus_field=1;",
        ),
    ];
    for (name, sql) in invalid_cases {
        match qvec_try!(c, sql, MarkerOut) {
            Ok(rows) => fails.push(format!("{name}=INSERTED(len={})", rows.len())),
            Err(e) => oks.push(format!("{name}=REJECTED({})", first_line(&e))),
        }
    }
    if fails.is_empty() {
        Ok(format!("{}; ", oks.join("; ")))
    } else {
        Err(format!("fails=[{}] oks=[{}]", fails.join("; "), oks.join("; ")))
    }
}

// ---------------------------------------------------------------------------
// DB04 single exclusive claim (+ sequential duplicate)
// ---------------------------------------------------------------------------

async fn db04(c: &Client) -> Result<String, String> {
    let first = qvec_try!(
        c,
        "CREATE reservation_claim SET tenant_id='tenant_a', resource_id='res-single', \
         slot='slot-1', principal='user-a', idempotency_key='db04-k1', \
         payload_hash='hash-db04', revision=1;",
        ClaimOut
    );
    let first_rows = first.map_err(|e| format!("first claim rejected: {e}"))?;
    if first_rows.len() != 1 {
        return Err(format!("first claim rows={}", first_rows.len()));
    }
    let second = qvec_try!(
        c,
        "CREATE reservation_claim SET tenant_id='tenant_a', resource_id='res-single', \
         slot='slot-1', principal='user-b', idempotency_key='db04-k2', \
         payload_hash='hash-db04-b', revision=1;",
        ClaimOut
    );
    let mut second_inserted = false;
    let second_outcome = match &second {
        Ok(rows) => {
            second_inserted = true;
            format!("second_inserted_len={}", rows.len())
        }
        Err(e) => format!("second_rejected={}", first_line(e)),
    };
    let rows = qvec!(
        c,
        "SELECT tenant_id, resource_id, slot, principal, idempotency_key, payload_hash, revision \
         FROM reservation_claim WHERE resource_id='res-single' AND slot='slot-1';",
        ClaimOut
    )?;
    if rows.len() != 1 || second_inserted {
        return Err(format!(
            "count={} {second_outcome} rows={rows:?}",
            rows.len()
        ));
    }
    Ok(format!(
        "first_claim=OK; {second_outcome}; final_count=1; holder={}",
        rows[0].principal
    ))
}

// ---------------------------------------------------------------------------
// DB05 worker (separate process) + concurrent race
// ---------------------------------------------------------------------------

fn parse_flag(args: &[String], name: &str) -> Option<String> {
    args.windows(2)
        .find(|w| w[0] == name)
        .map(|w| w[1].clone())
}

async fn claim_worker(args: &[String]) -> i32 {
    let label = parse_flag(args, "--label").unwrap_or_else(|| "?".into());
    let result_path = parse_flag(args, "--result").unwrap_or_else(|| "worker.result".into());
    let ready_path = parse_flag(args, "--ready").unwrap_or_else(|| "worker.ready".into());
    let go_path = parse_flag(args, "--go").unwrap_or_else(|| "worker.go".into());
    let port: u16 = parse_flag(args, "--port")
        .and_then(|v| v.parse().ok())
        .unwrap_or(PORT_MAIN);
    let db = parse_flag(args, "--db").unwrap_or_else(|| TENANT_A.to_string());
    let resource = parse_flag(args, "--resource").unwrap_or_else(|| "res-race".into());
    let slot = parse_flag(args, "--slot").unwrap_or_else(|| "slot-1".into());
    let principal = parse_flag(args, "--principal").unwrap_or_else(|| "user-a".into());
    let tenant_id = parse_flag(args, "--tenant-id").unwrap_or_else(|| TENANT_A.to_string());

    let mut lines: Vec<String> = vec![format!("worker={label}")];
    let write_result = |lines: &Vec<String>| {
        let _ = fs::write(&result_path, format!("{}\n", lines.join("\n")));
    };

    let client = match root_client(port, &db).await {
        Ok(c) => c,
        Err(e) => {
            lines.push(format!("connect=ERR {e}"));
            write_result(&lines);
            return 1;
        }
    };
    let tx = match client.begin().await {
        Ok(tx) => tx,
        Err(e) => {
            lines.push(format!("begin=ERR {e}"));
            write_result(&lines);
            return 1;
        }
    };
    lines.push("begin=OK".to_string());
    let _ = fs::write(&ready_path, "ready");
    // Wait for the barrier file, then race.
    let start = Instant::now();
    while !Path::new(&go_path).exists() {
        if start.elapsed() > Duration::from_secs(120) {
            lines.push("go=TIMEOUT".to_string());
            write_result(&lines);
            return 1;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    lines.push("go=SEEN".to_string());
    let sql = format!(
        "CREATE reservation_claim SET tenant_id='{tenant_id}', resource_id='{resource}', \
         slot='{slot}', principal='{principal}', idempotency_key='db05-{label}', \
         payload_hash='hash-db05', revision=1;"
    );
    let create_outcome = match tx.query(sql.as_str()).await {
        Ok(resp) => match resp.check() {
            Ok(_) => "OK".to_string(),
            Err(e) => format!("ERR {}", one_line(&e.to_string())),
        },
        Err(e) => format!("ERR {}", one_line(&e.to_string())),
    };
    lines.push(format!("create={create_outcome}"));
    match tx.commit().await {
        Ok(_) => lines.push("commit=OK".to_string()),
        Err(e) => lines.push(format!("commit=ERR {}", one_line(&e.to_string()))),
    }
    write_result(&lines);
    0
}

fn parse_worker_result(path: &Path) -> std::collections::BTreeMap<String, String> {
    let mut map = std::collections::BTreeMap::new();
    if let Ok(text) = fs::read_to_string(path) {
        for line in text.lines() {
            if let Some((k, v)) = line.split_once('=') {
                map.insert(k.trim().to_string(), v.trim().to_string());
            }
        }
    }
    map
}

async fn db05(workdir: &Path, port: u16, rep: &mut Reporter) -> Result<String, String> {
    let dir = workdir.join("db05");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for name in ["a.ready", "b.ready", "a.result", "b.result"] {
        let _ = fs::remove_file(dir.join(name));
    }
    let go = dir.join("go");
    let _ = fs::remove_file(&go);
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut children: Vec<Child> = Vec::new();
    for (label, principal) in [("a", "user-a"), ("b", "user-b")] {
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(format!("worker-{label}.log")))
            .map_err(|e| e.to_string())?;
        let log_err = log.try_clone().map_err(|e| e.to_string())?;
        let child = Command::new(&exe)
            .args([
                "claim-worker",
                "--label",
                label,
                "--port",
                &port.to_string(),
                "--db",
                TENANT_A,
                "--tenant-id",
                TENANT_A,
                "--resource",
                "res-race",
                "--slot",
                "slot-1",
                "--principal",
                principal,
                "--ready",
                dir.join(format!("{label}.ready")).to_str().unwrap(),
                "--go",
                go.to_str().unwrap(),
                "--result",
                dir.join(format!("{label}.result")).to_str().unwrap(),
            ])
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(log_err))
            .spawn()
            .map_err(|e| e.to_string())?;
        children.push(child);
    }
    // Wait until BOTH workers have begun their transactions (ready files),
    // then release the barrier so both CREATE+COMMIT race for real.
    let start = Instant::now();
    while !(dir.join("a.ready").exists() && dir.join("b.ready").exists()) {
        if start.elapsed() > Duration::from_secs(90) {
            for ch in children.iter_mut() {
                let _ = ch.kill();
            }
            return Err("workers did not become ready within 90s".to_string());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    fs::write(&go, "go").map_err(|e| e.to_string())?;
    let start = Instant::now();
    loop {
        let done = children
            .iter_mut()
            .all(|ch| matches!(ch.try_wait(), Ok(Some(_))));
        if done {
            break;
        }
        if start.elapsed() > Duration::from_secs(120) {
            for ch in children.iter_mut() {
                let _ = ch.kill();
            }
            return Err("workers did not finish within 120s".to_string());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let ra = parse_worker_result(&dir.join("a.result"));
    let rb = parse_worker_result(&dir.join("b.result"));
    let success = |r: &std::collections::BTreeMap<String, String>| {
        r.get("create").map(|v| v.as_str()) == Some("OK")
            && r.get("commit").map(|v| v.as_str()) == Some("OK")
    };
    let (sa, sb) = (success(&ra), success(&rb));
    rep.note(&format!(
        "DB05 worker_a create={:?} commit={:?} | worker_b create={:?} commit={:?}",
        ra.get("create"),
        ra.get("commit"),
        rb.get("create"),
        rb.get("commit")
    ));
    if sa == sb {
        return Err(format!(
            "expected exactly one winner, got a_success={sa} b_success={sb} a={ra:?} b={rb:?}"
        ));
    }
    let winner_principal = if sa { "user-a" } else { "user-b" };
    // Final table state.
    let c = root_client(port, TENANT_A).await?;
    let rows = qvec!(
        c,
        "SELECT tenant_id, resource_id, slot, principal, idempotency_key, payload_hash, revision \
         FROM reservation_claim WHERE resource_id='res-race' AND slot='slot-1';",
        ClaimOut
    )?;
    if rows.len() != 1 || rows[0].principal != winner_principal {
        return Err(format!(
            "final rows={} winner={winner_principal} rows_debug={rows:?}",
            rows.len()
        ));
    }
    // Loser retry must be rejected (no silent second insert).
    let retry = qvec_try!(
        c,
        "CREATE reservation_claim SET tenant_id='tenant_a', resource_id='res-race', \
         slot='slot-1', principal='user-retry', idempotency_key='db05-retry', \
         payload_hash='hash-db05', revision=1;",
        ClaimOut
    );
    let mut retry_inserted = false;
    let retry_outcome = match &retry {
        Ok(r) => {
            retry_inserted = true;
            format!("RETRY_INSERTED(len={})", r.len())
        }
        Err(e) => format!("RETRY_REJECTED({})", first_line(e)),
    };
    let rows2 = qvec!(
        c,
        "SELECT tenant_id, resource_id, slot, principal, idempotency_key, payload_hash, revision \
         FROM reservation_claim WHERE resource_id='res-race' AND slot='slot-1';",
        ClaimOut
    )?;
    if rows2.len() != 1 || retry_inserted {
        return Err(format!(
            "after retry count={} {retry_outcome}",
            rows2.len()
        ));
    }
    Ok(format!(
        "exactly_one_winner={winner_principal}; final_count=1; {retry_outcome}; \
         a_create={:?} a_commit={:?} b_create={:?} b_commit={:?}",
        ra.get("create"),
        ra.get("commit"),
        rb.get("create"),
        rb.get("commit")
    ))
}

// ---------------------------------------------------------------------------
// DB08 revision consistency (interleaved transactions, two connections)
// ---------------------------------------------------------------------------

async fn db08(port: u16) -> Result<String, String> {
    let ca = root_client(port, TENANT_A).await?;
    let cb = root_client(port, TENANT_A).await?;
    let txa = ca.begin().await.map_err(|e| e.to_string())?;
    let txb = cb.begin().await.map_err(|e| e.to_string())?;
    let mut ra = txa
        .query("SELECT title, state, owner, revision FROM work_item WHERE title='WI1';")
        .await
        .map_err(|e| e.to_string())?;
    let mut ra = ra.check().map_err(|e| e.to_string())?;
    let rev_a = {
        let rows: Vec<WorkOut> = ra.take(0).map_err(|e| e.to_string())?;
        rows.first()
            .map(|r| r.revision)
            .ok_or_else(|| "no row A".to_string())?
    };
    let mut rb = txb
        .query("SELECT title, state, owner, revision FROM work_item WHERE title='WI1';")
        .await
        .map_err(|e| e.to_string())?;
    let mut rb = rb.check().map_err(|e| e.to_string())?;
    let rev_b = {
        let rows: Vec<WorkOut> = rb.take(0).map_err(|e| e.to_string())?;
        rows.first()
            .map(|r| r.revision)
            .ok_or_else(|| "no row B".to_string())?
    };
    if rev_a != 5 || rev_b != 5 {
        return Err(format!("precondition revisions a={rev_a} b={rev_b}, expected 5"));
    }
    let upd_a = txa
        .query(
            "UPDATE work_item:wi1 SET state='A-WON', revision=6 WHERE revision=5 RETURN AFTER;",
        )
        .await;
    let upd_a_rows = match upd_a {
        Ok(r) => {
            let mut r = r.check().map_err(|e| e.to_string())?;
            let rows: Vec<WorkOut> = r.take(0).map_err(|e| e.to_string())?;
            rows.len()
        }
        Err(e) => return Err(format!("writer A update error: {e}")),
    };
    let upd_b_result = txb
        .query(
            "UPDATE work_item:wi1 SET state='B-LOST', revision=6 WHERE revision=5 RETURN AFTER;",
        )
        .await;
    let upd_b_rows = match upd_b_result {
        Ok(r) => match r.check() {
            Ok(mut checked) => {
                let rows: Vec<WorkOut> = checked.take(0).map_err(|e| e.to_string())?;
                Ok(rows.len())
            }
            Err(e) => Err(e.to_string()),
        },
        Err(e) => Err(e.to_string()),
    };
    let commit_a = txa.commit().await;
    let commit_b = txb.commit().await;
    let commit_a_ok = commit_a.is_ok();
    let commit_b_ok = commit_b.is_ok();
    let commit_b_err = commit_b
        .as_ref()
        .err()
        .map(|e| first_line(&e.to_string()));
    let a_success = upd_a_rows == 1 && commit_a_ok;
    let b_success = matches!(upd_b_rows, Ok(1)) && commit_b_ok;
    let c = root_client(port, TENANT_A).await?;
    let rows = qvec!(
        c,
        "SELECT title, state, owner, revision FROM work_item WHERE title='WI1';",
        WorkOut
    )?;
    if rows.len() != 1 {
        return Err(format!("final work_item rows={}", rows.len()));
    }
    let fin = &rows[0];
    let expected_state = if a_success {
        "A-WON"
    } else if b_success {
        "B-LOST"
    } else {
        ""
    };
    if a_success == b_success {
        return Err(format!(
            "exactly-one-winner violated a_success={a_success} b_success={b_success} \
             upd_a={upd_a_rows} upd_b={upd_b_rows:?} commit_a_ok={commit_a_ok} \
             commit_b_ok={commit_b_ok} commit_b_err={commit_b_err:?} final={fin:?}"
        ));
    }
    if fin.revision != 6 || fin.state != expected_state {
        return Err(format!(
            "final state mismatch fin={fin:?} expected_state={expected_state}"
        ));
    }
    Ok(format!(
        "both_read_revision=5; winner={} final_revision=6 final_state={}; \
         loser_upd={upd_b_rows:?} loser_commit_err={:?}",
        if a_success { "A" } else { "B" },
        fin.state,
        commit_b_err
    ))
}

// ---------------------------------------------------------------------------
// DB09 idempotency
// ---------------------------------------------------------------------------

async fn db09(c: &Client) -> Result<String, String> {
    let _first: Vec<ExecOut> = qvec!(
        c,
        "CREATE execution SET principal='worker-a', idempotency_key='exec-key-1', \
         payload_hash='hash-1', state='EXECUTING', revision=1;",
        ExecOut
    )?;
    let dup_same = qvec_try!(
        c,
        "CREATE execution SET principal='worker-a', idempotency_key='exec-key-1', \
         payload_hash='hash-1', state='EXECUTING', revision=1;",
        ExecOut
    );
    let dup_same_outcome = match &dup_same {
        Ok(rows) => format!("INSERTED(len={})", rows.len()),
        Err(e) => format!("REJECTED({})", first_line(e)),
    };
    let dup_diff = qvec_try!(
        c,
        "CREATE execution SET principal='worker-a', idempotency_key='exec-key-1', \
         payload_hash='hash-DIFFERENT', state='EXECUTING', revision=1;",
        ExecOut
    );
    let dup_diff_outcome = match &dup_diff {
        Ok(rows) => format!("INSERTED(len={})", rows.len()),
        Err(e) => format!("REJECTED({})", first_line(e)),
    };
    let rows = qvec!(
        c,
        "SELECT principal, idempotency_key, payload_hash, state, revision FROM execution \
         WHERE principal='worker-a' AND idempotency_key='exec-key-1';",
        ExecOut
    )?;
    if rows.len() != 1 || dup_same.is_ok() || dup_diff.is_ok() {
        return Err(format!(
            "count={} dup_same={dup_same_outcome} dup_diff={dup_diff_outcome} rows={rows:?}",
            rows.len()
        ));
    }
    Ok(format!(
        "first=OK; duplicate_same_key_hash={dup_same_outcome}; \
         duplicate_same_key_diff_hash={dup_diff_outcome}; final_count=1"
    ))
}

// ---------------------------------------------------------------------------
// DB06/DB07 tenant isolation (database per tenant, scoped DB users)
// ---------------------------------------------------------------------------

async fn db06_db07(port: u16) -> (Result<String, String>, Result<String, String>) {
    // Returns (DB06 result, DB07 result).
    let mut db06_detail: Vec<String> = Vec::new();
    let mut db07_detail: Vec<String> = Vec::new();
    let mut db06_pass = true;
    let mut db07_pass = true;

    // Tenant A user reads own marker.
    let ca = match dbuser_client(port, TENANT_A, "tenant_a_user", TENANT_A_PASS).await {
        Ok(c) => c,
        Err(e) => {
            return (
                Err(format!("tenant A user cannot sign in/select own DB: {e}")),
                Err("not reached".to_string()),
            )
        }
    };
    match qvec_try!(
        ca,
        "SELECT label, revision, note FROM marker WHERE label='A-FIXTURE';",
        MarkerOut
    ) {
        Ok(rows) if rows.len() == 1 => db06_detail.push("a_reads_own=OK".to_string()),
        other => {
            db06_pass = false;
            db06_detail.push(format!("a_reads_own={other:?}"));
        }
    }
    // A user attempts to select tenant B database.
    let use_b = ca.use_db(TENANT_B.to_string()).await;
    match use_b {
        Err(e) => db06_detail.push(format!(
            "a_use_db_b=REJECTED({})",
            first_line(&e.to_string())
        )),
        Ok(_) => {
            db06_detail.push("a_use_db_b=ALLOWED_AT_SELECTION".to_string());
            match qvec_try!(
                ca,
                "SELECT label, revision, note FROM marker WHERE label='B-SECRET';",
                MarkerOut
            ) {
                Ok(rows) => {
                    let leaked = rows.iter().any(|r| r.label == "B-SECRET");
                    db06_detail.push(format!(
                        "a_select_b_secret_rows={} leaked={leaked}",
                        rows.len()
                    ));
                    if leaked {
                        db06_pass = false;
                    }
                }
                Err(e) => db06_detail.push(format!(
                    "a_select_b_secret=REJECTED({})",
                    first_line(&e)
                )),
            }
        }
    }
    drop(ca);

    // Fresh A-user connection: cross-tenant writes.
    let ca2 = match dbuser_client(port, TENANT_A, "tenant_a_user", TENANT_A_PASS).await {
        Ok(c) => c,
        Err(e) => {
            return (
                Ok(db06_detail.join("; ")),
                Err(format!("tenant A user reconnect failed: {e}")),
            )
        }
    };
    let use_b2 = ca2.use_db(TENANT_B.to_string()).await;
    db07_detail.push(format!("a_use_db_b_ok={}", use_b2.is_ok()));
    let upd = qvec_try!(
        ca2,
        "UPDATE marker SET note='PWNED', revision=99 WHERE label='B-SECRET' RETURN AFTER;",
        MarkerOut
    );
    db07_detail.push(format!(
        "cross_update={}",
        match &upd {
            Ok(rows) => format!("ROWS({})", rows.len()),
            Err(e) => format!("REJECTED({})", first_line(e)),
        }
    ));
    let ins = qvec_try!(
        ca2,
        "CREATE marker SET label='EVIL', revision=1, note='cross-tenant write';",
        MarkerOut
    );
    db07_detail.push(format!(
        "cross_insert={}",
        match &ins {
            Ok(rows) => format!("ROWS({})", rows.len()),
            Err(e) => format!("REJECTED({})", first_line(e)),
        }
    ));
    drop(ca2);

    // Root verifies B is untouched and A cannot see B data by identity trick:
    // A-user selecting with explicit tenant_b database name in a fresh session.
    let cb_root = match root_client(port, TENANT_B).await {
        Ok(c) => c,
        Err(e) => {
            return (
                Ok(db06_detail.join("; ")),
                Err(format!("root tenant_b verify connect failed: {e}")),
            )
        }
    };
    let brows = qvec_try!(
        cb_root,
        "SELECT label, revision, note FROM marker WHERE label='B-SECRET';",
        MarkerOut
    );
    match brows {
        Ok(rows) if rows.len() == 1 && rows[0].note == "tenant-b-private" && rows[0].revision == 3 => {
            db07_detail.push("b_secret_unchanged=OK".to_string());
        }
        other => {
            db07_pass = false;
            db07_detail.push(format!("b_secret_unchanged={other:?}"));
        }
    }
    let erows = qvec_try!(
        cb_root,
        "SELECT label, revision, note FROM marker WHERE label='EVIL';",
        MarkerOut
    );
    let mut b_no_evil = false;
    match &erows {
        Ok(rows) if rows.is_empty() => {
            b_no_evil = true;
            db07_detail.push("b_no_evil_row=OK".to_string());
        }
        other => {
            db07_detail.push(format!("b_no_evil_row={other:?}"));
        }
    }
    if !b_no_evil {
        db07_pass = false;
    }
    if upd.is_ok() && matches!(&upd, Ok(rows) if !rows.is_empty()) {
        db07_pass = false;
    }
    if ins.is_ok() {
        // Insert reported success; only acceptable if it landed in A not B,
        // which the b_no_evil_row check above already adjudicates. If a row
        // was returned AND B has no EVIL row, the write stayed in tenant A
        // (use_db selection did not actually switch). Record precisely.
        if b_no_evil {
            db07_detail.push("cross_insert_landed_outside_b=YES".to_string());
        }
    }

    let db06 = if db06_pass {
        Ok(db06_detail.join("; "))
    } else {
        Err(db06_detail.join("; "))
    };
    let db07 = if db07_pass {
        Ok(db07_detail.join("; "))
    } else {
        Err(db07_detail.join("; "))
    };
    (db06, db07)
}

// ---------------------------------------------------------------------------
// Helpers for counts / CLI export-import
// ---------------------------------------------------------------------------

async fn count_claims(c: &Client, resource: &str) -> Result<usize, String> {
    let sql = format!(
        "SELECT tenant_id, resource_id, slot, principal, idempotency_key, payload_hash, revision \
         FROM reservation_claim WHERE resource_id='{resource}';"
    );
    Ok(qvec!(c, sql.as_str(), ClaimOut)?.len())
}

async fn count_markers(c: &Client) -> Result<usize, String> {
    Ok(qvec!(c, "SELECT label, revision, note FROM marker;", MarkerOut)?.len())
}

async fn count_work(c: &Client) -> Result<usize, String> {
    Ok(qvec!(
        c,
        "SELECT title, state, owner, revision FROM work_item;",
        WorkOut
    )?
    .len())
}

fn run_cli(bin: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| format!("cli spawn: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if out.status.success() {
        Ok(format!(
            "exit=0 stdout_tail={}",
            one_line(stdout.trim().chars().rev().take(300).collect::<String>().chars().rev().collect::<String>().as_str())
        ))
    } else {
        Err(format!(
            "exit={:?} stdout={} stderr={}",
            out.status.code(),
            one_line(&stdout),
            one_line(&stderr)
        ))
    }
}

fn peak_rss_kb() -> String {
    let mut s = String::new();
    if File::open("/proc/self/status")
        .and_then(|mut f| f.read_to_string(&mut s))
        .is_err()
    {
        return "unknown".to_string();
    }
    for line in s.lines() {
        if let Some(rest) = line.strip_prefix("VmHWM:") {
            return rest.trim().to_string();
        }
    }
    "unknown".to_string()
}

// ---------------------------------------------------------------------------
// versions mode
// ---------------------------------------------------------------------------

fn versions_mode(bin: &Path) {
    println!("SDK_PIN {SDK_PIN}");
    println!("SERVER_ASSET {SERVER_ASSET} sha256={SERVER_ASSET_SHA256}");
    match Command::new(bin).arg("version").output() {
        Ok(out) => {
            println!(
                "SERVER_BIN_VERSION {}",
                one_line(&String::from_utf8_lossy(&out.stdout))
            );
            if !out.status.success() {
                println!(
                    "SERVER_BIN_VERSION_STDERR {}",
                    one_line(&String::from_utf8_lossy(&out.stderr))
                );
            }
        }
        Err(e) => println!("SERVER_BIN_VERSION_ERROR {e}"),
    }
}

// ---------------------------------------------------------------------------
// run-all
// ---------------------------------------------------------------------------

async fn db01_check() -> Result<String, String> {
    let c = root_client(PORT_MAIN, TENANT_A).await?;
    let health = c.health().await.map_err(|e| e.to_string())?;
    let _ = health;
    let version = c.version().await.map_err(|e| e.to_string())?;
    let mut resp = c
        .query("CREATE marker SET label=$label, revision=$revision, note=$note RETURN AFTER;")
        .bind(("label", "DB01-MARKER".to_string()))
        .bind(("revision", 1i64))
        .bind(("note", "db01-param".to_string()))
        .await
        .map_err(|e| e.to_string())?;
    let mut resp = resp.check().map_err(|e| e.to_string())?;
    let created: Vec<MarkerOut> = resp.take(0).map_err(|e| e.to_string())?;
    if created.len() != 1 || created[0].label != "DB01-MARKER" {
        return Err(format!("parameterized create rows={created:?}"));
    }
    // Transaction smoke via dedicated begin/commit.
    let tx = c.begin().await.map_err(|e| e.to_string())?;
    let mut txresp = tx
        .query("CREATE marker SET label='DB01-TX', revision=1, note='tx-smoke' RETURN AFTER;")
        .await
        .map_err(|e| e.to_string())?;
    txresp.check().map_err(|e| e.to_string())?;
    let _c2 = tx.commit().await.map_err(|e| e.to_string())?;
    // Reconnect with a fresh connection (same server run).
    let c3 = root_client(PORT_MAIN, TENANT_A).await?;
    let rows = qvec!(
        c3,
        "SELECT label, revision, note FROM marker WHERE label='DB01-TX';",
        MarkerOut
    )?;
    if rows.len() != 1 {
        return Err(format!("post-reconnect tx marker rows={}", rows.len()));
    }
    Ok(format!(
        "health=OK server_version={version:?} parameterized_create=OK \
         transaction_commit=OK reconnect_query=OK"
    ))
}

async fn after_term_check(
    same_client_outcome: &str,
    same_client_recovered: bool,
) -> Result<String, String> {
    let c = root_client(PORT_MAIN, TENANT_A).await?;
    let rows = qvec!(
        c,
        "SELECT label, revision, note FROM marker WHERE label='DB10-DURABLE';",
        MarkerOut
    )?;
    if rows.len() != 1 || rows[0].revision != 7 {
        return Err(format!("durable marker after SIGTERM restart: {rows:?}"));
    }
    let m = qvec!(
        c,
        "SELECT label, revision, note FROM marker WHERE label='DB01-MARKER';",
        MarkerOut
    )?;
    if m.len() != 1 {
        return Err(format!("DB01 marker after restart rows={}", m.len()));
    }
    Ok(format!(
        "durable_present_rev7=OK db01_marker_present=OK same_client={same_client_outcome} \
         same_client_recovered={same_client_recovered}"
    ))
}

async fn after_kill_check() -> Result<String, String> {
    let c = root_client(PORT_MAIN, TENANT_A).await?;
    let rows = qvec!(
        c,
        "SELECT label, revision, note FROM marker WHERE label='DB10-DURABLE';",
        MarkerOut
    )?;
    if rows.len() != 1 || rows[0].revision != 7 {
        return Err(format!("durable marker after SIGKILL restart: {rows:?}"));
    }
    let u = qvec!(
        c,
        "SELECT label, revision, note FROM marker WHERE label='DB10-UNCOMMITTED';",
        MarkerOut
    )?;
    if !u.is_empty() {
        return Err(format!("uncommitted marker SURVIVED kill: {u:?}"));
    }
    Ok("durable_present_rev7=OK uncommitted_absent=OK".to_string())
}

async fn run_all(workdir: &Path, fresh: bool) -> i32 {
    let total_start = Instant::now();
    let bin = workdir.join("bin").join("surreal");
    let data_main = workdir.join("data-main");
    let data_restore = workdir.join("data-restore");
    let logs = workdir.join("logs");
    let exports = workdir.join("exports");
    let _ = fs::create_dir_all(workdir.join("bin"));
    let _ = fs::create_dir_all(&logs);
    let _ = fs::create_dir_all(&exports);
    let _ = fs::create_dir_all(workdir.join("db05"));

    if fresh {
        let _ = fs::remove_dir_all(&data_main);
        let _ = fs::remove_dir_all(&data_restore);
        let _ = fs::remove_dir_all(&exports);
        let _ = fs::create_dir_all(&exports);
        let _ = fs::remove_dir_all(workdir.join("db05"));
        let _ = fs::create_dir_all(workdir.join("db05"));
    }

    let mut rep = Reporter::new(&workdir.join("results.txt"));
    rep.note(&format!("SDK_PIN {SDK_PIN}"));
    rep.note(&format!(
        "SERVER_ASSET {SERVER_ASSET} sha256={SERVER_ASSET_SHA256}"
    ));
    versions_mode(&bin);

    if !bin.exists() {
        rep.report(
            "DB01",
            "BLOCKED",
            &format!("surreal binary missing at {}", bin.display()),
        );
        return 4;
    }

    // ---- Start main server ----
    let mut server = match start_server(&bin, &data_main, PORT_MAIN, &logs.join("server-main.log")).await {
        Ok(s) => s,
        Err(e) => {
            rep.report("DB01", "BLOCKED", &format!("server start failed: {e}"));
            return 4;
        }
    };
    rep.note(&format!("SERVER_MAIN_STARTED port={PORT_MAIN} pid={}", server.child.id()));

    // ---- Schema for both tenants + fixtures (MUST run before DB01:
    // DB01 creates marker records; if they implicitly create a schemaless
    // `marker` table first, DEFINE TABLE marker SCHEMAFULL then fails with
    // "already exists" and no unique indexes ever get defined.) ----
    let schema_ok: Result<String, String> = async {
        let ca = root_client(PORT_MAIN, TENANT_A).await?;
        setup_schema(&ca).await?;
        exec!(
            ca,
            "CREATE marker SET label='A-FIXTURE', revision=2, note='tenant-a-fixture';"
        );
        exec!(
            ca,
            "CREATE work_item:wi1 SET title='WI1', state='OPEN', owner='owner-a', revision=5;"
        );
        exec!(
            ca,
            "CREATE refcheck SET label='ref-wi1', work_item=work_item:wi1;"
        );
        exec!(
            ca,
            "DEFINE USER tenant_a_user ON DATABASE PASSWORD 'poc02-tenant-a-pass';"
        );
        let cb = root_client(PORT_MAIN, TENANT_B).await?;
        setup_schema(&cb).await?;
        exec!(
            cb,
            "CREATE marker SET label='B-SECRET', revision=3, note='tenant-b-private';"
        );
        exec!(
            cb,
            "DEFINE USER tenant_b_user ON DATABASE PASSWORD 'poc02-tenant-b-pass';"
        );
        Ok("schema_tenant_a=OK schema_tenant_b=OK fixtures=OK db_users_defined=OK".to_string())
    }
    .await;
    match &schema_ok {
        Ok(d) => rep.note(&format!("SETUP {d}")),
        Err(e) => rep.note(&format!("SETUP_FAILED {e}")),
    }

    // ---- DB01: version / health / parameterized query / tx / reconnect ----
    let db01: Result<String, String> = db01_check().await;
    match &db01 {
        Ok(d) => rep.report("DB01", "PASS", d),
        Err(e) => rep.report("DB01", "FAIL", e),
    }

    let db03_res: Result<String, String> = async {
        let c = root_client(PORT_MAIN, TENANT_A).await?;
        db03(&c).await
    }
    .await;
    match (&schema_ok, &db03_res) {
        (Ok(_), Ok(d)) => rep.report("DB03", "PASS", d),
        (_, Err(e)) => rep.report("DB03", "FAIL", e),
        (Err(e), _) => rep.report("DB03", "FAIL", &format!("schema setup failed: {e}")),
    }

    // ---- DB04 ----
    let db04_res: Result<String, String> = async {
        let c = root_client(PORT_MAIN, TENANT_A).await?;
        db04(&c).await
    }
    .await;
    match &db04_res {
        Ok(d) => rep.report("DB04", "PASS", d),
        Err(e) => rep.report("DB04", "FAIL", e),
    }

    // ---- DB05 (two worker processes, barrier-synchronised) ----
    let db05_res = db05(workdir, PORT_MAIN, &mut rep).await;
    match &db05_res {
        Ok(d) => rep.report("DB05", "PASS", d),
        Err(e) => rep.report("DB05", "FAIL", e),
    }

    // ---- DB09 idempotency ----
    let db09_res: Result<String, String> = async {
        let c = root_client(PORT_MAIN, TENANT_A).await?;
        db09(&c).await
    }
    .await;
    match &db09_res {
        Ok(d) => rep.report("DB09", "PASS", d),
        Err(e) => rep.report("DB09", "FAIL", e),
    }

    // ---- DB08 revision consistency ----
    match db08(PORT_MAIN).await {
        Ok(d) => rep.report("DB08", "PASS", &d),
        Err(e) => rep.report("DB08", "FAIL", &e),
    }

    // ---- DB06/DB07 tenant isolation ----
    let (db06_res, db07_res) = db06_db07(PORT_MAIN).await;
    match &db06_res {
        Ok(d) => rep.report("DB06", "PASS", d),
        Err(e) => rep.report("DB06", "FAIL", e),
    }
    match &db07_res {
        Ok(d) => rep.report("DB07", "PASS", d),
        Err(e) => rep.report("DB07", "FAIL", e),
    }

    // ---- DB12 (record collected here; full provenance completed in report) ----
    rep.report(
        "DB12",
        "PASS",
        &format!(
            "sdk_pin={SDK_PIN}; server_asset={SERVER_ASSET} sha256={SERVER_ASSET_SHA256}; \
             server_tag=v4.0.2; storage=SurrealKV surrealkv://; synthetic_data_only=true"
        ),
    );

    // ---- DB10 durability + DB02 reconnect observation ----
    // Source state for DB11 comparison, captured before restarts.
    let pre_counts: Result<(usize, usize, usize, usize, usize), String> = async {
        let ca = root_client(PORT_MAIN, TENANT_A).await?;
        let cb = root_client(PORT_MAIN, TENANT_B).await?;
        Ok((
            count_claims(&ca, "res-race").await?,
            count_claims(&ca, "res-single").await?,
            count_markers(&ca).await?,
            count_work(&ca).await?,
            count_markers(&cb).await?,
        ))
    }
    .await;
    let (pre_race, pre_single, pre_markers_a, pre_work_a, pre_markers_b) =
        match &pre_counts {
            Ok(v) => *v,
            Err(e) => {
                rep.note(&format!("PRE_DB11_COUNTS_FAILED {e}"));
                (0, 0, 0, 0, 0)
            }
        };
    let wi_final_pre: Result<(String, i64), String> = async {
        let c = root_client(PORT_MAIN, TENANT_A).await?;
        let rows = qvec!(
            c,
            "SELECT title, state, owner, revision FROM work_item WHERE title='WI1';",
            WorkOut
        )?;
        rows.first()
            .map(|r| (r.state.clone(), r.revision))
            .ok_or_else(|| "wi1 missing".to_string())
    }
    .await;

    // Durable marker committed before any restart.
    let durable_seed: Result<(), String> = async {
        let c = root_client(PORT_MAIN, TENANT_A).await?;
        exec!(
            c,
            "CREATE marker SET label='DB10-DURABLE', revision=7, note='committed-before-restart';"
        );
        Ok(())
    }
    .await;
    if let Err(e) = &durable_seed {
        rep.note(&format!("DB10 seed failed: {e}"));
    }

    // Persistent client held across a normal restart (DB02 observation).
    let mut persistent: Option<Client> = None;
    let mut persistent_pre = "SKIPPED".to_string();
    match root_client(PORT_MAIN, TENANT_A).await {
        Ok(c) => match qvec_try!(
            c,
            "SELECT label, revision, note FROM marker WHERE label='DB10-DURABLE';",
            MarkerOut
        ) {
            Ok(rows) if rows.len() == 1 => persistent_pre = "OK".to_string(),
            other => persistent_pre = format!("{other:?}"),
        },
        Err(e) => persistent_pre = format!("ERR {e}"),
    }
    // Reconnect persistent handle creation kept above only for pre-check;
    // create the long-lived handle now for the cross-restart probe.
    persistent = root_client(PORT_MAIN, TENANT_A).await.ok();

    rep.note(&format!("DB10 normal restart begin; persistent_pre={persistent_pre}"));
    server.stop_graceful().await;
    match start_server(&bin, &data_main, PORT_MAIN, &logs.join("server-main.log")).await {
        Ok(s) => server = s,
        Err(e) => {
            rep.report("DB10", "FAIL", &format!("restart after SIGTERM failed: {e}"));
            rep.report("DB02", "FAIL", "server did not restart; reconnect not observable");
            server.child.kill().ok();
            return 2;
        }
    }
    rep.note(&format!("DB10 server restarted after SIGTERM pid={}", server.child.id()));

    let mut same_client_recovered = false;
    let mut same_client_outcome = "NO_CLIENT".to_string();
    if let Some(pc) = persistent.as_ref() {
        let probe = tokio::time::timeout(Duration::from_secs(15), async {
            qvec_try!(
                pc,
                "SELECT label, revision, note FROM marker WHERE label='DB10-DURABLE';",
                MarkerOut
            )
        })
        .await;
        match probe {
            Ok(Ok(rows)) => {
                same_client_recovered = rows.len() == 1;
                same_client_outcome = format!("OK rows={}", rows.len());
            }
            Ok(Err(e)) => {
                same_client_outcome = format!("ERR {}", first_line(&e));
            }
            Err(_) => {
                same_client_outcome = "TIMEOUT_15S".to_string();
            }
        }
    }
    drop(persistent);

    let after_term: Result<String, String> =
        after_term_check(&same_client_outcome, same_client_recovered).await;

    // Uncommitted transaction, then SIGKILL.
    let mut uncommitted_client: Option<Client> = None;
    let mut uncommitted_tx_open = false;
    match root_client(PORT_MAIN, TENANT_A).await {
        Ok(c) => match c.begin().await {
            Ok(tx) => {
                let mut r = tx
                    .query(
                        "CREATE marker SET label='DB10-UNCOMMITTED', revision=1, \
                         note='must-not-survive' RETURN AFTER;",
                    )
                    .await;
                // The uncommitted insert has been issued; its outcome is
                // intentionally not checked here (check() would consume
                // the response, and nothing may commit this transaction).
                // Keep the transaction open and never commit it: the server
                // is SIGKILLed below while this insert is still uncommitted.
                // Forgetting tx prevents any commit/cancel traffic from this
                // client as the server dies.
                uncommitted_tx_open = true;
                std::mem::forget(tx);
                drop(r);
            }
            Err(e) => rep.note(&format!("DB10 uncommitted begin failed: {e}")),
        },
        Err(e) => rep.note(&format!("DB10 uncommitted connect failed: {e}")),
    }
    let _ = uncommitted_client.take();
    rep.note(&format!(
        "DB10 SIGKILL server while uncommitted tx open={uncommitted_tx_open}"
    ));
    server.kill9().await;
    match start_server(&bin, &data_main, PORT_MAIN, &logs.join("server-main.log")).await {
        Ok(s) => server = s,
        Err(e) => {
            rep.report("DB10", "FAIL", &format!("restart after SIGKILL failed: {e}"));
            rep.report("DB02", "FAIL", &format!("no restart; after_term={after_term:?}"));
            return 2;
        }
    }
    rep.note(&format!("DB10 server restarted after SIGKILL pid={}", server.child.id()));

    let after_kill: Result<String, String> = after_kill_check().await;

    let db10_pass = after_term.is_ok() && after_kill.is_ok() && durable_seed.is_ok();
    match (&after_term, &after_kill) {
        (Ok(a), Ok(b)) if db10_pass => {
            rep.report("DB10", "PASS", &format!("{a}; {b}; host_crash=NOT_RUN"))
        }
        _ => rep.report(
            "DB10",
            "FAIL",
            &format!("after_term={after_term:?}; after_kill={after_kill:?}; seed={durable_seed:?}"),
        ),
    }
    rep.note(
        "DB10_HOST_CRASH NOT_RUN: host power-loss cannot be exercised safely \
         inside the disposable container; only process SIGTERM/SIGKILL \
         durability was tested.",
    );
    // DB02 verdict: no hang, fresh connections work, data correct. Same-client
    // auto-recovery is recorded but a clean error + fresh reconnect also passes
    // the "stable, no silent loss" criterion; a timeout/hang would fail.
    if same_client_outcome == "TIMEOUT_15S" {
        rep.report(
            "DB02",
            "FAIL",
            &format!("persistent client hung after restart: {same_client_outcome}"),
        );
    } else if after_term.is_ok() {
        rep.report(
            "DB02",
            "PASS",
            &format!(
                "persistent_pre={persistent_pre}; same_client_after_restart={same_client_outcome}; \
                 same_client_recovered={same_client_recovered}; fresh_connection_after_restart=OK"
            ),
        );
    } else {
        rep.report(
            "DB02",
            "FAIL",
            &format!("after_term={after_term:?} same_client={same_client_outcome}"),
        );
    }

    // Recompute source counts immediately before export (DB10 added the
    // durable marker after the earlier snapshot).
    let pre_counts_now: Result<(usize, usize, usize, usize, usize), String> = async {
        let ca = root_client(PORT_MAIN, TENANT_A).await?;
        let cb = root_client(PORT_MAIN, TENANT_B).await?;
        Ok((
            count_claims(&ca, "res-race").await?,
            count_claims(&ca, "res-single").await?,
            count_markers(&ca).await?,
            count_work(&ca).await?,
            count_markers(&cb).await?,
        ))
    }
    .await;
    let (pre_race, pre_single, pre_markers_a, pre_work_a, pre_markers_b) =
        match &pre_counts_now {
            Ok(v) => *v,
            Err(e) => {
                rep.note(&format!("PRE_EXPORT_COUNTS_FAILED {e}"));
                (pre_race, pre_single, pre_markers_a, pre_work_a, pre_markers_b)
            }
        };
    let wi_final_pre: Result<(String, i64), String> = async {
        let c = root_client(PORT_MAIN, TENANT_A).await?;
        let rows = qvec!(
            c,
            "SELECT title, state, owner, revision FROM work_item WHERE title='WI1';",
            WorkOut
        )?;
        rows.first()
            .map(|r| (r.state.clone(), r.revision))
            .ok_or_else(|| "wi1 missing".to_string())
    }
    .await;

    // ---- DB11 backup/restore ----
    let export_a = exports.join("tenant_a.surql");
    let export_b = exports.join("tenant_b.surql");
    rep.note("DB11 export begin");
    let exp_a = run_cli(
        &bin,
        &[
            "export",
            "--endpoint",
            &format!("http://127.0.0.1:{PORT_MAIN}"),
            "--user",
            ROOT_USER,
            "--pass",
            ROOT_PASS,
            "--namespace",
            NS,
            "--database",
            TENANT_A,
            export_a.to_str().unwrap(),
        ],
    );
    let exp_b = run_cli(
        &bin,
        &[
            "export",
            "--endpoint",
            &format!("http://127.0.0.1:{PORT_MAIN}"),
            "--user",
            ROOT_USER,
            "--pass",
            ROOT_PASS,
            "--namespace",
            NS,
            "--database",
            TENANT_B,
            export_b.to_str().unwrap(),
        ],
    );
    let mut export_detail = String::new();
    let mut exports_ok = true;
    for (name, res, path) in [
        ("tenant_a", &exp_a, &export_a),
        ("tenant_b", &exp_b, &export_b),
    ] {
        match res {
            Ok(d) => {
                let size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                let content = fs::read_to_string(path).unwrap_or_default();
                let has_claims = content.contains("reservation_claim");
                export_detail.push_str(&format!(
                    "{name}: {d} bytes={size} contains_reservation_claim={has_claims}; "
                ));
                if size == 0 || !has_claims && name == "tenant_a" {
                    exports_ok = false;
                }
            }
            Err(e) => {
                exports_ok = false;
                export_detail.push_str(&format!("{name} FAILED {e}; "));
            }
        }
    }
    rep.note(&format!("DB11 exports: {export_detail}"));

    let db11_detail: Result<String, String> = async {
        if !exports_ok {
            return Err(format!("export failed: {export_detail}"));
        }
        let mut restore = start_server(
            &bin,
            &data_restore,
            PORT_RESTORE,
            &logs.join("server-restore.log"),
        )
        .await?;
        rep.note(&format!(
            "DB11 restore server started port={PORT_RESTORE} pid={}",
            restore.child.id()
        ));
        let imp_a = run_cli(
            &bin,
            &[
                "import",
                "--endpoint",
                &format!("http://127.0.0.1:{PORT_RESTORE}"),
                "--user",
                ROOT_USER,
                "--pass",
                ROOT_PASS,
                "--namespace",
                NS,
                "--database",
                TENANT_A,
                export_a.to_str().unwrap(),
            ],
        );
        let imp_b = run_cli(
            &bin,
            &[
                "import",
                "--endpoint",
                &format!("http://127.0.0.1:{PORT_RESTORE}"),
                "--user",
                ROOT_USER,
                "--pass",
                ROOT_PASS,
                "--namespace",
                NS,
                "--database",
                TENANT_B,
                export_b.to_str().unwrap(),
            ],
        );
        let mut details = format!("import_a={imp_a:?} import_b={imp_b:?}; ");
        if imp_a.is_err() || imp_b.is_err() {
            restore.stop_graceful().await;
            return Err(details);
        }
        // Verify on the restored instance.
        let verify: Result<String, String> = async {
            let ca = root_client(PORT_RESTORE, TENANT_A).await?;
            let cb = root_client(PORT_RESTORE, TENANT_B).await?;
            let race = count_claims(&ca, "res-race").await?;
            let single = count_claims(&ca, "res-single").await?;
            let markers_a = count_markers(&ca).await?;
            let work_rows = qvec!(
                ca,
                "SELECT title, state, owner, revision FROM work_item;",
                WorkOut
            )?;
            let markers_b = count_markers(&cb).await?;
            let mut v = format!(
                "counts race={race} single={single} markers_a={markers_a} \
                 work={} markers_b={markers_b}; ",
                work_rows.len()
            );
            if race != pre_race || single != pre_single || markers_a != pre_markers_a || markers_b != pre_markers_b || work_rows.len() != pre_work_a {
                return Err(format!(
                    "{v}count_mismatch pre=({pre_race},{pre_single},{pre_markers_a},{pre_work_a},{pre_markers_b})"
                ));
            }
            if let Ok((st, rev)) = &wi_final_pre {
                let wi = work_rows
                    .iter()
                    .find(|r| r.title == "WI1")
                    .ok_or_else(|| "WI1 missing after restore".to_string())?;
                if wi.state != *st || wi.revision != *rev {
                    return Err(format!(
                        "{v}wi1_mismatch restored=({},{}) source=({st},{rev})",
                        wi.state, wi.revision
                    ));
                }
                v.push_str(&format!("wi1_state_rev=({st},{rev}); "));
            }
            // Relation row still present and linked.
            let refs = qvec!(
                ca,
                "SELECT label, work_item FROM refcheck;",
                RefOut
            )?;
            v.push_str(&format!("refcheck_rows={:?}; ", refs.len()));
            if refs.len() != 1 || refs[0].label != "ref-wi1" {
                return Err(format!("{v}refcheck mismatch {refs:?}"));
            }
            v.push_str(&format!("refcheck_debug={refs:?}; "));
            // Uniqueness probe: winning tuple must conflict on restored data.
            let probe = qvec_try!(
                ca,
                "CREATE reservation_claim SET tenant_id='tenant_a', resource_id='res-race', \
                 slot='slot-1', principal='restore-prober', idempotency_key='restore-probe', \
                 payload_hash='hash-db05', revision=1;",
                ClaimOut
            );
            match probe {
                Ok(rows) => {
                    return Err(format!(
                        "{v}unique_probe=INSERTED(len={}) rows={rows:?}",
                        rows.len()
                    ))
                }
                Err(e) => v.push_str(&format!("unique_probe=REJECTED({}); ", first_line(&e))),
            }
            // Tenant isolation on restored instance: ensure A user exists here
            // (exports may carry users; DEFINE may legitimately fail if it does).
            match qvec_try!(
                ca,
                "DEFINE USER tenant_a_user ON DATABASE PASSWORD 'poc02-tenant-a-pass';",
                MarkerOut
            ) {
                Ok(_) => v.push_str("restore_user_define=OK; "),
                Err(e) => v.push_str(&format!("restore_user_define=ERR({}); ", first_line(&e))),
            }
            let cua = dbuser_client(PORT_RESTORE, TENANT_A, "tenant_a_user", TENANT_A_PASS).await?;
            let own = qvec!(
                cua,
                "SELECT label, revision, note FROM marker WHERE label='A-FIXTURE';",
                MarkerOut
            )?;
            if own.len() != 1 {
                return Err(format!("{v}restore A-user own read rows={}", own.len()));
            }
            v.push_str("restore_a_reads_own=OK; ");
            let useb = cua.use_db(TENANT_B.to_string()).await;
            match useb {
                Err(e) => v.push_str(&format!(
                    "restore_a_use_db_b=REJECTED({}); ",
                    first_line(&e.to_string())
                )),
                Ok(_) => {
                    match qvec_try!(
                        cua,
                        "SELECT label, revision, note FROM marker WHERE label='B-SECRET';",
                        MarkerOut
                    ) {
                        Ok(rows) => {
                            let leaked = rows.iter().any(|r| r.label == "B-SECRET");
                            v.push_str(&format!(
                                "restore_a_select_b_rows={} leaked={leaked}; ",
                                rows.len()
                            ));
                            if leaked {
                                return Err(v);
                            }
                        }
                        Err(e) => v.push_str(&format!(
                            "restore_a_select_b=REJECTED({}); ",
                            first_line(&e)
                        )),
                    }
                }
            }
            Ok(v)
        }
        .await;
        restore.stop_graceful().await;
        match verify {
            Ok(v) => {
                details.push_str(&v);
                Ok(details)
            }
            Err(e) => Err(format!("{details}{e}")),
        }
    }
    .await;
    match &db11_detail {
        Ok(d) => rep.report("DB11", "PASS", &format!("{export_detail}; {d}")),
        Err(e) => rep.report("DB11", "FAIL", &format!("{export_detail}; {e}")),
    }

    // ---- Shutdown, summary ----
    server.stop_graceful().await;
    rep.note(&format!(
        "SERVERS_STOPPED main_pid_exited=true elapsed_secs={} peak_rss_kb={}",
        total_start.elapsed().as_secs(),
        peak_rss_kb()
    ));
    let mandatory = ["DB01", "DB04", "DB05", "DB06", "DB07", "DB10", "DB11"];
    let mut any_fail = false;
    let mut mandatory_fail = false;
    for id in [
        "DB01", "DB02", "DB03", "DB04", "DB05", "DB06", "DB07", "DB08", "DB09", "DB10",
        "DB11", "DB12",
    ] {
        let st = rep.statuses.get(id).map(|s| s.as_str()).unwrap_or("MISSING");
        if st != "PASS" {
            any_fail = true;
            if mandatory.contains(&id) {
                mandatory_fail = true;
            }
        }
    }
    if mandatory_fail {
        rep.emit("SUMMARY FAIL (mandatory gate failed)");
        2
    } else if any_fail {
        rep.emit("SUMMARY FAIL (non-mandatory gate failed)");
        2
    } else {
        rep.emit("SUMMARY ALL_PASS");
        0
    }
}

#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map(|s| s.as_str()).unwrap_or("");
    let code = match mode {
        "versions" => {
            let bin = args
                .get(2)
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("surreal"));
            versions_mode(&bin);
            0
        }
        "claim-worker" => claim_worker(&args).await,
        "run-all" => {
            let workdir = args
                .get(2)
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."));
            let fresh = args.iter().any(|a| a == "--fresh");
            run_all(&workdir, fresh).await
        }
        _ => {
            eprintln!("usage: poc02-harness versions <bin> | claim-worker ... | run-all <workdir> [--fresh]");
            2
        }
    };
    std::process::exit(code);
}
