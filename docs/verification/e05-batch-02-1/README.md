# E05 Batch 2.1: penyempurnaan visual Living Office

Branch `e05/living-office-realtime`. Seluruh Batch 2 dipertahankan. Belum di-commit, belum di-push.

## 1. Perubahan visual

| Bagian | Sebelum | Sesudah |
| --- | --- | --- |
| Karakter | satu gambar, warna diputar | sprite modular asli buatan projek (SVG), 8 variasi |
| Nama | 4 digit heksa | `OpenCode 01`, `02`, dst. ID penuh ada di "Detail teknis" |
| Pose | satu gerak naik-turun | mengetik, membaca, mengawasi layar, duduk, angkat tangan, menunggu, istirahat, bermasalah |
| Posisi | berdiri di depan perabot | titik per ruang: kursi, meja, konsol, sofa, meja pantry, dengan perabot di depan karakter |
| Gerak | - | berjalan lewat koridor, pintu, dan tangga |
| Ruang penuh | - | `+N` dan daftar semua penghuni |
| Kartu sorot | kecil, ID dominan | nama, status, pekerjaan, aktivitas, waktu, workspace, runtime/model, tindakan, lalu detail teknis |
| Bahasa | campuran | status operasional berbahasa Indonesia |
| Inspector | tab `Evidence`/`Session` terpotong | lima tab terlihat (ikon hanya di mode popout) |

Aset denah utama tidak diganti.

Tangkapan layar: `screenshots/before/` dan `screenshots/after/` (13 keadaan, 1440×900 dan 1280×800). Data contoh, bukan eksekusi asli.
Rekaman gerak: lihat `../e05-batch-02-2/screenshots/`.

## 2. Sistem identitas karakter

- Variasi: rambut, pakaian, aksesori, bentuk badan, warna baju; 5 warna kulit alami. `src/lib/agentIdentity.ts`, `src/components/AgentSprite.tsx`.
- Tampilan ditentukan dari ID sesi, jadi sama sesudah muat ulang, sambung ulang, dan instruksi lanjutan.
- Nama: alias dari profil agen bila diisi pengguna; selain itu `OpenCode NN`, urut waktu pembuatan sesi. Server memberi nomor yang sama pada daftar, halaman, dan rincian sesi.

## 3. Animasi dan navigasi

- Pose mengikuti bukti dari runtime. Tanpa bukti, karakter tidak memperagakan aktivitas.
- Jalur: lantai tiap tingkat dan dua tangga tengah. Karakter yang baru muncul masuk dari resepsionis.
- Pindah ruang antar jenis pekerjaan menunggu 4 detik. Perubahan status langsung.
- Izin ditanyakan dan penghentian dijalankan di tempat agen berada. Data lama tidak menggerakkan siapa pun.
- `prefers-reduced-motion`: tidak ada animasi maupun jalan kaki.

## 4. Kapasitas visual per ruang

| Ruang | Tempat |
| --- | --- |
| Waiting Area | 6 |
| Command Center | 5 |
| Development | 5 |
| Research | 4 |
| Pantry | 4 |
| Operations | 4 |

Yang dipilih dan yang meminta izin atau perhatian didahulukan. Angka di label ruang tetap sesuai jumlah sesi. `+N` menyebut berapa yang tersembunyi dan butuh perhatian.

## 5. Performa

Perangkat: Chrome headless, 1440×900, render perangkat lunak, 20 CPU. Data contoh.

| Karakter | FPS | CPU (bagian satu inti) | Heap MB | Node DOM |
| --- | --- | --- | --- | --- |
| 1 | 60 | 0,12 | 4,0 | 550 |
| 3 | 60 | 0,14 | 4,3 | 666 |
| 10 | 60 | 0,20 | 4,5 | 1073 |
| 25 | 60 | 0,26 | 4,8 | 1465 |
| 50 | 60 | 0,29 | 5,2 | 1833 |

Stack asli (Control Plane + Executor + SurrealDB, runtime tiruan, 250 sesi): lihat `logs/perf-real-stack.log`.
Tidak ada polling baru untuk animasi. Belum diukur pada perangkat pengguna atau ponsel.

## 6. Regresi

| Pemeriksaan (kode final) | Hasil |
| --- | --- |
| Backend | 386/387; satu uji antrean gagal sekali, lalu 120/120 pada enam ulangan |
| `cargo fmt --check`, build | bersih |
| clippy | hanya peringatan lama |
| Frontend | 206/206 (baseline 191) |
| tsc, build, `git diff --check` | bersih |
| Office / kasus tepi / HUD / akun (browser) | 57/57, 8/8, 40/40, 5/5 |
| Walkthrough runtime tiruan / OpenCode asli / Batch 1 | 23/23, 21/21, 25/25 |
| 250 sesi: daftar p95 | 85 ms (target ≤300) |
| Perhatian tampil p95 | 103 ms (target ≤300) |
| Keputusan terkonfirmasi tampil p95 | 182 ms (target ≤500) |

Walkthrough Batch 1 dijalankan dari salinan `tests/walkthrough-b1.cjs`: dua baris pencari `Session ses-…` diganti `OpenCode 01`.

Tiga bug ditemukan dan ditutup selama batch ini, di luar temuan tinjauan:

- Potongan perabot membuat tiap karakter berukuran sebesar denah: kartu sorot dan bingkai fokus salah letak.
- Kartu izin tidak pernah tampil di inspector Office, padahal tanda perhatian mengarah ke sana.
- Nama berubah menjadi kode heksa saat rincian sesi lebih baru dari daftar (ditemukan di stack asli).

## 7. Tinjauan independen

9 temuan. 8 ditutup dengan uji yang gagal dulu (`tests/edges.cjs`, uji unit, uji server).
Temuan "tombol izin terpotong di ponsel pendek" tidak terbukti: tombol terjangkau di 375×667.

## 8. Walkthrough OpenCode asli

Lihat `logs/walkthrough-real.log`. Kuota gratis sudah pulih, tanpa layanan berbayar, satu eksekusi native pada satu waktu.

## 9. Catatan untuk Batch 3

| Catatan PM | Keadaan |
| --- | --- |
| Pesan kuota muncul dua kali | belum dikerjakan |
| Aktivitas masih "in progress" pada sesi selesai | belum dikerjakan |
| Tab inspector paling kanan terpotong | **ditutup** di Batch 2.1 |
| Kartu izin tidak terlihat saat diarahkan | **ditutup** di Batch 2.1 |
| ID sesi teknis terlalu dominan | berkurang; header inspector masih menampilkannya |
| Bahasa panel komunikasi tidak konsisten | belum dikerjakan |

## 10. Sisa

- Belum ada layar untuk memberi alias per sesi. Profil agen hanya satu per akun.
- axe melaporkan `label-content-name-mismatch` pada tiga tombol HUD (di luar karakter, kartu, dan daftar).
- Uji `r1_backing_off_keeps_the_order_and_can_be_cancelled` gagal sekali saat mesin sibuk, lalu 120/120 pada enam ulangan. Ia peka terhadap waktu.
- Uji `r3_http` (15 uji) waktu itu belum ada di repo; dimasukkan di Batch 2.2.
- Label nama berselang dua baris di ruang penuh; pada 1280×800 hurufnya kecil.

## Menjalankan ulang

```
npm run build
NODE_PATH=<playwright-core, axe-core> SHOTS=<dir> node tests/office.cjs
node tests/edges.cjs ; node tests/hud.cjs ; node tests/account.cjs ; SHOTS=<dir> node tests/shots.cjs
SP=<dir berisi bin/ dan node_modules> bash tests/run.sh real|perf
```
