# AHQ-E05 Batch 5.4 — Pengerasan keamanan dan penutupan Terminal Viewer

Cabang `e05/living-office-realtime`, di atas `249f136`. Memuat pekerjaan Batch 5.2, 5.3, dan 5.4.
Terminal tetap **hanya baca**. Tidak ada merge, deploy, atau perubahan host.

Semua rahasia pada uji dan bukti adalah buatan (berisi `SYNTH`).

## 1. Matriks penerimaan E05.08

Teks roadmap: "PTY input/output/resize and authorized controller". Keputusan PO: terminal hanya baca.

| Butir | Status | Keterangan |
|---|---|---|
| Lihat keluaran shell agen | Terpenuhi | Snapshot, streaming, riwayat per attempt |
| Ikuti langsung | Terpenuhi | p95 937 ms sampai ke layar (runtime asli) |
| Sambung ulang | Terpenuhi | Dari record terakhir, tanpa ganda |
| Pindah mode tanpa kehilangan sesi | Terpenuhi | Office, Comms, Multi membuka Terminal |
| Ubah ukuran | Terpenuhi untuk tampilan | Lebar, huruf, perbesar. Tidak ada resize PTY runtime |
| Akses berizin dan dicabut | Terpenuhi | Pemilik workspace saja; pencabutan memutus stream |
| Input PTY | **Tidak dikerjakan** (keputusan PO) | Tidak ada jalur tulis; 405 untuk metode tulis |
| Controller tunggal | **Tidak dikerjakan** | Hanya relevan bila input ada |
| Target p95 ≤ 1.000 ms | Terpenuhi | Target blueprint 50 ms tetap tidak tercapai (polling) |

Butir input dan controller tetap terbuka pada E05.08.

## 2. Jalur keluaran ke browser

Pengurangan bersama ada di `backend/src/redact.rs`, memakai penyensor `terminal.rs`.
Semua dilakukan di server. Data lama yang sudah tersimpan disaring saat dibaca.

| Jalur | Sebelum | Sesudah |
|---|---|---|
| `GET /ws` (stream eksekusi): snapshot, delta, resync | mentah | disaring; snapshot dibersihkan dari awal spool |
| `attempts[].output`, `report`, `exit`, `evidence` | mentah | disaring |
| Diagnostik, lifecycle, izin tertunda, alasan perhatian | mentah | disaring |
| `/attention` (detail, bukti, aksi) | mentah | disaring |
| `/sessions/{sid}/commands` (hasil perintah) | mentah | disaring |
| Continuity (termasuk galat penyedia dan `outcome`) | mentah | disaring |
| Penolakan balasan izin dan jawaban 502 | mentah | disaring |
| Rute eksekusi publik (`public_view`) | sebagian | seluruh jawaban disaring |
| Terminal GET dan `/ws/terminal` | disaring | disaring |
| Salin, teks biasa, ekspor transkrip | dari data mentah | dari data yang sudah disaring |

Bila penyaringan gagal, hasilnya kosong, bukan mentah.

Perubahan pendukung:

- Jawaban event Executor dibatasi 600 KiB, agar muat dalam bingkai IPC 1 MiB.
- Baris panjang yang memuat hal sensitif tidak dipotong. Ia ditahan sampai 512 KiB, lebihnya disembunyikan.
- Dalam percakapan, kalimat biasa dan kode tidak disensor. Hanya setelan dan kunci berbentuk dikenal.

### Batas penyensoran

Penyensor hanya mengenali bentuk tertentu: nama yang menandai rahasia, awalan kunci yang dikenal,
kredensial di alamat, blok private key, dan kata sandi runtime sendiri.

Yang **bisa lolos**:

- rahasia tanpa nama atau awalan;
- rahasia yang disandikan, dipecah, atau dieja;
- di percakapan: kata sandi berupa huruf saja, juga sesudah opsi seperti `--password`;
- `curl -u user:pass`.

Pemilik harus tetap menganggap keluaran bisa memuat data sensitif.

## 3. Pencabutan akses

Server menghentikan stream dan mengirim `{"kind":"revoked"}`. Browser mengosongkan buffer,
teks biasa, pencarian, pilihan teks, dan stream eksekusi sesi itu.

