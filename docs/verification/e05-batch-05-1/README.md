# E05 Batch 5.1: Pengamanan Autentikasi dan Sesi

Baseline: `e05/living-office-realtime`, HEAD `9d37825`. Status: selesai di ruang kerja, **belum commit, push, merge, atau deploy**. Batch 5.2 tidak dimulai.

## Ringkasan

| Hal | Hasil |
|---|---|
| Cacat logout (tampilan, kegagalan database, CSRF) | Diperbaiki, terbukti sebelum dan sesudah |
| Dua tab dengan akun berbeda | Diperbaiki |
| WebSocket sesi tetap terbuka sesudah logout | Diperbaiki |
| Uji browser Batch 5.1 | Baseline 27/37, sesudah 40/40 |
| Uji backend | 422 lulus di 29 suite, ditambah 15 uji historis `r3_http`; 0 tidak lulus |
| Uji frontend | `tsc` bersih, 311/311, build berhasil |
| Regresi browser | 15 rangkaian; satu skenario tidak lulus, cacat lama |
| Review independen | Temuan F1–F9 dan N1–N4 diperbaiki |

## 1. Akar masalah

| Cacat | Akar masalah |
|---|---|
| Halaman login tampil padahal logout gagal | Frontend membuang sesi lokal tanpa membaca jawaban server |
| Server menyatakan berhasil padahal pencabutan gagal | Hasil `revoke_session_by_hash` diabaikan, cookie tetap dihapus |
| Logout tanpa CSRF diterima (HTTP 200) | `logout_handler` tidak memanggil pemeriksaan CSRF |
| `/ws` tetap mengirim sesudah logout | Login hanya diperiksa saat WebSocket dibuka |
| Tab lama bertindak atas nama akun baru | Cookie dipakai bersama semua tab, permintaan tidak menyebut akun yang ditampilkan |
| Jawaban terlambat diterapkan | Tidak ada penanda pergantian akun di klien API |

## 2. Perubahan kontrak autentikasi

| Kontrak | Perilaku |
|---|---|
| `POST /auth/logout` | Wajib header CSRF dan origin yang benar, selain itu 403 `CSRF_FAILED` |
| Logout berhasil | 200 `logged_out:true` hanya bila pencabutan sudah tersimpan, cookie dihapus |
| Pencabutan gagal disimpan | 503 `LOGOUT_UNCONFIRMED`, cookie dipertahankan agar bisa diulang |
| Token yang pencabutannya belum tersimpan | Ditolak proses ini: 401 `LOGOUT_UNCONFIRMED` |
| Login sudah berakhir sebelumnya | 200 `logged_out:true`, tanpa `Set-Cookie` (cookie yang lebih baru tidak terhapus) |
| Header `x-ahq-principal` | Akun yang ditampilkan halaman. Berbeda dengan cookie: 409 `IDENTITY_CHANGED` |
| WebSocket `?principal=` | Aturan sama untuk `/ws` dan `/ws/workspace` |
| `POST /auth/login` | Mencabut login lama akun itu dan cookie yang digantikan. Gagal mencabut: 503, tidak masuk |

Perilaku yang berubah: `/ws` kini tertutup bila login tidak bisa dibaca dari database. Gangguan database singkat memutus keluaran langsung, lalu browser menyambung ulang.

Daftar penolakan sementara ada di memori proses (paling banyak 4096, berlaku 24 jam). Bila server dinyalakan ulang sebelum pencabutan tersimpan, token itu berlaku lagi sampai logout diulang.

## 3. Logout di browser

- Tampilan akun dibuang seketika, sebelum server menjawab.
- Selama belum terkonfirmasi, halaman login menampilkan pemberitahuan dan tombol "Coba keluar lagi".
- Tanda tertunda (`ahq.logout-pending.v1`) hanya berisi nama akun. Tidak ada token di penyimpanan browser.
- Pemuatan ulang tidak masuk kembali selama tanda itu ada.
- Login dan logout berjalan bergiliran lewat Web Locks, dengan batas waktu 15 detik.

## 4. Sinkronisasi antar-tab

- `BroadcastChannel` `ahq.auth` hanya mengirim kata `logout`, `logged-out`, atau `login`.
- Identitas selalu ditanyakan ke server (`/me`). Sinyal hanya pemicu.
- Tab juga memeriksa saat mendapat fokus, dan saat server menjawab 401, `IDENTITY_CHANGED`, atau `REVOKED`.
- Ganti akun memasang ulang seluruh aplikasi, sehingga state lama hilang.
- Jawaban API dari akun sebelumnya dibuang (`STALE_IDENTITY`).
- Draf dan sesi yang dibuka akun sebelumnya di tab dihapus. Nama tab yang terbuka dipertahankan. Layout Multi-Agent tetap tersimpan per akun.
- Notifikasi desktop milik akun sebelumnya ditutup.

