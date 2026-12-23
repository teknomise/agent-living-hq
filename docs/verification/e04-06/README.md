# AHQ-E04.06 — Command Ledger & Deduplication (bukti)

Dasar: `ab9b3a444bf7d1bd8f3796cc9dae7cff7d7b0ce6` (penutupan E04.01). Sidik berkas ada di
`source-changed.sha256`. **Bagian 1–6 adalah keadaan saat laporan pertama; keadaan akhir ada di bagian 7.** Rancangan, status, API, dan batas: `backend/README.md`, bagian "Command ledger".

## 1. T01–T18

Uji ada di `backend/tests/commands.rs` bila tidak disebut lain. Efek selalu dihitung di runtime dan penghitung
proses Executor, bukan di ledger yang diuji. Runtime uji ini tiruan; OpenCode asli ada di bagian 3.

| ID | Uji |
|---|---|
| T01, T06 | `t01_t06_…`, `t06_t07_t15_open_decisions_…`, `t06_t07_t15_open_executions_…`, `t06_t11_t16_…` |
| T02 | `t02_eight_identical_requests_…`, `t02_t03_t12_plain_executions_…` |
| T03 | `t03_an_id_cannot_be_used_for_something_else` |
| T04 | `t04_a_browser_that_disconnects_…`; `tests/request-ids.test.ts` |
| T05, T09, T17 | `t05_t09_t17_replays_and_history_survive_restarts_of_both_sides`; `e0406_input_and_stop_run_once_per_id` (`executor_identity.rs`) |
| T07 | `t07_crash_between_dispatch_and_acknowledgement`, `t07_t16_a_command_lost_on_the_way_…` |
| T08 | `t08_a_database_timeout_…`, `t08_t11_an_unsent_decision_…` |
| T10 | `t10_duplicate_…`, `t10_t16_a_lost_answer_…`, `t10_t16_crash_during_a_decision` |
| T11 | `t11_a_second_different_decision_is_refused` (berurutan dan serentak) |
| T12 | `t12_duplicate_stops_are_one_stop`, `t12_a_stop_racing_the_normal_end_…`, `t12_t16_crash_during_a_stop` |
| T13 | `t13_commands_of_an_old_attempt_and_expired_replies_do_nothing` |
| T14 | `t14_commands_of_different_owners_are_separate` |
| T15 | `t15_t16_a_deleted_ledger_…`, `t15_t16_an_older_copy_…`, `t15_an_unreachable_executor_…`; `e0406_a_command_bound_to_another_ledger_…` |
| T16 | semua uji di atas menuntut jumlah proses tepat; `e0406_a_closed_command_id_never_runs` |
| T18 | seluruh uji E04.01 (`cancel_safety`, `containment`, `integrity`, `hardening`, `registry`, `sessions`) dan 15 uji R3 |

## 2. Regresi pada sumber akhir

| Pemeriksaan | Hasil |
|---|---|
| Uji backend (`cargo test --locked`, per target, tanpa jaringan) | 183/183 (dasar 146) |
| Uji balapan, 5 putaran | 55/55 |
| `cargo fmt --check`, `cargo build --locked`, `cargo clippy` | exit 0; peringatan clippy hanya yang lama |
| `npm test`, `tsc --noEmit`, `npm run build` | 101/101 (dasar 96); 0; 0 |
| `git diff --check` | bersih |
| 15 uji R3 | 14/15; `r3_n1` tetap (R3-04, E04.09/E05.02) |
| Mutasi | 19 perlindungan dibuang satu per satu, semuanya tertangkap (`logs/mutations.log`) |

m1–m16 dijalankan sebelum perbaikan dari pemeriksaan terpisah (bagian 4). Bentuk kode m4–m6 berubah sesudahnya; m18
menggantinya. Uji R3 dijalankan sebelum perubahan terakhir, yaitu pengutipan id workspace.

Satu asersi lama disesuaikan: daftar versi skema di `hardening.rs` kini sampai 8. Harness `sessions.rs` dipindah ke
`tests/support/session_harness.rs` agar dipakai bersama; `gen.py` milik R3 karena itu memerlukan `sessions.rs` dari commit dasar.

## 3. OpenCode asli

`tests/smoke-e06.cjs` + `tests/smoke-run.sh`: Chrome → UI → Control Plane → Executor → OpenCode 2.5.1, HOME kosong, jalur
gratis. Diulang pada sumber akhir: 0 masalah. Dua keputusan izin serentak = satu balasan; keputusan lawan ditolak; dua Stop
serentak = satu Stop; 3 instruksi = 3 proses; tiap perintah `send_count` 1.

## 4. Pemeriksaan terpisah

Pemeriksa kedua membaca kode tanpa menjalankannya dan menemukan 7 hal; semuanya diperbaiki, kecuali batas pada F7.
Perbaikannya sendiri tidak diperiksa ulang oleh pemeriksa itu.

| | Temuan | Perbaikan |
|---|---|---|
| F1 tinggi | "Batalkan karena belum terkirim" juga mengenai perintah yang baru saja terkirim | `command_withdraw`, hanya dari `ACCEPTED`; uji balapan + m17 |
| F2 | Catatan basi dibaca sebagai "tidak pernah dijalankan" | penanda "sedang berjalan" dibaca sebelum catatan (tanpa uji khusus: jendelanya tidak bisa dipaksa dari luar) |
| F3 | Stop di UI bisa terjawab oleh Stop attempt lama | id Stop di UI terikat pada attempt |
| F4 | Keputusan lawan terbuka setelah `STILL_PENDING` | semua keputusan sebelumnya diperiksa; m18 |
| F5 | Keputusan yang tidak terkirim memblokir keputusan lawan | dicari tahu dulu sebelum menolak; m19 |
| F6 | Kirim ulang setelah penolakan pasti tidak menjalankan apa pun | id dilepas untuk kode yang membuktikan tidak ada efek |
| F7 rendah | Sidik input terminal pendek bisa ditebak | tidak ditampilkan di API; tetap tersimpan di ledger (batas) |

