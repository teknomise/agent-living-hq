# AHQ-E04-B1-R3 — Review akhir E04.01 Persistent Session Registry

Tanggal: 23 Desember 2026. Branch `e04/e04-01-session-registry`, baseline
`cddcec155658f1f92961576332462e62ece80f8f`, implementasi di working tree (belum di-commit).

Tanda bukti: **[UJI]** = dijalankan sendiri dalam review ini. **[BACA]** = hanya dibaca di kode.

## 1. Putusan

**CHANGES REQUIRED.**

Registry-nya sendiri kuat: identitas, transaksi, idempotensi, penanganan database, dan migrasi lulus semua
uji independen. Yang belum aman adalah bukti "proses sudah selesai". Pada jalur bawaan yang aktif hari ini,
HQ melepas claim padahal proses milik attempt itu masih hidup dan masih menulis ke workspace. Instruksi
berikutnya lalu diterima, dan dua eksekusi berjalan bersamaan. Ini direproduksi 3 dari 3 kali.

Perintah kerja menetapkan: residual yang memungkinkan eksekusi ganda atau pelepasan claim yang tidak aman pada
jalur aktif adalah temuan pemblokir. Handbook juga melarangnya: "don't release lease without process
reconciliation" (Engineering Execution Handbook, baris 132).

Perbaikannya kecil dan terpusat di Executor serta satu aturan bukti. Tidak perlu menunggu cgroup (E04.02).

## 2. Independensi reviewer

Reviewer memakai konteks baru dan tidak menulis E04.01 maupun R2A–R2C. Tetapi reviewer dijalankan oleh sesi
implementor, yang juga menyusun instruksi teknisnya. Jadi independensinya terbatas: konteks terpisah, pemanggil
sama. Harness uji memakai ulang bagian awal `backend/tests/sessions.rs`; skenario dan kriterianya baru.

## 3. Revisi dan manifest

- **[UJI]** SHA-256 daftar `source-after.sha256` = `7a4cb833…15e3719`, sama dengan paket review.
- **[UJI]** 79 dari 79 berkas cocok; jumlah berkas di pohon juga 79.
- **[UJI]** 15 berkas berubah dan 11 berkas baru, sesuai daftar implementor. HEAD masih di baseline.
- **[UJI]** Blueprint, roadmap, lockfile dan dependensi tidak berubah.

## 4. Matriks requirement E04.01

Dasar: Roadmap E04.01 "Stable native identifiers and ownership"; System Blueprint (registry, baris 114; invariant
transaksi, baris 215; gate G06, baris 318); Handbook baris 132.

| Requirement | Hasil | Bukti |
|---|---|---|
| Identitas stabil dan terpisah | terpenuhi | [UJI] suite, smoke test nyata |
| Kepemilikan sesi; pemilik lain tidak melihat apa pun | terpenuhi | [UJI] suite `r2c_t06` |
| Persisten setelah browser, Control Plane, database mulai ulang | terpenuhi | [UJI] `r3_l1`, smoke test, suite |
| Dua follow-up serentak: satu attempt | terpenuhi | [UJI] `r3_a1`, 12 putaran |
| Permintaan ulang tidak mengulang pekerjaan | terpenuhi | [UJI] `r3_f1`, `r3_f2` |
| Attempt terikat ke Executor yang menjalankannya | terpenuhi | [UJI] suite; [BACA] `check_reporter` |
| Data lama tetap terpakai | terpenuhi | [UJI] `r3_h1`, database asli buatan biner E03 |
| Hasil tidak pasti tidak ditampilkan selesai | **tidak terpenuhi** | R3-01, R3-02 |
| Claim lepas hanya setelah proses direkonsiliasi | **tidak terpenuhi** | R3-01, R3-02 |

Penyimpangan arsitektur: tidak ada selain dua baris terakhir. Pemisahan state, revisi, dan "tanya Executor di luar
transaksi" sesuai blueprint.

## 5. Disposisi F1–F11

