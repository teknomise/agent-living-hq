# AHQ-E04.02 — Runtime Supervisor Lifecycle (bukti)

Dasar: `03ac1ec` + `844eddd` (penutupan E04.06). Sidik berkas ada di `source-changed.sha256`. **Bagian 1–7 adalah keadaan saat
laporan pertama; keadaan akhir ada di bagian 8.**
Rancangan, matriks lifecycle, matriks penanganan gangguan, API, dan batas: `backend/README.md`, bagian "Runtime lifecycle".

## 1. T01–T18

Uji ada di `backend/tests/lifecycle.rs` bila tidak disebut lain. Runtime uji ini tiruan (fixture). Kolom terakhir menyebut
yang juga dibuktikan dengan OpenCode asli (`logs/smoke-opencode.log`).

| ID | Uji | OpenCode asli |
|---|---|---|
| T01 | `t01_start_and_shutdown` | ya |
| T02 | `t02_a_crash_with_a_tool_at_work` | ya |
| T03, T04, T17 | `t03_t04_t17_an_executor_that_dies_and_its_successor` | ya, tetapi tanpa proses sisa (bagian 3) |
| T05 | `t05_a_control_plane_restart_leaves_the_runtime_alone` | ya |
| T06, T07 | `t06_t07_an_executor_that_hangs_and_comes_back` | ya |
| T08 | `t08_what_an_old_generation_says_changes_nothing` | – |
| T09 | uji unit `survivors` di `agent-hq-executor.rs` (pid sama, waktu mulai beda), `containment.rs`, `t03_t04_t17_…` | – |
| T10, T15 | `t10_t15_an_orphan_keeps_the_stop_unverified` | – |
| T11 | `t11_a_graceful_stop` | ya |
| T12, T13 | `t12_t13_a_forced_stop_asked_for_many_times` | – |
| T14 | `t14_a_stop_reaches_only_its_own_attempt` | – |
| T16 | `t16_an_executor_lost_after_it_took_a_command` | – |
| T18 | seluruh uji E04.01 dan E04.06, dan 15 uji R3 | – |
| gerbang | `one_native_execution_at_a_time`, `a_process_nobody_recorded_…`, `a_repeated_instruction_…` | ya (penolakan 409) |
| penutupan Executor | `an_unproven_stop_is_seen_through_at_shutdown`, `t01_…` | ya |

## 2. Regresi pada sumber akhir

| Pemeriksaan | Hasil |
|---|---|
| Backend (`cargo test --locked`, per target, tanpa jaringan) | 220/220 (dasar 194) |
| R3 | 14/15; `r3_n1` tetap (R3-04, E04.09/E05.02) |
| `npm test`, `tsc --noEmit`, build | 107/107 (dasar 102); 0; 0 |
| `cargo fmt --check`, build, clippy, `git diff --check` | bersih; clippy hanya peringatan lama |
| Mutasi | 12 perlindungan dibuang satu per satu: 10 tertangkap, 2 tidak (`logs/mutations.log`) |

Dua yang tidak tertangkap, jadi perlindungan ini ada tetapi tidak dibuktikan uji: `g5` (perintah yang sama persis datang di celah
beberapa milidetik saat yang pertama sedang dimulai) dan `s2` ("sudah berakhir" hanya dijawab dengan laporan bersih).

Satu putaran sebelumnya memuat satu kegagalan pada uji lama `e0406_input_and_stop_run_once_per_id` (batas baca 5 detik
terlewati). 1.401 ulangan tanpa beban disk: tidak ada yang lambat. Dengan 3 GB tulisan serentak ke disk, uji yang sama naik
dari 0,2 menjadi sampai 6,7 detik. Kesimpulan: disk server yang sibuk. Uji itu tidak diubah.

Uji lama yang disesuaikan: `hardening.rs` (versi skema sampai 9). Harness lama memakai `AHQ_UNSAFE_CONCURRENT_NATIVE=1`,
karena beberapa uji lama menjalankan dua runtime tiruan sekaligus.

## 3. OpenCode asli

