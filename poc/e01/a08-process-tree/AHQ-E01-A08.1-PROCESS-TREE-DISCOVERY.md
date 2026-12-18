# AHQ-E01-A08.1 — Process-Tree Lifecycle Discovery & Engineering Contract

Status: read-only discovery. No implementation, compilation, Docker, process
spawn, or signal was performed for this document. Evidence levels are marked
throughout: **[runtime]** = proven by an accepted prior experiment on
tmserver22; **[source]** = read from the current POC source; **[docs]** =
documented API verified earlier in this programme; **[to-verify]** = must be
proven by the A08.2 native experiment before being relied upon.

## 1. Executive recommendation

Adopt **Unix process-group ownership** as the single containment mechanism for
the A08.2 POC:

1. Every root child is placed in its **own new session/process group at spawn
   time** (`setsid` in pre-exec for tokio children; PTY children are expected
   to already be session leaders via portable-pty — to be read back and
   proven in A08.2, see §4.3). After this, `pgid == root pid` and the root
   pid/group identity are recorded once, from `/proc/<pid>/stat`
   (pid, ppid, pgrp, session, starttime) as the ownership record.
2. Graceful termination signals the **group** (`kill(-pgid, SIGTERM)`),
   waits a bounded grace period, then force-signals the **group**
   (`kill(-pgid, SIGKILL)`) if anything remains.
3. The direct child is reaped through its owned handle; tree cleanliness is
   verified independently by group liveness (`kill(-pgid, 0)` → `ESRCH`)
   polled within a bound, plus a `/proc` census filtered by pgid recorded as
   evidence (never as the signalling authority).
4. Cancellation is an explicit state machine (see §7): a successful
   cancellation means *direct child reaped **and** group verified empty
   **and** all IO workers joined within their bounds*. The direct child's
   exit status alone never counts as success.

Rejected as primary mechanisms: explicit descendant-PID registry walking
(`/proc` ppid tree) is best-effort census only — it loses double-forked
descendants the moment their intermediate parent exits, and signalling
bare PIDs from a snapshot races with PID reuse. A cgroup-v2 supervisor
(`cgroup.kill`) is the strongest containment on Linux but requires a
delegated writable cgroup subtree, which the disposable container does not
provide; it is recorded as a future server-grade option requiring
administrator provisioning, not as the A08.2 POC mechanism.

## 2. Current architecture (evidence inventory)

### 2.1 A06 — direct child lifecycle (tokio)

| Operation | Location | Evidence |
|---|---|---|
| Spawn | `spawn_directed` lib.rs:21–29: `tokio::process::Command`, piped stdin/stdout/stderr, `kill_on_drop(true)`. No `pre_exec`, no session/group change | [source] |
| PID | `child.id()` in `collect` (lib.rs:45) and tests | [source] |
| Running observation | `try_wait()` polling in `observe_running` (tests:11–22) | [source] |
| Termination | `child.start_kill()` inside `ensure_reaped` (lib.rs:138), then bounded `child.wait()` | [runtime] SIGKILL+reap proven A06.2 |
| Wait/reap | `collect`: concurrent stdout/stderr drain tasks + bounded `child.wait()` (lib.rs:44–128); `ensure_reaped` idempotent confirmation | [runtime] A06.2 T01–T03 |
| Threads | Tokio drain tasks (joined/aborted on every path in `collect`); no OS threads in lib | [source] |

Descendants: the A06 fixture itself spawns **no** subprocess (modes ok/fail/hold only read stdin and exit). The only process in every A06 test tree is the direct child.

### 2.2 A07 — PTY child lifecycle (portable-pty)

| Operation | Location | Evidence |
|---|---|---|
| PTY allocate | `native_pty_system().openpty(PtySize)` (main.rs:16, tests `pty()` helper) | [runtime] A07.2 |
| Spawn on slave | `slave.spawn_command(CommandBuilder)` (main.rs:26; tests ×4). Parent drops its slave copy immediately after spawn | [source+runtime] |
| PID | `child.process_id()` (main.rs:28; tests) | [source] |
| Termination | `child.kill()` via supertrait `ChildKiller` (tests `reap_bounded`, main.rs:76 timeout branch) | [docs]+[source]; runtime-proven in T03 |
| Wait/reap | `child.wait()` (main) / bounded polling `try_wait()` loop in `reap_bounded` (tests) | [runtime] A07.2 T01–T03 |
| Reader worker | `master.try_clone_reader()` → thread → mpsc (tests:35, main:32); joined on all paths | [source] |
| Writer worker | `BoundedWriter` thread (tests) / inline worker (main); joined via `shutdown()`/explicit join | [runtime] A07.2-R01 T04 double |
| Resize | `master.resize(PtySize)`; child observes via `stty size` on its stdin | [runtime] A07.2 T02 |

