# E05 Batch 4.3 — Integrasi dan penutupan Multi-Agent (E05.06)

Baseline: branch `e05/living-office-realtime`, HEAD `b37f4f8`. Mencakup Batch 4.1, 4.2 dan 4.3.
Backend tidak diubah.

## 1. Matriks penerimaan E05.06

Syarat roadmap: "Correct session selection and concurrent control".

| Kriteria | Bukti | Hasil |
|---|---|---|
| Memilih sesi per panel, Split / Grid / Focus | tampilan Multi (`logs/multi-fixture.log`), walkthrough langkah 4–10 | Terpenuhi |
| Tindakan selalu ke sesi, attempt dan izin yang benar | T01–T20, `guard` G4–G5, ledger walkthrough | Terpenuhi |
| Kendali independen: kirim, izin, tolak, hentikan, batal antrean | T03–T05, T16, walkthrough langkah 8, 12, 14 | Terpenuhi |
| Draf, status kirim dan galat terpisah per sesi | T02, T07, T08, T10 | Terpenuhi |
| Perhatian lintas panel tanpa merebut fokus | T09, T18, walkthrough langkah 7 | Terpenuhi |
| Data basi tidak dipakai untuk bertindak | `guard` G1–G3, T13 | Terpenuhi |
| Antar-akun terisolasi | T14, T15, G6 | Terpenuhi, lihat residual 7 |
| Susunan bertahan setelah reload | T12, walkthrough langkah 15–16 | Terpenuhi |
| Keadaan sama di Multi, Comms dan Office | T17, walkthrough langkah 11–18 | Terpenuhi |

**Putusan: E05.06 memenuhi gerbang penutupan**, dengan residual di bagian 7.

## 2. Keputusan Product Owner yang diterapkan

- **A. Data basi** (sambungan stream terputus): kirim instruksi, izinkan, batalkan antrean, sesi baru, "Coba lagi",
  pelepasan kuota dan pemulihan yang mengirim instruksi diblokir. **Hentikan** dan **Tolak** lebih dulu membaca
  sesi dari server; dikirim hanya bila sasarannya masih sama dan server menyatakan tindakan itu tersedia. Bila
  server tidak dapat ditanya atau Executor tidak terjangkau, tidak ada yang dikirim. "Periksa lagi" dan riwayat
  tetap tersedia.
- **B. Needs You**: tidak ada "Izinkan sekali" di popover. Persetujuan lewat panel; permintaan yang isinya tidak
  lengkap dibuka dengan "Baca & putuskan".
- **C. Streaming**: satu koneksi workspace, paling banyak satu stream transkrip, satu eksekusi native.

## 3. Disposisi review independen (satu putaran)

Bersih: respons terlambat dan dua izin bersamaan; sasaran tindakan setelah panel ditukar.

| # | Temuan | Disposisi | Bukti |
|---|---|---|---|
| 6a | Klik kedua bisa menyetujui permintaan lain yang belum dibaca | Diperbaiki: klik kedua dari klik ganda diabaikan; kartu yang sudah dijawab tetap di tempat; jeda dipicu oleh perubahan daftar ID, sejak tampilan pertama | G4, G7 |
| 6c | Hal sama di popover Needs You | Diperbaiki dengan penjaga yang sama | kode |
| 1a | Permintaan menumpuk saat server mati | Diperbaiki: satu pewaktu ulang; yang gagal tidak di-poll | G8 (15 baca dalam 45 dtk) |
| 1b | Sesi yang mengantre dibaca tiap 3 dtk | Diperbaiki: hanya Stop dan keputusan izin | uji unit |
| 3 | Penolakan terlambat bisa membuat sesi dobel | Diperbaiki | G9 |
| 4a | Stop/Tolak terkirim walau Executor tidak terjangkau | Diperbaiki | uji unit `decisionGuard` |
| 4b, 4c, 4d | Dialog kuota, sesi baru, pemulihan dan "Coba lagi" bisa jalan saat data basi | Diperbaiki | uji unit dan kode |
| 4d | "Sudah saya lihat" dan "Tandai sudah ditangani" tetap terkirim | Dibiarkan: pencatatan, bukan tindakan pada agen | residual 8 |
| 6b | Kartu baru menggeser kartu lama | Dijaga oleh jeda dan pengabaian klik kedua | residual 6 |
| 7 | Logout gagal; dua tab berganti akun | Sudah ada sebelum Batch 4 | residual 7 |

`test-guard-without-fixes.log`: tanpa perbaikan, G4, G7 dan G9 gagal.

Perbaikan setelah review diuji otomatis, tidak direview ulang oleh agen terpisah.

## 4. Integrasi akhir (18 langkah)

