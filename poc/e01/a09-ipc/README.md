# Agent HQ POC — Authenticated IPC Boundary (AHQ-E01-A09.2)

Feasibility POC only, implementing the frozen design in
`AHQ-E01-A09.1-IPC-DISCOVERY.md` (R03): length-prefixed JSON over a Unix
domain socket, `0710`/`0660` permission model with dedicated
`agent-hq-ipc` group, SO_PEERCRED + uid/cgroup/starttime peer
authentication re-read per connection, separate per-message
authorization, an atomic durable idempotency ledger, at-most-once
dispatch (durable DISPATCH_ATTEMPTED before spawn), fail-closed recovery
(Option B in this container; Option A cgroup anchoring only where
delegation is proven), and session-owned process-tree cancellation via
pidfd-verified signalling.

Binaries: `executor` (daemon under test), `fixture` (synthetic tree
workloads), `launcher` (trusted launcher: optional cgroup self-placement,
then parks or execs the workload), `cp_client` (restart-test client that
announces its kernel identity, waits to be registered, connects, sends one
request, records the response, and holds the connection).

No `Cargo.lock` for A09 ran yet in this source-preparation stage; it is
generated in Phase 1 below and copied back into this directory. **No test
has been run by the coding agent.** In the disposable POC container there
is no cgroup delegation and only one OS user, so: per-execution cgroup
anchoring (Option A) is capability-gated off and recovery runs in Option B
fail-closed semantics; distinct-user permission mutation checks (T03b
unlink/replace by a non-owner) are blocked by the single-user environment
and are reported as such by the test instead of being faked. Session
containment for live-owned trees is the A08-proven mechanism.

## Administrator execution procedure (A09.2)