Descendants already present in current POC behaviour: the A07 `resize`
fixture spawns `stty size` as a **grandchild** of the test process
(fixture → stty). The test/parent holds no handle to it; it is short-lived,
synchronous (`output()` waits), and reaped by the fixture itself. This is
the first concrete unmanaged-descendant instance in the existing POCs and
is benign only because it is synchronous and tiny.

Known stale comment: A07 fixture `hold` mode comments still describe the
pre-A07.2 assumption that a master write “fills the raw PTY input queue and
blocks”. A07.2 runs disproved that (64 KiB writes completed without blocking
in both canonical and raw-park modes). The comment must not be cited as
behaviour evidence; the run outputs govern.

### 2.3 Lifecycle trace (spawn → cleanup), both POCs

1. Parent allocates pipes/PTY → spawns direct child with explicit exe+args (no shell) → records PID from the owned handle.
2. IO runs concurrently (tokio drain tasks / PTY reader+writer threads), each bounded and joined.
3. Running state is observed only on the owned handle (`try_wait`/`Child::try_wait`).
4. Natural exit → `wait`/`wait_with_output` reaps; timeout paths → kill via handle → bounded wait reaps.
5. Parent drops its stdin/slave copies, joins IO workers, then asserts.

At no point does any POC enumerate, signal, or reap anything beyond the direct child (except the implicit, parent-managed `stty` grandchild above).

## 3. Root cause and capability gap

Killing a direct child cannot guarantee descendant termination for
structural reasons, independent of implementation quality:

1. **Signals are per-process (or per-group), not per-tree.** `Child::kill` /
   `start_kill` (tokio) and `ChildKiller::kill` (portable-pty) deliver to
   exactly the process identified by the direct child's PID. A grandchild
   in a different PID receives nothing and keeps running.
2. **Parentage is not ownership.** When the direct child dies first, its
   children are orphaned and reparented (to init/subreaper). The POC parent
   loses the ppid link it might have used for discovery, and — critically —
   also loses any `waitpid` ability over them: only a parent can reap a
   child, so descendants of a dead intermediate are not reapable by us at
   all, only terminable and then adopted/reaped by init.
3. **Descendants can leave the family voluntarily.** Any descendant may
   `setsid`/`setpgid` itself (daemonisation), after which neither ppid
   walking from the root nor group signalling necessarily reaches it.
4. **Pipes and TTYs outlive the direct child.** A grandchild inheriting the
   direct child's stdout/stderr/PTY slave keeps those descriptors open;
   the parent's readers then never see EOF even though the direct child was
   reaped — a hang risk that A06's bounded collects mitigate only by
   timeout, not by cleanliness.
5. **Zombie/identity hazards.** A PID recorded earlier can be reused by an
   unrelated process after the original exits; signalling bare PIDs from a
   stale snapshot can kill strangers. Conversely a zombie descendant
   (`Z` state in `/proc/<pid>/stat`) is already dead but still occupies a
   PID entry until its (possibly dead) parent or init reaps it.

Therefore "direct child exited" and "tree is gone" are different
propositions, and any correct design must establish membership **before**
descendants exist (at spawn), signal by that membership, and verify
emptiness independently of the direct child's status.

## 4. OS/Rust API findings

### 4.1 What the pinned dependencies actually expose

- **tokio 1.54.2** (`tokio::process`): spawn, `id()`, `try_wait()`,
  `wait()`, `wait_with_output()`, `kill()`/`start_kill()`, `kill_on_drop`
  — all **direct-child only**. Unix extension traits
  (`std::os::unix::process::CommandExt::pre_exec` via std, and tokio's
  `CommandExt`) allow running setup code in the child between fork and
  exec — the documented hook for `setsid()`/`setpgid()`. **[docs; not yet
  used in POCs]**
- **portable-pty 0.9.0**: `openpty`, `spawn_command`, `process_id()`,
  `try_wait()`, `wait()`, and termination via the `ChildKiller`
  supertrait (`kill()`, `clone_killer()`). No tree/group APIs are
  exposed. **[docs; runtime-proven for direct child in A07.2]**
