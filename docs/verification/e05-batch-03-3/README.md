# E05 Batch 3.3: integrasi, verifikasi akhir, dan penutupan Communication & Control Dock

Dasar: `da01794`. Batch 3.1, 3.2 dan 3.3 ditutup bersama.

## Putusan

Batch 3 memenuhi syarat ditutup dengan residual yang tercatat di bawah. Semua temuan pemblokir sudah ditutup dan regresi pada sumber final hijau.

## Yang diubah di 3.3

- **Jawaban terlambat atau hilang** tidak lagi bisa membuat sesi kedua, memindahkan pengguna, menutup formulir lain, atau menimpa kata yang baru diketik.
- **"Coba lagi" pada tahanan penyedia** sekarang bertanya dulu. Dialognya menyebut model, jumlah sesi, cakupan, dan bahwa belum ada bukti penyedia pulih.
- **Server menolak melepas tahanan** bila pekerjaan akun lain menunggu model yang sama (`SHARED_QUOTA_HOLD`), atau bila jumlah sesi sudah berubah (`IMPACT_CHANGED`).
- **UI:** pesan penghentian belum terbukti tidak lagi berulang; alasan pemblokiran tetap ada. Halaman yang sedang memulihkan sesi menampilkan "Memuat sesi…" bersama daftar sesi, bukan sesi lain.
- **Uji 250 sesi** yang sesekali gagal: sebabnya ditemukan dan prasyarat ujinya diperbaiki.

## Matriks penerimaan E05.05, Communication Mode

Roadmap: "Native transcript/terminal or supported structured state". Yang dipakai adalah keadaan terstruktur dari server. Terminal asli adalah E05.08 dan belum ada.

| Butir | Bukti | Jenis | Hasil |
|---|---|---|---|
| Transkrip dan status dari server | walkthrough 14 | OpenCode asli | lolos |
| Jawaban terlihat mengalir lalu utuh | walkthrough 07 | OpenCode asli | lolos |
| Instruksi lanjutan di sesi native yang sama | walkthrough 11 | OpenCode asli | lolos |
| Izinkan satu, tolak satu, berkas sesuai | walkthrough 08–10 | OpenCode asli | lolos |
| Riwayat sama setelah muat ulang | walkthrough 13–14 | OpenCode asli | lolos |
| Sesi yang sama dari Office ke Comms | walkthrough 04–05 | OpenCode asli | lolos |
| Daftar, pencarian, saringan, empat ukuran layar | `comms-fixture.log` | fixture | lolos |
| Markdown dari agen tidak menjalankan skrip | `tests/markdown.test.ts` | uji unit | lolos |
| Tidak ada kiriman ganda saat jawaban hilang | F1–F3, T08 | fixture | lolos |

## Matriks penerimaan E05.07, Control Dock

Roadmap: "Context-sensitive real controls". Matriks status dan tindakan ada di `../e05-batch-03-2/README.md`.

| Butir | Bukti | Jenis | Hasil |
|---|---|---|---|
| Hanya tindakan yang punya rute server | matriks 3.2 | baca kode | lolos |
| Berhenti terbukti, satu perintah | walkthrough 12, T02, T07 | asli dan fixture | lolos |
| Status sama di Office dan Comms | C, T17 | fixture | lolos |
| Hentikan proses sisa | P1 | fixture | lolos |
| Mulai dari checkpoint | P2 | fixture | lolos |
| Pulih setelah koneksi terputus | T10 | fixture | lolos |
| Dua tab bertindak bersamaan | T18 | fixture | lolos |
| Kuota yang mengenai beberapa sesi | Q1–Q5, `tests/quota.rs` | fixture | lolos |
| Antrean: satu eksekusi native | walkthrough 15 | OpenCode asli | lolos |
| Perintah dari attempt lama ditolak | T11 | fixture | lolos |
| Tanpa hak, tanpa login, tanpa CSRF ditolak | T12 | fixture | lolos |
| Aksesibilitas WCAG 2.1 AA pada dock dan dialog | A11Y di C dan Q | fixture | lolos |

## Disposisi temuan pemeriksa