| ID | Status | Lokasi dan alasan |
|---|---|---|
| F1 Cancellation safety | CLOSED | `session_state.rs` (`is_ended`), `session_store.rs:620`. CANCEL_UNVERIFIED/UNKNOWN memblokir, juga setelah restart [UJI]. Laporan "bersih" yang salah dibahas di F9 |
| F2 Identitas Executor | CLOSED | `agent-hq-executor.rs:339`, `session_store.rs:934` [UJI] |
| F3 Transisi terikat attempt | CLOSED | `session_store.rs:264`, `:973` [UJI] |
| F4 Integritas transaksi | CLOSED | `session_store.rs:359`; claim, attempt, sesi satu transaksi [UJI] |
| F5 Konflik transaksi | CLOSED | `db.rs:91`, `:218` [UJI] |
| F6 Idempotensi | CLOSED | `request_identity.rs`, `session_store.rs:466` [UJI] |
| F7 Migrasi | CLOSED | `session_migrations.rs`; data ambigu tetap diblokir [UJI] |
| F8 Bukti terminal | **PARTIALLY MITIGATED** | Pencocokan command, sesi, dan instance benar. Tetapi exit saja diterima tanpa laporan kebersihan proses (`session_state.rs:458`), lihat R3-01 |
| F9 Containment | **PARTIALLY MITIGATED** | Pindai hanya sekali, di akhir (`agent-hq-executor.rs:1310`, `:1955`), lihat R3-02 |
| F10 Integritas referensi | CLOSED | `session_store.rs:620` [UJI] |
| F11 Kualitas kode | CLOSED | fmt bersih; clippy tanpa peringatan di kode registry [UJI] |

## 6. Temuan baru

### R3-01 — BLOCKER — Runtime mati sendiri, claim dilepas walau prosesnya masih hidup

- **Lokasi:** `backend/src/bin/agent-hq-executor.rs:1099-1138` (poller) dan `:1736-1777` (query): exit proses utama
  dicatat sebagai akhir tanpa memeriksa proses lain. `backend/src/session_state.rs:458`: exit saja diterima sebagai
  bukti. Komentar di `session_state.rs:297-298` sendiri menjanjikan laporan bersih untuk transport server.
- **Reproduksi:** `r3_i1`, `r3_i2`. Transport server (bawaan). Runtime menjalankan perintah tool, lalu proses runtime
  mati sendiri (di uji: SIGKILL, setara crash atau OOM).
- **Hasil aktual:** attempt `FAILED`, `terminal=true`, claim hilang, `new_execution_blocked=false`. Follow-up dijawab
  201, spawn menjadi 2, proses lama masih menulis ke workspace saat eksekusi kedua berjalan. Pada `r3_i2` proses itu
  bahkan masih anggota sesi yang sama, jadi sensus yang sudah ada pasti melihatnya bila dipanggil.
- **Hasil yang diharapkan:** attempt `UNKNOWN`, claim tetap, follow-up 409 sampai proses terbukti habis.
- **Pembanding:** proses yang sama, dihentikan lewat Stop, diblokir dengan benar (`r3_i3` lulus).
- **Dampak:** dua penulis di satu workspace dan satu sesi native; evidence attempt pertama juga sudah dibekukan.
- **Asal:** perilaku poller sudah ada sejak E03, tetapi E04.01 yang menetapkan aturan bukti dan pelepasan claim.
  README R2A hanya menyebutnya untuk transport CLI (`r3_i4`), dan daftar risiko paket review akhir tidak memuatnya.
- **Perbaikan minimum:** saat proses utama runtime berakhir sendiri, jalankan pembersihan dan laporan yang sama dengan
  `driver_terminal`, lalu sertakan laporannya. Di registry, tolak bukti `ExecutorExit` tanpa laporan bersih.
  Tambahkan `r3_i1`, `r3_i2`, `r3_i4` sebagai uji tetap.

### R3-02 — HIGH, memblokir — Proses latar lolos pemindaian, Stop tetap menyatakan "terverifikasi"

- **Lokasi:** `backend/src/session.rs:345-356` (hanya rantai induk dan sesi utama), dipanggil hanya di akhir
  (`agent-hq-executor.rs:1310`, `:1955`). Klaim ke pengguna: `backend/src/sessions_api.rs:262`, `:1987` dan
  `src/lib/runtimeSessions.ts:111` ("Executor memverifikasi proses bersih").
- **Reproduksi:** `r3_j1` (Stop) dan `r3_j2` (selesai normal). Tool menjalankan `perintah &`, shell-nya selesai, proses
  latar diadopsi init.
- **Hasil aktual:** `VerifiedCleanWithinSession`, `escaped=[]`, `stop_verified=true`, `new_execution_blocked=false`,
  sedangkan prosesnya hidup dan masih menulis.
