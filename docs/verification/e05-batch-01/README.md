# E05 Batch 1 — laporan (E05.02, E05.04, pemilik terakhir)

Baseline `40700dd`, branch lokal `e05/living-office-realtime`. Belum di-commit, di-push, di-merge atau di-deploy.

## 1. Keadaan bersama (E05.02)

- Server adalah satu-satunya sumber. Aliran `GET /ws/workspace` per akun mengirim snapshot, lalu delta bernomor.
- Office, Communication, Multi-Agent dan HUD membaca keadaan yang sama (`src/lib/workspaceStream.ts`).
- Nomor yang loncat membuat browser menyambung ulang dan mengambil snapshot baru. Tidak ada replay.
- Ringkasan sesi tidak memuat transkrip. Detail diambil hanya untuk sesi yang tampil.
- Daftar sesi berhalaman (`?limit=&before=`). Hitungan HUD selalu atas seluruh sesi.
- Sesudah muat ulang, mode, sesi terpilih, lantai dan panel kembali (hanya ID di `sessionStorage`).

## 2. Perhatian real-time (E05.04)

- Perhatian baru dan keputusan didorong lewat aliran yang sama. Polling hanya cadangan saat aliran putus.
- Item Needs You: agen, sesi, jenis, alasan, waktu, keadaan, dan aksi yang sah menurut server.
- "Sudah saya lihat" tidak menjawab izin. Klik ganda menghasilkan satu keputusan.
- Saat aliran putus HUD menampilkan "DATA LAMA" dan pengguna tetap login.

## 3. Perubahan HUD

- Chip hitungan "kerja / antre / gangguan" (mulai lebar 1280).
- Supaya muat satu baris, **ada perubahan tampilan**:
  - label panjang (Communication, Multi-Agent, BACKEND OK) baru muncul mulai 1800 piksel;
  - label Tasks, Approvals dan View mulai 1440 piksel;
  - chip hitungan dua baris di bawah 1800 piksel.
- Tasks dan Approvals menampilkan "belum tersedia" karena belum ada datanya.
- Uji `tests/hud.cjs`: 8 lebar (390–1920) × 4 keadaan, tidak ada tombol terpotong atau tanpa nama (`logs/hud.log`).
- Jarak sisa paling sempit 13 piksel (lebar 1280, angka besar).

## 4. Notifikasi lokal

- Diminta hanya lewat klik pengguna. Ada bisukan suara.
- Satu item diumumkan sekali, juga sesudah muat ulang. Item yang dibuka lagi diumumkan lagi.
- Teks hanya jenis dan nama workspace, tanpa perintah atau alasan.
- **Bukti:** panggilan Notification API di Chrome asli tanpa layar; "tab tersembunyi" disimulasikan.
- **NOT RUN:** notifikasi sistem operasi di macOS, Windows maupun Linux.

## 5. Pemilik terakhir

- Pencabutan pemilik terakhir yang bisa login ditolak (409 `LAST_OWNER`), atomik (skema v16).
- Pemilik: `AHQ_INITIAL_OWNER_PRINCIPAL` dan `AHQ_OWNER_PRINCIPALS`. Token kedaluwarsa tidak dihitung.
- Operasi penurunan peran tidak ada di produk, jadi hanya pencabutan yang dijaga.

## 6. Hasil T01–T27

| Uji | Hasil | Bukti |
|---|---|---|
| T01, T03, T04 | lulus | walkthrough (tiga mode, satu sesi, tanpa spawn baru) |
| T02 | lulus | `workspaceStream.test.ts`, `workspace_stream.rs` |
| T05 | lulus | walkthrough langkah 14 |
| T06, T07, T09 | lulus | `workspaceStream.test.ts` |
| T08 | lulus | `workspace_stream.rs`, walkthrough (Control Plane dimatikan) |
| T10 | lulus | walkthrough (workspace kosong) |
| T11, T12 | lulus | `workspace_stream.rs`, walkthrough |
| T13 | lulus | `attention.rs` t03 (dua uji) |
| T14, T15, T16, T17 | lulus | walkthrough |
| T18 | lulus | walkthrough, `attention.rs` t13–t15 |
| T19, T20, T21 | lulus (tingkat browser) | `notify.test.ts`, walkthrough |
| T22 | lulus | `attention.rs` t08/t19, `workspace_stream.rs` |
| T23, T24 | lulus | `revocation.rs` |
| T25, T26 | lulus | `workspace_stream.rs`, `logs/perf-250.log` |
| T27 | lulus, lihat catatan kuota | regresi penuh |

## 7. Walkthrough OpenCode 2.5.1 asli

25 dari 25 cek lulus pada sumber akhir (`logs/walkthrough.log`).

Cacat yang ditemukan walkthrough dan gambar, lalu diperbaiki:

- Control Plane mati sebentar membuat pengguna terlempar ke halaman login.
- HUD meluber di 1280 dan 1440: tombol View dan akun tidak terlihat.

Screenshot (`screenshots/`, 1440×900 dan 1280×800): 01 Office sebelum, 02 saat perhatian, 03 Needs You, 04 Communication dengan kartu izin, 05 sesudah dijawab, 06 Multi-Agent, 07 sambung ulang, 08 kegagalan.

## 8. G22 sebelum dan sesudah

Sesudah: biner rilis, 290 sesi fixture, kontainer 4 CPU / 6 GB, mesin bersama. Sebelum: angka E04 (241 sesi).