Pemeriksaan pertama 3.3 (atas sepuluh perbaikan 3.2): belum layak di-commit, empat temuan pemblokir.

| Temuan | Berat | Disposisi | Bukti merah tanpa perbaikan |
|---|---|---|---|
| F1 sesi baru bisa jalan dua kali | pemblokir | diperbaiki | +2 sesi, +2 spawn |
| F2 formulir terkirim tetap terbuka | pemblokir | diperbaiki | formulir masih ada |
| F3 reload dan tab lain membuat id baru | pemblokir | diperbaiki | 3 attempt, +2 spawn |
| F4 jawaban terlambat memindahkan pengguna | pemblokir | diperbaiki | F4a, F4b, F4c merah |
| F5 pengulangan sengaja tertelan | kecil | diperbaiki | uji unit |
| F6 sesi lain tampil saat memulihkan | kecil | diperbaiki | R2: 1 dock sesi lain |
| F7 galat 5xx yang dikenal disebut tidak diketahui | kecil | diperbaiki | uji unit |
| F8 ulangi penghentian butuh dua klik | kecil | diperbaiki | uji unit |
| F9 dock menyasar attempt yang belum tampil | kecil | diperbaiki | uji unit |
| F10 `keepNewer` pada nomor sama; `found` berarti tercatat | kecil | sisa, lihat residual | — |

Dua perbaikan 3.2 yang dulu hanya dibaca sekarang punya uji deterministik: F4 (jawaban terlambat memindahkan sesi) dan R1 (jawaban lambat menimpa data baru; tanpa penjaga, teks percakapan menyusut 231 → 156 huruf).

Pemeriksaan kedua (atas perbaikan 3.3): tidak ada pemblokir, lima cacat kecil.

| Temuan | Disposisi | Bukti |
|---|---|---|
| Akun yang dicabut mengunci tahanan selamanya | diperbaiki | `work_of_a_revoked_account_does_not_keep_the_hold`, merah lalu hijau |
| Dialog menyebut "kuota" untuk login yang ditolak | diperbaiki, kata netral "penyedia" | Q1 |
| Tab tetap menyimpan id setelah terbukti tidak jalan, juga setelah "Buang" | diperbaiki | uji unit `provenNothingRan`; alur `NOT_SPAWNED` tidak diuji di browser |
| Jawaban terlambat menutup formulir yang isinya sudah berubah | diperbaiki | F4d, merah lalu hijau |
| Jawaban sesi lama menutup formulir sesi yang lebih baru | diperbaiki | F4e, merah lalu hijau |

Lima perbaikan terakhir tidak diperiksa ulang oleh pemeriksa.

## Uji 250 sesi yang sesekali gagal

`a_list_of_250_sessions_does_not_cost_250_queries` menunggu runtime berkata "ended", bukan status sesi "completed". Keduanya ditulis berurutan. Bila uji menyalin saat status masih "running", 249 salinan berstatus terbuka dan semuanya masuk jendela. Menyalin dengan status "running" menghasilkan tepat 250, sama dengan kegagalan lama. Sepuluh ulangan pada 2 CPU tidak menangkap kejadian aslinya. Uji sekarang menunggu status "completed"; asersi 50 tidak diubah.

## Regresi pada sumber final

| Pemeriksaan | Hasil | Log |
|---|---|---|
| Backend utama | 377 lolos, 0 gagal | `backend-regression.log` |
| Backend historis `r3_http` | 15/15 | `backend-regression.log` |
| `cargo fmt --check`, clippy (juga fitur historis) | bersih | `backend-regression.log` |
| Frontend `tsc`, `npm test`, build | bersih, 265/265, berhasil | `frontend-*.log` |
| Integrasi 3.3 (fixture) | 27/27 | `integrate-fixture.log` |
| Control Dock T01–T18 (fixture) | 58/58 | `dock-fixture.log` |
| Communication (fixture) | 70/70 | `comms-fixture.log` |
| Office: 6 skrip, termasuk aksesibilitas | 57, 8, 40, 5, 6, 25 lolos | `office-*.log` |
| Walkthrough OpenCode 2.5.1 asli | 18/18 | `walkthrough-real.log` |

