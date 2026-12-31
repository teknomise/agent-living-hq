# E05 Batch 3.1: Communication Workspace

Status: diterima dengan catatan; ditutup dan di-commit bersama Batch 3.3.
Dasar: `da01794` (Batch 2 sampai 2.2, sama di lokal dan remote).

## Yang berubah

- Susunan Comms: daftar sesi, percakapan, dan detail sesi yang dibuka bila perlu (awalnya tertutup). Di ponsel daftar dan percakapan bergantian.
- Daftar sesi: pencarian, saringan status, ringkasan, waktu, tanda perhatian dan antrean.
- Percakapan: Markdown, blok kode dengan tombol salin, aktivitas tool dengan status jujur, pemisah instruksi, waktu selesai, pemberitahuan kegagalan, gulir otomatis hanya di bagian bawah, penanda "Pesan baru".
- Kotak instruksi: Enter kirim, Shift+Enter baris baru, draf per sesi (bertahan saat reload), satu kiriman per tekan, draf hilang hanya bila server menerima.
- Perbaikan wajib: pesan kuota tidak dobel; tool tidak "berjalan" sesudah berakhir; tidak ada centang sukses saat menunggu izin; status belum pasti tidak disebut berjalan; ID teknis pindah ke "Detail teknis".
- Office: tata letak tidak berubah. Panelnya memakai percakapan yang sama, tab berbahasa Indonesia, ID di header dipindah ke tab Sesi, merah tanda LIVE digelapkan agar kontrasnya cukup.
- Backend: ringkasan sesi membawa 160 karakter pertama instruksi terakhir. Tidak ada ledger, mesin status, atau konkurensi baru.
- Tombol lampiran dan mention dihapus karena tidak melakukan apa pun yang nyata.

## Hasil uji

### Runtime nyata (OpenCode 2.5.1, rute gratis, satu eksekusi native sekaligus)

20 dari 20 (`logs/real-opencode-walkthrough.log`, `screenshots/real/`, `real-opencode-comms-flow.mp4`).

Jawaban mengalir: runtime mengirim 13 potongan selama 5,3 detik, halaman menggambar 13 panjang teks berbeda dalam waktu yang sama. Dua putaran sebelumnya 19 dari 20, karena skrip uji terlalu jarang mengambil sampel.

### Data tiruan (bukan bukti tentang runtime nyata)

- Alur Comms: 70 dari 70 di 1440x900, 1280x800, 768x1024, 390x844, termasuk aturan aksesibilitas otomatis (`logs/browser-fixture.log`, `screenshots/fixture/`).
- Sebelum dan sesudah: `screenshots/before/`, `screenshots/after/`.
- Regresi Office: 57, 8, 40, 5, 6, 25 pemeriksaan (`logs/regression-office-*.log`).

### Regresi

- Frontend: 232 dari 232, `tsc` bersih, build berhasil.
- Backend: utama 373 dari 373, historis `r3_http` 15 dari 15, `fmt` dan `clippy` bersih (`logs/backend-regression.log`).
- 250 sesi (runtime tiruan): p95 daftar penuh 83 ms, halaman 50 sesi 50 ms, permintaan izin muncul 108 ms (`logs/perf-250-sessions.log`).

### Perubahan pada uji lama

- `tests/e03-runtime.test.ts`: teks yang dicari diganti ke bahasa Indonesia (`Instruksi untuk OpenCode`, `Hentikan`, `aktivitas tool`).
- `tests/queue.test.ts`: catatan pembatalan sekarang diperiksa pada pemberitahuan, bukan pada teks jawaban.

## Pemeriksaan terpisah

Satu pemeriksa membaca kode dan menemukan 11 masalah. Yang terberat: sesudah jawaban server hilang, instruksi bisa dijalankan dua kali. Sepuluh diperbaiki dan diberi uji. Perbaikan itu tidak diperiksa ulang oleh pemeriksa terpisah. Sisa satu ada di batasan, butir 1.

## Batasan tersisa

1. Instruksi yang gagal menampilkan pemberitahuan di percakapan dan kartu perhatian di bawahnya. Kartu itu membawa tombol aksi, jadi dipertahankan.
2. Selama eksekusi berjalan, sesudah reload hanya 16 KiB terakhir yang tersedia. Layar memberi tahu; lengkap setelah selesai.
3. Sesi yang belum dibuka menampilkan instruksi terakhir ("Anda: …"), bukan jawaban agen.
4. Pada OpenCode asli, tool shell tertulis "tool:", bukan "shell:".
5. Penolakan izin tampil dengan kata runtime "Step interrupted", tanpa menyebut "ditolak".
6. Bilah atas masih berbahasa Inggris (Office, Comms, Needs you, Sessions, Tasks, Approvals).
7. Kuota habis hanya diuji pada data tiruan.
8. Pustaka baru `react-markdown` dan `remark-gfm` (100 paket). Bundel JS naik dari 141 kB ke 197 kB (gzip). Versi paket lama tidak berubah.
9. Multi-Agent ikut memakai percakapan dan kotak instruksi yang sama, tetapi tidak diuji di browser pada batch ini.

## Menjalankan ulang

Perlu `playwright-core` dan `axe-core` lewat `NODE_PATH`, serta `npm run build`.

```
SHOTS=<folder> node tests/comms.cjs            # data tiruan
SHOTS=<folder> node tests/shots.cjs            # foto
SP=<folder dengan bin/> bash tests/run.sh      # OpenCode asli
```
