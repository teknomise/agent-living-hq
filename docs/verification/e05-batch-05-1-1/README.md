# E05 Batch 5.1.1: Penutupan Keamanan Autentikasi

Baseline: `e05/living-office-realtime`, `9d37825`, ditambah perubahan Batch 5.1 yang belum di-commit. Terminal Viewer tidak dimulai.

## Ringkasan

| Hal | Hasil |
|---|---|
| Logout tertunda hilang saat restart | Diperbaiki: dicatat di berkas sebelum database ditanya |
| Pencabutan hak workspace | Ditegakkan. Model hanya punya satu pemilik per workspace (bagian 3) |
| Review independen | 2 pemblokir dan temuan lain; lihat bagian 4 |
| Backend | 442 lulus di 29 suite, ditambah 15 uji historis; 0 tidak lulus |
| Frontend | `tsc` bersih, 319/319, build berhasil |
| Rust | `fmt --check` bersih, `clippy` tanpa peringatan pada berkas yang diubah |
| Regresi browser | Semua set lulus; satu kegagalan lama pada `responsive` Multi 4.1 |

## 1. Mekanisme pencabutan login

Penyimpanan yang sudah ada dievaluasi dulu. Database adalah satu-satunya penyimpanan durable milik Control Plane, dan justru ia yang gagal pada kasus ini. Karena itu ditambah satu berkas kecil, tanpa komponen atau dependensi baru.

Urutan satu logout (`backend/src/logout_hold.rs`):

1. CSRF diperiksa.
2. Hash token ditulis ke berkas (`fsync`, lalu `rename`) **sebelum** database ditanya.
3. Database ditanya. Cookie yang tidak mengakhiri apa pun ditarik lagi dari catatan.
4. Login ditolak seketika, lalu pencabutan ditulis ke database.
5. Berhasil: catatan dihapus, cookie dihapus, jawaban 200.
6. Gagal: 503 `LOGOUT_UNCONFIRMED` dengan `held`. Server menawarkan ulang ke database tiap 2 detik.

Logout berjalan di task sendiri, jadi tetap selesai walau browser pergi. Berkas hanya berisi hash SHA-256 dan batas waktu, bukan token.

Lokasi: `AHQ_STATE_DIR`, jika tidak ada `$XDG_STATE_HOME/agent-hq`, jika tidak ada `$HOME/.local/state/agent-hq`. Satu berkas per namespace dan database.

### Perilaku saat gagal

| Keadaan | Jawaban | Sesudah restart |
|---|---|---|
| Database menyimpan pencabutan | 200 | Tetap keluar |
| Database gagal menulis, berkas bisa ditulis | 503, `held: true` | Tetap ditolak; database menyusul saat pulih |
| Server mati sebelum database menjawab | Tidak ada jawaban | Tetap ditolak |
| Berkas tidak bisa ditulis, database gagal | 503, `held: false` | **Login itu berlaku lagi** |
| Seluruh penyimpanan tidak tersedia | Tidak pernah 200 | Sesuai dua baris di atas |
| Catatan rusak | Server tetap mulai | Semua login lama ditolak |
| Catatan ada tetapi tidak bisa dibaca | Server menolak mulai | |

Halaman login membedakan tiga keadaan: permintaan mungkin belum sampai, sudah diterima dan dijaga, atau sudah diterima tetapi hanya di memori.

### Kapasitas dan batas waktu

- Daftar login yang dikenal proses dan daftar cookie tak dikenal terpisah, masing-masing 4096.
- Daftar login dikenal penuh: semua login yang terbit sampai saat itu ditolak, lalu dicabut di database. Tidak ada entri yang dibuang diam-diam.
- Daftar cookie tak dikenal penuh: tidak ada login lain yang terdampak. Jawabannya 503 `JOURNAL_UNAVAILABLE`.
- Entri disimpan selama umur login, 24 jam. Sesudah itu token sudah kedaluwarsa sendiri.

### Batas jaminan