| Ukuran | Hasil |
|---|---|
| Server berhenti sesudah pengalihan (uji backend) | 57 ms |
| Sesi berjalan: layar browser bersih | 0,39–0,52 detik |
| Sesi selesai: layar browser bersih | 0,7–2,0 detik (cadangan: cek ulang tiap 10 detik) |
| Logout di tab lain: layar bersih | 0,13–0,16 detik |
| Logout: server mulai menolak | 0,14–0,17 detik |

Browser bisa lebih dulu menutup stream karena berita workspace tiba lebih cepat.
Workspace lain milik pemilik yang sama tetap bisa dibuka.

## 4. Perbaikan UX

- Status memisahkan eksekusi dari perintah: `Eksekusi berakhir · Semua perintah berhasil`,
  `· 1 perintah gagal`, `· hasil N perintah tidak diketahui`, `· N perintah tidak dijalankan`.
  Baris perintah: `Perintah gagal (exit 1)`.
- Pembaca yang mengikuti attempt terbaru dipindahkan ke attempt baru. Pembaca yang memilih attempt
  lama, mencari, atau menggulir riwayat tetap di tempat dan diberi tahu.
- Riwayat: T1–T30 ada, masing-masing sekali, saat viewer dibuka lagi, dan T1 bisa digulir.

## 5. Tiga regresi lama

| Uji | Perubahan |
|---|---|
| Multi 4.1 responsif | Tombol kini "Izinkan sekali" atau "Baca & putuskan"; tombol "Tolak" juga diperiksa |
| Closing, pengalihan workspace | Sesuai S4: attempt dibatalkan; claim tidak dilepas sebelum penghentian terbukti |
| Closing, daftar workspace | Menunggu sampai hilang, batas 5 detik (hilang dalam 869 ms) |

Satu asersi di `terminal.cjs` (T16) mengikuti label status baru dengan arti yang sama.

## 6. Review independen

Satu peninjau yang sama, hanya membaca kode, tiga putaran.

| Temuan | Tingkat | Disposisi |
|---|---|---|
| B1 galat penyedia di continuity dan balasan izin mentah | Pemblokir | Diperbaiki; **dinyatakan tertutup** |
| B2 pemotongan baris panjang memecah alamat atau kunci | Pemblokir | Diperbaiki dua kali; **dinyatakan tertutup** |
| M1 kredensial sesudah celah di percakapan | Wajib | Diperbaiki; tertutup |
| M2 snapshot kosong karena batas IPC | Wajib | Diperbaiki; tertutup |
| M3 kode dan kalimat di percakapan rusak | Wajib | Diperbaiki; sisa kalimat sesudah opsi diperbaiki sesuai saran peninjau |
| Token panjang sesudah `Bearer` terpecah | Kecil | Diperbaiki, dengan uji |
| N1 aturan percakapan transport CLI | Kecil | Diperbaiki |
| N3 tool shell yang ditolak dihitung berhasil | Kecil | Diperbaiki |
| N4 teks tertinggal bila cek ulang gagal | Kecil | Diperbaiki |
| N2 baris pertama disembunyikan pada keluaran terpotong | Kecil | Residual |

Dua perbaikan terakhir (kalimat sesudah opsi, `Bearer`) tidak ditinjau ulang. Keduanya punya uji.
Isolasi akun, workspace, sesi, attempt, dan S4: tidak ada temuan.

## 7. Hasil uji pada source final

| Gerbang | Hasil |
|---|---|
| Backend, semua suite termasuk historis | 504 lulus, 0 gagal |
| `fmt` | bersih |
| `clippy` | 28 peringatan lama, 0 di berkas yang diubah |
| Frontend unit | 344/344 |
| `tsc`, build | bersih |
| Office / HUD / akun / edges / labels / a11y | 57 / 40 / 5 / 8 / 25 / 6 |
| Comms / Dock / integrasi | 70 / 58 / 28 |
| Multi 4.1 / 4.2 | 112 / 125 |
| Kontrol 4.2 / loop / guard / walkthrough 4.3 | 52 / 0 di atas batas / 20 / 20 |
| Auth 5.1 / 5.1.1 | 40 / 30 |
| Terminal / temuan review 5.3 | 100 / 10 |
| Uji baru 5.4 (`tests/hardening.cjs`) | 34/34, tiga kali berturut-turut |
| OpenCode 2.5.1 asli (`tests/real.cjs`) | 15/15 |