| Ukuran (p95) | Sebelum | Sesudah | Target |
|---|---|---|---|
| Daftar sesi penuh | 587 ms | 81 ms | ≤300 ms |
| Perhatian tercatat → tampil | 2.352 ms | 106 ms | ≤300 ms |
| Keputusan terkonfirmasi → tampil | — | 181 ms | ≤500 ms |
| Klik keputusan → hilang (termasuk runtime) | 2.991 ms | 526 ms | — |
| Ganti mode | — | 115 ms | — |
| Sambung ulang aliran (termasuk jeda 250 ms) | — | 328 ms | — |

| Diam (CPU % satu inti / RSS MB) | Sebelum | Sesudah, 1 browser | Sesudah, tanpa browser |
|---|---|---|---|
| SurrealDB | 0,23 / 92 | 2,86 / 179 | 0,36 / 165 |
| Control Plane | 0,03 / 27 | 1,34 / 59 | 0,10 / 59 |
| Executor | 0,02 / 4 | 0,08 / 13 | 0,10 / 13 |

Browser: heap 4,5 → 8,1 MB, simpul DOM 550 → 4.230.

## 9. Review terpisah

Pemeriksa terpisah menemukan 2 cacat tinggi, 6 sedang dan 5 rendah.

- Tinggi: akun yang dicabut tidak keluar di browser; data akun lama bisa terlihat oleh akun berikutnya di tab yang sama. Keduanya diperbaiki.
- Semua sedang dan rendah diperbaiki, kecuali satu rendah: klien non-web yang memegang cookie sama masih menerima aliran paling lama 5 detik sesudah logout.
- Perbaikan "pencabutan tersimpan tetapi belum diberlakukan" tidak punya uji otomatis (belum ada cara menyuntik galat database).

## 10. Regresi

- Backend: 378 uji. Satu putaran penuh: 377 lulus, 1 gagal (`quota t05_t13`, di bawah beban). Berkas kuota diulang 4 kali: 64/64.
- Uji kuota itu membaca batas penyedia segera sesudah sesi "failed"; kegagalannya tidak tetap dan belum diperbaiki.
- Frontend: 169/169. `tsc`, build, `cargo fmt --check`, `git diff --check` bersih.
- Clippy: peringatan lama masih ada. Satu peringatan baru (di uji) sudah dibetulkan.

## 11. Sisa dan batas

- Karakter agen native belum digambar di ruang Development; hanya hitungan dan sorotan (perilaku lama, E05.03).
- Lencana "LIVE" di panel sesi tetap tampil untuk sesi selesai atau data lama (label lama).
- Notifikasi hanya muncul bila tab tersembunyi saat item tiba.
- Dengan browser terbuka CPU diam naik (server memeriksa tiap 2 detik).
- Daftar sesi di browser belum divirtualisasi.
- Chip hitungan tidak tampil di bawah lebar 1280.
- HUD pernah sekali memotong tombol akun di 1440 saat mesin sangat sibuk; tidak terulang pada 5 putaran berikutnya, sebabnya belum diketahui.
- Papan PM Dashboard tidak diperbarui: belum ada tiket projek ini.

## 12. Penutupan Batch 1 (sesudah review PM)

Bagian ini menggantikan butir §10 tentang uji kuota.

### Uji `quota t05_t13`: balapan di produk, bukan di uji

- Direproduksi di bawah beban berat. Antrean ketiga berjalan mendahului antrean kedua.
- Sebab: satu putaran penjadwal membaca jam ulang untuk tiap antrean. Bila jeda penyedia habis di antara dua antrean, urutan terlanggar.
- Perbaikan: satu waktu untuk seluruh putaran (`queue_api.rs`).
- Uji deterministik `a_hold_ending_during_a_round_keeps_the_order` merah sebelum perbaikan. Jeda sisipannya hanya ada di build debug.
- Sesudah perbaikan, uji lama di bawah beban: 48 dari 48 lulus. Assertion dan timeout tidak diubah.

### Uji regresi tambahan

| Kebutuhan | Uji | Perbaikan produk |
|---|---|---|
| Pencabutan tersimpan tetapi belum diberlakukan | `revocation.rs` `a_stored_revocation_is_enforced_without_being_told` | server membaca pencabutan tersimpan saat login, saat token dipakai, dan di tiap putaran penjadwal |
| Stream aktif sesudah logout | `workspace_stream.rs` `nothing_is_sent_after_a_logout` | login diperiksa sebelum tiap frame |
| Pergantian akun satu tab, pembersihan data | `tests/account.cjs`, `tests/forgetAccount.test.ts` | status tampilan dan riwayat notifikasi dihapus |

Instruksi yang belum terjawab (pengaman E04, berisi teks) dihapus saat logout atau saat akun lain masuk. Bila login hanya kedaluwarsa, ia disimpan untuk akun yang sama.

### Regresi pada revisi penutupan

- Backend 381/381 (`logs/regresi-backend.log`). Frontend 172/172. `tsc` dan `cargo fmt` bersih; peringatan clippy hanya yang lama.
- HUD 32 kombinasi lulus. Uji akun 5/5.
- Walkthrough **OpenCode asli** pada revisi ini: langkah 1–14 lulus, lalu berhenti. Kuota rute gratis habis (`provider.free-limit`), di semua model gratis (`logs/walkthrough.log`).
- Walkthrough yang sama dengan **runtime tiruan**: 25/25 (`logs/walkthrough-fake.log`). Ini memeriksa alur produk, bukan OpenCode.
- Walkthrough asli 25/25 ada pada revisi sebelum penutupan.
