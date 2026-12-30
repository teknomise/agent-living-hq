# Agent HQ — Laporan E04 untuk PM

> **Pembaruan 30 Des 2026:** dokumen ini keadaan sebelum penutupan. E04.10/11 sudah diterima PM dan di-commit; E0406-R2, E0410-R1, dan R2 sudah ditutup. Lihat `../e04-closure/README.md`.

30 Desember 2026. Cabang `e04/e04-01-session-registry`.

## 1. Ringkasan

- E04.01 sampai E04.11 sudah dikerjakan secara rekayasa.
- **E04 belum layak dinyatakan diterima penuh.** Gerbang G06 baru terpenuhi sebagian, dan G22 belum dijalankan.
- Agent HQ hanya boleh menjalankan **satu eksekusi native** pada satu waktu. Containment: DEGRADED.
- E04.10 dan E04.11 **belum di-commit**. Belum ada deploy, dan `main` tidak disentuh.

Saran saya: simpan E04.10/11, catat E04 sebagai "selesai dengan batas", lalu buka E05. Isolasi dan pengukuran kinerja tetap menjadi syarat sebelum dipakai orang lain.

## 2. Apa yang sekarang bisa dilakukan

- Membuat beberapa sesi OpenCode dari browser. Sesi berikutnya antre dan jalan sendiri.
- Menjawab permintaan izin dari browser.
- Tetap utuh sesudah browser dimuat ulang atau Control Plane dinyalakan ulang.
- Membatalkan antrean, mengirim instruksi lanjutan, dan melihat riwayat perintah.
- Melihat checkpoint dan pilihan pemulihan bila ada gangguan.
- Menahan pekerjaan saat penyedia model kena batas, habis kuota, menolak login, atau tidak tersedia.

## 3. Yang tidak bisa, dan akibatnya

| Keterbatasan | Akibat |
| --- | --- |
| Belum ada isolasi antarpengguna sistem operasi | runtime dapat menulis di luar workspace dan menjangkau layanan lain di server |
| Batas CPU, memori, dan proses tidak dipaksakan kernel | satu eksekusi dapat menghabiskan sumber daya server bersama |
| Hanya satu eksekusi native | antrean memanjang bila kerja banyak |
| Executor mati paksa | pekerjaan yang tak terbukti berakhir tetap ditahan sampai server boot ulang |
| Sisa kuota tidak diberikan OpenCode 2.5.1 | tidak ada peringatan sebelum kuota habis |
| Prioritas antrean selalu sama | pekerjaan mendesak tidak bisa didahulukan |

## 4. Paket kerja

| Paket | Keadaan |
| --- | --- |
| E04.01 Registry sesi | diterima |
| E04.02 Siklus hidup proses | ditutup |
| E04.03 Scheduler dan antrean | ditutup; prioritas belum ada |
| E04.04 Satu penulis per workspace | ditutup; bind mount di dalam workspace tidak dikenali |
| E04.05 Resource Manager | ditutup DEGRADED |
| E04.06 Command Ledger | selesai |
| E04.07 Attention Manager | ditutup |
| E04.08 Checkpoint | diterima dengan catatan |
| E04.09 Pemulihan | diterima dengan catatan |
| E04.10 Kendali kuota | selesai dikerjakan, **menunggu penerimaan** |
| E04.11 Uji konkurensi dan pemulihan | selesai dengan fixture; bagian native bersamaan BLOCKED |

## 5. Gerbang roadmap

| Gerbang | Isi | Keadaan |
| --- | --- | --- |
| G06 | identitas, isolasi, reservasi, perintah aman | **sebagian**: isolasi belum terbukti, lainnya teruji |
| G07 | siklus hidup dan pemulihan jujur | teruji; pergantian mode tampilan tidak diuji tersendiri |
| G17 | keutuhan realtime | teruji; kendali terminal belum dibuat (E05.08) |
| G22 | kinerja dan sumber daya terukur | **belum dijalankan**; anggaran belum disepakati |
| G16 | wewenang dan isolasi | uji penolakan wewenang lulus; isolasi OS belum terbukti |
| G18 | rilis dan rollback | belum dijalankan |

## 6. Hasil uji

| Uji | Hasil |
| --- | --- |
| Backend | 357 lulus, 0 gagal (sebelumnya 336) |
| Tampilan | 140 lulus, 0 gagal (sebelumnya 135) |
| Build, format, cek tipe | lulus; peringatan clippy hanya yang lama |
| Kuota T01–T18 | lulus |
| Skenario S01–S25 | semua punya uji atau walkthrough |
| Uji mutasi perlindungan kuota | 10 dari 10 tertangkap |
| Walkthrough Chrome + OpenCode 2.5.1 rute gratis | 16 pemeriksaan lulus, mencakup langkah 1–17 |

Cara membacanya:

- Sebagian besar skenario diuji dengan runtime tiruan. Proses database, Executor, dan Control Plane-nya asli.
- Galat batas dan kuota dipicu penyedia tiruan. Batas asli rute gratis **belum pernah teruji**.
- Uji mutasi dijalankan sebelum perbaikan hasil review. Perbaikan itu dibuktikan dengan uji yang gagal dulu, lalu lulus.
- Mutasi untuk integrasi hanya terbatas; bagian lain bersandar pada mutasi paket asalnya.

### Konkurensi

| Tingkat | Isi | Status |
| --- | --- | --- |
| A | beberapa sesi native tersimpan | terbukti di runtime asli |
| B | beberapa sesi native antre | terbukti di runtime asli |
| C | beberapa eksekusi bersamaan dengan fixture | terbukti di uji |
| D | beberapa OpenCode asli bersamaan dengan isolasi | **BLOCKED** |

