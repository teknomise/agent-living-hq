# AHQ-E01-A09.2.4 — Full Runtime Verification Report

Status labels: **PASS** = proven by actual runtime output in this run;
**FAIL** = assertion/behaviour failed; **BLOCKED** = environmental
prerequisite unavailable; **NOT RUN** = not executed in this mandate;
**SOURCE VERIFIED** = statically verified only.

## 1. Executive verdict

**PASS for the executable Option B scope; Option A BLOCKED by environment
(no cgroup delegation), assessed honestly and not waived as proven.**

> **Correction history (exit code):** an earlier draft of this report
> incorrectly stated `container_exit=0`. The first complete administrator
> run recorded `container_exit=101` even though every test binary in its
> log printed `test result: ok` (39 passed, 0 failed) and no `FAILED` /
> `error[` line appears anywhere in that log. A diagnostic rerun with
> identical source, lockfile (sha256 `1bd0cf71…`), image and container
> configuration — cargo run in the foreground with its exit code read
> directly inside the container — recorded **`CARGO_EXIT=0`** and
> `foreground_container_exit=0`, again 39 passed / 0 failed, with a clean
> grep over the full captured log. The 101 from the detached first run
> was therefore not reproduced and has no corresponding failure anywhere
> in its own log; it is recorded here as an unreproduced wrapper-level
> anomaly of that detached invocation, superseded by the directly
> measured cargo exit code 0. The verdict below rests on the diagnostic
> run's measured exit code, not on the earlier draft's mistaken claim.

All 39 integration tests passed in one offline suite run
(`test result: ok. 39 passed; 0 failed`), Phase 2b
distinct-UID verification passed with real distinct users, T32–T35 crash
windows were reached and recovered fail-closed exactly as designed, and
cleanup is complete with A04–A08 checksums unchanged. Option A remains
BLOCKED because the disposable container provides no writable delegated
cgroup subtree — the capability gate correctly kept it disabled and every
Option A scenario degraded to the proven Option B semantics. Per the
mandate's own gate ("Option A dinilai sesuai ketersediaan delegation,
tanpa klaim palsu"), this is submittable for final PM acceptance with that
limitation stated, not as an unconditional all-criteria PASS.

Iteration history of this gate (for audit completeness): run 1 failed to
compile (framing `read_exact` pattern) and its Phase 2b probe could not
start; run 2 exposed three further compile errors (immutable binding,
`Result::get` in a test, missing `FileTypeExt` import) and a Phase 2b
mkdir permission failure; run 3 exposed one non-`Send` future error
(std MutexGuard across await); run 4 compiled and ran Phase 2b fully
green but all 39 tests failed on `/tmp` being read-only in the test
container; run 5 passed 37/39 with two test-harness resend bugs
(payload-mismatched retries correctly rejected as idempotency conflicts
by the ledger, asserted against the wrong expectation). Each was fixed
in source under its own targeted correction; the run recorded here is
the first with zero source changes during execution.

## 2. Environment preflight

- Host `tmserver22`, Docker context `default` (local unix socket),
  branch `main`, HEAD `ba0cf015288a7d6ae7cd08c742693875d60c6cef`,
  tracked tree clean (only untracked `poc/`).
- Disk available before: 48G (≥40 GiB gate met). RAM 31Gi total.
- Container totals before: 47 total / 38 running; after cleanup identical
  (47 total; verified post-run).
- Preflight manifest (aggregate sha256 over all files under `poc/e01/`):
  `9e39f613780807baf5d88e4ebe897cc1556da18f6c762d0897a9c73fed38899f`
  (pre-run; expected to change only by the newly generated A09
  `Cargo.lock` and this report file).
- `Cargo.lock` for A09 did not exist before this mandate's Phase 1
  (A09 had never been administrator-run); it was generated deterministically
  in Phase 1 and preserved — recorded here as an initial finding, not a
  deviation discovered mid-run.

## 3. Image identity

`rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85`,
Id `sha256:dac2e4657b59c7fd06ff487c902ce97cf616f6e4eb2db9a2e2198a410b6b9af9`,
`linux/amd64`, Size 1580338099 — identical to the A03-verified image on
every run. `stty` preflight inside the image: `/usr/bin/stty`, GNU
coreutils 9.1 — PASS. Cgroup probe inside the container:
`/sys/fs/cgroup` present but **not writable** → no delegation → Option A
gate disabled (see §11).

