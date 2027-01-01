# E05 Batch 4.2 — Monitoring dan kendali independen di Multi

Baseline Git `b37f4f8`. Perubahan Batch 4.1 dan 4.2 ada di working tree. Belum di-commit, belum di-push.
Backend tidak diubah, jadi uji cargo tidak dijalankan ulang.

## 1. Yang berubah

- **Grid**: kartu izin ringkas (jenis tindakan, sasaran, ringkasan). "Baca & putuskan" membuka perintah atau diff
  lengkap dalam satu jendela dengan satu scroll. "Izinkan sekali" langsung hanya bila seluruh isi sudah terlihat.
- **Focus**: panel samping berisi nama, avatar, workspace, pekerjaan, aktivitas terbaru, status, waktu perubahan
  dan penanda perhatian. Tidak ada potongan Markdown mentah.
- **Mobile**: bar akun dan workspace dipadatkan; info sekunder ada di "Akun & detail".
- **Kendali per panel**: status kirim dan galat terpisah per sesi. Keputusan izin hanya dikirim bila
  permintaannya masih ada pada sesi itu.
- **Perhatian**: penanda di panel samping dan mobile, tombol "N perlu Anda di luar panel". Popover Needs You
  tidak lagi menawarkan "Izinkan sekali", karena isinya tidak terbaca di sana.

## 2. Monitoring

- Satu koneksi workspace dan paling banyak satu stream transkrip (sesi yang sedang berjalan). Label LIVE hanya
  di panel yang menerima stream itu. Panel lain memakai pembaruan status dan detail yang diambil saat berubah.
- Tidak ada polling baru.

### Cacat lama yang ditemukan dan diperbaiki

Satu sesi berjalan memicu **141 permintaan per 10 detik** di Comms dan Multi (ada sejak 4.1 atau sebelumnya).
Server menaikkan `registry_rev` setiap kali detail dibaca, dan browser mengambil detail setiap `registry_rev`
naik. Sekarang selama attempt belum selesai `registry_rev` diabaikan; keluaran baru dikenali dari
`event_cursor`. Hasil: **1 permintaan per 10 detik** (`test-loop-before.log`, `test-loop-after.log`).

Perbaikan urutan jawaban yang saya buat lebih dulu di batch ini sempat membuat kartu izin tidak pernah tampil
saat dua izin datang bersamaan. Sekarang hanya jawaban yang lebih tua dari yang sudah tampil yang dibuang.
Keduanya punya uji permanen di `tests/workspaceStream.test.ts`.

## 3. Matriks T01–T20

Backend asli + runtime fixture deterministik. Hasil dihitung dari server: spawn, ledger, ID attempt, log
runtime, berkas. `test-control.log`: **52/52**, 27 attempt dikirim = 27 proses dijalankan.

| Uji | Isi | Bukti utama | Hasil |
|---|---|---|---|
| T01 | Empat panel, empat sesi | tiap panel hanya memuat kata sesinya | Lulus |
| T02 | Empat draf | tetap pada sesinya lewat layout dan tukar | Lulus |
| T03 | Kirim dari panel kedua | satu POST ke sesi kedua; tiga lainnya tidak berubah | Lulus |
| T04 | Hentikan dari panel ketiga | satu `session.stop` di ledger, attempt yang benar | Lulus |
| T05 | Jawab izin | satu balasan, untuk permintaan sesi itu | Lulus |
| T06 | Dua izin sekaligus | dua ID permintaan berbeda | Lulus |
| T07 | Tukar saat mengirim | berjalan sekali pada sesi yang diminta | Lulus |
| T08 | Tutup saat mengirim | agen tidak dihentikan, instruksi sekali | Lulus |
| T09 | Ganti layout saat ada izin | satu kartu, dijawab sekali | Lulus |
| T10 | Respons terlambat | panel lain tidak tersentuh | Lulus |
| T11 | Dua tab | satu keputusan di runtime | Lulus |
| T12 | Reload saat berjalan | layout kembali, tidak ada eksekusi ulang | Lulus |
| T13 | Putus dan sambung | tidak ada eksekusi ganda | Lulus |
| T14 | Hak akses hilang | panel kosong, server 403 | Lulus |
| T15 | Akun lain | tidak ada data atau draf akun pertama, 403 | Lulus |
| T16 | Batalkan antrean | instruksi keluar antrean, tidak pernah berjalan | Lulus |
| T17 | Multi, Office, Comms | susunan dan draf tetap, tidak ada eksekusi | Lulus |
| T18 | Aktivitas baru | kursor tetap di draf yang dipakai | Lulus |
| T19 | Buka-tutup sepuluh kali | satu soket workspace, nol stream tersisa | Lulus |
| T20 | Tidak ganda, tidak salah sasaran | spawn = attempt dikirim | Lulus |

Pemeriksaan tampilan dengan fixture: `test-multi.log`, tanpa kegagalan. Screenshot: `screenshots/`
(`04-grid.png`, `05-focus.png`, `12-mobile.png`, `12b-mobile-permission.png`, `02-permission-full.png`).

## 4. Runtime nyata

OpenCode 2.5.1 jalur gratis, tiga sesi, satu eksekusi native. Satu menunggu izin, dua mengantre; izin
dijawab di panel; antrean berpindah; sesi kedua dihentikan saat berjalan; sesi ketiga lalu selesai.
**16/16** (`test-real.log`, `screenshots/real/`). Jalan ini dilakukan sebelum perbaikan formulir di bagian 7. OpenCode kadang meminta izin lebih dari sekali untuk perintah
yang sama; setiap permintaan punya kartu dan ID sendiri.

