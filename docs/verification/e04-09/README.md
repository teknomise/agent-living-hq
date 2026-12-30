# E04.09 — Recovery & Reconciliation

Status: diimplementasikan dan diuji, **belum di-commit**. Baseline `195f49d`.

## Arsitektur

- `backend/src/recovery.rs`: aturan murni dari fakta ke kondisi, tindakan, dan kesinambungan.
- `backend/src/continuity_api.rs`: mengumpulkan fakta dari registry, attempt, ledger, journal, checkpoint,
  reservasi, dan attention. Tidak ada sumber kebenaran tambahan.
- Rekonsiliasi memakai `reconcile_attempt` yang sudah ada: hanya bertanya, tidak mengirim ulang, aman diulang.
- `GET /sessions/{sid}/continuity`, `POST /sessions/{sid}/recovery {action, attempt_id, phase, seen}`.
- Tiap tindakan: cek pemilik, cek attempt dan fase yang dilihat (`STALE_COMMAND`), cek tindakan memang tersedia
  (`ACTION_NOT_AVAILABLE`), dicatat di `recovery_audit`. Tindakan ke proses lewat Command Ledger.
- Tidak ada tombol lepas paksa.

## Matriks gangguan dan tindakan

| Kode | Bukti | Dampak | Tindakan yang mungkin |
|---|---|---|---|
| `EXECUTOR_UNREACHABLE` | heartbeat | keadaan proses tidak diketahui; tidak dianggap selesai | `check_again` |
| `EXECUTOR_HUNG` | heartbeat | sama; tidak ada yang dikirim ulang | `check_again` |
| `EXECUTOR_REPLACED` | identitas instance | Executor baru tidak bisa membuktikan akhir pekerjaan | `check_again` |
| `LEFTOVER_PROCESSES` | token eksekusi pada proses | proses lama memakai slot | `stop_leftovers` |
| `LEDGER_NOT_COMPARABLE` | ledger Executor | tidak bisa dibuktikan apakah perintah berjalan | `check_again` |
| `START_INTERRUPTED` | ledger Executor | mungkin ada proses; tidak dimulai ulang | `check_again` |
| `STOP_NOT_VERIFIED` | laporan penghentian | sebagian proses mungkin hidup | `check_again`, `stop` |
| `RUNTIME_END_UNVERIFIED` | laporan pembersihan | hasil belum dianggap selesai | `check_again` |
| `DISPATCH_UNCONFIRMED` | Command Ledger | hanya ditanyakan ulang | `check_again` |
| `PERMISSION_UNVERIFIED` | daftar attention | belum bisa dijawab | `check_again` |
| `HOST_REBOOTED` | boot id host | proses pasti tidak ada; attempt ditutup (`FAILED`, atau `CANCELLED` bila sedang dihentikan) | `send_follow_up`, `start_from_checkpoint` |
| `NATIVE_SESSION_UNAVAILABLE` | jawaban runtime | sesi native tidak bisa dilanjutkan | `start_from_checkpoint` |
| `CHECKPOINT_INVALID` | sidik checkpoint | dipakai checkpoint utuh sebelumnya bila ada | – |
| `WORKSPACE_HELD`, `RESOURCE_HELD` | reservasi | tetap ditahan selama belum pasti | menurut kondisi di atas |
| `WORKSPACE_CHANGED_OUTSIDE` | potret checkpoint | periksa dulu; HQ tidak mengubah apa pun | `review_workspace` |

Gangguan lain pada direktif: browser atau WebSocket putus tidak mengubah keadaan kerja. Control Plane restart atau
crash diselesaikan rekonsiliasi saat start. Database putus atau lambat: permintaan ditolak atau menjadi `UNKNOWN`,
tidak dikirim ulang.

## Peta uji T01–T28

Berkas `backend/tests/recovery.rs` (lab dengan Executor asli dan runtime tiruan), kecuali disebut lain.

| Butir | Uji |
|---|---|
| T01, T04 | `t01_t04_checkpoints_follow_the_work` |
| T02, T10, T17, T23 | `t02_t10_t17_t23_a_restart_while_asking` |
| T03, T07 | `t03_t07_sessions_apart_and_the_same_native_session` |
| T05 | `t05_a_damaged_checkpoint_is_not_used` |
| T06, T24 | `t06_t24_an_outside_change_is_seen_and_left_alone`, `t06_large_files_and_a_damaged_snapshot` |
| T08 | `t08_a_browser_that_leaves_during_dispatch` |
| T09 | `tests/streaming.rs`: `t03_duplicate_and_reconnect_dedupe`, `t04_reconnect_from_cursor` (WebSocket) |
| T11 | `t11_t23_a_crash_during_dispatch` |
| T12 | `t12_a_graceful_shutdown_of_the_executor` |
| T13, T14, T25 | `t13_t14_t19_t20_t25_a_replaced_executor` |
| T15 | `t15_a_lost_ledger_is_not_guessed` |
| T16 | `t16_a_database_that_times_out` |
| T18 | `t18_a_permission_reply_with_no_answer` |
| T19, T20 | `t13_…`, `t19_t20_another_boot_of_the_host_ends_what_was_held`, `t20_an_unproven_stop_ends_with_the_boot` |
| T21, T22 | `t21_t22_repeated_and_refused_recovery`, `t21_leftovers_that_stay_do_not_rewrite_the_attempt` |
| T26 | `t26_a_new_execution_from_a_checkpoint` |
| T27 | `t27_one_answer_is_one_state` |
| T28 | seluruh uji backend dan frontend |

Ganti boot server disimulasikan (build uji membaca boot id dari berkas). Server tidak dinyalakan ulang sungguhan.