- **Hasil yang diharapkan:** tidak dinyatakan bersih, atau tidak diklaim terverifikasi.
- **Relevansi nyata:** OpenCode 2.5.1 asli menempatkan `sleep 278 &` persis begitu: `ppid=1`, sesi lain dari runtime, dan
  tetap hidup setelah runtime dimatikan (`logs/native-shell-probe.log`). Contoh sehari-hari: `npm run dev &`.
- **Residual ini diungkap, tetapi terlalu ringan.** Paket review menulis "dimulai dan lepas di antara dua pemindaian".
  Kenyataannya tidak ada pemindaian berkala; proses yang lepas kapan pun sebelum akhir akan terlewat.
- **Dampak:** melanggar prioritas J (jaminan berhenti melebihi kemampuan) dan I (pelepasan claim tanpa bukti).
- **Perbaikan minimum (belum diuji):** panggil `track_ancestry` berkala dari poller yang sudah ada; anggap juga proses
  yang satu sesi dengan anggota pohon sebagai milik attempt; jadikan Executor child subreaper supaya proses yatim
  tetap terlihat. Yang tidak bisa dipastikan harus menjadi "tidak terverifikasi". Batas penuh tetap milik E04.02/E04.05.

### R3-03 — MEDIUM, tidak memblokir — Browser putus saat dispatch: status tertinggal

Handler HTTP ikut berhenti ketika browser putus, sehingga watcher tidak pernah dibuat (`sessions_api.rs:1087`, `:1132`).
Pada satu dari delapan titik putus, daftar sesi masih menulis `created/REQUESTED` enam detik setelah proses berjalan
(`r3_m1`). Aman: claim tetap, tidak ada spawn ganda, dan pulih saat sesi dibuka. Saran: jalankan dispatch di task
terpisah. Pemilik: E04.09, atau sekalian dengan perbaikan di atas.

### R3-04 — LOW, tidak memblokir — Satu jawaban API bisa mencampur dua revisi

`full_view` (`sessions_api.rs:1234`) membaca sesi, attempt, dan claim lewat kueri terpisah. Akibatnya jawaban dapat
berbunyi `completed` bersama attempt baru yang `REQUESTED`: 6 dari 3200 pembacaan, dan sekali di smoke test nyata.
Pulih sendiri pada pembacaan berikutnya. Saran: pakai `load_aggregate` yang sudah ada. Pemilik: E05.02.

## 7. Uji independen

Server, Executor, dan SurrealDB 4.0.2 asli; runtime **tiruan**; kontainer tanpa jaringan.
"Jawaban hilang" dibuat dengan proxy di antara Control Plane dan database.

| Prioritas | Uji | Hasil |
|---|---|---|
| A dua follow-up serentak | `r3_a1`, 12 putaran | lulus: selalu 201 + 409, 13 spawn untuk 13 attempt |
| B blokir setelah restart | suite `t05`, `r2a_surviving…`; `r3_h1` | lulus |
| C, D event lama / terlambat | suite `integrity`, `cancel_safety::t11` | lulus |
| E request id, isi atau workspace lain | suite `r2c_t01`, `t07`; `r3_h1` | lulus: 409 |
| F commit berhasil, jawaban hilang | `r3_f1`, `r3_f2` | lulus: 503, lalu 8 ulangan serentak menghasilkan 1 spawn |
| G penyimpanan gagal setelah spawn | `r3_g1`, `r3_g2` | lulus: claim tetap, 1 spawn |
| H migrasi E03 ke v7 | `r3_h1`; suite `r2c_t12`–`t17` (14 titik potong) | lulus: hanya fase attempt yang sedang berjalan berubah, menjadi UNKNOWN |
| I pelepasan claim | `r3_i1`, `i2`, `i4` | **tidak lulus** (R3-01), 3 dari 3 kali |
| I pembanding Stop | `r3_i3` | lulus |
| I Executor membeku 33 detik, 12 spawn antre | `r3_j3` | lulus: 12 spawn, tidak ada yang disebut "tidak pernah jalan" |
| J jaminan Stop | `r3_j1`, `j2` | **tidak lulus** (R3-02), 3 dari 3 kali |
| K ganti Executor vs restart Control Plane | suite `r2b_t01…`, `executor_identity` | lulus |
| L database mati lalu hidup | `r3_l1` | lulus: login, daftar, sesi, follow-up semuanya 503; pulih 1,1 detik tanpa restart |
| tambahan | `r3_m1` / `r3_n1` | lulus dengan catatan R3-03 / tidak lulus, R3-04 |

Uji mutasi tidak diulang karena manifest cocok. Menurut implementor, mutasi dijalankan sebelum perbaikan F9 terakhir.