- **OpenCode 2.5.1 asli, jalur gratis: 22/22** (`test-walkthrough-real.log`, `screenshots/real/`,
  `walkthrough-final-real.mp4`). Empat attempt, empat proses, satu `session.stop`, berkas `one.txt` tertulis,
  `two.txt` tidak pernah tertulis.
- Runtime fixture, sumber yang sama: 20/20 (`logs/final-walk-fixture.log`).
- Dua jalan nyata sebelumnya: yang pertama 18/20 (kartu Office tidak berganti karena klik skrip tertahan kartu
  terbuka; satu pemeriksaan jawaban gagal tanpa rincian tercatat), yang kedua 20/20. Pemeriksaan jawaban
  kemudian dibuat membaca seluruh potongan jawaban.

## 5. Regresi pada sumber final

Sidik sumber sama sebelum dan sesudah (`logs/summary.log`).

| Pemeriksaan | Hasil |
|---|---|
| Backend utama | paruh 1: 298 lulus, 1 gagal; diulang 299/299. Paruh 2: 111/111 |
| `r3_http` historis | 15/15 |
| fmt, clippy (juga historis), build backend | bersih |
| Lint dan type check, build frontend | bersih |
| Unit frontend | 288/288 |
| Office, edges, HUD, akun, aksesibilitas, label | 57, 8, 40, 5, 6, 25, tanpa kegagalan |
| Communication | 70/70 |
| Control Dock | 58/58 |
| Integrasi | 28/28 |
| Multi | 125, tanpa kegagalan |
| T01–T20 | 52/52 |
| Guard 4.3 | 20/20 |

Dua hal yang gagal pada jalan pertama:
- `attention::a_failure_waits_for_somebody`: gagal sekali di bawah beban; lulus 5/5 sendirian dan 299/299 pada
  ulangan (`logs/backend-part1-rerun.log`). Backend tidak diubah.
- HUD dan akun: server pratinjau milik skrip belum siap dalam 2 detik; diulang, lulus.

Uji lama tidak dihapus atau dilonggarkan. Yang berubah pada Batch 4.1–4.2 dijelaskan di README masing-masing.

## 6. Performa (4 panel, 250 sesi, fixture; dua kali jalan)

| Ukuran | 4.1 | 4.2 | 4.3 |
|---|---|---|---|
| Koneksi aktif | 2 | 2 | 2 |
| Permintaan per menit | 10 | 10 | 10 |
| CPU diam (%) | 2,35 / 1,97 | 2,07 / 1,92 | 2,03 / 1,96 |
| CPU streaming (%) | 37,9 / 30,2 | 30,1 / 30,5 | 29,6 / 30,4 |
| Heap (MB) | 8,5 | 8,6 | 8,6 |
| Status berubah (ms) | 87 / 94 | 92 / 88 | 91 / 93 |
| Izin tampil (ms) | 174 / 181 | 186 / 176 | 188 / 182 |
| Ganti layout (ms) | 56 / 59 | 49 / 47 | 49 / 50 |
| Heap tumbuh, 20 / 40 siklus (MB) | 0,90 / 0,97 | 0,81 / 0,89 | 1,12 / 1,23 |

Angka 4.1 dan 4.2 diambil dari rekaman Batch 4.2, tidak diukur ulang. Heap 4.3 naik sekitar 0,3 MB dan mendatar
antara 20 dan 40 siklus. Request loop: 1 permintaan per 10 detik di semua keadaan (`logs/request-loop.log`).
Soket kembali ke 2 setelah panel ditutup.

## 7. Residual dan pemilik

| # | Residual | Pemilik |
|---|---|---|
| 1 | Eksekusi native masih satu pada satu waktu; memantau beberapa sesi bukan bukti eksekusi paralel | PO (keputusan produk) |
| 2 | Stream transkrip masih satu | Engineering |
| 3 | Layout tersimpan per browser | Engineering |
| 4 | Mode Six belum tersedia | PO |
| 5 | CPU sekitar 30 % satu inti saat streaming 5 peristiwa per detik dengan 250 sesi | Engineering |
| 6 | Kartu izin baru masih menggeser kartu lama; klik tunggal yang lambat dijaga jeda 600 ms | Engineering |
| 7 | Logout yang gagal menampilkan layar login tanpa pesan; dua tab yang berganti akun dapat tertukar identitas tampilan (server tetap memeriksa hak). Sudah ada sebelum Batch 4 | Engineering, perlu tiket |
| 8 | "Sudah saya lihat" dan "Tandai sudah ditangani" tetap terkirim saat data basi | PO |
| 9 | Satu uji backend rapuh di bawah beban | Engineering |
