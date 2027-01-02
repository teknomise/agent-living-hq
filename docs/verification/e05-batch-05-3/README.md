# AHQ-E05 Batch 5.3 — Terminal Viewer (frontend, hanya baca)

Baseline: cabang `e05/living-office-realtime`, HEAD `249f136`. Perubahan backend Batch 5.2 tetap di
working tree. **Belum di-commit dan belum di-push.** Menunggu review visual Product Owner.

Semua keluaran pada bukti di folder ini adalah data buatan (runtime tiruan dari uji backend, atau
perintah sederhana yang dijalankan OpenCode 2.5.1 asli di kontainer sekali pakai).

## 1. Yang dibangun

- Tab **Terminal** di navigasi utama: Office | Comms | Multi | Terminal | Menu.
- Dibuka juga dari Inspector Office, header Comms, dan menu panel Multi. Sesi dan attempt terbaru
  langsung terpilih. Berpindah mode tidak membuat sesi atau proses.
- Daftar sesi (avatar, nama, workspace, status, indikator shell, cari, saring, bisa disembunyikan).
  Di ponsel diganti pemilih ringkas.
- Header: avatar, nama, workspace, status, runtime dan model, pemilih attempt, tanda **Hanya baca**,
  detail ID.
- Alat: cari (berikutnya/sebelumnya), salin, tampilan teks biasa, ke keluaran terbaru, ukuran huruf,
  perbesar, sembunyikan daftar, attempt sebelumnya.
- Perintah, exit code, gap, dan pemotongan tampil **di luar** layar terminal. Hanya teks record
  `output` yang ditulis ke xterm (ditambah reset warna dan ganti baris sebelum perintah berikutnya).
- Tidak ada input perintah, tombol Run, atau pengiriman apa pun ke server.

Tambahan di luar daftar: **tampilan teks biasa**. xterm tidak mendukung pemilihan teks dengan sentuhan,
jadi di ponsel ini cara menyalin.

## 2. Data

`GET /sessions/{sid}/attempts/{aid}/terminal?after=N`, lalu `/ws/terminal` dari `next_after`.
Sambungan ulang melanjutkan dari record terakhir (`seq`), tanpa duplikasi. Setiap 10 detik hak baca
dikonfirmasi ulang dengan satu GET. Saat ditolak, terminal dibuang dan buffer dikosongkan.
Isi terminal tidak disimpan di `localStorage`, `sessionStorage`, IndexedDB, atau log. Yang disimpan
per akun hanya ukuran huruf dan tampil/tidaknya daftar sesi.

## 3. Dependensi dan ukuran bundle

| Paket | Versi | Lisensi | Dependensi tambahan |
|---|---|---|---|
| `@xterm/xterm` | 6.0.0 | MIT | tidak ada |
| `@xterm/addon-fit` | 0.11.0 | MIT | tidak ada |
| `@xterm/addon-search` | 0.16.0 | MIT | tidak ada |

| Berkas | Sebelum | Sesudah |
|---|---|---|
| JS utama | 731,72 kB (gzip 208,41) | 742,17 kB (gzip 211,93) |
| CSS utama | 79,95 kB (gzip 13,28) | 81,53 kB (gzip 13,49) |
| Potongan Terminal (dimuat saat dibuka) | — | 391,80 kB (gzip 101,52) + CSS 3,93 kB (gzip 1,01) |

## 4. Hasil uji

- Unit dan state: **340/340** lulus (319 lama + 21 baru). `tsc --noEmit` bersih. Build berhasil.
- Suite Terminal dengan runtime tiruan (`tests/terminal.cjs`): **100/100**.
- Temuan peninjau (`tests/review.cjs`): **10/10** sesudah perbaikan, 3/10 sebelum perbaikan.
- OpenCode 2.5.1 asli, jalur gratis (`tests/real.cjs`): **7/7**. Model `opencode/big-pickle`.

| No | Skenario | Bukti |
|---|---|---|
| T01–T03 | Buka dari Office, Comms, Multi | `terminal.log` |
| T04 | Bertahap; baris pertama terlihat sebelum perintah selesai | tiruan dan asli |
| T05–T07 | Singkat, panjang, kesalahan compiler dengan exit code | tiruan; compiler asli (`gcc`) |
| T08, T09 | Warna ANSI, Unicode terpotong antar-baca | tiruan; warna juga asli |
| T10, T11 | Cari, salin, ukuran huruf, ukuran jendela | `terminal.log` |
| T12 | Pembaca tidak dipaksa turun; indikator keluaran baru | `terminal.log` |
| T13–T15 | Antar sesi, antar attempt, reload dan jaringan putus tanpa duplikasi | `terminal.log` |
| T16 | Gap dan truncated | tiruan dan jawaban buatan di peramban |
| T17–T19 | Logout, ganti akun, workspace dialihkan, akun lain ditolak | `terminal.log` |
| T20, T21 | Ketik dan paste tidak terkirim; escape berbahaya tanpa efek | `terminal.log` |
| T22–T24 | Buka-tutup 35 kali, tanpa sesi/proses tambahan, agen tanpa shell | `terminal.log` |

Ukuran layar 1920×1080, 1440×900, 1280×800, 1024×768, 768×1024, 390×844: tanpa gulir samping dan
semua alat terlihat. axe WCAG 2.1 A/AA pada tampilan Terminal: tanpa pelanggaran.