```bash
cd /usr/local/share/ai-projects/agent-living-hq
RUST_IMAGE="rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85"
LABEL="agent-hq.task=AHQ-E01-A09.2"

# Phase 0 — preflight (stop if available disk < 40 GiB or the A09 volume exists):
hostname; docker context show; free -h; df -h /var/lib/docker
docker image inspect "$RUST_IMAGE" --format 'Id={{.Id}} RepoDigests={{.RepoDigests}} Os={{.Os}} Arch={{.Architecture}} Size={{.Size}}'
docker run --rm --pull=never --network none --user 1000:1000 --read-only \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'command -v stty && stty --version'
docker volume ls | grep agent-hq-e01-a09-work || echo "volume absent: ok"
docker ps -a --filter "label=$LABEL" --format '{{.Names}} {{.Status}}'
sha256sum poc/e01/a04-http/Cargo.lock poc/e01/a05-websocket/Cargo.lock poc/e01/a06-child-process/Cargo.lock poc/e01/a07-pty/Cargo.lock poc/e01/a08-process-tree/Cargo.lock poc/e01/a08-process-tree/AHQ-E01-A08.1-PROCESS-TREE-DISCOVERY.md poc/e01/a09-ipc/AHQ-E01-A09.1-IPC-DISCOVERY.md
docker ps -a --format '{{.Names}}' | wc -l; docker ps --format '{{.Names}}' | wc -l

# Phase 1 — dependency acquisition (network authorized for this phase only):
docker volume create --label "$LABEL" agent-hq-e01-a09-work
docker volume inspect agent-hq-e01-a09-work --format '{{.Name}} {{json .Labels}}'
# Ownership prep only (--rm, network none, volume only; create dirs BEFORE chown;
# sole extra capability is CHOWN which chown itself requires):
docker run --rm --pull=never --network none --user 0:0 \
  --mount type=volume,src=agent-hq-e01-a09-work,dst=/workspace \
  --cap-drop ALL --cap-add CHOWN --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" \
  -c 'mkdir -p /workspace/tmp /workspace/target && chown -R 1000:1000 /workspace'
# Transfer source via tar stdin (extracted as uid 1000):
tar -C poc/e01/a09-ipc -cf - . | docker run -i --rm --pull=never --network none \
  --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-a09-work,dst=/workspace \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'tar -xf - -C /workspace'
FETCH_NAME="agent-hq-e01-a09-fetch-$(date +%s)"
FETCH_CID=$(docker create --name "$FETCH_NAME" --label "$LABEL" \
  --cpus=2 --memory=4g --memory-swap=4g --pids-limit=128 \
  --network bridge --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-a09-work,dst=/workspace \
  --env HOME=/workspace --env CARGO_HOME=/workspace/.cargo \
  --env CARGO_TARGET_DIR=/workspace/target --env TMPDIR=/workspace/tmp \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'sleep infinity')
docker start "$FETCH_CID"
docker exec "$FETCH_CID" sh -c 'cd /workspace && cargo generate-lockfile && cargo fetch --locked'
docker exec "$FETCH_CID" sh -c 'ls -l /workspace/Cargo.lock && sha256sum /workspace/Cargo.lock && du -sh /workspace/.cargo'
docker cp "$FETCH_CID":/workspace/Cargo.lock poc/e01/a09-ipc/Cargo.lock
sha256sum poc/e01/a09-ipc/Cargo.lock
docker stop "$FETCH_CID"; docker rm "$FETCH_CID"
# Volume retained for Phase 2. On fetch failure: stop and report; do not change versions.

# Phase 2 — offline compilation + IPC/process tests (network none):
TEST_NAME="agent-hq-e01-a09-test-$(date +%s)"
TEST_CID=$(docker run -d --name "$TEST_NAME" --label "$LABEL" \
  --cpus=2 --memory=4g --memory-swap=4g --pids-limit=128 \
  --network none --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-a09-work,dst=/workspace \
  --env HOME=/workspace --env CARGO_HOME=/workspace/.cargo \
  --env CARGO_TARGET_DIR=/workspace/target --env TMPDIR=/workspace/tmp \
  --env CARGO_NET_OFFLINE=true \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'cd /workspace && cargo test --locked --offline -- --nocapture')
echo "TEST_CID=$TEST_CID"
docker inspect "$TEST_CID" --format 'Name={{.Name}} Status={{.State.Status}} User={{.Config.User}} NetworkMode={{.HostConfig.NetworkMode}} Memory={{.HostConfig.Memory}} MemorySwap={{.HostConfig.MemorySwap}} NanoCpus={{.HostConfig.NanoCpus}} PidsLimit={{.HostConfig.PidsLimit}} ReadonlyRootfs={{.HostConfig.ReadonlyRootfs}} CapDrop={{.HostConfig.CapDrop}} SecurityOpt={{.HostConfig.SecurityOpt}} Restart={{.HostConfig.RestartPolicy.Name}} Ports={{.HostConfig.PortBindings}} Mounts={{json .Mounts}} Labels={{json .Config.Labels}}'
WAIT_OUT=$(timeout 900 docker wait "$TEST_CID"); echo "container_exit=$WAIT_OUT"
docker logs "$TEST_CID"
# Expected: Finished; all tests t01..t28 (incl. t03b, t03c, t28a, t28b, t29, t30, t31, t32, t33, t34, t35) ok; test result: ok. 39 passed;
# container_exit=0. Any [a09-cancel] hard_fail line or test failure means
# the run is a FAIL — report it as-is, do not relax assertions.

# Phase 3 — cleanup (experiments only; no prune):
docker run --rm --pull=never --network none --user 1000:1000 --read-only \
  --mount type=volume,src=agent-hq-e01-a09-work,dst=/workspace \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --entrypoint /bin/sh "$RUST_IMAGE" -c 'du -sh /workspace /workspace/.cargo /workspace/target'
docker rm "$TEST_CID"
docker volume rm agent-hq-e01-a09-work
docker ps -a --filter "label=$LABEL" --format '{{.Names}} {{.Status}}'
docker volume ls | grep agent-hq-e01-a09-work || echo "volume absent: ok"
df -h /var/lib/docker
sha256sum poc/e01/a04-http/Cargo.lock poc/e01/a05-websocket/Cargo.lock poc/e01/a06-child-process/Cargo.lock poc/e01/a07-pty/Cargo.lock poc/e01/a08-process-tree/Cargo.lock poc/e01/a08-process-tree/AHQ-E01-A08.1-PROCESS-TREE-DISCOVERY.md poc/e01/a09-ipc/AHQ-E01-A09.1-IPC-DISCOVERY.md poc/e01/a09-ipc/Cargo.lock
```