- Neither library exposes descendant enumeration, group signalling, or
  tree termination. A08.2 will need direct OS primitives (via a pinned
  `libc` direct dependency — currently only transitive — or `nix`) for
  `setsid`/`killpg`/`kill`, unless std's `CommandExt::pre_exec` plus
  `/proc` reading suffices for the chosen design. **[to-verify/decision §11]**

### 4.2 Linux primitives evaluated

| Primitive | What it gives | Limits |
|---|---|---|
| `setsid()` / `setpgid()` in pre-exec | New session/group owned by the root child; all descendants inherit the group unless they leave it | Must happen before exec/descendants; races if done by parent after spawn |
| `kill(-pgid, sig)` | Signals every current group member atomically by membership, not by enumerated PIDs | Group can be escaped by setsid; pgid persists while any member lives (safe signalling target even after leader death) |
| `kill(-pgid, 0)` | Liveness probe: ESRCH ⇒ group empty | Permission errors (EPERM) must be treated as "exists" |
| `/proc/<pid>/stat` | ppid, pgrp, session, starttime for identity verification and census | Race-prone snapshot; starttime is the standard PID-reuse guard |
| `pidfd_open` / `pidfd_send_signal` | Unforgeable handle to one specific process; immune to PID reuse for that process | Signals one PID (not a group, on current kernels); availability under the container seccomp profile must be verified in A08.2 **[to-verify]** |
| `PR_SET_CHILD_SUBREAPER` | Orphaned descendants reparent to us, becoming waitable | Process-wide setting with its own races; hardening option, not v1 |
| cgroup v2 (`cgroup.kill`, `memory.current`…) | Kernel-enforced membership incl. escaped/daemonised processes; atomic kill | Requires delegated writable cgroup subtree — not provided by the disposable container; administrator provisioning, future option |

### 4.3 PTY-specific note

portable-pty's Unix spawn is designed around a login-tty child (new
session, controlling terminal, `TIOCSCTTY`), which implies the PTY child
is a session/group leader with `pgid == pid` **[docs/design; to-verify by
reading `/proc/<pid>/stat` pgrp field in A08.2 before relying on it]**.
If that readback holds, PTY roots need no extra `setsid`; tokio roots
always need pre-exec `setsid`. Descendant `stty` in T02 inherits the
fixture's group and is reaped by the fixture synchronously, so it never
escapes in practice.

## 5. Ownership model comparison

| Criterion | A. Unix process group | B. Explicit descendant PID registry | C. OS supervisor (cgroup/subereaper) |
|---|---|---|---|
| Membership established | Atomically at spawn (pre-exec `setsid`); descendants inherit | Continuously rediscovered by scanning `/proc` ppid links | At placement into cgroup; subreaper adopts orphans |
| Correctness | Correct for all descendants that stay in the group; **escapes** only via deliberate setsid/setpgid by a descendant | Correct only for a snapshot; double-fork/daemonise breaks the ppid chain immediately (reparent to init) | Correct incl. setsid escapees (cgroup membership survives setsid) |
| Race conditions | Minimal: group exists before first descendant can be created; kill-by-group needs no enumeration | TOCTOU between census and signal is inherent; parent can die between polls | Minimal inside kernel; provider must set up before spawn |
| PID reuse | Signalling is by pgid, not bare PID; pgid cannot be reused while members exist. Root identity additionally pinned by starttime | Bare-PID signalling is unsafe after reuse window; needs starttime revalidation per PID per signal | Kernel objects, no reuse ambiguity inside the cgroup |
| Orphan handling | Group persists after leader death; `kill(-pgid)` still reaches orphans; orphans are reaped by init, verified by group emptiness | Orphans invisible from root (ppid now init) | Subreaper: orphans become our children and are waitable; cgroup: still members |
| Security boundary | Signals confined to our session's group; cannot hit unrelated processes if pgid verified before signalling | Depends on verification discipline for every signal | Strongest boundary available on Linux (kernel-enforced) |
| Complexity | Low: one pre-exec call + group signals + liveness polls | Medium-high: census, identity validation, polling loops, still best-effort | High: cgroup delegation, lifecycle of subtree, privilege requirements |

**Conclusion:** A provides *reliable containment* for the POC threat model
(well-behaved synthetic descendants that do not setsid), with B retained
only as an observation/census aid and C recorded as the production-grade
future option. B alone only provides *best-effort tracking* and must never
be the signalling authority. This is a security containment judgment, not
an implementation-convenience choice: A is the only evaluated model whose
membership is established by the kernel before any descendant can exist,
without new privileges or a supervisor daemon.