Uji lama dari `da01794` semuanya masih ada. Yang berubah: teks bahasa Indonesia di `e03-runtime.test.ts`, satu pemeriksaan di `queue.test.ts` dipindah ke pemberitahuan (dicatat di 3.1), prasyarat uji 250 sesi, dan uji baru.

## Performa 250 sesi, sebelum dan sesudah Batch 3

Runtime tiruan, mesin dan hari yang sama. Sebelum = `da01794`. p95 dalam milidetik.

| Ukuran | Sebelum | Sesudah |
|---|---|---|
| Daftar penuh | 80,2 | 88,4 |
| Halaman 50 sesi | 52,2 | 55,7 |
| Muat ulang sampai status tampil | 261 | 284 |
| Ganti mode | 69 | 59 |
| Sambung ulang aliran | 336 | 339 |
| Permintaan izin muncul | 108 | 109 |
| Klik keputusan sampai hilang | 520 | 519 |
| Daftar penuh, ukuran jawaban | 453 kB | 466 kB |

Daftar penuh naik sekitar 8 ms. Run sebelumnya pada sumber yang hampir sama mengukur 82,0 ms, jadi sebagian selisih adalah variasi mesin. Jawaban membesar karena ringkasan sesi membawa awal instruksi terakhir. Log: `perf-before.log`, `perf-after.log`.

## Dependensi

- Langsung: `react-markdown` 10.1.0 dan `remark-gfm` 4.0.1, keduanya dipakai `src/components/Markdown.tsx`.
- 100 paket tambahan, tidak ada yang hilang: 99 MIT dan 1 ISC (`dependencies.csv`). Semua punya integrity, dari registry npm.
- `npm audit --omit=dev`: 0 kerentanan.
- HTML dari agen tampil sebagai teks. Tautan `javascript:`, `vbscript:`, `data:` dan `file:` dikosongkan. Gambar menjadi tautan, tidak diambil otomatis.

## Residual

| Sisa | Akibat | Pemilik |
|---|---|---|
| Tahanan penyedia berlaku per model, bukan per akun | Bila dua akun sama-sama mengantre dan waktu pemulihan tidak diketahui, tidak ada yang bisa melepas dari layar. Salah satu harus membatalkan antreannya. | Batch berikut: tahanan per akun |
| Celah sangat sempit antara pemeriksaan dan pelepasan tahanan | Antrean yang masuk tepat di celah itu ikut terlepas, sama seperti masuk sesaat sesudahnya | Batch berikut, bersama butir di atas |
| `continuity` menampilkan teks galat penyedia untuk model, dari akun mana pun (bukan dari Batch 3) | Akun lain bisa melihat pesan penyedia | Batch berikut: keamanan |
| `found` pada permintaan berarti tercatat, bukan terjalankan; `keepNewer` menerima data bernomor sama | Kasus tepi tampilan | Batch berikut |
| Alasan antrean tampil dua kali (percakapan dan dock) | Kerapian saja | E05.09 |
| Terminal asli (E05.08) dan Multi-Agent (E05.06) belum dikerjakan atau diuji | Di luar cakupan Batch 3 | Batch 4 |
| Kuota habis, proses sisa, UNKNOWN, Executor diam hanya diuji dengan fixture | Belum ada bukti pada OpenCode asli | Batch berikut bila bisa dibuat |
| Muat ulang di tengah eksekusi hanya menampilkan 16 KiB terakhir sampai selesai | Sudah diberi tahu di layar | E05.05 lanjutan |

## Bukti

- `walkthrough-real-opencode.mp4`: walkthrough 15 langkah, OpenCode 2.5.1 rute gratis, satu eksekusi native.
- `screenshots/`: `walk-*` OpenCode asli; lainnya fixture.
- `logs/`: semua keluaran run final.

## Menjalankan ulang

```
SP=<folder dengan bin/ dan node_modules/> bash tests/run.sh fake integrate.cjs
SP=<folder itu> bash tests/run.sh real walkthrough.cjs
```