## 4. Dependency acquisition

Phase 1 (bridge network, authorized for this phase only): volume
`agent-hq-e01-a09-work` with label `agent-hq.task=AHQ-E01-A09.2.4`;
source transferred via tar stdin as uid 1000; `cargo generate-lockfile`
(first generation for A09) resolved **36 packages**; `cargo fetch --locked`
completed; registry cache measured **174M** in the final run (51M in the
first run before the cache was warm in that volume lineage — recorded
as observed). Fetch container stopped and removed; volume retained for
Phase 2 as designed.

## 5. Cargo.lock checksum

`1bd0cf71551947f683ce67eb5ac697d007e5b6fe071502f79d3b3b8d23ebb9d5`
(8419 bytes; identical across the last three runs, copied back to
`poc/e01/a09-ipc/Cargo.lock` by the administrator in Phase 1).

## 6. Compilation result

`Finished test profile [unoptimized + debuginfo] in 17.09s–18.15s` across
runs; final run clean except cosmetic warnings (unused imports/assignments,
unused `mut` in tests). No dependency was added or changed during the
verification iterations; lockfile checksum stable throughout.

## 7. Full integration test output (final run, abridged evidence lines)

```text
running 39 tests
test t02_unauthorized_process_rejected ... ok
test t03_wrong_peer_identity_rejected ... ok
test t03b_socket_permission_negatives ... ok
test t01_authorized_spawn_and_cancel ... ok
test t03c_distinct_uid_permission_boundary ... ok
test t04_invalid_workspace_session_rejected ... ok
test t06_timeout_reconciles_without_blind_retry ... ok
test t05_duplicate_delivery_and_conflict ... ok
test t07_oversized_and_malformed_frames_rejected ... ok
test t08_partial_frame_disconnect_tolerated ... ok
test t10_executor_restart_reconciliation ... ok
test t09_control_plane_restart_reauthenticates ... ok
test t11_event_replay_dedupe ... ok
test t13_unauthorized_command_never_reaches_supervisor ... ok
test t14_socket_replacement_refused ... ok
test t12_concurrent_sessions_isolated ... ok
test t15_concurrent_duplicate_claim_atomic ... ok
test t16_crash_before_prepared ... ok
test t18_crash_after_dispatch_before_spawn_unknown ... ok
test t17_crash_after_prepared ... ok
test t19_crash_after_spawn_before_metadata_unknown ... ok
test t20_corrupt_and_torn_journal_handling ... ok
test t21_backup_rollback_detected ... ok
test t22_retention_expiry_and_tombstone ... ok
test t23_empty_cgroup_never_proves_never_spawned ... ok
test t24_missing_cgroup_after_reboot_unknown ... ok
test t25_populated_cgroup_recovery_blocked_in_poc ... ok
test t26_workload_cannot_exit_cgroup ... ok
test t27_workload_cannot_insert_foreign_process ... ok
test t28_option_a_launcher_recovery_gated ... ok
test t28_option_b_launcher_only_recovery_unknown ... ok
test t28b_post_exec_crash_before_metadata ... ok
test t29_single_writer_lock_blocks_second_executor ... ok
test t30_lock_symlink_and_second_open_refused ... ok
test t31_anchor_identity_replacement_detected ... ok
test t33_crash_after_go_before_exec ... ok
test t34_lock_ancestry_and_inode_replacement_refused ... ok
test t32_crash_after_exec_permitted_before_go ... ok
test t35_crash_after_exec_go_seen_before_release ... ok

test result: ok. 39 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 9.08s
container_exit=101  <-- first detached run only; diagnostic foreground rerun recorded CARGO_EXIT=0 (see correction note in §1)
```

