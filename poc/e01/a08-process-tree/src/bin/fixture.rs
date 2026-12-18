use agent_hq_a08_poc::procfs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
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

fn write_ready(path: &Path, entries: &[(String, u32, u64)]) {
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

fn read_ready(path: &Path) -> Vec<(String, u32, u64)> {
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

fn spawn_child(mode: &str, ready: Option<&Path>) -> Child {
    let exe = std::env::current_exe().expect("current exe");
    let mut cmd = Command::new(exe);
    cmd.arg(mode);
    if let Some(path) = ready {
        cmd.arg(path);
    }
    cmd.spawn().expect("spawn fixture child")
}

fn self_entry(role: &str) -> (String, u32, u64) {
    let pid = std::process::id();
    (role.to_string(), pid, starttime_of(pid))
}

fn park_forever() -> ! {
    loop {
        std::thread::park();
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map(|s| s.as_str()).unwrap_or("park");
    let ready_dir = args.get(2).map(PathBuf::from);

    match mode {
        "park" => {
            if let Some(path) = &ready_dir {
                write_ready(path, &[self_entry("self")]);
            }
            park_forever();
        }
        "park-write" => {
            if let Some(path) = &ready_dir {
                write_ready(path, &[self_entry("self")]);
            }
            let mut out = std::io::stdout().lock();
            let _ = writeln!(out, "GRANDCHILD_MARKER");
            let _ = out.flush();
            park_forever();
        }
        "ignore-term" => {
            // SAFETY: signal() with SIG_IGN is a plain constants call.
            unsafe {
                libc::signal(libc::SIGTERM, libc::SIG_IGN);
            }
            if let Some(path) = &ready_dir {
                write_ready(path, &[self_entry("self")]);
            }
            park_forever();
        }
        "pgid-escape" => {
            // Become leader of a new process group inside the same session.
            let rc = unsafe { libc::setpgid(0, 0) };
            if rc != 0 {
                std::process::exit(2);
            }
            if let Some(path) = &ready_dir {
                write_ready(path, &[self_entry("self")]);
            }
            park_forever();
        }
        "branch" | "branch-pgid" => {
            if mode == "branch-pgid" {
                let rc = unsafe { libc::setpgid(0, 0) };
                if rc != 0 {
                    std::process::exit(2);
                }
            }
            let dir = ready_dir.expect("branch modes need a ready dir");
            let child_ready = dir.join("branch-child.ready");
            let child = spawn_child("park", Some(&child_ready));
            let child_pid = child.id();
            let grandchild = read_ready(&child_ready);
            let mut entries = vec![self_entry("branch")];
            entries.extend(grandchild);
            let _ = child_pid;
            write_ready(&dir.join("branch.ready"), &entries);
            park_forever();
        }
        "tree1" | "tree1-write" => {
            let dir = ready_dir.expect("tree1 modes need a ready dir");
            let child_ready = dir.join("tree1-child.ready");
            let child_mode = if mode == "tree1-write" { "park-write" } else { "park" };
            spawn_child(child_mode, Some(&child_ready));
            let mut entries = vec![self_entry("root")];
            entries.extend(read_ready(&child_ready));
            write_ready(&dir.join("root.ready"), &entries);
            park_forever();
        }
        "tree2" => {
            let dir = ready_dir.expect("tree2 needs a ready dir");
            let a_ready = dir.join("tree2-a.ready");
            spawn_child("park", Some(&a_ready));
            let b_ready = dir.join("branch.ready");
            spawn_child("branch-pgid", Some(&dir));
            let mut entries = vec![self_entry("root")];
            entries.extend(read_ready(&a_ready));
            entries.extend(read_ready(&b_ready));
            write_ready(&dir.join("root.ready"), &entries);
            park_forever();
        }
        "orphan" => {
            let dir = ready_dir.expect("orphan needs a ready dir");
            let child_ready = dir.join("orphan-child.ready");
            spawn_child("park", Some(&child_ready));
            let mut entries = vec![self_entry("root")];
            entries.extend(read_ready(&child_ready));
            write_ready(&dir.join("root.ready"), &entries);
            std::process::exit(0);
        }
        "ignore-tree" => {
            let dir = ready_dir.expect("ignore-tree needs a ready dir");
            let child_ready = dir.join("ignore-child.ready");
            spawn_child("ignore-term", Some(&child_ready));
            let mut entries = vec![self_entry("root")];
            entries.extend(read_ready(&child_ready));
            write_ready(&dir.join("root.ready"), &entries);
            park_forever();
        }
        "setpgid-tree" => {
            let dir = ready_dir.expect("setpgid-tree needs a ready dir");
            let child_ready = dir.join("pgid-child.ready");
            spawn_child("pgid-escape", Some(&child_ready));
            let mut entries = vec![self_entry("root")];
            entries.extend(read_ready(&child_ready));
            write_ready(&dir.join("root.ready"), &entries);
            park_forever();
        }
        "setsid-tree" => {
            use std::os::unix::process::CommandExt;
            let dir = ready_dir.expect("setsid-tree needs a ready dir");
            let child_ready = dir.join("setsid-child.ready");
            let exe = std::env::current_exe().expect("current exe");
            let mut cmd = Command::new(exe);
            cmd.arg("park").arg(&child_ready);
            // SAFETY: pre_exec closure performs only the setsid syscall.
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
            entries.extend(read_ready(&child_ready));
            write_ready(&dir.join("root.ready"), &entries);
            park_forever();
        }
        "partial-fail" => {
            let dir = ready_dir.expect("partial-fail needs a ready dir");
            let child_ready = dir.join("partial-child.ready");
            spawn_child("park", Some(&child_ready));
            let mut entries = vec![self_entry("root")];
            entries.extend(read_ready(&child_ready));
            write_ready(&dir.join("root.ready"), &entries);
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