### Regresi suite lama, pada build final

Office 57, HUD 40, akun 5, edges 8, labels 25, a11y 6, Comms 70, Multi (4.2) 125, Dock 58,
integrasi 28, kontrol 52, loop 0 di atas batas, guard 20, final walk 20, sesi 40: **lulus**.

Tiga butir tidak lulus:

1. Multi (4.1) `responsive`: skrip mencari tombol berlabel lama "Izinkan sekali". Sudah begitu sebelum
   batch ini.
2. Closing T12: uji lama mengharapkan agen di workspace yang dialihkan tetap `RUNNING`. Keputusan S4
   di Batch 5.2 membatalkannya otomatis. Gagal juga dengan UI lama.
3. Closing "workspace tidak ditawarkan lagi": skrip membaca daftar terlalu cepat. Diukur: pilihan itu
   hilang dalam 2 detik. Gagal juga dengan UI lama, jadi berasal dari backend 5.2. Suite peramban
   tidak dijalankan di Batch 5.2, sehingga butir 2 dan 3 baru terlihat sekarang.

## 5. Performa

| Ukuran | Hasil |
|---|---|
| Runtime mencetak → tampil di layar (asli, 30 baris, dua kali jalan) | p95 931 ms dan 601 ms; p50 696 ms dan 366 ms |
| Pesan diterima peramban → tampil | p50 12 ms, p95 18–19 ms |
| Thread utama sibuk selama keluaran langsung | 5,8–6,1 % |
| Heap selama keluaran langsung | 8,3 → 10,0 MB |
| Buka-tutup: sesudah 5 kali → sesudah 35 kali | 9,9 → 10,5 MB; jumlah elemen tetap 846 |
| Koneksi terminal | 1 per viewer terbuka dan berjalan; 0 sesudah selesai atau ditutup |
| Muat Office/Comms/Multi (median 7 kali), sebelum → sesudah | skrip 193 → 196 ms; tugas 629 → 657 ms; heap 5,23 → 5,36 MB |

Target tahap ini (p95 < 1 detik) tercapai. Sebagian besar jeda berasal dari pengumpulan 500 ms di
Executor dan 500 ms di Control Plane. Target blueprint tidak diubah.

## 6. Perubahan pada HUD (perlu dilihat PO)

Tab kelima membuat tombol akun terpotong di 390, 1024, 1280, 1440, 1600, dan 1920 px (suite HUD lama
menangkapnya). Perbaikan:

- Label tab selalu pendek: di layar ≥1800 px tidak lagi "Communication" dan "Multi-Agent".
- Jarak tab lebih rapat; di bawah 440 px tab menjadi 26 px lebarnya.
- Panah di tombol Menu disembunyikan di bawah 1800 px.

## 7. Peninjauan independen

Satu peninjau (hanya membaca kode) menemukan 1 pemblokir, 5 "perlu diperbaiki", 6 kecil.

- Diperbaiki dan diuji: sambungan ulang hilang saat cek akses berjalan (pemblokir); keluaran masih
  tergambar sesudah akses ditolak; baris yang dibuang peramban tidak disebut; GET tanpa batas waktu;
  posisi baca tertimpa; seluruh aplikasi kosong bila potongan Terminal gagal dimuat; jawaban terlambat
  mengubah status selesai; record hilang di tengah tidak disebut; posisi baca tertulis lagi sesudah
  logout; pilihan teks hilang saat keluaran masuk.
- Diperbaiki, tanpa uji khusus: status bolak-balik saat batas 8 viewer tercapai.
- Tidak diperbaiki: posisi baca disimpan sebagai nomor baris, jadi bergeser bila lebar atau ukuran
  huruf berubah.

Perbaikan ini tidak ditinjau ulang oleh peninjau.

## 8. Keterbatasan

- Hanya Chrome. Ponsel diuji dengan emulasi; Safari, Firefox, dan perangkat asli belum.
- Pembaca attempt terbaru dipindahkan otomatis saat attempt baru mulai. Perlu keputusan PO bila
  sebaliknya yang diinginkan.
- Keluaran yang sudah selesai hilang dari layar paling lambat sekitar 10 detik sesudah akses dicabut.
  Yang sedang berjalan diukur 0,6 detik.
- Layar menyimpan 5.000 baris. Selebihnya disebut "Riwayat terpotong".
- Batas 8 viewer per akun tidak dijelaskan ke pengguna; tampil sebagai terputus.
- stdout dan stderr tergabung, sesuai kontrak backend.
- Lebar emoji tidak diverifikasi (addon unicode11 tidak dipasang).

## 9. Wajib sebelum penutupan Batch 5.4

Jalur keluaran mentah lama masih membawa isi alat tanpa pembersihan sejak E03: WebSocket eksekusi
`/ws` dan `attempts[].output`. Terminal Viewer tidak memakainya (di tab Terminal WebSocket itu bahkan
tidak dibuka), tetapi Office, Comms, dan Multi masih menerimanya.

## 10. Menjalankan ulang

`SP=<folder kerja> tests/run.sh real|fake <skrip>.cjs`. Folder kerja memuat `bin/` (server, executor,
`poc-fixture`, `surreal` 4.0.2, `opencode` 2.5.1, runtime tiruan dari `session_harness.rs`) dan
`node_modules/` (`playwright-core` 1.66.1, `axe-core`).