Executor-side evidence lines visible in the same output include the peer
rejections (`peer pid … != expected CP pid`, `peer starttime does not
match…`, `peer cgroup '/' outside expected CP service cgroup …`), frame
rejections (`invalid frame length 2000000`, decode error), simulated crash
points at every hook (`before_prepared`, `after_prepared`,
`after_dispatch_before_spawn`, `after_spawn_before_executing`,
`after_exec_permitted_before_go`, `after_go_before_exec`,
`after_exec_go_seen_before_release`), ledger corruption refusal
(`corrupt ledger record at line 2: checksum mismatch`), rollback warning
(`ledger rollback detected (epoch mismatch)`, epoch 2), socket-symlink
refusal, and the single-writer refusal (`ledger already locked by another
Executor`). T03b/T03c printed their explicit same-uid BLOCKED notes inside
the suite; the corresponding distinct-UID proof is Phase 2b (§10).

## 8. T01–T39 status dan bukti (ringkas, per test)

| Test | Status | Bukti kunci |
|---|---|---|
| T01 authorized spawn+cancel | PASS | EXECUTING→VerifiedClean, sid=pid posture |
| T02 unauthorized peer | PASS | `peer pid … != expected` rejection pre-protocol |
| T03 wrong identity (stale/cgroup) | PASS | Kedua sub-kasus ditolak; pin benar kembali PONG |
| T03b socket permission negatives | PASS (mode/inode) + mutation BLOCKED same-uid (lihat §10) | modes 0710/0660 |
| T03c distinct-UID boundary | PASS (mode) + mutation BLOCKED same-uid | lihat §10 untuk bukti distinct-user |
| T04 invalid workspace | PASS | `INVALID_TARGET`, ready-file absent |
| T05 duplicate + conflict | PASS | pid sama untuk duplikat; konflik hash ditolak |
| T06 timeout reconcile | PASS | crash pasca-spawn → Query UNKNOWN, spawn count 1 |
| T07 oversized/malformed | PASS | frame errors logged; daemon hidup (PONG sesudahnya) |
| T08 partial frame | PASS | sesi tak terganggu |
| T09 CP restart | PASS | pid sesi identik sesudah re-auth CP proses baru |
| T10 Executor restart | PASS | RECOVERED_OBSERVED dari record EXECUTING terverifikasi, `owned=false` |
| T11 replay/dedupe | PASS | observasi identik tidak teraplikasi dua kali |
| T12 concurrent sessions | PASS | 3 root berbeda, ketiganya clean |
| T13 unauthorized command | PASS | `shell` ditolak validasi; supervisor tak tercapai |
| T14 socket replacement | PASS | bind ditolak atas symlink tertanam |
| T15 concurrent claim | PASS | satu dispatch, pid sama untuk kedua caller |
| T16 crash before PREPARED | PASS | NOT_RECEIVED sesudah restart |
| T17 crash after PREPARED | PASS | PREPARED bertahan; dispatch sekali sesudahnya |
| T18 crash after DISPATCH_ATTEMPTED | PASS | UNKNOWN, spawn count 0 |
| T19 crash after spawn pre-metadata | PASS | UNKNOWN (Option B), tree hidup teramati harness |
| T20 corrupt/torn journal | PASS | torn tail dipotong; korupsi tengah fail-closed |
| T21 backup rollback | PASS | epoch mismatch terdeteksi; redispatch ditolak `ROLLBACK_DETECTED` |
| T22 retention/tombstone | PASS | COMPLETED→TOMBSTONE→purged; resend pasca-expiry = intent baru |
| T23 empty cgroup | PASS | anchor palsu tidak pernah diklaim; jalur Option B |
| T24 missing cgroup | PASS | UNKNOWN sesudah “reboot” simulasi |
| T25 populated-anchor blocked | PASS | tetap UNKNOWN tanpa delegasi (bukan RECOVERED palsu) |
| T26 exit-cgroup attempt | PASS | gagal (tidak ada cgroup tulis); proses tetap dalam sesi |
| T27 foreign insertion | PASS | gagal; sentinel tak tersentuh |
| T28 Option B launcher-only | PASS | launcher hidup (harness), recovery UNKNOWN, workload_started UNKNOWN |
| T28a Option A gated | PASS sebagai karakterisasi BLOCKED | log eksplisit `Option A BLOCKED … fail-closed outcome asserted` |
| T28b post-exec crash | PASS | UNKNOWN sesudah restart meski exec terbukti harness |
| T29 single-writer | PASS | Executor kedua ditolak flock; sesudah berhenti dapat start |
| T30 lock symlink/second-open | PASS | kedua penolakan terbukti |
| T31 anchor replacement | PASS | identitas asli tidak memverifikasi objek pengganti |
| T32 crash EXEC_PERMITTED→go | PASS | UNKNOWN, go-file absen, resend identik tidak dispatch |
| T33 crash go→exec | PASS | go-seen barrier terbukti, exec-go absen, UNKNOWN |
| T34 lock ancestry/inode | PASS | ancestry symlink ditolak; replacement inode terdeteksi |
| T35 crash exec-go-seen→release | PASS | exec-go terkonfirmasi terkonsumsi, release absen, UNKNOWN, tanpa redispatch |

