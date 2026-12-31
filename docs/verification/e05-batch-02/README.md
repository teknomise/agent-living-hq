# AHQ-E05 Batch 2 — E05.03 aktivitas teramati dan Living Office

Cabang `e05/living-office-realtime`. Baseline: `355ab30` (Batch 1, sudah di-push). Batch 2 **belum di-commit**.

## 1. Penutupan Batch 1

- Commit `355ab307e245eea0cdec276a6bd8ccca8e0a50ef` ada di `origin/e05/living-office-realtime`. `main` tidak disentuh.
- Uji kuota `t05_t13` yang tidak tetap: balapan di produk, sudah diperbaiki di `355ab30`.
- Pencabutan tersimpan, logout saat stream aktif, dan ganti akun satu tab: ada uji regresinya di `355ab30`.

| Sisa Batch 1 | Keadaan |
|---|---|
| Karakter agen native belum digambar | Selesai di Batch 2 |
| Lencana "LIVE" menempel pada sesi selesai / data lama | Selesai di Batch 2 (§5) |
| Tombol akun sekali terpotong di 1440 | Nama akun kini tampil mulai 1600 px; HUD 40 kombinasi lulus |
| Chip hitungan tidak tampil di bawah 1280 | Tetap |
| Daftar sesi belum divirtualisasi; CPU diam naik karena pemeriksaan tiap 2 detik | Tetap |
| Papan PM Dashboard tidak diperbarui (belum ada tiket projek) | Tetap |

## 2. Karakter agen native

- Satu sesi = satu karakter. Identitas (label 4 karakter dan warna) dihitung dari id sesi. Reload, sambung ulang, ganti mode, dan percobaan baru tidak mengubahnya.
- Gambar karakter memakai `claude-waiting.png` yang sudah ada, dengan putaran warna. Denah tidak diganti.
- Pembeda tanpa warna: label, ikon aktivitas, dan ikon perhatian. Nama runtime ada di label aksesibel dan kartu.
- Tiga karakter lama (riset, operasi, waiting) diganti satu perender.

### Siapa yang tampil

| Keadaan sesi | Tampil |
|---|---|
| Antre, memulai, berjalan, menghentikan, tidak pasti | Ya |
| Punya permintaan perhatian terbuka | Ya |
| Selesai / gagal / dibatalkan | Beristirahat 10 menit sejak aktivitas terakhir |
| Lebih lama dari itu (riwayat) | Tidak; tetap ada di daftar sesi |

## 3. Aktivitas dan penempatan

Executor membaca event tool dari runtime. Yang dikirim hanya jenis kerja (`kind`, `since_ms`, `ended_ms`), tanpa perintah, nama berkas, atau isi.

| Aktivitas | Bukti | Ruang | Gerak |
|---|---|---|---|
| Memulai | status `starting` | Development | kerja |
| Bekerja (netral) | berjalan tanpa tool yang dikenal | Development | kerja |
| Membaca berkas | tool read/grep/glob/list/search, sesudah dipanggil | Research | kerja |
| Menulis berkas | tool write/edit/patch | Development | kerja |
| Menjalankan perintah | tool shell/bash | Development | kerja |
| Menjalankan uji | shell yang perintahnya memanggil test runner | Operations | kerja |
| Menunggu izin | permintaan izin native | ruang kerja terakhirnya | diam ringan |
| Mengantre | antrean server | Waiting Area | diam ringan |
| Menunggu sumber daya | alasan antrean sumber daya | Waiting Area | diam ringan |
| Menunggu kuota | alasan antrean penyedia | Waiting Area | diam ringan |
| Menghentikan | lifecycle | Development | kerja |
| Terputus | Executor tidak terhubung / tidak merespons | Command Center | tidak bergerak |
| Belum pasti | `unknown`, `cancel_unverified` | Command Center | tidak bergerak |
| Gagal, masih perlu keputusan | item perhatian terbuka | Command Center | tidak bergerak |
| Selesai, dibatalkan, gagal tanpa permintaan | status akhir | Pantry | tidak bergerak |