### Review terpisah atas E04.10

Pemeriksa menemukan cacat yang lolos dari uji pelaksana. Yang terberat: laporan lama bisa menimpa keadaan kuota yang baru.
Enam temuan diperbaiki. Dua masih terbuka dan berdampak kecil:

- sesudah model bawaan diganti, sesi baru masih ditahan keadaan model lama sampai "Coba lagi" atau waktu tunggu lewat;
- item perhatian kuota muncul sebagai item baru bila antrean pertamanya dibatalkan.

## 7. Keputusan yang diperlukan

### K1. Menerima E04.10 dan mengizinkan commit E04.10/11

Saran: **terima dan commit ke cabang fitur**. Pekerjaan ini baru ada di satu server dan bisa hilang.
Repo bersifat publik, jadi berkas dipindai rahasia sebelum push.

### K2. Status E04

| Pilihan | Akibat |
| --- | --- |
| Catat "selesai dengan batas: satu eksekusi native" (**disarankan**) | E05 bisa jalan; G06 isolasi dan G22 tetap tercatat terbuka |
| Tahan E04 sampai isolasi dan G22 terpenuhi | menunggu administrator dan host uji sebelum E04 ditutup |

### K3. Memulai E05

Roadmap mensyaratkan inti E03, serta kontrak keadaan E04 untuk integrasi penuh. Keduanya ada.
Saran: **izinkan**, dengan syarat E05 tidak menganggap eksekusi native bisa bersamaan.
E06 mensyaratkan inti E04 dan Gate B. Gate B tidak dinilai dalam laporan ini.

### K4. Versi OpenCode

Server sekarang memasang OpenCode 2.7.0. Semua bukti E04 memakai 2.5.1.
Saran: **kunci 2.5.1** untuk Agent HQ sampai 2.7.0 diuji dengan walkthrough dan ukuran kemampuan yang sama.
Keputusan ini perlu sebelum deploy apa pun.

### K5. Isolasi

Rincian: `docs/isolation/KEPUTUSAN-ISOLASI.md`. Tiga hal yang diputuskan:

1. **Cara menjalankan runtime.** Saran: systemd sebagai peluncur, tanpa program berhak tinggi buatan sendiri.
   Harganya: menambah workspace menjadi pekerjaan administrator.
2. **Kebijakan jaringan runtime.** Runtime harus menjangkau penyedia model, tetapi tidak database dan layanan lain.
   Cara menyaringnya belum terbukti.
3. **Host uji** untuk purwarupa, sebelum dipasang di server bersama.

Saran waktu: selesaikan **sebelum Agent HQ dibuka untuk orang lain** atau diberi pekerjaan yang tidak dipercaya.

### K6. Pengukuran kinerja (G22)

Belum ada beban uji maupun anggaran. Saran: ukur dulu p95/p99 dan jejak sumber daya pada satu eksekusi, lalu PM menetapkan anggaran dari angka itu.

### K7. Deploy uji coba

Paket di `deploy/` belum lengkap: skrip pemasang ditolak pengaman rahasia, dan belum pernah dicoba.
Direktif E04 melarang deploy. Saran: putuskan sesudah K4, dan hanya untuk pemakaian pemilik sendiri selama isolasi belum ada.

### K8. Prioritas antrean

Belum ada pemiliknya. Saran: jadwalkan bersama E05 atau nyatakan tidak diperlukan.

## 8. Tindakan administrator server

| Tindakan | Membuka |
| --- | --- |
| Delegasi cgroup untuk Executor (`docs/verification/e04-05/ADMINISTRATOR.md`, langkah A) | batas CPU, memori, proses dipaksakan kernel |
| Pengguna dan unit terpisah sesuai K5 | syarat isolasi terverifikasi |
| Menjaga kapasitas disk server bersama | build dan uji tetap bisa jalan; sekarang bebas 41 GB, terpakai 79% |

Langkah A saja belum cukup untuk eksekusi bersamaan. Agen tidak menjalankan satu pun tindakan ini.

## 9. Residual lain

| ID | Isi | Arah |
| --- | --- | --- |
| E0406-R1 | pemulihan seluruh folder keadaan Executor tidak dikenali | terbuka |
| E0406-R4 | satu Control Plane per database | terbuka |
| E0406-R2 | pencabutan akses admin hilang saat restart | E05 |
| E0407-R1, R4 | perhatian belum didorong ke browser; dua tombol belum dicoba nyata | E05 |
| E0407-R3 | batas waktu izin di OpenCode asli belum diuji | UNVERIFIED |
| E0402, E0404, E0405 | bergantung pada isolasi atau boot ulang server | K5 |

## 10. Urutan langkah yang disarankan

1. Terima E04.10, commit dan push E04.10/11 (K1).
2. Tetapkan status E04 (K2) dan versi OpenCode (K4).
3. Terbitkan direktif E05 dengan batas satu eksekusi native (K3).
4. Sejalan dengan itu, siapkan host uji dan purwarupa isolasi (K5).
5. Tetapkan pengukuran G22 (K6).
6. Baru bahas deploy (K7).

## 11. Rujukan

- Laporan teknis 15 butir: `docs/verification/e04-11/README.md`
- Bukti E04.10: `docs/verification/e04-10/README.md`
- Keputusan isolasi: `docs/isolation/KEPUTUSAN-ISOLASI.md`
- Commit E04.08/09: `55a73b8`, `917444e`, `7a36f22`; HEAD lokal dan remote `7918aa2`

Berkas E04.10, E04.11, dan laporan ini belum ada di repo remote.
