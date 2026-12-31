# E05 Batch 4.0 — Isolasi informasi antar-akun dan pengelolaan kuota

Baseline: `e05/living-office-realtime` @ `a7a157d`. Belum ada commit, push, merge, atau deploy.

> Diterima bersyarat. M3, M7, posisi antrean, dan temuan review ulang ditutup di [Batch 4.0.1](../e05-batch-04-0-1/README.md). Bagian 5 dan 7 di bawah menggambarkan keadaan sebelum 4.0.1.

## 1. Akar masalah

1. **Catatan kuota hanya berkunci model.** Satu baris per model menyimpan status, jenis galat, pesan penyedia, dan waktu pengamatan. Semua akun dengan sesi pada model itu menerima baris utuhnya lewat continuity.
2. **Tahanan juga berkunci model.** Kegagalan login satu folder menahan semua akun, walau foldernya memakai kunci lain.
3. **"Coba lagi" membuka tahanan.** Membukanya menuntut tidak ada sesi akun lain yang menunggu (`SHARED_QUOTA_HOLD`). Akun lain harus membatalkan pekerjaannya lebih dulu.
4. **`/resources` menjumlahkan semua akun** (antrean, slot, memori dicadangkan, memori dipakai).

## 2. Model kepemilikan kuota yang sebenarnya

- Satu Executor adalah satu lingkungan runtime. **Semua akun Agent HQ memakai login penyedia yang sama** (`host`). Akun Agent HQ bukan pemilik kuota.
- Yang bisa berbeda hanya konfigurasi provider di `opencode.json(c)` milik folder workspace.
- Folder dianggap punya jatah terpisah **hanya** bila operator mendaftarkannya di `AHQ_INDEPENDENT_WORKSPACES` (env Executor, nama folder dipisah koma, bawaan kosong). Kunci yang sama dengan nilai env Executor tetap dihitung `host`.
- Kunci dan alamat hanya disimpan sebagai sidik (digest) dan tidak dikirim ke klien.

| Keadaan | Cakupan tahanan |
|---|---|
| Kuota habis / dibatasi | (model, kunci) |
| Login ditolak | (model, kunci, alamat) |
| Penyedia tidak tersedia | (model, alamat) — semua kunci |
| Belum diketahui | tidak menahan apa pun |

Folder dengan kunci sendiri yang tidak didaftarkan: kegagalannya dicatat pada kuncinya sendiri, tetapi tahanan bersama `host` tetap berlaku untuknya.

Pada keadaan bawaan (tidak ada folder terdaftar), dua akun berbagi satu jatah. Perlindungan bersama itu dipertahankan.

## 3. Perubahan implementasi

| Berkas | Isi |
|---|---|
| `runtime.rs`, `agent-hq-executor.rs` | `provider_sources`: sidik kunci dan alamat per provider |
| `quota.rs`, `session_migrations.rs` | Skema v17: `credential`, `endpoint`, `principal`, `probe_attempt`, `probe_ms`; indeks unik (model, credential, endpoint) |
| `continuity_api.rs`, `app_stream.rs` | Pesan, jenis galat, waktu pengamatan hanya untuk akun yang mengamatinya |
| `queue_api.rs`, `attention_api.rs` | Percobaan satu instruksi; `impact {model, sessions}` hanya sesi milik pemanggil |
| `sessions_api.rs` | `/resources` per pemanggil; `slots.elsewhere` (boolean) |
| `agent-hq-server.rs` | `sources` dan `route` dibuang dari jawaban `/executions*` |
| Frontend | Dialog "Coba penyedia dengan satu instruksi?"; ringkasan kapasitas menyebut "dipakai pekerjaan lain" |

### Perilaku "Coba lagi" yang berubah

- Tindakan ini **tidak membuka tahanan**. Ia mengirim satu instruksi antrean milik pemanggil sebagai percobaan.
- Tahanan dilepas hanya bila penyedia menjawab percobaan itu. Antrean semua akun pada kunci itu lalu jalan.
- Percobaan yang ditolak atau tanpa jawaban membiarkan tahanan.
- Instruksi yang sudah gagal atau hasilnya belum diketahui tidak diulang.
- Selama satu percobaan berjalan, percobaan lain ditolak (`PROBE_UNDER_WAY`). Tanpa antrean sendiri: `NOTHING_WAITING`.
- Jumlah sesi berubah setelah konfirmasi: `IMPACT_CHANGED`, tidak ada yang dikirim.

## 4. Hasil T01–T12

Semua memakai fixture runtime; kuota OpenCode asli tidak disentuh. Dua akun aktif; satu akun dicabut pada T08.

