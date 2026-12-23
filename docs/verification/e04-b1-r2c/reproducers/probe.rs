mod support;
use std::time::{Duration, Instant};
use support::Db;
async fn q(c: &surrealdb::Surreal<surrealdb::engine::any::Any>, name: &str, sql: &str) {
    let t = Instant::now();
    match tokio::time::timeout(Duration::from_secs(8), c.query(sql.to_string())).await {
        Err(_) => println!("## {name}: HANG >8s"),
        Ok(Err(e)) => println!("## {name}: SEND {:?} | {e}", e),
        Ok(Ok(mut r)) => { let m = r.take_errors(); println!("## {name}: {:?} n={}", t.elapsed(), m.len());
            for (k, e) in m { println!("   [{k}] kind={} details={:?} msg={}", e.kind_str(), e.details(), e.message()); } }
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn probe() {
    let mut db = Db::start().await;
    let _j = db.journal().await;
    let c = db.raw().await;
    q(&c, "schema", "DEFINE TABLE t SCHEMAFULL; DEFINE FIELD a ON t TYPE string ASSERT $value != ''; DEFINE FIELD n ON t TYPE int; DEFINE INDEX ta ON t FIELDS a UNIQUE; CREATE t:1 SET a='x', n=0;").await;
    q(&c, "unique", "CREATE t SET a='x', n=1;").await;
    q(&c, "unique-in-txn", "BEGIN; CREATE t SET a='x', n=1; CREATE t SET a='zz', n=1; COMMIT;").await;
    q(&c, "assert", "BEGIN; CREATE t SET a='', n=1; COMMIT;").await;
    q(&c, "type", "CREATE t SET a='q', n='nope';").await;
    q(&c, "throw", "BEGIN; THROW 'REGISTRY_REV_CONFLICT'; COMMIT;").await;
    q(&c, "record-exists", "CREATE t:1 SET a='y', n=1;").await;
    q(&c, "define-again", "DEFINE TABLE t SCHEMAFULL;").await;
    q(&c, "parse", "SELEC;").await;
    q(&c, "timeout", "SELECT sleep(2s) FROM t TIMEOUT 50ms;").await;
    let mut hs = vec![];
    for i in 0..12 { let c = db.raw().await; hs.push(tokio::spawn(async move { for _ in 0..3 { q(&c, &format!("conflict{i}"), "BEGIN; LET $x=(SELECT VALUE n FROM t:1)[0]; sleep(30ms); UPDATE t:1 SET n=$x+1; COMMIT;").await; } })); }
    for h in hs { h.await.unwrap(); }
    let pid = db.child.as_ref().unwrap().id().unwrap() as i32;
    unsafe { libc::kill(pid, libc::SIGSTOP) };
    q(&c, "frozen", "SELECT * FROM t;").await;
    unsafe { libc::kill(pid, libc::SIGCONT) };
    q(&c, "thawed", "SELECT * FROM t;").await;
    let t = {let c=c.clone(); tokio::spawn(async move { q(&c, "killed-midquery", "RETURN sleep(3s);").await; })};
    tokio::time::sleep(Duration::from_millis(500)).await;
    if let Some(mut ch) = db.child.take() { let _ = ch.kill().await; let _ = ch.wait().await; }
    t.await.unwrap();
    q(&c, "dead1", "SELECT * FROM t;").await;
    q(&c, "dead2", "SELECT * FROM t;").await;
    db.spawn().await;
    for i in 0..4 { tokio::time::sleep(Duration::from_secs(1)).await; q(&c, &format!("back{i}"), "SELECT * FROM t;").await; }
}