## 6. Recommended design (smallest viable, A08.2)

```
OwnedTree {
  root: Child,            // tokio Child or portable-pty dyn Child
  root_pid: u32,          // from handle id()/process_id()
  pgid: i32,              // == root_pid, verified via /proc stat or getpgid readback
  root_starttime: u64,    // from /proc/<root_pid>/stat field 22 (identity pin)
  state: Running | Terminating | VerifiedClean | Failed,
}
```

Rules:

- Spawn: tokio path uses `CommandExt::pre_exec` calling `setsid()` (in the
  child, before exec; no parent-side race). PTY path spawns via
  portable-pty then **verifies** `pgrp == pid` from `/proc` before any
  reliance; verification failure = spawn failure → kill group-safe path
  (direct kill only) and report.
- Observe: direct liveness via handle `try_wait`; tree liveness via
  `kill(-pgid, 0)`; census via `/proc` scan filtered `pgrp == pgid`
  recorded as evidence only.
- Graceful: `kill(-pgid, SIGTERM)` → poll (direct reaped? group empty?)
  until grace bound (POC contract: tests use 300 ms–2 s per scenario,
  absolute cap 5 s).
- Force: `kill(-pgid, SIGKILL)` → bounded reap of direct child (existing
  A06 `ensure_reaped` pattern for tokio; portable `kill()`+bounded
  `wait()` polling for PTY) → poll group emptiness (ESRCH) ≤5 s.
- Identity guard before every group signal: if root is still alive,
  re-read `/proc/<pid>/stat` and require starttime unchanged; the signal
  target remains `-pgid` regardless (kernel resolves current members).
- Success (VerifiedClean) requires **all**: direct child reaped with an
  exit status, `kill(-pgid,0)` returns ESRCH, IO workers (readers/writers)
  joined, and total elapsed within bounds. Anything else is Failed with
  the specific unmet condition named.

## 7. Lifecycle contract

1. **Spawn root:** explicit exe+args (no shell), new session/group established in pre-exec (tokio) or verified session-leader (PTY); record pid/pgid/starttime before returning ownership. Failure to establish ⇒ no tree exists ⇒ direct kill only, reported as spawn failure.
2. **Descendants:** created only by the root's own code; they inherit the group. The POC contract forbids fixtures from calling setsid/setpgid (escape would void containment and is itself a testable negative in T03-style detection via census, §8 note).
3. **Observe:** `try_wait` for direct; `kill(-pgid,0)` for group; `/proc` census for evidence. Polling intervals are observation bounds, never state proof by sleep.
4. **Graceful request:** SIGTERM to `-pgid` once per cancellation episode; transition state Running→Terminating (repeated requests handled idempotently, §7.11).
5. **Grace bound:** configurable per cancellation (POC tests: 300 ms–2 s; hard cap 5 s aligning with A06 reap bound).
6. **Force:** SIGKILL to `-pgid` if group non-empty after grace or direct child still running after grace.
7. **Reap direct:** bounded wait via owned handle (existing A06/A07 patterns); record actual exit status/signal.
8. **Verify descendants:** poll `kill(-pgid,0)`→ESRCH ≤5 s; census snapshot attached to evidence.
9. **Release resources:** close stdin/PTY handles, join IO workers (A07 `BoundedWriter`/reader patterns), drop handles. Container teardown is never counted as cleanup evidence.
10. **Repeated cancellation:** second+ calls while Terminating/VerifiedClean are no-ops returning the recorded outcome; after VerifiedClean, further signals are never sent (pgid may be recycled once empty — signalling an empty/reused pgid is prohibited by state check).
11. **Partial failures & races:** root exits during grace (success path = reap + group check decides), root exits before group verification (orphans still group-addressable), spawn failure mid-tree (T10: rooted group still owned, cancel proceeds), signal EPERM/ESRCH races (ESRCH on group signal = already empty ⇒ verify, not error; EPERM = hard failure, never retry blindly). Every race resolves to the same terminal predicate: reaped ∧ group-empty ∧ joined, within bounds, or Failed with the unmet clause named.

**Success definition:** `VerifiedClean` as in §6. Direct-child exit status
is one clause of four and is neither necessary to infer (group may empty
via graceful exits) nor sufficient (orphans may remain).