Chrome → UI → Control Plane → Executor → OpenCode, HOME kosong, jalur gratis: 0 masalah, pada biner akhir.
Batas bukti: ketika Executor dimatikan paksa, OpenCode dan alatnya ikut berakhir (`survivors=[]`); proses sisa hanya
dibuktikan dengan fixture. Attempt tetap ditahan dalam kedua keadaan.

Satu putaran memeriksa hasil penutupan terlalu dini; skrip kini menunggu `ended` paling lama 30 detik. Dua putaran awal berhenti di langkah restart Control Plane. Sebabnya skrip uji (penerus port berhenti saat koneksi ditolak),
bukan produk.

## 4. Kemampuan containment aktual

`DEGRADED`: child subreaper, token lingkungan, dan silsilah proses. cgroup v2 ada, tetapi tidak didelegasikan dan tidak ada
batas kernel (`CGROUP_NOT_DELEGATED`, `NO_CGROUP_BOUNDARY`). Diukur di kontainer uji, bukan di instalasi produksi.

Untuk `VERIFIED` administrator host perlu menyediakan (tidak dikerjakan di sini):

1. Unit layanan Executor dengan user bukan root dan `Delegate=yes` (subpohon cgroup v2 milik user itu).
2. User kedua untuk runtime, dan cara terbatas untuk memulai proses sebagai user itu, supaya runtime tidak dapat keluar dari
   cgroup-nya.
3. Hak baca/tulis yang sesuai pada folder kerja untuk user kedua itu.

Kode yang memakai batas itu (cgroup per eksekusi, `cgroup.kill`) adalah E04.05.

## 5. Pemeriksaan terpisah

Pemeriksa kedua membaca kode tanpa menjalankannya. Putaran pertama: 10 temuan.

| | Temuan | Perbaikan |
|---|---|---|
| 1 berat | Gerbang tidak melihat proses dari start yang terputus sebelum tercatat | token memuat id ledger dan instance; proses hidup dibaca langsung |
| 2 berat | Gerbang tertutup selamanya setelah Stop yang tidak bersih | dibuka ketika proses sisanya hilang; putusan attempt tidak berubah |
| 3 | Penolakan membocorkan id eksekusi orang lain | hanya `owner` |
| 4 | Start masih bisa lolos saat Executor ditutup | diperiksa sebelum dan sesudah gerbang |
| 5 | Perintah yang diulang ditolak karena dirinya sendiri | ulangan dicari lagi sebelum menolak |
| 6 | Penutupan melewati Stop yang belum terbukti | ikut dituntaskan |
| 7 | "Sudah berakhir" dijawab tanpa laporan bersih | wajib laporan bersih |
| 8 | Batas waktu memakai jam dinding | jam monoton |
| 9 | Kabar koneksi hilang bila antrean penuh | dikirim lagi |
| 10 | `/executor/status` tidak memeriksa pencabutan | diperiksa (uji hanya untuk tanpa login) |

Putaran kedua: 9 tertutup, nomor 4 sebagian, dan 4 cacat dari perbaikan itu sendiri. Semuanya diperbaiki sesudahnya; perbaikan
terakhir ini **tidak** diperiksa ulang olehnya:

| | Cacat | Perbaikan |
|---|---|---|
| A | `/proc` dibaca 20 kali per detik selama runtime berjalan | hanya setelah eksekusi berakhir |
| B | `EXECUTOR_CLOSING` hampir tidak pernah terkirim | diperiksa juga sebelum menunggu; tanpa uji khusus |
| C | Gerbang percaya pada satu kali lihat | dua kali berturut-turut; tanpa uji khusus |
| D | Proses sisa dari Executor versi lama tidak menutup gerbang | catatan ledger ikut diperiksa; tanpa uji khusus |
| 4 | Start yang lebih lama dari batas tunggu penutupan | batas 5 → 20 detik; sesudah itu ditemukan Executor berikutnya |

## 6. Yang perlu diketahui

**Sebelum E04.02 tidak ada yang mencegah dua eksekusi native berjalan bersamaan** di sesi berbeda. Kini yang kedua ditolak
(409 `RUNTIME_BUSY`) sebelum apa pun dicatat. Pengguna yang terbiasa menjalankan dua sesi akan melihat penolakan ini.

## 7. Residual