Pada regresi penuh, `hardening.cjs` sekali 33/34. Halaman ponsel yang baru login menimpa pilihan
tab sebelum dimuat ulang. Itu balapan di skrip; skrip kini menunggu dulu. Suite lain tidak diulang.

### Asli dan fixture

| Bukti | Sumber |
|---|---|
| `tests/real.cjs`, `screenshots/real-*.png`, `walkthrough-opencode.mp4`, angka latensi | OpenCode 2.5.1 asli, rute gratis `opencode/big-pickle` |
| `tests/hardening.cjs`, `screenshots/0*.png` | runtime tiruan dari uji backend (rahasia, escape, celah, pencabutan) |
| Suite Office sampai Multi | API tiruan di browser |

`hardening.cjs` memeriksa isi mentah yang diterima browser: sekitar 310 jawaban HTTP (1,1 MB) dan
325 frame dari tiga WebSocket. Tidak ada kredensial buatan atau escape berbahaya.

Walkthrough (45 detik) memuat: buka dari Office, Terminal, keluaran bertahap, compiler error,
sesi lain yang berhasil, attempt baru lewat Comms, putus dan sambung ulang, attempt lama, logout.

## 8. Performa

| Ukuran | Hasil |
|---|---|
| Dicetak → tampil (asli, 30 baris) | p50 490 ms, p95 937 ms, maks 985 ms (jalan sebelumnya p95 928 ms) |
| Pesan diterima → tampil | p50 12 ms, p95 19 ms |
| Thread utama selama keluaran | 6 % |
| Heap selama keluaran | 8,0 → 11,2 MB |
| Buka-tutup 5 → 35 kali | 10,0 → 10,6 MB; elemen tetap 849 |
| Stream terminal sesudah selesai atau ditutup | 0 |
| Viewer selesai | 2 permintaan dalam 21 detik (cek hak baca) |
| Diam 60 detik | 10 permintaan, 0 soket baru |
| Tanpa shell berjalan | tidak ada pembacaan keluaran runtime (uji backend) |
| Sesi atau proses tambahan karena viewer | tidak ada |

| Berkas bundle | Sebelum 5.3 | Final |
|---|---|---|
| JS utama | 731,72 kB (gzip 208,41) | 743,47 kB (gzip 212,35) |
| CSS utama | 79,95 kB (gzip 13,28) | 81,53 kB (gzip 13,49) |
| Potongan Terminal | — | 392,93 kB (gzip 101,89) + CSS 3,93 kB |

## 9. Residual

- Batas penyensoran pada bagian 2.
- Keluaran yang terpotong karena batas 2 MiB kehilangan baris pertamanya, walau awalnya utuh.
- Baris di atas 4 KiB yang memuat kata sensitif baru tampil saat barisnya selesai.
- Satu event runtime di atas 600 KiB masih lewat sendirian; di atas 1 MiB akan gagal.
- Bila pembacaan riwayat gagal, snapshot stream eksekusi kosong.
- Posisi baca disimpan sebagai nomor baris; bergeser bila lebar atau huruf berubah.
- Layar menyimpan 5.000 baris.
- Hanya Chrome. Ponsel diemulasi.
- Shell milik sub-agen tidak dikumpulkan. Transport CLI tidak punya terminal.
- Pengalihan workspace hanya lewat perubahan database; deteksi server sekitar 2 detik.

## 10. Wajib sebelum deployment: `AHQ_STATE_DIR`

Unit server di `deploy/` memakai `ProtectHome=yes`. Tanpa `AHQ_STATE_DIR`, Control Plane tidak bisa
menyimpan logout yang belum diterima database. Setel ke folder yang bisa ditulis layanan, misalnya
`/var/lib/agent-hq/cp`, mode 0700. Konfigurasi host tidak diubah di batch ini.

Papan PM Dashboard tidak diperbarui: tidak ada tiket, dan kredensialnya tidak boleh dibaca agen.

## 11. Menjalankan ulang

`SP=<folder kerja> tests/run.sh real|fake <skrip>.cjs`. Folder kerja memuat `bin/` (server, executor,
`poc-fixture`, `surreal` 4.0.2, `opencode` 2.5.1, `fake-oc-server.py` dari `session_harness.rs`) dan
`node_modules/` (`playwright-core` 1.66.1, `axe-core`).