| Uji | Hasil | Uji otomatis |
|---|---|---|
| T01 kegagalan akun A | Lulus | `tests/quota.rs::t01_t03_…` |
| T02 B tidak menerima pesan privat A | Lulus | `t01_t03_…`; peramban Q6 |
| T03 B tidak menerima data sesi A lewat API | Lulus | `t01_t03_…` |
| T04 B tidak menerima data privat lewat event | Lulus | `tests/workspace_stream.rs::what_the_provider_told_one_account_is_in_no_event_of_another` |
| T05 kuota independen, model sama | Lulus (folder terdaftar) | `t05_…` |
| T06 kuota bersama, kunci sama | Lulus | `t06_…` |
| T07 dua akun "Coba lagi" bersamaan | Lulus, satu terkirim | `t07_…`, `a_trial_decides_…` |
| T08 akun dicabut dengan antrean | Lulus | `t08_…` |
| T09 restart Control Plane | Lulus | `t09_…` |
| T10 respons terlambat atau hilang | Lulus | `t10_…`, `a_trial_lost_with_its_executor_…` |
| T11 jumlah sesi berubah | Lulus | `t11_another_number_…`; peramban Q3 |
| T12 tanpa eksekusi ganda dan fallback berbayar | Lulus | hitungan spawn pada T06, T07, T09, T10; `t06_t14_t15_…` |

T01–T11 versi awal dijalankan pada kode lama dulu: 6 gagal, sesuai harapan.

## 5. Review terarah

Pemeriksa terpisah tidak menemukan kebocoran teks penyedia, identitas, instruksi, atau workspace. Ia menemukan:

| ID | Temuan | Status |
|---|---|---|
| B1 | Ubah konfigurasi asal-asalan lolos dari tahanan `host` | Ditutup: independen hanya lewat daftar operator |
| B2 | Menulis kunci host memecah satu jatah jadi dua | Ditutup |
| B3 | Percobaan yang kena rate limit membuka tahanan "habis" | Ditutup |
| B4 | Percobaan tanpa bukti akhir memblokir selamanya | Ditutup |
| B5 | `/resources` membocorkan hitungan eksekusi akun lain | Ditutup |
| M1 | Dua percobaan masih mungkin | Ditutup |
| M2 | Tahanan kunci akun lain tampil saat Executor tak terjangkau | Ditutup |
| M4 | `{file:}` bisa menggantung | Ditutup: hanya berkas biasa ≤64 KB |
| M5 | Baris lama dihapus oleh kunci tak terkait | Ditutup |
| M6 | Sidik kunci sampai ke peramban | Ditutup |
| M3 | Sesi baru dengan model bawaan setelah konfigurasi diubah tidak tertahan | Terbuka (perilaku sejak E04.10) |
| M7 | `/healthz` menampilkan jumlah pelanggan aktif semua akun | Terbuka (sudah ada sebelumnya) |

Perbaikan sesudah review diuji, tetapi **tidak direview ulang** oleh pemeriksa.

## 6. Regresi

| Pemeriksaan | Hasil |
|---|---|
| `npm run lint` | bersih |
| `npm test` | 265/265 |
| `npm run build` | lulus |
| Communication (`comms.cjs`) | 70/70 |
| Control Dock (`dock.cjs`) | 58/58 pada jalan kedua; jalan pertama 1 klik T11 habis waktu |
| Kuota di peramban (`integrate.cjs`, ONLY=Q) | 9/9 |
| Office (6 skrip batch 2.1) | 141/141 |
| Backend penuh, sumber akhir | 408/408 (282 + 111 + historis `r3_http` 15); fmt, clippy, build lulus |

Control Dock dan kuota peramban diulang sesudah regresi akhir: 58/58 dan 9/9.

### Celah lama yang muncul saat regresi

Jalan pertama: `t02_eight_identical_requests_have_one_effect` gagal (`409 ATTEMPT_QUEUED`). Dua pesan lanjutan kembar: yang satu membuat instruksi di antara pengecekan ulangan dan pembacaan sesi milik kembarannya. Kembarannya lalu ditolak untuk instruksinya sendiri. Tidak ada eksekusi ganda. Kodenya sama dengan baseline. Uji pasti `t02_a_twin_created_in_between_is_answered_as_itself` (jeda hanya di build debug) gagal lebih dulu, lalu lulus sesudah `post_message` mengecek jawaban ulangan sekali lagi sebelum menolak.

Skrip `dock.cjs` (3.2) dan `integrate.cjs` (3.3) disesuaikan dengan tombol dan arti baru "Coba lagi".

Empat uji `resources.rs` disesuaikan: field `elsewhere`, dan akun lain kini membaca nol, bukan jumlah milik akun lain.

## 7. Risiko yang tersisa

| Risiko | Penentu |
|---|---|
| `position` antrean masih menghitung entri akun lain (kontrak E04.03) | Aris |
| Belum dibuktikan pada penyedia asli bahwa OpenCode 2.5.1 benar memakai kunci folder | operator, sebelum mengisi `AHQ_INDEPENDENT_WORKSPACES` |
| M3 dan M7 | engineering |
| `slots.elsewhere` memberi tahu bahwa ada pekerjaan lain (tanpa jumlah) | diterima sebagai informasi kapasitas bersama |
| Semua akun berbagi satu login penyedia: satu akun dapat menghabiskan jatah bersama | Aris |

`AHQ_INDEPENDENT_WORKSPACES` tidak diisi di host. Konfigurasi host tidak diubah.

## 8. Kesiapan E05.06 Multi-Agent Workspace

Dua residual Batch 3 ditutup di backend. Panel Multi-Agent bisa memakai API yang sama tanpa penyaringan tambahan di frontend. Yang perlu diputuskan lebih dulu hanya `position` antrean, bila panel akan menampilkannya.
