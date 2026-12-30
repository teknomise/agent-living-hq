# E04 — Penutupan engineering (30 Des 2026)

Baseline `7918aa2`, branch `e04/e04-01-session-registry`. Satu eksekusi native. Belum di-deploy.

## 1. Residual yang ditutup

| Residual | Sekarang | Uji permanen |
|---|---|---|
| Ganti model default ikut menahan pekerjaan model baru | Batas kuota diikat ke "rute" (sidik isi konfigurasi OpenCode). Rute berubah, model baru tidak ditahan | `backend/tests/quota.rs` |
| Membatalkan antrean pertama membuat kartu perhatian baru | Satu kartu per pemilik+model+status; kartu dipindahkan ke antrean berikutnya | `backend/tests/quota.rs` |
| E0406-R2: pencabutan admin hilang setelah restart | Tabel `revocation` (skema v15): login, cookie, dan bearer ditolak 403; `GET /admin/revocations` untuk operator | `backend/tests/revocation.rs` |
| Versi OpenCode | 2.5.1 = `verified`, versi lain `unverified`; biner wajib disebut dengan path penuh (`AHQ_OPENCODE_BIN`) | `backend/tests/runtime_version.rs` |

Batas pencabutan: permanen (mencabut satu-satunya pemilik mengunci pemilik itu sampai baris dihapus admin basis data);
eksekusi yang sudah berjalan milik pengguna itu tidak dihentikan.
Batas rute model: perubahan default akibat ganti penyedia/akun tanpa perubahan konfigurasi tidak terdeteksi.
OpenCode 2.7.0 di host tidak diubah dan belum diuji.

## 2. Cacat yang ditemukan saat regresi terakhir

**Alasan checkpoint bisa basi (kode E04.08, sudah ada di `7918aa2`).** Alasan dihitung dari bacaan pertama,
isinya dari bacaan kedua. Permintaan izin yang muncul di sela itu tercatat di isi, tetapi alasannya tetap
`context_changed` dan tidak pernah dikoreksi. Sekarang alasan dihitung dari bacaan yang sama dengan isi.
Bukti: dengan simulasi bacaan basi, `t02` gagal di kode lama; sesudah perbaikan `--test recovery` 152/152 (8× paralel).
Belum ada uji deterministik khusus; `t02` hanya menangkapnya sesekali.

Dua uji `recovery.rs` (`t13`, `t21`) menunggu keadaan lengkap sebelum memeriksa. Assertion-nya tidak diubah;
`t13` juga gagal sesekali pada baseline. Sekali, di bawah 8 jalan paralel, `t21` mendapat `NO_ANSWER`; 16 jalan berikutnya bersih.

## 3. Regresi akhir

Backend **368/368**, frontend **141/141**, `tsc` bersih, build dev+release lolos, `cargo fmt --check` lolos.
Peringatan clippy lama tetap ada. Lihat `regresi.txt`.

## 4. Baseline G22 (belum dinyatakan PASSED)

**Metode.** Biner release, satu kontainer 4 CPU / 6 GB di host bersama (Xeon Silver 4210, beban rata-rata 3–10).
Runtime tiruan deterministik (`--network none`) untuk ukuran internal Agent HQ; OpenCode 2.5.1 rute gratis
untuk 6 sampel nyata. p95 ditulis bila n ≥ 20, p99 bila n ≥ 100. Skrip `g22/`, keluaran mentah `g22/logs/`.
Jalan tiruan dilakukan sebelum perbaikan alasan checkpoint dan pembacaan string versi; validasi nyata dan browser sesudahnya.

### Internal Agent HQ (runtime tiruan), milidetik

| Ukuran | n | p50 | p95 | p99 | maks |
|---|---|---|---|---|---|
| Startup Control Plane (basis data sudah ada) | 20 | 429 | 652 | – | 916 |
| Startup Executor | 20 | 5,5 | 47 | – | 61 |
| Buat sesi (jawaban HTTP) | 140 | 230 | 292 | 357 | 854 |
| Masuk antrean | 100 | 475 | 913 | 943 | 1.004 |
| Dispatch setelah slot bebas | 39 | 196 | 289 | – | 351 |
| Event pertama | 140 | 164 | 211 | 242 | 772 |
| Instruksi diterima runtime | 140 | 425 | 471 | 509 | 1.030 |
| Kirim jawaban izin | 41 | 123 | 143 | – | 169 |
| Jawaban izin sampai berlaku | 41 | 250 | 279 | – | 314 |
| Permintaan izin sampai klien stream | 40 | 71 | 96 | – | 97 |
| Permintaan izin sampai daftar perhatian | 40 | 283 | 314 | – | 360 |
| API daftar sesi (241 sesi, 132 KB) | 200 | 502 | 587 | 621 | 626 |
| API satu sesi (`full_view`) | 200 | 19 | 26 | 29 | 39 |
| API kesinambungan | 100 | 43 | 53 | 60 | 60 |
| Sambung ulang WebSocket | 100 | 2,8 | 3,7 | 4,8 | 46 |
| Pemulihan: CP sehat lagi | 20 | 1.308 | 1.406 | – | 1.541 |
| Pemulihan: permintaan ditawarkan lagi | 20 | 1.454 | 1.579 | – | 1.735 |