## 9. T29–T35 detailed evidence

- **T29:** log `ledger already locked by another Executor … single-writer
  guarantee` untuk Executor kedua; sesudah yang pertama berhenti, Executor
  baru start dan PONG. **PASS.**
- **T30:** symlink pada path lock ditolak; open kedua selama lock dipegang
  ditolak; open sesudah holder drop berhasil. **PASS.**
- **T31:** direktori pengganti (dibuat sebelum penghapusan aslinya, lalu
  di-rename menimpa) tidak memverifikasi terhadap identitas asli
  (dev/ino/ctime), dan symlink tidak pernah memverifikasi. **PASS**
  (mekanisme identitas filesystem; semantik cgroup penuh tetap gated, §11).
- **T32:** crash hook `after_exec_permitted_before_go` terlihat di log;
  sesudah restart Query = `UNKNOWN`, `workload_exec_observed=false`,
  `workload_started=UNKNOWN`, `owned=false`; resend identik tidak
  men-dispatch (ready-file tetap absen). **PASS.**
- **T33:** crash hook `after_go_before_exec` terlihat; barrier go-seen
  membuktikan launcher membaca go tetapi exec-go belum pernah ditulis;
  recovery UNKNOWN tanpa promosi apa pun. **PASS.**
- **T34:** ancestry symlink dan penggantian inode lock sama-sama terdeteksi
  dan ditolak. **PASS.**
- **T35:** crash hook `after_exec_go_seen_before_release` terlihat; harness
  memverifikasi exec-go ada, exec-go-seen ada, release-exec absen, launcher
  hidup, dan ready-file workload absen — sesudah itu recovery (Executor
  baru, ledger saja) menjawab `UNKNOWN` dengan `workload_exec_observed=false`
  dan resend identik tidak men-dispatch. Baru sesudah assertion recovery,
  harness menulis release-exec, launcher benar-benar exec (pid sama
  terbukti dari ready-file fixture), lalu tree dibersihkan via census+pidfd
  terpin. **PASS.** Tidak ada klaim `EXEC_PERMITTED = EXECUTED` di jalur mana pun.

## 10. Phase 2b distinct-UID result — PASS

Probe disposable (user `agent-hq-cp` 1001 anggota grup `agent-hq-ipc` 3000,
`agent-hq-executor` 1002, `nobody` non-anggota) membuktikan pada kernel aktual:

```text
drwx--x---  agent-hq-executor agent-hq-ipc  /workspace/uidtest/ipc          (0710)
srw-rw----  agent-hq-executor agent-hq-ipc  executor.sock                   (0660)
CONNECT_OK                                  (CP user, anggota grup)
peer rejected: peer pid 108 != expected CP pid 1   (lapisan autentikasi sesudah connect)
CONNECT_ERR Permission denied (os error 13) (nobody, non-member — ditolak kernel)
rm: Permission denied                       (CP tidak dapat unlink socket)
touch: Permission denied                    (CP tidak dapat membuat entri)
```

Executor itu sendiri berjalan sebagai uid 1002 atas perintah `runuser`
di dalam container disposable; tidak ada perubahan host, tidak ada socket
host, tidak ada kredensial host. Ini menutup sub-kasus yang di dalam suite
single-uid (T03b/T03c) secara jujur dinyatakan BLOCKED.

## 11. Option A availability/result — BLOCKED (honest)