- Planning, Meeting, Focus, Print, Restroom tidak dipakai: tidak ada bukti aktivitas untuknya. Reception hanya pintu masuk.
- Pindah ruang antar jenis kerja ditahan minimal 1,5 detik. Perubahan status langsung berlaku.
- Tool disebut hanya sesudah runtime memanggilnya. Saat model masih menyusun isinya, tampil "Bekerja".
- Hanya panggilan yang berhasil disebut "Baru saja: …", paling lama 4 detik. Panggilan gagal tidak disebut.
- Tool web tampil sebagai "Bekerja", bukan membaca berkas.
- Teks di dalam tanda kutip atau heredoc tidak dianggap perintah uji.
- Runtime yang masih menyiapkan diri tampil "Memulai". Executor yang belum menjawab tampil "Belum dapat dipastikan".
- Tidak ada event pertanyaan untuk manusia dari adapter saat ini, jadi "menunggu jawaban" belum bisa ditampilkan.

## 4. Interaksi

- Arahkan atau fokus: kartu berisi agen, runtime, model, workspace, pekerjaan, aktivitas, status, perhatian, waktu terakhir, koneksi. Kartu di samping karakter, di dalam layar.
- Klik, Enter, atau sentuh: memilih sesi, membuka panelnya, tanpa menjalankan apa pun.
- Ikon perhatian di atas karakter membuka permintaan itu.
- Ruang penuh: karakter mengecil; sisanya dihitung "+N" dan bisa dibuka dari daftar.

## 5. Kejujuran status

Lencana sesi: `LIVE` hanya untuk proses berjalan yang terlihat lewat stream hidup. Selain itu: `ANTRE`, `MEMULAI`, `SELESAI`, `GAGAL`, `DIBATALKAN`, `TERPUTUS`, `BELUM PASTI`, `DATA LAMA`. Saat data lama, karakter berhenti bergerak.

## 6. Hasil T01–T24

| Uji | Hasil | Bukti |
|---|---|---|
| T01–T05 karakter, identitas, reload, sambung ulang | lulus | `officeActivity.test.ts`, `office.log`, `walkthrough-fake.log` |
| T06–T07 status dan tool mengikuti backend | lulus | `backend/tests/activity.rs`, `office.log`, walkthrough |
| T08–T09 antrean, terputus, tidak pasti | lulus | ketiganya |
| T10–T11 perhatian pada karakter yang benar | lulus | `office.log`, walkthrough |
| T12–T14 kartu, pilih, ganti mode | lulus | `office.log`, walkthrough |
| T15–T16 riwayat dan data lama | lulus | unit, `sessionBadge.test.ts`, `office.log` |
| T17 tidak bertumpuk | lulus | `officeLayout.test.ts`, `office.log` |
| T18 animasi tidak membuat aktivitas | lulus | `office.log` |
| T19 reduced motion | lulus | `office.log` |
| T20 tanpa data contoh | lulus | `office.log`, walkthrough |
| T21 HUD tidak terpotong | lulus, 40 kombinasi | `hud.log` |
| T22 sampai 50 karakter | lulus (fixture) | `office.log` |
| T23 pengaman E04 | lihat §9 | regresi backend |
| T24 target Batch 1 | lulus | §8 |

## 7. Walkthrough

**OpenCode 2.5.1 asli belum selesai.** Kuota rute gratis habis (`provider.free-limit`). Yang terlihat nyata: karakter muncul dan "Bekerja", satu antre, lalu satu gagal dan dua "Menunggu kuota" (`logs/walkthrough-real-quota.log`, `screenshots/real-opencode-quota-exhausted-1440x900.png`).

Langkah 1–17 dijalankan penuh dengan **runtime tiruan** di rantai asli (Chrome, Control Plane, Executor): `logs/walkthrough-fake.log`. Ini memeriksa alur produk. Ini bukan bukti tentang OpenCode, dan nama tool asli OpenCode belum teruji langsung.

Selalu satu eksekusi native. Semua gambar "banyak agen" bernama `fixture` adalah data buatan, bukan eksekusi paralel.

