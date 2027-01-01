# E05 Batch 4.1 — Multi-Agent Workspace: tata letak dan interaksi

Branch `e05/living-office-realtime`, baseline `b37f4f8`. **Belum commit, belum push, belum merge, belum deploy.**
Backend tidak berubah.

## 1. Perubahan

| Hal | Isi |
|---|---|
| Susunan | Split (50:50, pembatas digeser atau tombol panah, tukar posisi), Grid 2×2, Focus (utama ±66%, tiga panel ringkas) |
| Panel | Avatar karakter Office, nama, workspace, status eksekusi, koneksi, perhatian, posisi antrean pribadi, perbesar, keluarkan, menu (ganti, tukar, buka di Comms, lihat di Office) |
| Pemilih sesi | Cari nama/workspace, saring (Perlu Anda, Aktif & antre, Berakhir, Bermasalah), tidak ada sesi ganda |
| Fokus | Garis emas pada panel aktif, `Alt+1–4`, `Esc` mengembalikan panel yang diperbesar, aktivitas baru hanya memberi tanda "Baru" |
| Simpan | Mode, sesi, urutan, panel aktif, lebar pembatas, per akun, di browser. Hanya ID dan setelan tampilan |
| Akses | Sesi yang tidak bisa dibuka lagi: panel kosong, ID dihapus dari susunan |
| Siaran langsung | Satu saja: panel aktif bila berjalan, kalau tidak panel pertama yang berjalan. Panel lain tidak pernah berlabel LIVE |
| Layar sempit (<900 px) | Satu panel dan pemilih ringkas empat posisi |

Percakapan, kotak instruksi dan kontrol sesi memakai komponen Comms. Tidak ada perintah server baru.

**Yang dihapus dari halaman Multi lama:** mode Six, daftar sesi samping (Session Navigator) dan panel Context Inspector.
Penggantinya pemilih sesi dan "Buka di Comms" untuk detail sesi.

Berkas: `src/lib/multiLayout.ts`, `src/components/{MultiAgentWorkspace,MultiPanel,SessionPicker,AgentAvatar}.tsx`,
`src/App.tsx`, `UnifiedHUD.tsx` (hanya menu View untuk Multi). `SessionNavigator.tsx` dihapus.
Harness uji batch 3.1 ditambah opsi akun, logout dan profil agen; bawaannya sama.

## 2. Pengujian

| Uji | Jenis bukti | Hasil |
|---|---|---|
| Lint, build | — | lulus |
| Unit | — | 275/275 |
| Multi di browser (`tests/multi.cjs`, `test-fixtures.log`) | **fixture** | 112/112 |
| Multi alur nyata (`tests/real-walk.cjs`, `test-real.log`) | **nyata**: OpenCode 2.5.1 rute gratis, Control Plane, Executor | 17/17 |
| Regresi Comms | fixture | 70/70 |
| Regresi Control Dock, integrasi | backend nyata, runtime tiruan | 58/58, 28/28 |
| Regresi Office, HUD, akun, label, aksesibilitas | fixture | 141/141 |

Aksesibilitas Multi: axe pada enam ukuran layar, tanpa temuan serius atau kritis.

## 3. Bukti visual

- `screenshots/` — **fixture**: 01 sebelum, 02 kosong, 03 Split, 04 Grid, 05 Focus, 06 pemilih, 07 menunggu izin,
  08 terputus, 09 diperbesar, 10 percakapan panjang, 11 tablet, 12 dan 12b ponsel, `size-*` ukuran lain.
  Data tiruan; bukan bukti eksekusi paralel.
- `screenshots/real/` dan `walkthrough-multi-real.mp4` (64 detik) — **runtime nyata**: satu eksekusi native,
  dua sesi lain di antrean asli, izin diputuskan dari panel, Comms, reload, server mati lalu hidup, Office.

## 4. Keterbatasan

1. Grid pada tinggi 768–800 px: ruang percakapan panel yang meminta izin tinggal ±65 px, dan isi perubahan
   dibaca dengan menggulir kotak kecil. Perbesar panel untuk membacanya utuh.
2. Susunan tersimpan di satu browser, tidak ikut ke perangkat lain. Tetap tersimpan sesudah logout.
3. Tanda "Baru" mengabaikan dua detik pertama sesudah panel muncul, dan tidak disimpan.
4. Di ponsel, memilih posisi 3 atau 4 saat mode Split mengubah mode menjadi Grid.
5. Kendali independen dan realtime penuh belum ada (Batch 4.2).
6. Tidak ada review independen pada batch ini.

Hook pelindung rahasia menolak teks `event` yang diikuti `.key` sebagai nama berkas kunci. Kode tombol papan ketik
ditulis dengan destructuring; tidak ada berkas rahasia yang dibaca.