**Rekaman MP4 belum ada.** Bingkai rekaman jalan yang lulus terhapus oleh jalan ulang berikutnya (kesalahan
skrip saya; sekarang skrip menyimpan bingkai lama). Jalan ulang berikutnya berhenti karena kuota jalur gratis
habis (`provider.free-limit`, juga pada model gratis kedua; dicoba lagi 19.05, masih habis). Perintah untuk merekam saat kuota pulih:

```bash
SP=<scratch> docs/verification/e05-batch-03-3/tests/run.sh real ../../e05-batch-04-2/tests/real-walk.cjs
python3 docs/verification/e05-batch-03-1/tests/mp4.py <scratch>/real/frames42 walkthrough.mp4 <ffmpeg>
```

`tests/run-real.sh` menjalankan hal yang sama dengan model gratis lain (diatur di dalam kontainer saja).

## 5. Review independen

Agen terpisah. Salah sasaran, eksekusi ganda, kebocoran antar-akun, respons terlambat ke sesi lain, kebocoran
soket/timer dan draf tercampur: **tidak ada temuan**. Temuan yang terbukti, semuanya diperbaiki:

| # | Temuan | Perbaikan |
|---|---|---|
| 1 | Diff banyak berkas hanya tampil berkas pertama | semua berkas tampil dengan judul |
| 2 | Popover Needs You bisa mengizinkan tanpa isi, juga saat data basi | tombol itu dihapus dari popover |
| 3 | Perintah banyak baris menyatu di kartu penuh | baris dipertahankan |
| 4 | Dianggap "sudah lengkap" padahal isi tidak diberikan | wajib dibuka, dengan keterangan |
| 5 | Jawaban detail lama bisa menghapus kartu | jawaban yang lebih tua dibuang |
| 6 | Keputusan hilang diam-diam saat perintah lain berjalan | tombol nonaktif selama itu |
| 7 | Office tanpa status "sedang mengirim" | diteruskan |
| 8 | Permintaan tanpa jawaban tidak menyebut sesi; ID elemen ganda | nama sesi; ID unik |
| 9 | Tombol X di panel tidak aktif mengaktifkannya dulu | tidak lagi |
| 10 | Klik ganda mengenai kartu kedua | tombol ditahan 600 ms setelah kartu berkurang |

Review dilakukan sebelum dua perbaikan di bagian 2 dan perbaikan formulir di bagian 7. Ketiganya diuji dengan uji
otomatis, tetapi tidak direview ulang oleh agen terpisah.

## 6. Performa (4 panel, 250 sesi, fixture; dua kali jalan)

| Ukuran | 4.1 | 4.2 |
|---|---|---|
| Koneksi aktif | 2 / 2 | 2 / 2 |
| Permintaan per menit (diam) | 10 / 10 | 10 / 10 |
| CPU diam | 2,35 / 1,97 % | 2,07 / 1,92 % |
| CPU saat streaming | 37,9 / 30,2 % | 30,1 / 30,5 % |
| Memori (heap) | 8,5 / 8,5 MB | 8,6 / 8,6 MB |
| Status berubah di layar | 87 / 94 ms | 92 / 88 ms |
| Izin tampil | 174 / 181 ms | 186 / 176 ms |
| Ganti layout | 56 / 59 ms | 49 / 47 ms |
| Pertumbuhan heap, 20 / 40 kali buka-tutup | 0,9 / 0,96–0,98 MB | 0,80–0,82 / 0,89 MB |

Runtime nyata, halaman sudah terbuka: izin tampil 116–268 ms setelah server mencatatnya (target 300 ms).
Permintaan per sesi berjalan di backend nyata: 141 → 1 per 10 detik.

## 7. Regresi

Pada build akhir (`test-regression.log`): lint, build, unit 284/284, Comms 70/70, Office 57, Control Dock 58/58,
integrasi 28/28, T01–T20 52/52, tampilan Multi tanpa kegagalan.

Regresi pertama gagal di integrasi (`F4e`): tombol formulir "Sesi baru" tetap terkunci selama pembuatan
sebelumnya belum dijawab. Di 4.1 tombol itu terbuka hanya karena efek samping pengiriman instruksi lain.
Sekarang formulir punya status sendiri, dilepas saat formulir ditutup, dan tidak mengunci kendali sesi lain.

## 8. Residual dan pilihan untuk PO

1. **Hentikan** dan **Tolak** tetap aktif saat data basi (kebijakan Batch 3.2, terikat ID attempt). Kirim,
   Izinkan dan batalkan antrean diblokir. Direktif menyebut "jangan izinkan tindakan dari data basi"; bila
   maksudnya termasuk Hentikan dan Tolak, perlu diubah.
2. Popover Needs You tidak lagi bisa mengizinkan; harus lewat panel.
3. Hanya satu stream transkrip. Panel lain diperbarui saat ada peristiwa baru.
4. CPU sekitar 30 % satu inti saat streaming 5 peristiwa per detik dengan 250 sesi (sama dengan 4.1).
5. Layout disimpan per browser.
6. Rekaman MP4 belum ada (kuota gratis).
7. Papan PM Dashboard tidak diperbarui: projek ini belum punya tiket.