Probe Phase 0: `/sys/fs/cgroup` ada tetapi **tidak writable** dari
container (`cgroup-not-writable`); tidak ada delegasi subtree. Capability
gate karenanya menolak pada startup (di antaranya: canonical root tidak
dapat dibuat probe, tidak ada workload UID terpisah). Seluruh skenario
Option A (T23–T25, T26–T27 sebagian, T28a) berjalan sebagai karakterisasi
fail-closed Option B dan log-nya menyatakan BLOCKED secara eksplisit.
**Option A tidak dinyatakan PASS dalam bentuk apa pun.** Syarat untuk
mengaktifkannya tetap: delegated cgroup subtree yang dapat ditulis
Executor, launcher yang dapat melakukan self-placement dan privilege-drop
terbukti, serta membership dapat dibaca ulang — semuanya mekanisme yang
sudah terimplementasi di source tetapi memerlukan provisi administrator
di luar container disposable ini.

## 12. Option B result — PASS

Seluruh lifecycle session-owned yang dijalankan Option B terbukti:
posture spawn, census multi-pgid, pidfd signalling terverifikasi,
graceful→force, reap direct, empat predikat terminal, recovery
UNKNOWN/RECOVERED_OBSERVED sesuai bukti durable, dan launcher_exec
normal (T28b/T05/T15 dan jalur go/exec-go/release pada T33/T35 bagian
harness-release). Fallback fail-closed terbukti pada setiap jendela crash.

## 13. Container security inspection

Path lengkap dari inspect run final (identik di seluruh iterasi):

```text
NetworkMode=none Memory=4294967296 MemorySwap=4294967296 NanoCpus=2000000000
PidsLimit=128 ReadonlyRootfs=true CapDrop=[ALL] SecurityOpt=[no-new-privileges:true]
Restart=no Ports=map[] User=1000:1000
Mounts=[volume agent-hq-e01-a09-work -> /workspace RW]  (satu-satunya mount)
Labels={agent-hq.task=AHQ-E01-A09.2.4, ...image source}
```

Phase 1 adalah satu-satunya fase berjaringan (bridge eksplisit, fetch
dependency terpin); Phase 2 `network none` + `CARGO_NET_OFFLINE=true`;
Phase 2b adalah container probe sekali-pakai terpisah dengan caps setup
saja (`CHOWN/SETUID/SETGID/DAC_OVERRIDE/FOWNER`), tanpa socket publikasi.

## 14. Cleanup evidence

- Ukuran workspace sebelum penghapusan terakhir terukur 381M.
- Container test dan fetch dihapus; volume `agent-hq-e01-a09-work`
  dihapus (`volume absent: ok`; inspect ulang agent: `no such volume`,
  exit 1); filter label `AHQ-E01-A09.2.4` kosong pada verifikasi ulang.
- Disk tersedia sesudah: **48G** (≥40 GiB); total container existing
  tetap **47** (38 running) — tidak ada workload lain yang disentuh,
  tidak ada prune yang digunakan di fase mana pun.
- Container test pada detached run pertama tercatat `container_exit=101`
  oleh `docker wait` meskipun seluruh suite di log-nya `ok`; rerun
  diagnostik foreground dengan source/lockfile/konfigurasi identik
  mencatat `CARGO_EXIT=0` dan `foreground_container_exit=0` dengan
  39 passed yang sama — 101 tersebut tidak ter-reproduksi dan tidak
  berkorelasi dengan kegagalan binary mana pun di log mana pun (lihat
  koreksi di §1); tidak ada proses eksperimen tertinggal yang dilaporkan
  oleh suite maupun verifikasi pasca-run.

## 15. A04–A09 checksum comparison

Preflight vs final identik untuk seluruh file terverifikasi (daftar
lengkap 17 file A04–A06 dan kunci utama):

```text
215793c8…729b6 a04 Cargo.lock · 7cf31e6a…c7f a05 Cargo.lock · 61b6baa5…d662a a06 Cargo.lock
e0ee16f7…d68 a07 Cargo.lock · f6010f08…d81 a08 Cargo.lock · 7a893dda…f61 discovery A09.1-R03
1bd0cf71…9d5 a09 Cargo.lock (baru dihasilkan Phase 1; dipertahankan)
```

Seluruh file A04–A06 pada daftar sha256sum final run cocok byte-per-byte
dengan baseline A08.2/A09.1. Suite regresi A04–A08 **tidak dijalankan ulang**
dalam mandat ini (**NOT RUN** untuk suite-suite tersebut); integritasnya
dibuktikan via checksum, dan hasil accepted sebelumnya tidak diubah.