## 5. Pencabutan subscription

- `/ws` dan `/ws/workspace` memakai satu pemeriksa (`LoginWatch`) sebelum setiap frame.
- Pengakhiran oleh proses ini (logout, login baru, pencabutan akun) berlaku seketika.
- Kedaluwarsa diperiksa lokal pada waktunya.
- Perubahan langsung di database terlihat paling lambat 2 detik, pada frame berikutnya.
- `/ws` juga memeriksa hak baca dan revisi izin eksekusi, serta membaca penutupan dari browser.
- Database dibaca paling sering sekali per 2 detik per stream. Sebelumnya stream workspace membaca tiap frame.

## 6. Logout bukan penghentian agen

Logout hanya mengakhiri login. Proses agen, antrean, reservasi workspace, dan sesi native tidak disentuh. Sesudah login ulang, sesi masih berjalan dengan satu attempt (uji backend dan browser, T15–T16).

## 7. Matriks T01–T18

Baseline = kode HEAD `9d37825`. "Server" = `backend/tests/auth_session.rs`, "Browser" = `tests/session.cjs`.

| ID | Skenario | Bukti | Baseline | Sesudah |
|---|---|---|---|---|
| T01 | Logout normal | Server, Browser | Server gagal (stream tetap terbuka) | Lulus |
| T02 | Logout tanpa CSRF | Server, Browser | Gagal (HTTP 200) | Lulus |
| T03 | Database tidak tersedia | Server, Browser | Gagal | Lulus |
| T04 | Koneksi terputus | Browser | Gagal | Lulus |
| T05 | Tab B masih terbuka | Browser | Tidak dinilai terpisah | Lulus |
| T06 | Login akun berbeda | Browser | Skenario tidak selesai | Lulus |
| T07 | Respons lama | Browser, unit frontend | Skenario tidak selesai | Lulus |
| T08 | WebSocket sesi saat logout | Server, Browser | Gagal | Lulus |
| T09 | WebSocket workspace saat logout | Server, Browser | Lihat catatan | Lulus |
| T10 | Sesi kedaluwarsa | Server, Browser | Server gagal | Lulus |
| T11 | Akun dicabut | Server, Browser | Server gagal | Lulus |
| T12 | Hak workspace dicabut | Server | Server gagal | Lulus, dengan batasan di bawah |
| T13 | Draf dan layout tidak tercampur | Browser, unit frontend | Tidak dinilai terpisah | Lulus |
| T14 | Perintah tab lama | Server, Browser | Gagal | Lulus |
| T15 | Agen tetap berjalan | Server, Browser | Lulus | Lulus |
| T16 | Login ulang dan pemulihan | Server, Browser | Lulus | Lulus |
| T17 | Multi-Agent saat akun berubah | Browser | Skenario tidak selesai | Lulus |
| T18 | Tidak ada data privat sesudah pencabutan | Server, Browser | Server gagal | Lulus |

Catatan:

- T12: aplikasi belum punya operasi untuk mencabut hak workspace atau grant saja. Yang diuji: pencabutan akun pembaca yang sudah diberi grant, ditambah pemeriksaan kepemilikan dan revisi izin.
- Di baseline, cookie dihapus walau pencabutan gagal. Hasil "server menolak" di browser baseline karena itu menyesatkan. Bukti yang sah adalah uji backend.
- Baseline uji backend: 10 uji awal gagal semua. Sesudah uji diperbaiki, T15–T16 lulus juga di baseline, sesuai harapan.

## 8. Review independen

Satu agen pemeriksa terpisah, dua putaran.