## 8. Regresi (satu putaran penuh)

| Pemeriksaan | Hasil |
|---|---|
| `cargo fmt --check`, `cargo build --locked` | exit 0 |
| `cargo clippy --locked --all-targets` | exit 0; peringatan hanya di kode lama dan dua berkas uji |
| `cargo test --locked` | 131/131 |
| `npm test` | 96/96 |
| `npx tsc --noEmit`, `npm run build`, `git diff --check` | exit 0 |

Suite hijau tidak menangkap R3-01 dan R3-02 karena tidak ada uji untuk runtime yang mati sendiri atau proses latar yatim.

## 9. Smoke test OpenCode asli

**Dijalankan, lulus.** OpenCode 2.5.1 asli, Chrome asli, kontainer sekali pakai dengan HOME kosong. Tidak ada kredensial
yang disalin; jalur gratis bawaan yang dipakai E03. Nama model disamarkan di log.

Terbukti: sesi dibuat dari browser; id HQ dan native tercatat dan berbeda; satu instruksi dikerjakan; izin dijawab lewat
kartu di browser; 14 event mengalir; status `completed`; reload menampilkan sesi yang sama; follow-up di sesi native yang
sama; evidence tersimpan; 2 spawn untuk 2 instruksi; tidak ada `opencode serve` tertinggal.

Catatan jujur: skrip berhenti sekali di tengah follow-up. Penyebabnya R3-04 (jawaban `completed` yang tercampur), bukan
eksekusi yang salah. Attempt yang sama dilanjutkan dari browser baru dan selesai (`logs/native-smoke-continued.log`).

Tidak dijalankan: Stop atau crash di tengah tool dengan model asli. Uji `native-shell-probe` memakai OpenCode asli tanpa
model dan tanpa HQ; ia hanya membuktikan letak prosesnya.

## 10. Residual

| Residual | Dampak | Melanggar E04.01? | Pemilik dan syarat |
|---|---|---|---|
| Containment tanpa cgroup | proses dapat lolos | Ya, sebatas R3-01/R3-02 | Tutup keduanya dulu; batas penuh E04.02/E04.05 sebelum eksekusi serentak lintas sesi |
| Proses terlewat di antara pemindaian | lihat R3-02 | Ya | sama |
| Executor hilang saat attempt aktif | tetap terblokir | Tidak | E04.02/E04.09: tindakan operator |
| Kunci dispatch di memori | aman; ledger Executor dan claim ikut menjaga [UJI `r3_j3`] | Tidak | E04.06 |
| Satu Control Plane per database | Executor hanya melayani identitas yang dipin [BACA] | Tidak | E04.06, sebelum ada lebih dari satu |
| Data lama dikarantina | terblokir, tidak ditebak | Tidak | E04.09 |
| Hasil transaksi setelah timeout | tidak menimbulkan dispatch ganda [UJI] | Tidak | E04.06/E04.09 |
| Pindai seluruh attempt saat mulai | waktu mulai naik seiring data | Tidak | E04.03 |
| Klasifikasi constraint dari teks SurrealDB 4.0.2 | kode galat bisa berubah, tidak menjadi sukses [BACA] | Tidak | siapa pun yang menaikkan versi SurrealDB |

Kualitas kode: pembagian modul baik, satu loop retry, satu definisi "ended". `sessions_api.rs` (2010 baris) sudah besar, dan
harness database disalin di `registry.rs` serta `cancel_safety.rs`. Keduanya tidak menahan penerimaan.

## 11. Kelayakan commit lokal

**Belum layak di-commit sebagai E04.01 selesai.** Perbaiki R3-01 dan R3-02, lalu periksa ulang hanya bagian itu: uji
`r3_i*` dan `r3_j*` ditambah satu putaran suite. Bagian lain tidak perlu diaudit ulang selama hash-nya tetap.

## 12. Kelayakan melanjutkan E04.06

**Tahan dulu.** Fondasi idempotensi dan transaksinya siap dipakai. Tetapi Command Ledger akan memercayai "attempt selesai"
sebagai izin mengirim perintah berikutnya, dan sinyal itu belum benar. Lanjutkan setelah kedua temuan ditutup.

## Berkas

`tests/`: `gen.py` merakit uji dari harness implementor dan `body_http.rs` / `body_upgrade.rs`; `smoke*.cjs`, `stack.sh`,
`probe.py` untuk OpenCode asli. `logs/`: hasil yang sudah diringkas.