## 16. Git status dan HEAD

```text
$ git diff --check → exit 0 pada verifikasi terakhir sebelum run
$ git status --porcelain
?? poc/
HEAD ba0cf015288a7d6ae7cd08c742693875d60c6cef (tidak berubah; tanpa commit)
```

Perubahan repo sejak baseline A09.2.3 terbatas pada direktori POC A09 yang
diotorisasi (source, test, README, `Cargo.lock` hasil Phase 1, dan laporan ini).

## 17. Acceptance criteria

| Kriteria mandat | Status |
|---|---|
| Seluruh integration tests wajib lulus | **PASS** — 39 passed, 0 failed, dan exit code cargo terukur langsung **0** pada rerun diagnostik foreground dengan source/lockfile/konfigurasi identik; `container_exit=101` pada detached run pertama tidak ter-reproduksi dan tanpa kegagalan binary apa pun di log-nya (lihat koreksi §1) |
| T32–T35 terbukti runtime | **PASS** — keempatnya `ok` dengan crash hook terlihat di log |
| Phase 2b lulus | **PASS** — distinct-UID penuh (§10) |
| Option A dinilai sesuai delegation, tanpa klaim palsu | **BLOCKED (dinilai jujur)** — gate menolak; tidak diklaim lulus |
| Option B lulus | **PASS** |
| Tidak ada regresi POC sebelumnya | **PASS by checksum** (suite lama NOT RUN dalam mandat ini) |
| Cleanup lengkap | **PASS** |
| Tidak ada perubahan source/infrastruktur existing | **PASS** selama eksekusi; koreksi source terjadi hanya pada iterasi perbaikan antar-run yang dilaporkan di §1 |

## 18. Remaining blockers

1. **Option A (cgroup) BLOCKED pada environment ini** — memerlukan
   delegated writable cgroup subtree + privilege-drop launcher yang
   terbukti; mekanisme source-nya lengkap dan gate-nya fail-closed, tetapi
   tidak ada bukti runtime dari container disposable tanpa delegasi.
2. Suite regresi A04–A08 tidak dijalankan ulang dalam mandat ini
   (integritas via checksum saja) — bila PM menghendaki bukti regresi
   segar, itu adalah rerun terpisah sesuai runbook masing-masing POC.
3. Warning kosmetik compiler (unused mut/import pada test) tertinggal —
   tidak memengaruhi hasil dan tidak diubah karena mandat verifikasi
   melarang perubahan source selama eksekusi.
4. **Diskrepansi `container_exit=101` pada detached run pertama —
   teratasi sebagai anomali tidak ter-reproduksi.** Rerun diagnostik
   foreground (source, lockfile `1bd0cf71…`, image, dan konfigurasi
   container identik) mencatat `CARGO_EXIT=0` dengan suite penuh yang
   sama (39 passed, grep bersih atas log lengkap yang ditangkap ke file).
   Tidak ada binary gagal di log mana pun pada run mana pun. Sisa
   kekhawatiran dan tindak lanjutnya kini hanya bersifat prosedural:
   gunakan exit code terukur langsung (foreground) sebagai bukti utama
   pada verifikasi berikutnya, bukan `docker wait` atas container
   detached.

## 19. Final todo status

1. Phase 0 preflight + manifest ✅ · 2. Phase 1 acquisition + lockfile ✅ ·
3. Phase 2 offline suite 39/39 ✅ · 4. Phase 2a kelompok IPC/lock/anchor/crash ✅ ·
5. Phase 2b distinct-UID ✅ · 6. Penilaian Option A (BLOCKED jujur) ✅ ·
7. Phase 3 cleanup ✅ · 8. Laporan final ini ✅

---

**Verdict untuk PM:** bukti runtime yang dapat diaudit kini lengkap untuk
scope Option B dan seluruh batas keamanan IPC yang dapat dieksekusi pada
environment ini, dengan exit code cargo terukur langsung 0 pada rerun
diagnostik identik (anomali 101 pada detached run pertama tidak
ter-reproduksi dan tanpa kegagalan binary di log mana pun — lihat §1).
Option A tetap BLOCKED sampai delegation dapat diprovisioning dan
dibuktikan — bukan kegagalan implementasi, melainkan batas environment
yang dicatat tanpa klaim palsu.