- Perlindungan mulai sejak catatan tertulis. Permintaan yang tidak pernah sampai tidak dilindungi.
- Berkas hilang, disk rusak, atau Control Plane kedua di mesin lain: catatan tidak ikut.
- Proses dengan akun OS yang sama dapat mengubah berkas itu. Di `deploy/`, server dan executor memakai akun yang sama.
- **Unit server di `deploy/` memakai `ProtectHome=yes`.** Tanpa `AHQ_STATE_DIR` (misalnya `/var/lib/agent-hq/cp`), hasilnya `held: false`. Konfigurasi itu tidak saya ubah.
- Nama berkas tidak memuat alamat database.
- Jam server yang melompat menggeser batas waktu.

## 2. Validasi identitas WebSocket

Parameter `principal` hanya menyatakan akun yang ditampilkan halaman. Identitas selalu dari cookie atau token. Uji: tanpa login tetap ditolak, cookie akun lain dengan `principal=owner` ditolak, tanpa parameter server memakai identitas cookie.

## 3. Pencabutan hak workspace

**Model saat ini tidak mendukung pencabutan grant individual.** Tidak ada grant workspace per pengguna: satu workspace punya satu pemilik. "Hak dicabut" berarti workspace itu menjadi milik akun lain. Sebelum batch ini, sesi yang sudah ada tetap bisa dibaca dan diperintah oleh akun lama.

Aturan yang ditegakkan sekarang: sesi hanya boleh diakses pemiliknya selama workspace-nya bukan milik akun lain. Berlaku pada baca sesi, daftar, stream workspace, stream eksekusi (termasuk grant baca), attention, pertanyaan kuota, pencarian permintaan, pengulangan permintaan pembuatan, dan semua aksi. Perubahan di database terlihat paling lambat 2 detik.

Workspace yang barisnya **dihapus** sengaja tidak ditutup: riwayatnya tetap bisa dibaca (uji E04 yang sudah ada).

Usulan minimum bila akses bersama diperlukan: tabel `workspace_access(principal, workspace_id)` dan satu operasi admin untuk memberi dan mencabut, memakai pemeriksaan yang sama. Belum dikerjakan.

Tidak ada API untuk mengalihkan pemilik. Uji mengubah baris database.

## 4. Review independen

Satu pemeriksa terpisah: satu review, lalu satu verifikasi atas temuannya sendiri. N1 dan N2 tidak ditemukan cacat di jalur normal.

| Temuan | Isi | Status |
|---|---|---|
| B1 (pemblokir) | Logout tanpa login bisa memicu penolakan semua akun | Ditutup, uji |
| B2 (pemblokir) | Mengulang permintaan buat sesi mengembalikan isi workspace yang dicabut | Ditutup, uji |
| S1 | Browser pergi, logout tidak berlaku | Ditutup, uji |
| S2, R2 | Sisa sesi workspace tetap di layar | Ditutup, uji |
| S3 | Pertanyaan kuota tersembunyi | Ditutup, uji |
| S5, R4 | Draf akun lama bertahan | Ditutup, uji |
| Catatan 1, R5 | Jawaban `held` atau penolakan diklaim keliru | Ditutup, uji |
| Catatan 4, R3 | Jawaban terlambat mengeluarkan login baru | Ditutup, uji |
| Catatan 5 | Pemberitahuan hilang oleh sinyal terlambat | Ditutup, uji |
| R1 | Penulisan berkas menahan thread server | Ditutup, uji |
| S4 | Lihat residual | **Butuh keputusan PO** |

**Perbaikan R1–R5 tidak diperiksa ulang oleh pemeriksa.**

Uji browser penutupan juga menemukan satu cacat di luar review: saat akun berganti tanpa muat ulang, pilihan tab masih terbuang. Sudah diperbaiki.

## 5. Matriks T01–T12

"Server" = `backend/tests/auth_session.rs`, "Browser" = `tests/closing.cjs`.