Rekaman: `walkthrough-fake-runtime.webp` (rangkaian tangkapan layar; perekam video tidak tersedia).

## 8. Performa

Mesin: server ini, 20 CPU, Chrome 154 headless, render perangkat lunak, 1440×900.

| Ukuran | Hasil | Target |
|---|---|---|
| FPS kosong / 3 karakter | 60 / 60 | 60 |
| FPS 50 karakter diam / berjalan | 60 / 60 | ≥30 |
| CPU browser (porsi satu utas), 50 karakter | 0,27 | — |
| Heap JS setelah 0 / 60 / 120 pembaruan | 4,6 / 5,2 / 5,3 MB | tidak terus naik |
| Node DOM, sama | 1141 / 1127 / 1127 | tidak terus naik |
| Ganti mode (2 sesi fixture) | 66 ms | — |
| Ubah aktivitas karakter sesudah frame | 14–19 ms | — |
| Perhatian tampil sesudah frame (fixture) | 29 ms | — |
| Rantai penuh 290 sesi: perhatian p95 | 102 ms | ≤300 ms |
| Rantai penuh: keputusan terkonfirmasi → tampil p95 | 182 ms | ≤500 ms |
| Rantai penuh: klik keputusan → bersih p95 (termasuk runtime) | 530 ms | — |
| Rantai penuh: daftar semua sesi p95 | 76 ms | ≤300 ms |
| Rantai penuh: ganti mode p95 | 82 ms | — |

Temuan performa: bayangan `drop-shadow` pada seluruh denah membuat FPS 12–26. Bayangan diganti lapisan bentuk tanpa filter; hasilnya 60. Tampilan bayangan sedikit berbeda.

## 9. Regresi

Pada revisi final (`logs/regresi.log`):

- Backend 387/387; `cargo fmt --check` dan build bersih; clippy hanya peringatan lama.
- Frontend 191/191; `tsc`, build, `git diff --check` bersih.
- Browser: Office 33/33, HUD 40/40, akun 5/5, walkthrough Batch 2 (tiruan) 22/22, walkthrough Batch 1 (tiruan) 25/25.

### Pemeriksaan terpisah

Satu pemeriksa membaca perubahan tanpa menjalankannya. Delapan temuan, semuanya diperbaiki dengan uji:

1. Tool yang gagal disebut "baru saja menulis".
2. Tool disebut sebelum dipanggil.
3. Teks dalam kutip dianggap menjalankan uji.
4. Sesi gagal dihitung aktif di ruang.
5. Tool web disebut membaca berkas.
6. "Baru saja" tidak pernah berakhir.
7. Runtime yang belum siap tampil "Bekerja" dan LIVE.
8. Executor yang belum menjawab tampil LIVE.

## 10. Sisa dan batas

- Walkthrough OpenCode asli harus diulang saat kuota pulih.
- Karakter berjalan lurus di lantai dan lewat tangga; dinding antar ruang tidak dihindari.
- Pada ruang sangat padat (baris rapat), label disembunyikan kecuali yang dipilih atau bertanya.
- Perintah uji dikenali dari daftar test runner; skrip buatan sendiri tampil sebagai "Menjalankan perintah".
- Bila event runtime terputus, jenis kerja dikosongkan dan tampil "Bekerja".
- FPS diukur tanpa GPU pada satu mesin; perangkat lemah dan ponsel belum diukur.
- Posisi karakter tidak diingat saat pindah mode; saat kembali ia langsung di tempatnya.

## 11. Cara menjalankan ulang

```
npm run build
NODE_PATH=<playwright-core> SHOTS=<dir> node docs/verification/e05-batch-02/tests/office.cjs
NODE_PATH=<playwright-core> node docs/verification/e05-batch-02/tests/hud.cjs
SP=<scratch> bash docs/verification/e05-batch-02/tests/run.sh real|perf
```

`walkthrough.cjs` dengan runtime tiruan: tambahkan `FAKE=1 RUNTIME_BIN=/bin2/fake-oc-server.py`.