## Crash-window matrix (recovery obligations)

| Crash injected at | Durable ledger state | Spawn invoked? | Launcher in cgroup? | Workload exec'd? | Identity persisted? | Required recovery outcome |
|---|---|---|---|---|---|---|
| before PREPARED (T16) | none | no | no | no | no | NOT_RECEIVED; may claim later under same key |
| after PREPARED (T17) | PREPARED | no | no | no | no | PREPARED; still dispatchable exactly once |
| after DISPATCH_ATTEMPTED (T18) | DISPATCH_ATTEMPTED | unknown to recovery runtime | unknown | unknown | no | UNKNOWN (Option B) — never respawn |
| after spawn, before EXECUTING (T19/T28) | DISPATCH_ATTEMPTED | yes (harness knowledge only) | yes if launcher mode | yes if launcher_exec | no | UNKNOWN in POC (Option B); RECOVERED_OBSERVED only with verified anchor membership (Option A) |
| after membership verification, before EXEC_PERMITTED/go (T28a gate) | DISPATCH_ATTEMPTED + anchor | launcher spawned | verified if Option A gate passed | **no — go-file not yet written, exec permission not granted** | no (identity) | launcher_observed=true (Option A only), workload_exec_observed=false, workload_started=UNKNOWN, no Owned claim, no redispatch |
| after EXEC_PERMITTED durable, before EXECUTING (T28b shape) | EXEC_PERMITTED + anchor identity | yes | verified if Option A | may already have exec'd (launcher acts on go-file) | no | recovery knows permission was granted but not that exec happened ⇒ workload_started=UNKNOWN; RECOVERED_OBSERVED only via verified anchor membership |
| after EXEC_PERMITTED, before go-file (T32) | EXEC_PERMITTED | launcher spawned | n/a (Option B) or verified (A) | **no — go-file never written** | no | UNKNOWN; workload_exec_observed=false; no redispatch on resend |
| after go-file seen, before exec-go (T33) | EXEC_PERMITTED | launcher spawned | per-transport | **no — launcher parked at barrier** | no | UNKNOWN; permission committed ≠ delivered ≠ exec'd; no redispatch |
| after exec-go seen, before release-exec (T35) | EXEC_PERMITTED | launcher spawned | per-transport | **no — launcher consumed exec-go (exec-go-seen barrier) but release-exec never written** | no | UNKNOWN; workload_exec_observed=false; harness releases barrier only after recovery assertions, then cleans up separately |
| after EXECUTING persisted (T10) | EXECUTING (pid/starttime/sid) | yes | per-transport | yes | yes | RECOVERED_OBSERVED on identity re-verification; never Owned |

Recovery never uses harness injection knowledge as evidence. An empty
or missing cgroup anchor yields UNKNOWN in all rows — it is never proof
that a dispatch did not happen.

## Option A capability matrix (12 requirements)

Option A is enabled only when **every** row verifies; any failure leaves
`OPTION_A = DISABLED` and Option B (fail-closed UNKNOWN) in force.
Statuses below are honest: SOURCE = implemented in code (runtime proof at
A09.2), RUNTIME REQUIRED = provable only by an administrator run on a
delegating environment, BLOCKED = cannot be proven in the disposable POC
container at all.