| ID | Skenario | Bukti | Sebelum batch ini | Sesudah |
|---|---|---|---|---|
| T01 | Logout lalu restart | Server | Lulus | Lulus |
| T02 | Logout diterima, database gagal | Server, Browser | Tidak durable | Lulus |
| T03 | Restart sebelum tersimpan | Server | Token aktif lagi (HTTP 200) | Lulus |
| T04 | Database pulih | Server, Browser | Tidak ada penyusulan | Lulus |
| T05 | Login lama tidak aktif lagi | Server, Browser | Aktif lagi | Lulus |
| T06 | Login pengguna lain valid | Server, Browser | Lulus | Lulus |
| T07 | Daftar penuh | Server, unit | Entri tertua dibuang | Lulus |
| T08 | A dicabut, B aktif | Server, Browser | A tetap terbuka | Lulus |
| T09 | Stream A terputus | Server, Browser | Tetap mengalir | Lulus |
| T10 | Aksi ke A ditolak | Server, Browser | Diterima | Lulus |
| T11 | Dua tab ganti akun tanpa logout berulang | Browser | Tab terbuang | Lulus |
| T12 | Agen dan antrean jalan sesudah logout | Server | Lulus | Lulus |

Catatan T09: stream workspace adalah satu stream per akun. Ia tetap hidup untuk B, dan mengirim ulang gambaran penuh tanpa A. Stream eksekusi milik A ditutup.

## 6. Regresi

Dijalankan pada build akhir. Log ada di `logs/regresi/`.

| Set | Lulus | Tidak lulus |
|---|---|---|
| Office, HUD, Account, Edges, Labels, A11y | 57, 40, 5, 8, 25, 6 | 0 |
| Comms | 70 | 0 |
| Multi 4.1 | 75 | 1 (`responsive`) |
| Multi 4.2 | 125 | 0 |
| Control Dock | 58 | 0 |
| Integrate, Control | 28, 52 | 0 |
| Loop | 0 melewati batas | 0 |
| Guard, Final walk | 20, 20 | 0 |
| Autentikasi 5.1, Penutupan 5.1.1 | 40, 28 | 0 |

Beban 60 detik: 10 permintaan, 3 socket, 0 dibuka ulang, 208 frame, CPU Control Plane 1080 ms, database 10020 ms. Baseline Batch 4.3: 10, 3, 0, 211, 1080 ms, 9460 ms.

Satu run sebelumnya menemukan dua kegagalan:

- `guard` G8: 28 pembacaan dalam 45 detik. Penyebabnya pengulangan baca dari perbaikan R2. Pengulangan dibatasi; hasil akhir 15.
- `integrate`, kasus stop belum terverifikasi: tidak lulus sekali, lalu 28/28 pada dua run berikutnya. Penyebabnya belum dipastikan.

Skenario `responsive` uji Multi 4.1 tidak lulus, sama seperti pada tampilan Batch 4.3. Ia mencari tombol "Izinkan sekali" di panel, padahal sejak 4.2 tombolnya "Baca & putuskan". Ia berhenti pada lebar pertama. Versi 4.2 menjalankan pemeriksaan yang sama pada enam lebar dan lulus. Residual uji basi, tidak terkait autentikasi. Tidak ada assertion yang dilemahkan.

## 7. Risiko tersisa

- **S4:** pekerjaan yang sedang berjalan di workspace yang dialihkan tidak bisa dihentikan lewat aplikasi, baik oleh pemilik lama maupun baru. Bila ia menunggu izin, slot dan reservasi workspace tertahan. Pilihan: izinkan pemilik lama hanya membatalkan, atau batalkan otomatis saat pemilik berganti. Saat ini tidak ada API pengalihan, jadi hanya terjadi lewat perubahan database.
- Batas jaminan di bagian 1.
- Bila penyimpanan izin gagal sesudah eksekusi dimulai, stream eksekusi itu belum terikat ke workspace sampai perintahnya diselesaikan.
- Urutan login dan logout lintas tab bergantung pada `navigator.locks` (HTTPS atau localhost).
- Banjir permintaan logout tanpa login tetap memakan disk dan memori, seperti banjir permintaan lain. Server secara bawaan hanya mendengar di loopback.

## 8. Kesiapan menuju Batch 5.2

Terminal hanya-baca dapat memakai `LoginWatch` dengan ikatan eksekusi, sehingga logout dan pengalihan workspace menutup streamnya. Yang perlu diputuskan sebelum 5.2: S4, dan apakah akses workspace bersama diperlukan.

Papan PM Dashboard tidak diperbarui: tidak ada tiket, dan kredensial papan tidak boleh dibaca agen.