| Id | Hal | Pemilik |
|---|---|---|
| E0402-R1 | Tidak ada batas kernel; proses yang menghapus lingkungannya dan melepaskan diri bisa luput | E04.05 |
| E0402-R2 | Proses sisa dari Executor yang mati tidak dapat dihentikan lewat Agent HQ, dan selama hidup menahan semua kerja native | E04.09 |
| E0402-R3 | Attempt dari Executor yang mati paksa tetap `UNKNOWN`; pemulihan oleh operator belum ada | E04.09 |
| E0402-R4 | Bila ledger ikut hilang, token lama tidak dikenali | E04.09 |
| E0402-R5 | Start yang ditolak tidak diantrekan | E04.03 |
| – | E0406-R1…R4, R3-03, R3-04 | tidak berubah |

## 8. Penutupan (keadaan akhir)

### Celah verifikasi terakhir

Keputusan yang tadinya tertanam di dalam proses kini menjadi fungsi sendiri, sehingga urutannya dapat dipaksa oleh uji. Tidak ada
yang mengandalkan pengulangan.

| | Uji | Mutasi |
|---|---|---|
| A: `/proc` dibaca terus | `a_slot_is_given_back_after_two_clear_looks_in_a_row` (pembacaan yang tidak perlu membuat uji berhenti) | rA tertangkap |
| B: `EXECUTOR_CLOSING` tidak terkirim | `a_closing_executor_answers_and_lets_nobody_in` (gerbang ditahan, langkah demi langkah) | rB tertangkap |
| C: satu kali lihat | uji yang sama dengan A | rC tertangkap |
| D: penanda versi lama | `strays_are_found_by_mark_and_by_record` | rD tertangkap |
| g5 | `an_instruction_accepted_meanwhile_is_answered_as_accepted`: Executor dihentikan sementara (SIGSTOP), perintah yang sama diterima lewat jalan lain, lalu Executor dilanjutkan | tertangkap |
| s2 | `only_a_proven_end_stands_against_a_stop` | tertangkap |

g5 dan s2 bukan mutasi ekuivalen. s2 hanya dapat dicapai selama Executor sedang ditutup, tetapi akibatnya nyata (Stop dijawab
"sudah berakhir" tanpa bukti).

### `RUNTIME_BUSY`

`busy_leaves_nothing_behind_and_blocks_no_answer`: jumlah baris sesi, attempt, claim, dan command, isi ledger, dan jumlah
proses sama sebelum dan sesudah penolakan; ulangan tetap dijawab; izin dan Stop tetap berjalan. Jumlah slot kini nilai
(`AHQ_MAX_CONCURRENT_EXECUTIONS`), dan `allowed_slots` menahannya pada satu selama containment belum `VERIFIED` atau workspace
belum terlindungi (E04.04).

### Executor dan ledger sama-sama hilang

**Pemeriksaan ini menemukan celah nyata.** Sesi yang bersangkutan tertahan, tetapi sesi lain dapat memulai runtime, karena hanya
Executor yang ditanya. Kini registry ikut menentukan: attempt terbuka memegang slotnya sampai berakhir dengan bukti, atau sampai
Executor yang memiliki ledger-nya tidak menemukan prosesnya lagi (dua kali berturut-turut). Tanpa ledger tidak ada yang dapat
membebaskannya. Attempt itu juga tidak lagi tertulis "running", melainkan `UNKNOWN` dengan alasan `LEDGER_NOT_COMPARABLE`.
Uji: `a_lost_ledger_opens_no_slot`, juga setelah Control Plane dinyalakan ulang.

⚠️ Akibatnya: setelah kejadian itu tidak ada kerja native sama sekali sampai pemulihan E04.09 tersedia.

### Regresi penutupan (satu putaran)

| Pemeriksaan | Hasil |
|---|---|
| Backend | 228/228 (sebelumnya 220) |
| Frontend, `tsc`, build | 107/107; 0; 0 |
| OpenCode asli | 13/13 |
| R3 | 14/15; `r3_n1` tetap |
| Mutasi terarah | 7/7 tertangkap (`logs/closure/mutations.log`) |
| fmt, clippy, diff-check | bersih; clippy hanya peringatan lama |
