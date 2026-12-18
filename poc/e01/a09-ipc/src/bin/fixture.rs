use agent_hq_a09_poc::procfs;
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

fn starttime_of(pid: u32) -> u64 {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(info) = procfs::read_stat(pid) {
            return info.starttime;
        }
        if std::time::Instant::now() >= deadline {
            return 0;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn self_entry(role: &str) -> (String, u32, u64) {
    let pid = std::process::id();
    (role.to_string(), pid, starttime_of(pid))
}

fn write_ready(path: &std::path::Path, entries: &[(String, u32, u64)]) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut content = String::new();
    for (role, pid, starttime) in entries {
        content.push_str(&format!("{role} pid={pid} starttime={starttime}\n"));
    }
    if let Ok(mut file) = std::fs::File::create(path) {
        let _ = file.write_all(content.as_bytes());
        let _ = file.flush();
        let _ = file.sync_all();
    }
}

fn ready_file_for(arg: &str) -> PathBuf {
    let path = PathBuf::from(arg);
    if path.is_dir() {
        path.join("root.ready")
    } else {
        path
    }
}

fn read_entries(path: &std::path::Path) -> Vec<(String, u32, u64)> {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(text) = std::fs::read_to_string(path) {
            let mut entries = Vec::new();
            for line in text.lines() {
                let mut role = String::new();
                let mut pid = 0u32;
                let mut starttime = 0u64;
                for token in line.split_whitespace() {
                    if let Some(v) = token.strip_prefix("pid=") {
                        pid = v.parse().unwrap_or(0);
                    } else if let Some(v) = token.strip_prefix("starttime=") {
                        starttime = v.parse().unwrap_or(0);
                    } else if role.is_empty() {
                        role = token.to_string();
                    }
                }
                if pid != 0 {
                    entries.push((role, pid, starttime));
                }
            }
            if !entries.is_empty() {
                return entries;
            }
        }
        if std::time::Instant::now() >= deadline {
            return Vec::new();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn spawn_child(mode: &str, ready: &std::path::Path) {
    let exe = std::env::current_exe().expect("current exe");
    let _ = Command::new(exe)
        .arg(mode)
        .arg(ready)
        .spawn()
        .expect("spawn fixture child");
}

fn park_forever() -> ! {
    loop {
        std::thread::park();
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map(|s| s.as_str()).unwrap_or("park");
    let ready_arg = args.get(2).cloned().unwrap_or_default();
    let ready_path = ready_file_for(&ready_arg);
    let ready_dir = if ready_path.is_file() || ready_path.extension().is_some() {
        ready_path.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."))
    } else {
        ready_path.clone()
    };

    match mode {
        "park" => {
            write_ready(&ready_path, &[self_entry("self")]);
            park_forever();
        }
        "park-write" => {
            let mut out = std::io::stdout().lock();
            let _ = writeln!(out, "GRANDCHILD_MARKER");
            let _ = out.flush();
            write_ready(&ready_path, &[self_entry("self")]);
            park_forever();
        }
        "ignore-term" => {
            unsafe {
                libc::signal(libc::SIGTERM, libc::SIG_IGN);
            }
            write_ready(&ready_path, &[self_entry("self")]);
            park_forever();
        }
        "pgid-escape" => {
            let rc = unsafe { libc::setpgid(0, 0) };
            if rc != 0 {
                std::process::exit(2);
            }
            write_ready(&ready_path, &[self_entry("self")]);
            park_forever();
        }
        "try-exit-cgroup" => {
            let cgroup = std::env::var("TRY_CGROUP_PATH").unwrap_or_default();
            let pid = std::process::id();
            let result = std::fs::write(format!("{cgroup}/cgroup.procs"), format!("{pid}\n"));
            let role = if result.is_ok() {
                "self-cgroup-write-ok"
            } else {
                "self-cgroup-write-failed"
            };
            write_ready(&ready_path, &[self_entry(role)]);
            park_forever();
        }
        "try-join-foreign" => {
            let cgroup = std::env::var("TRY_CGROUP_PATH").unwrap_or_default();
            let foreign = std::env::var("FOREIGN_PID").unwrap_or_default();
            let result = std::fs::write(format!("{cgroup}/cgroup.procs"), format!("{foreign}\n"));
            let role = if result.is_ok() {
                "self-join-write-ok"
            } else {
                "self-join-write-failed"
            };
            write_ready(&ready_path, &[self_entry(role)]);
            park_forever();
        }
        "tree1" | "tree1-write" => {
            let child_ready = ready_dir.join("tree1-child.ready");
            let child_mode = if mode == "tree1-write" { "park-write" } else { "park" };
            spawn_child(child_mode, &child_ready);
            let mut entries = vec![self_entry("root")];
            entries.extend(read_entries(&child_ready));
            write_ready(&ready_path, &entries);
            park_forever();
        }
        "tree2" => {
            let a_ready = ready_dir.join("tree2-a.ready");
            spawn_child("park", &a_ready);
            let b_ready = ready_dir.join("branch.ready");
            spawn_child("branch-pgid", &b_ready);
            let mut entries = vec![self_entry("root")];
            entries.extend(read_entries(&a_ready));
            entries.extend(read_entries(&b_ready));
            write_ready(&ready_path, &entries);
            park_forever();
        }
        "branch" | "branch-pgid" => {
            if mode == "branch-pgid" {
                let rc = unsafe { libc::setpgid(0, 0) };
                if rc != 0 {
                    std::process::exit(2);
                }
            }
            let child_ready = ready_dir.join("branch-child.ready");
            spawn_child("park", &child_ready);
            let mut entries = vec![self_entry("branch")];
            entries.extend(read_entries(&child_ready));
            write_ready(&ready_path, &entries);
            park_forever();
        }
        "orphan" => {
            let child_ready = ready_dir.join("orphan-child.ready");
            spawn_child("park", &child_ready);
            let mut entries = vec![self_entry("root")];
            entries.extend(read_entries(&child_ready));
            write_ready(&ready_path, &entries);
            std::process::exit(0);
        }
        "ignore-tree" => {
            let child_ready = ready_dir.join("ignore-child.ready");
            spawn_child("ignore-term", &child_ready);
            let mut entries = vec![self_entry("root")];
            entries.extend(read_entries(&child_ready));
            write_ready(&ready_path, &entries);
            park_forever();
        }
        "setpgid-tree" => {
            let child_ready = ready_dir.join("pgid-child.ready");
            spawn_child("pgid-escape", &child_ready);
            let mut entries = vec![self_entry("root")];
            entries.extend(read_entries(&child_ready));
            write_ready(&ready_path, &entries);
            park_forever();
        }
        "setsid-tree" => {
            use std::os::unix::process::CommandExt;
            let child_ready = ready_dir.join("setsid-child.ready");
            let exe = std::env::current_exe().expect("current exe");
            let mut cmd = Command::new(exe);
            cmd.arg("park").arg(&child_ready);
            unsafe {
                cmd.pre_exec(|| {
                    if libc::setsid() == -1 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
            cmd.spawn().expect("spawn setsid grandchild");
            let mut entries = vec![self_entry("root")];
            entries.extend(read_entries(&child_ready));
            write_ready(&ready_path, &entries);
            park_forever();
        }
        "partial-fail" => {
            let child_ready = ready_dir.join("partial-child.ready");
            spawn_child("park", &child_ready);
            let mut entries = vec![self_entry("root")];
            entries.extend(read_entries(&child_ready));
            write_ready(&ready_path, &entries);
            match Command::new("/nonexistent/agent-hq-nope").spawn() {
                Err(_) => {
                    let mut err = std::io::stderr().lock();
                    let _ = writeln!(err, "AGENT_HQ_PARTIAL_SPAWN_FAILED");
                    let _ = err.flush();
                    std::process::exit(7);
                }
                Ok(_) => std::process::exit(2),
            }
        }
        _ => std::process::exit(2),
    }
}
