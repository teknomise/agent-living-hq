//! Disposable SurrealDB for the registry integrity tests (one process and data dir per test).

use agent_hq_backend::journal::Journal;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use surrealdb::engine::any::Any;
use surrealdb::opt::auth::Root;
use surrealdb::Surreal;
use tokio::net::TcpStream;
use tokio::process::{Child, Command};

static COUNTER: AtomicU64 = AtomicU64::new(1);
const PASS: &str = "e04-synthetic-pass";

fn surreal_bin() -> String {
    std::env::var("AHQ_SURREAL_BIN")
        .or_else(|_| std::env::var("POC07_SURREAL_BIN"))
        .unwrap_or_else(|_| "/workspace/poc07run/bin/surreal".to_string())
}

fn free_port() -> u16 {
    // Above the ports the kernel gives to outgoing connections: any of those could be taken again
    // before the process this port is for binds it.
    static NEXT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(61_000);
    loop {
        let port = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        assert!(port >= 61_000, "no port left");
        if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}

pub struct Db {
    dir: PathBuf,
    port: u16,
    pub child: Option<Child>,
}

impl Drop for Db {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.start_kill();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Db {
    pub async fn start() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("r2b-integrity-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let mut db = Db {
            dir,
            port: free_port(),
            child: None,
        };
        db.spawn().await;
        db
    }

    pub async fn spawn(&mut self) {
        let slog = std::fs::File::create(self.dir.join(format!("surreal-{}.log", self.port)))
            .expect("log");
        let serr = slog.try_clone().expect("clone");
        let mut child = Command::new(surreal_bin())
            .args([
                "start",
                "--user",
                "root",
                "--pass",
                PASS,
                "--bind",
                &format!("127.0.0.1:{}", self.port),
                &format!("surrealkv://{}", self.dir.join("data").display()),
            ])
            .stdout(std::process::Stdio::from(slog))
            .stderr(std::process::Stdio::from(serr))
            .spawn()
            .unwrap_or_else(|e| panic!("spawn surreal {}: {e}", surreal_bin()));
        let t0 = Instant::now();
        loop {
            if TcpStream::connect(("127.0.0.1", self.port)).await.is_ok() {
                break;
            }
            assert!(
                t0.elapsed() < Duration::from_secs(30),
                "surreal start timeout"
            );
            if matches!(child.try_wait(), Ok(Some(_))) {
                panic!("surreal exited during startup");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        self.child = Some(child);
    }

    fn url(&self) -> String {
        format!("ws://127.0.0.1:{}", self.port)
    }

    pub async fn journal(&self) -> Journal {
        // The port opens before the database serves (503 meanwhile, seconds on a loaded machine).
        let t0 = Instant::now();
        loop {
            match Journal::connect(&self.url(), "e04ns", "e04", "root", PASS).await {
                Ok(j) => return j,
                Err(e) if e.contains("503") && t0.elapsed() < Duration::from_secs(60) => {}
                Err(e) => panic!("journal connect: {e}"),
            }
        }
    }

    pub async fn raw(&self) -> Surreal<Any> {
        let c = Surreal::<Any>::init();
        c.connect(self.url()).await.expect("raw connect");
        c.signin(Root {
            username: "root".to_string(),
            password: PASS.to_string(),
        })
        .await
        .expect("raw signin");
        c.use_ns("e04ns").use_db("e04").await.expect("raw use");
        c
    }
}