## 5. Cacat lama yang ikut ditutup

- Id workspace yang seluruhnya angka (sekitar 1 dari 1.800) disimpan sebagai bilangan dan tidak pernah ditemukan lagi. Ini
  penjelasan yang cocok untuk satu kegagalan sesaat `f05`; id pada kejadian itu sendiri tidak tercatat.
- Izin baca (`/admin/grant`) sebelumnya juga mengizinkan input dan Stop pada eksekusi orang lain.

## 6. Residual

| Hal | Usulan pemilik |
|---|---|
| Satu Control Plane per database | E04.09 |
| Salinan lama ledger yang sudah tumbuh melewati jumlah entri tercatat tidak dikenali | E04.09 |
| Executor yang menerima koneksi tetapi tidak menjawab: panggilan tanpa batas waktu | E04.09 |
| Intent dari sebelum v8 yang mungkin terkirim tetap `UNCERTAIN` dan sesinya terblokir | E04.09 |
| R3-03: permintaan kini selesai walau browser putus; pembuktiannya tetap di sana | E04.09 |
| R3-04 (`r3_n1`) | E04.09, E05.02 |
| Containment proses penuh | E04.02, E04.05 |

## 7. Penutupan (keadaan akhir)

### Tujuh temuan pertama

| | Status | Perbaikan akhir |
|---|---|---|
| F1 | tertutup | pembatalan hanya dari `ACCEPTED`; sesudah `DISPATCHED` tidak ada jalan kembali |
| F2 | tertutup | catatan dan penanda "sedang berjalan" dibaca di bawah satu kunci ledger; uji `a_spawn_during_a_query_…` |
| F3 | tertutup | id Stop terikat pada attempt |
| F4, F5 | tertutup | semua keputusan sebelumnya diperiksa; yang belum jelas dicari tahu dulu |
| F6 | tertutup | hanya kode yang membuktikan tidak ada efek yang melepas id; 401/403/408/429 menahannya |
| F7 | tertutup | sidik input terminal kini HMAC-SHA-256 berkunci acak di memori; uji `terminal_input_leaves_nothing_to_guess_from` |

### Temuan pemeriksaan ulang (konteks terpisah), semuanya diperbaiki sebelum commit

| | Temuan | Perbaikan |
|---|---|---|
| N1 berat | Perbaikan F2 pertama membuka balapan kebalikannya | satu kunci untuk kedua bacaan |
| N2 | Pengakuan yang tidak tersimpan dijawab 4xx, browser lalu memakai id baru | selalu 502 `COMMAND_UNCERTAIN` |
| N3 | Id hilang setelah login kedaluwarsa; ulangan ditolak bila workspace sudah hilang | id ditahan; ulangan dijawab lebih dulu |
| N4 | Salinan ledger tepat pada saat pengikatan tidak dikenali | jumlah entri disimpan di luar ledger; epoch baru bila lebih pendek atau ledger dibuat ulang |
| N5 | Jawaban penutup tidak diperiksa ulang | `absence_is_proof` diperiksa dua kali |
| N6 | Baris terakhir tanpa newline merusak ledger | dilengkapi saat dibuka |
| N7, N8 | `/executions` dapat memulai kerja native tanpa pemeriksaan pemilik; id cadangan dapat dipakai klien | ditolak untuk semua pemanggil |
| N9 | Ulangan input/Stop bergantung pada Executor yang hidup | dijawab dari ledger |

Pemeriksa mengonfirmasi N1–N3 dan N5–N9. Sisa N4 dan N9 yang ia sebut diperbaiki sesudahnya, dengan uji untuk N4; perbaikan
terakhir itu tidak diperiksa ulang olehnya.

Juga ditutup: `/admin/grant` dan `/admin/revoke` tadinya tanpa autentikasi sama sekali; ledger lama yang sudah tumbuh kini
dikenali; panggilan ke Executor berbatas waktu, tanpa kirim ulang.

### Regresi akhir

| Pemeriksaan | Hasil |
|---|---|
| Backend | 194/194 |
| Frontend, `tsc`, build | 102/102; 0; 0 |
| R3 | 14/15; `r3_n1` tetap. Harapan kode `r3_g1`/`r3_g2` diubah dari 503 ke 502 karena N2; invariant lain tetap |
| Mutasi baru | 12/12 tertangkap (`logs/closure/mutations-*.log`) |
| fmt, build, clippy, diff-check | bersih; clippy hanya peringatan lama |

OpenCode asli tidak diulang pada penutupan ini; diulang bersama E04.02.

### Residual

| Id | Hal | Pemilik |
|---|---|---|
| E0406-R1 | Pemulihan seluruh folder keadaan Executor ke saat perintah dikirim tidak dikenali | E04.09 |
| E0406-R2 | `/admin/revoke` hanya berlaku sampai Control Plane dinyalakan ulang | E05 |
| E0406-R3 | Pemulihan penuh bila Executor diam (kini hanya berbatas waktu dan `UNCERTAIN`) | E04.09 |
| E0406-R4 | Satu Control Plane per database; intent pra-v8 dapat tetap `UNCERTAIN` | E04.09 |
| R3-03, R3-04 | tidak berubah | E04.09, E05.02 |