## Temuan pemeriksa terpisah (8, semua diperbaiki; uji ditulis dan gagal lebih dulu)

| # | Cacat | Perbaikan |
|---|---|---|
| 1 | "Mulai dari checkpoint" ditekan lagi membuat eksekusi kedua | satu eksekusi per attempt yang berakhir; yang sudah ada ditemukan lagi |
| 2 | hentikan sisa proses bisa mengenai PID yang dipakai ulang | sinyal hanya ke identitas proses yang terlihat membawa token |
| 3 | perintah hentikan sisa proses mengubah `UNKNOWN` menjadi `CANCEL_UNVERIFIED` | perintah itu tidak pernah mengubah attempt |
| 4 | boot baru tidak menutup penghentian yang tak terbukti | ditutup `CANCELLED`; akhir yang tak terbukti tidak menghalangi |
| 5 | "sudah diperiksa" tidak terikat pada yang dilihat | wajib `seen`; beda → `STALE_COMMAND` |
| 6 | potret workspace rusak tetap dipakai | sidik diverifikasi; yang rusak diganti |
| 7 | suntingan manusia sesudah reboot dicatat sebagai karya agen | tidak ada bukti susulan; dinyatakan `undetermined`, perlu diperiksa |
| 8 | "tidak berubah" padahal tidak bisa tahu | berkas besar dan folder terlalu dalam → `undetermined` |
| 9 (tambahan) | checkpoint baru menyerap perubahan luar, layar menulis "tidak berubah" walau belum diperiksa | perubahan tetap ditampilkan sampai diperiksa |

Semua sembilan temuan: **diperbaiki**. Pencegah eksekusi ganda dari checkpoint dijaga `t26_a_new_execution_from_a_checkpoint`
(mutan F1 tertangkap).

Penutupan (PM): layar tidak lagi menyatakan seluruh workspace tidak berubah. Ia menyebut bahwa hanya berkas yang
diperiksa yang dibandingkan, dan bagian mana yang tidak diperiksa (`tests/continuity.test.ts`).

## Walkthrough nyata (Chrome + OpenCode 2.5.1 asli, model gratis, satu workspace sekali pakai)

14 langkah, semua lulus: `logs/walkthrough-nyata.txt`, gambar di `screenshots/`, skrip di `tests/`.
Executor dan Control Plane adalah biner biasa (tanpa fitur uji). Uji `recovery.rs` memakai runtime **tiruan**.

Temuan nyata: saat Executor dibunuh, OpenCode beserta perintah biasanya ikut mati
(`logs/walkthrough-tanpa-proses-sisa.txt`). Tidak ada sisa untuk dihentikan, jadi sesi tetap `UNKNOWN` dan
workspace ditahan sampai host boot ulang. Langkah 13-14 memakai satu proses terlepas (`setsid`) agar tombol
"Hentikan proses sisa" teruji. Berkas log itu juga memuat jalur diagnosis (`DBG`).

## Regresi

| Pemeriksaan | Hasil | Sebelumnya |
|---|---|---|
| backend (`cargo test --locked`, termasuk R3) | 336 lulus, 0 gagal | 296 |
| R3 | 15/15 | 14/15 |
| frontend (`npm test`) | 135/135 | 131/131 |
| `tsc`, `npm run build`, `cargo fmt --check`, `cargo build --locked`, `git diff --check` | bersih | |
| clippy | hanya peringatan lama (lib 7, foundation 7, streaming 10) | sama |

## Mutasi (`tests/mutate.py`)

16 mutan pada aturan pemulihan dan checkpoint. Putaran pertama 14 tertangkap; dua lolos (penjaga checkpoint
ganda, asal perubahan yang tidak bisa dipastikan). Sesudah uji ditambah, keduanya tertangkap: 16/16.

## Residual sebelumnya

| ID | Keadaan |
|---|---|
| E0402-R2 | proses sisa dapat dihentikan terverifikasi dari UI; slot bebas. Attempt tetap `UNKNOWN` sampai host boot ulang |
| E0402-R3, E0405-R4, E0404-R3 | tertutup **sesudah host boot ulang**. Tanpa boot ulang tetap ditahan |
| E0402-R4 | ledger hilang bersama token: tertutup sesudah boot ulang |
| E0406-R3 | berbatas waktu, ditambah `check_again` |
| E0406-R1 | **terbuka**: pemulihan seluruh folder keadaan Executor tidak dikenali; salinan ledger lama yang tumbuh lagi juga |
| E0406-R4 | **terbuka**: satu Control Plane per database; intent pra-v8 dapat tetap `UNCERTAIN` |
| E0406-R2 | E05 |
| E0405-R1, E0405-R2, E0404-R2 | menunggu administrator / keputusan Aris |
| E0407-R2 | tertutup oleh T09 |
| R3-03 | tertutup: T08. Permintaan diterima utuh atau tidak sama sekali |
| R3-04 | tertutup: tampilan sesi dibaca dalam satu transaksi; R3 15/15 |

## Kemampuan yang masih terbatas

Membutuhkan boot ulang host (tidak ada jalan lain dari UI): attempt `UNKNOWN` sesudah Executor mati atau diganti,
workspace dan jatah host yang ditahannya, serta `CANCEL_UNVERIFIED` yang tidak pernah terbukti.

- Pekerjaan yang tidak bisa dibuktikan berakhir tetap ditahan sampai host boot ulang.
- Sisa pekerjaan (`remaining`) tidak pernah diketahui.
- Perubahan di berkas titik dan folder yang dilewati tidak terlihat.
- Containment tetap `DEGRADED`; satu eksekusi native pada satu waktu.