## 8. Ten-test matrix (design only; synthetic fixtures)

Common fixture family (future A08.2, single binary with mode argument):
spawns its own children via `std::process::Command` (inheriting the
fixture's group), writes ready-files (own pid + child pids) atomically into
the workspace, then parks reading stdin or `thread::park`. All parent-side
state observations poll with deadlines; ready-files/`try_wait`/group probes
are the synchronization, never sleeps alone.

| Test | Topology | Synchronization | Expected lifecycle | Timeout | Evidence | Cleanup |
|---|---|---|---|---|---|---|
| T01 direct+grandchild | Root spawns 1 grandchild (park) | Ready-file from root listing grandchild pid; parent polls file + `try_wait()==None` | SIGTERM group → both exit; direct reaped; group empty | Grace 2s, force/reap 5s | PIDs, ready-file, statuses, ESRCH probe | Group kill path is the test; then handles dropped |
| T02 multiple descendants | Root spawns 2 children + 1 grandchild (great) | Ready-file with full pid list; census by pgid | Whole tree terminates via group | Grace 2s; total ≤10s | Census before/after (pgid-filtered), statuses | As T01 |
| T03 orphan descendant | Root spawns grandchild, then root exits intentionally | Root ready-file, then direct `try_wait` becomes Some while group probe still succeeds | Orphan detected (group alive, root reaped) and cleaned via group signal | Grace 2s from cancel start | Direct status recorded; group-empty only after cancel — proves exit≠clean | Group cancel; orphan reap is by init, verified by ESRCH |
| T04 ignores graceful | Grandchild installs SIGTERM-ignore then parks; root default | Ready-file after signal disposition set; parent SIGTERM → grace expires with group alive | Force SIGKILL group succeeds; direct reaped | Grace 500ms (test-specified), force 5s | Elapsed grace measured; final ESRCH; statuses | Kill path is the test |
| T05 unrelated sentinel | Root+grandchild tree, plus sentinel spawned by test in its own session/group before cancel | Sentinel ready-file; verify sentinel pgid ≠ tree pgid via `/proc` | Tree cancelled; sentinel `try_wait()==None` and `/proc` present afterwards | Cancel ≤10s; sentinel checked at +0s and after | Sentinel pid/starttime unchanged, still running | Sentinel killed+reaped last, separately |
| T06 repeated cancellation | As T01 | Two concurrent cancel calls (threads) + one after completion | Idempotent: single termination episode, same VerifiedClean outcome, no error/panic | ≤10s total | State transitions recorded; second call returns recorded outcome | As T01 |
| T07 exit during cancellation | Root+grandchild exit promptly on SIGTERM (default disposition) | Cancel issued; race natural — outcome predicate evaluated either way | No false success: success only if reaped ∧ ESRCH ∧ joined | Bounds as T01 | Terminal predicate values, regardless of who exited first | As T01 |
| T08 descendant holds pipes | Grandchild inherits root's piped stdout/stderr, writes marker, parks | Marker read via parent's bounded concurrent drain; grandchild pid in ready-file | Cancel kills both; drains reach EOF within bound (no deadlock) | Collect bound 10s (A06 contract) | EOF observed only after group death; elapsed < bound | Group kill unblocks drains; tasks joined/aborted per collect rules |
| T09 cancellation timeout | Grandchild ignores SIGTERM and SIGINT | Ready-file after ignoring; grace deliberately 300ms | Grace expiry → SIGKILL → clean; whole cancel ≤ grace+force+reap bounds, measured | Hard cap 5s+grace | Elapsed assertions in test; ESRCH final | As T04 |
| T10 partial spawn failure | Root spawns grandchild#1 ok, then fails spawning #2 (bad exe path) and exits nonzero reporting it | Ready-file from #1; root reaped nonzero while #1 alive (group probe) | Parent cancel still cleans #1 via group; root spawn failure reported distinctly from tree failure | Grace 2s, force 5s | Root status≠0 recorded; #1 terminated; group empty | As T01 |

Notes: T03/T10 deliberately separate "direct status" from "tree clean" in
evidence. A negative variant (descendant calling `setsid`) is **not** in
the ten mandated tests; if PM wants escape-proofing proven, it requires the
cgroup/subereaper decision and is listed under §11 open decisions rather
than smuggled into this matrix.

## 9. Platform scope

| Platform | Scope decision |
|---|---|
| **Linux (tmserver22)** | **Only verified target.** All mechanisms above (setsid, killpg, /proc census, PTY sessions) are Linux/POSIX-specific and will be proven in the disposable container on this host. |
| macOS | Not claimed. POSIX groups exist there, but `/proc` census does not (libproc/kqueue equivalents), and no host is available to verify. Future adapter would use `proc_listpids`/`getpgid` equivalents behind the same boundary. |
| Windows | Not claimed, fundamentally different: containment requires Job Objects (`CreateJobObject`/`AssignProcessToJobObject`/`TerminateJobObject`), no POSIX groups/signals; portable-pty uses ConPTY with different child semantics. Out of scope without explicit PM decision. |

Implementation boundary for A08.2: a single `cfg(unix)` tree-control
module (spawn attributes + group signalling + procfs readback) behind a
narrow internal interface, with non-Unix targets returning
`Unsupported` rather than silently degrading to direct-child kill.

## 10. Risks and unresolved decisions

1. **setsid vs setpgid for tokio roots:** `setsid` also detaches any controlling terminal (correct for pipe children; for PTY children portable-pty already establishes session+ctty — calling setsid again would fail if already leader). A08.2 must confirm per-transport spawn posture by readback before signalling. **[to-verify]**
2. **Descendant escape (own setsid):** undetectable after the fact from the root alone. Mitigation options are subreaper adoption (detectable via reparenting to us, but signalling then needs identity-pinned PIDs) or cgroups (kernel membership). Neither is required for the synthetic POC threat model; both are recorded here so the limitation is a decision, not a surprise.
3. **Dependency for raw primitives:** `libc` (already transitive via tokio/portable-pty, would become a direct pin) vs `nix` — smallest-surprise choice is a direct `libc` pin for `setsid/kill/getpgid` plus std `/proc` parsing, but this needs PM/architecture approval in A08.2 planning since A08.1 forbids new dependencies being introduced silently.
4. **pidfd availability** under the container's seccomp profile for identity-pinned signalling of the root: useful hardening, not required by the group design; verify in A08.2 before relying on it.
5. **Zombie descendants after root death** are reaped by init, not us; verification is by group emptiness (ESRCH), never by `waitpid` on grandchildren. Tests T03/T10 encode this explicitly.
6. **Graceful semantics for arbitrary descendants** are best-effort by definition (a process may ignore SIGTERM); the contract bounds the *wait*, then forces. Signals to the group during grace already in flight are handled by state machine idempotency, not by re-sending.

## 11. Evidence inventory

- A06 lib/tests/fixture read in full for this discovery: spawn (lib.rs:21), PID (lib.rs:45, tests via `child.id()`), running observation (`try_wait` polling), stdout/stderr concurrent capture (`collect`), termination (`start_kill` in `ensure_reaped`), reap (bounded `wait`, idempotent confirmation), stdin-hold synchronisation in fixture/tests. All direct-child only. **[source+runtime A06.2]**
- A07 main/tests/fixture read for this discovery: `openpty`+`spawn_command` (main.rs:16–26; tests ×4), `process_id()`, reader/writer worker threads with explicit joins, `BoundedWriter` timeout+join (test-double-proven A07.2-R01), `ChildKiller::kill` via supertrait (docs-verified), bounded polling reap, `stty` grandchild inside fixture `resize` mode (unmanaged by parent, synchronous). **[source+runtime A07.2/R01]**
- portable-pty 0.9.0 API surface verified against official docs/source during A07.1 (openpty/resize/try_clone_reader/take_writer/spawn_command/process_id/try_wait/wait/ChildKiller::kill+clone_killer/ExitStatus). No tree/group API exists in the crate. **[docs]**
- tokio process API as used in A06 (spawn/id/try_wait/wait/wait_with_output/start_kill/kill_on_drop) proven at runtime A06.2; `CommandExt::pre_exec` is the documented Unix spawn hook not yet exercised. **[runtime+docs]**
- Empirical PTY facts carried forward unchanged: 64 KiB master writes complete without blocking in canonical and raw-park modes (A07.2 runs 2–3); resize proven by child-observed `stty size`; SIGWINCH handling not proven.

## 12. Git status and HEAD

```text
$ git status --porcelain
?? poc/
$ git rev-parse HEAD
ba0cf015288a7d6ae7cd08c742693875d60c6cef
```

Only new path created by this task is this document under
`poc/e01/a08-process-tree/`. No source, lockfile, configuration, or
infrastructure was modified; no process was spawned and no signal was
delivered during discovery.