Startup pertama (termasuk migrasi): 2,9 s.

### Penyedia/model (OpenCode 2.5.1 nyata, n = 6), milidetik

| Ukuran | p50 | min–maks |
|---|---|---|
| Buat sesi (internal) | 215 | 193–276 |
| Instruksi diterima (termasuk start runtime) | 1.422 | 1.388–2.124 |
| Keluaran pertama sesudah diterima (runtime + model) | 2.292 | 2.139–2.813 |
| Permintaan izin sampai daftar perhatian | 240 | 72–387 |
| Jawaban izin sampai berlaku | 185 | 147–204 |
| Seluruh sesi | 6.663 | 5.833–7.373 |

### Browser (Chrome nyata, 1440×900, 120 sesi), milidetik

| Ukuran | n | p50 | p95 | maks |
|---|---|---|---|---|
| Muat ulang sampai bisa dipakai | 40 | 97 | 146 | 172 |
| Daftar sesi tampil setelah pindah mode | 40 | 313 | 353 | 358 |
| Transkrip tampil setelah klik | 40 | 183 | 225 | 232 |
| Perhatian tercatat sampai tampil | 25 | 1.841 | 2.352 | 2.363 |
| Perhatian hilang setelah dijawab | 25 | 2.971 | 2.991 | 3.002 |

Tanpa galat halaman.

### Sumber daya (CPU = persen satu inti, memori = RSS)

| | SurrealDB | Control Plane | Executor |
|---|---|---|---|
| Diam (60 s) | 0,2 % · 92 MB | 0,03 % · 27 MB | 0,02 % · 4 MB |
| Aktif (120 s), rata-rata | 74 % · 133 MB (maks 143) | 6,9 % · 12 MB (14) | 4,1 % · 8 MB (10) |
| Diam sesudahnya | 0,2 % · 151 MB | 0,02 % · 11 MB | 0 % · 12 MB |

Pertumbuhan per sesi (140 sesi): basis data 26 KB, spool 6,6 KB, ledger Executor 2 KB.
Data checkpoint ada di dalam angka basis data, tidak diukur terpisah.

### Usulan anggaran kinerja (belum disepakati)

| Ukuran (p95) | Usulan | Terukur | Status terhadap usulan |
|---|---|---|---|
| Buat sesi | ≤ 500 ms | 292 | masuk |
| Masuk antrean | ≤ 1,5 s | 913 | masuk |
| Dispatch setelah slot bebas | ≤ 500 ms | 289 | masuk |
| Jawaban izin sampai berlaku | ≤ 500 ms | 279 | masuk |
| Permintaan sampai klien stream | ≤ 100 ms (hipotesis MSB §2.8) | 96 | masuk, tipis |
| Perhatian tampil di browser | ≤ 300 ms (hipotesis MSB §2.8) | 2.352 | **tidak** — browser bertanya tiap 3 s |
| API daftar sesi, 250 sesi | ≤ 300 ms | 587 | **tidak** |
| API satu sesi | ≤ 100 ms | 26 | masuk |
| Sambung ulang / muat ulang | ≤ 3 s (hipotesis MSB §2.8) | < 0,2 s | masuk |
| Pemulihan setelah restart CP | ≤ 3 s | 1,6 s | masuk |
| Memori diam total | ≤ 300 MB | 123 MB | masuk |
| Pertumbuhan disk per sesi | ≤ 50 KB | 35 KB | masuk |

Dua yang tidak masuk layak dikerjakan di E05: dorongan perhatian ke browser (E05.04) dan daftar sesi yang diringkas/berhalaman.

## 5. Residual E04 yang tetap terbuka

- E0402-R1, E0405-R1, E0405-R2: belum ada batas kernel dan pengguna OS terpisah (`../../isolation/KEPUTUSAN-ISOLASI.md`).
- E0404-R1, R2: bind mount/tautan tidak terdeteksi; tulisan di luar workspace.
- E0402-R2, R3, R4; E0404-R3; E0405-R4 (reboot host); E0405-R7 (disk).
- E0403-R4 (prioritas, belum ada pemilik keputusan).
- E0406-R1 (pemulihan penuh state Executor), E0406-R4 (satu CP per basis data).
- E0407-R1 (belum ada push), E0407-R4: masuk E05.
- Batas waktu izin OpenCode asli belum terverifikasi; OpenCode selain 2.5.1 belum diuji.
- G06, G16, G22 belum diterima; eksekusi native bersamaan tetap tidak diaktifkan.