| # | Requirement | Implementing function | How checked | Test | Failure behavior | Status |
|---|---|---|---|---|---|---|
| 1 | cgroup v2 verified | `cgroup::is_cgroup2_mount` | `/proc/self/mountinfo` has cgroup2 at `/sys/fs/cgroup` | gate eval (T23/T24 negative branches) | gate disabled | SOURCE / RUNTIME REQUIRED (mount present in POC is not delegation) |
| 2 | Delegated root canonical, non-symlink | `evaluate_gate` canonicalize + symlink check | `canonicalize()` equality + `symlink_metadata` not symlink, under mount | T23 (fake root rejected) | disabled | SOURCE |
| 3 | Root ownership/mode | `evaluate_gate` | metadata uid == euid, owner rwx, `cgroup.procs` owner-only writable | T23 | disabled | SOURCE / RUNTIME REQUIRED |
| 4 | Executor can create+remove child cgroup | `evaluate_gate` probe + `create_anchor` | real create/remove of probe dir under root | T23/T24 (probe fails closed in POC) | disabled | SOURCE / RUNTIME REQUIRED |
| 5 | Launcher self-placement before workload exec | `launcher.rs` + Executor go-file gate | launcher writes own pid to `cgroup.procs`, waits go-file, then execs | T28a (gated) | membership verification fails ⇒ dispatch aborted, no retry | SOURCE / RUNTIME REQUIRED |
| 6 | Membership re-verified via `/proc` | `correlate_anchor` | per-pid `/proc` cgroup path == anchor suffix + anchor identity (dev/ino/ctime) match | T25/T31 | mismatch ⇒ None ⇒ UNKNOWN | SOURCE |
| 7 | Workload cannot write `cgroup.procs` to leave | gate mode checks + launcher privilege drop | procs owner-only writable; workload uid ≠ anchor owner (gate), drop proven at runtime | T26 | attempt fails; process remains member/session-visible | SOURCE / RUNTIME REQUIRED |
| 8 | Workload cannot move to parent/sibling | same mode checks | moving requires write on destination `procs`; workload holds none | T26 | denied; stays in anchor/session | SOURCE / RUNTIME REQUIRED |
| 9 | Workload cannot insert foreign process | same + recovery ancestry/starttime pinning | foreign pid never appears as verified member | T27 | denied; sentinel untouched | SOURCE / RUNTIME REQUIRED |
| 10 | No inherited writable cgroup FD | launcher (`fs::write` temp handle closed before exec; std fds CLOEXEC) | code inspection + `/proc/<pid>/fd` scan in T28a Option A branch | T28a | any writable cgroup fd found ⇒ gate claim void | SOURCE / RUNTIME REQUIRED |
| 11 | Anchor cleanup verifiable | gate probe remove + Executor orphan sweep (referenced anchors kept) | create/remove probe; sweep removes only unreferenced empty anchors | T23 | leftover anchor reported, never silently treated as executed/never-executed | SOURCE |
| 12 | No host changes required for checks | gate is read/probe-only under the delegated root | no mount/sysctl/systemd mutation anywhere in gate code | all T23–T27 | any need for host change ⇒ DISABLED + BLOCKED report | SOURCE |

In the current POC container rows 1–11 cannot all pass (no delegation,
single uid), so Option A remains DISABLED and every recovery runs Option B.

## Phase 2b (optional, distinct-UID permission probe)

The cargo tests run as a single uid, so socket *mutation* denial for a
different uid (T03b/T03c) is BLOCKED there and reported as such. To
exercise it with real distinct UIDs inside a disposable container only
(no host changes), run this after Phase 2 while the volume still exists:

```bash
docker run --rm --network none --cap-drop ALL \
  --cap-add CHOWN --cap-add SETUID --cap-add SETGID --cap-add DAC_OVERRIDE --cap-add FOWNER \
  --mount type=volume,src=agent-hq-e01-a09-work,dst=/workspace \
  --entrypoint /bin/sh "$RUST_IMAGE" -c '
    set -u
    groupadd -g 3000 agent-hq-ipc 2>/dev/null || true
    id agent-hq-cp >/dev/null 2>&1 || useradd -u 1001 -g agent-hq-ipc -M agent-hq-cp
    id agent-hq-executor >/dev/null 2>&1 || useradd -u 1002 -g agent-hq-ipc -M agent-hq-executor
    mkdir -p /workspace/uidtest/ipc /workspace/uidtest/state
    chown 1002:3000 /workspace/uidtest/ipc /workspace/uidtest/state
    chmod 0710 /workspace/uidtest/ipc
    printf "principal=agent-hq-cp\nuid=1001\npid=1\nstarttime=1\ncgroup=\n" > /workspace/uidtest/cp.identity
    chmod 0644 /workspace/uidtest/cp.identity
    runuser -u agent-hq-executor -- env \
      A09_SOCKET_DIR=/workspace/uidtest/ipc \
      A09_LEDGER_PATH=/workspace/uidtest/state/ledger.jsonl \
      A09_EXTERNAL_EPOCH_PATH=/workspace/uidtest/state/epoch.txt \
      A09_CP_IDENTITY_FILE=/workspace/uidtest/cp.identity \
      A09_ALLOWED_WORKSPACES=ws-test \
      A09_FIXTURE_BIN=/workspace/target/debug/fixture \
      A09_LAUNCHER_BIN=/workspace/target/debug/launcher \
      A09_READY_FILE=/workspace/uidtest/executor.ready \
      A09_ALLOW_UNVERIFIED_CGROUP=1 \
      /workspace/target/debug/executor &
    EXPID=$!
    i=0; while [ ! -f /workspace/uidtest/executor.ready ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i+1)); done
    ls -ld /workspace/uidtest/ipc; ls -l /workspace/uidtest/ipc/executor.sock
    runuser -u agent-hq-cp -- /workspace/target/debug/cp_client probe-connect /workspace/uidtest/ipc/executor.sock
    runuser -u nobody -- /workspace/target/debug/cp_client probe-connect /workspace/uidtest/ipc/executor.sock || echo "non-member connect denied (expected)"
    runuser -u agent-hq-cp -- rm /workspace/uidtest/ipc/executor.sock || echo "cp unlink denied (expected)"
    runuser -u agent-hq-cp -- touch /workspace/uidtest/ipc/evil.sock || echo "cp create denied (expected)"
    kill $EXPID 2>/dev/null || true
  '
```

Expected: CP-user connect prints `CONNECT_OK`; nobody connect is denied;
CP unlink/create are denied. If `runuser`/`useradd` are unavailable or any
step fails for environmental reasons, record Phase 2b as BLOCKED — do not
claim the distinct-UID boundary proven.

## Resources and lifecycle

| Resource | Location | Ownership | Lifecycle |
|---|---|---|---|
| Source copy | Volume `/workspace` (from tar stdin) | uid/gid 1000 | Deleted with volume |
| Cargo registry cache | Volume `/workspace/.cargo` | 1000:1000 | Phase 1 (network), reused offline Phase 2, deleted with volume |
| Cargo.lock | Volume `/workspace/Cargo.lock`, copied back to `poc/e01/a09-ipc/Cargo.lock` | 1000:1000 in volume | Generated Phase 1; host copy remains in repo |
| Build artifacts | Volume `/workspace/target` | 1000:1000 | Deleted with volume (A08 measured 454M total workspace) |
| Tmp dirs | Volume `/workspace/tmp` | 1000:1000 | Deleted with volume |
| Containers | Fetch + test, limits 2 vCPU / 4 GiB / swap 4 GiB / PID 128 | uid 1000 (chown helper is a separate `--rm` admin prep only) | Removed after each phase |
| Disk | Volume content measured with `du`; require ≥40 GiB free after cleanup | — | `docker volume rm` frees it |

Inside the tests, each scenario's socket directory, ledger, identity file,
and fixture ready-files live under a per-test temporary workspace that the
test removes where applicable; Executor processes are stopped and waited
on every path, and tree processes are cancelled through the protocol (or,
for the documented recovery paths, cleaned by the harness via pinned pidfd
identities — never by container teardown as evidence).