| Temuan | Isi singkat | Status |
|---|---|---|
| F1 | Logout terlambat menghapus cookie baru | Diperbaiki, uji |
| F2 | Tanda yang tidak tersimpan menyembunyikan kegagalan atau berputar | Diperbaiki, uji |
| F3 | Draf akun lama tertinggal di tab | Diperbaiki, uji |
| F4 | Pemeriksaan identitas terbuang | Diperbaiki |
| F5 | Logout tab basi mengganggu akun baru | Diperbaiki |
| F6 | Percobaan ulang tanpa nama akun | Diperbaiki |
| F7 | Celah jawaban terlambat | Diperbaiki |
| F8 | Logout tanpa login memaksa baca ulang database | Diperbaiki |
| F9 | Tanpa batas waktu | Diperbaiki |
| N1 | Dua tab berputar tanpa henti | Diperbaiki, uji |
| N2 | Logout antrean mengakhiri login baru | Diperbaiki, uji |
| N3 | `sessionStorage` penuh menghalangi masuk | Diperbaiki |
| N4 | Sinyal terlambat menghapus tanda yang lebih baru | Diperbaiki, uji |

Pemeriksa tidak menemukan jalan membaca atau bertindak lintas akun. **Perbaikan N1–N4, dan perbaikan tab di bagian 9, tidak diperiksa ulang oleh pemeriksa.**

Sisa yang diterima:

- Celah beberapa milidetik antara pemeriksaan dan pengiriman.
- Tanpa `navigator.locks` (HTTP biasa selain localhost), urutan login dan logout hanya terjamin dalam satu tab.
- Bila server mati, percobaan logout beberapa tab antre masing-masing sampai 15 detik.

## 9. Regresi dan performa

Build akhir, biner akhir.

| Rangkaian | Lulus | Tidak lulus |
|---|---|---|
| Office: office, hud, account, edges, labels, a11y | 141 | 0 |
| Comms | 70 | 0 |
| Control Dock: dock, integrate | 86 | 0 |
| Multi-Agent 4.1 | 75 | 1 |
| Multi-Agent 4.2 | 125 | 0 |
| control, guard, finalwalk | 92 | 0 |
| loop | 0 di atas batas permintaan | 0 |

Satu yang tidak lulus: skenario `responsive` di uji Multi 4.1. Ia gagal sama persis pada tampilan Batch 4.3; versi 4.2 dari uji yang sama lulus.

Beban 60 detik, tampilan Multi dengan satu sesi berjalan, dibanding kode Batch 4.3 di mesin yang sama:

| Ukuran | Batch 4.3 | Batch 5.1 |
|---|---|---|
| Permintaan HTTP | 10 | 10 |
| WebSocket dibuka / dibuka ulang | 3 / 0 | 3 / 0 |
| Frame diterima | 211 | 209 |
| CPU Control Plane | 1080 ms | 1090 ms |
| CPU database | 9460 ms | 9630 ms |

Satu kali pengukuran per sisi, jadi selisih di bawah 2% tidak bermakna.

Satu regresi ditemukan di sini dan diperbaiki: saat akun berganti lewat muat ulang, pilihan tab ikut terbuang, sehingga tampilan Multi kembali ke Office. Skenario `keeping` di uji Multi 4.1 dan 4.2 menangkapnya.

## 10. Perubahan pada uji lama

Alamat WebSocket kini membawa `?principal=`. Pola tiruan di lima berkas bantu uji lama diubah dari `**/api/ws/workspace` menjadi `**/api/ws/workspace*`. Isi pemeriksaannya tidak diubah.

## 11. Bukti

- `screenshots/05-logout-unconfirmed.png`: logout gagal.
- `screenshots/07-logout-offline.png`: logout saat offline.
- `screenshots/06-logout-confirmed-after-retry.png`: selesai sesudah diulang.
- `screenshots/01-tab-a-before.png`, `02-tab-b-before.png`, `08-tab-a-now-eve.png`: pergantian akun tanpa data owner.
- `screenshots/09-revoked.png`: akun dicabut.
- `logs/` dan `logs/regresi/`: keluaran uji sebelum dan sesudah (berkas `*.log` diabaikan git; bila di-commit pakai `git add -f`).
- `tests/session.cjs`, `tests/load.cjs`.

## 12. Kesiapan menuju Batch 5.2

Dasar autentikasi untuk Terminal Viewer hanya-baca (opsi D) sudah tersedia:

- Stream baru dapat memakai `LoginWatch` dan `?principal=`.
- Frontend sudah menutup stream dan membuang jawaban lama saat akun berganti.

Yang masih harus diputuskan atau dikerjakan di 5.2:

- Hak baca terminal per sesi. Belum ada operasi mencabut grant saja (batasan T12).
- Pewarisan kata sandi OpenCode belum diuji, sesuai direktif.
- xterm.js belum dipasang. PTY tidak dibuka ke browser.

Papan PM Dashboard tidak diperbarui: tidak ada tiket, dan kredensial papan tidak boleh dibaca agen.
