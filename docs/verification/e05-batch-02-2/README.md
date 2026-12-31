# E05 Batch 2.2: penutupan Living Office

Branch `e05/living-office-realtime`. Desain kantor, karakter, furnitur, pose, navigasi, dan mekanisme `+N` tidak diubah.

## 1. Uji antrean yang sesekali gagal

`r1_backing_off_keeps_the_order_and_can_be_cancelled`.

**Penyebab (terbukti dengan pengintai 5 ms di salinan uji):** saat antrean terdepan dikirim ulang, sekitar 140 ms ia berstatus `REQUESTED` tanpa posisi. Selama celah itu yang kedua terbaca posisi 1, bukan 2. Server uji mengirim ulang tiap sekitar 2 detik, jadi di mesin sibuk pembacaan bisa jatuh di celah itu.

**Perbaikan:** jeda ulang uji ini dijadikan 8 detik, dan posisi dibaca di dalam jeda pertama. Asersi lama tetap; ditambah asersi bahwa tidak ada kirim ulang selama pembacaan. Sepuluh ulangan serentak: 200/200.

**Perilaku produk yang tersisa:** angka posisi yang kedua memang turun sesaat selama kirim ulang. Urutan eksekusi tidak berubah. Kode antrean tidak diubah di batch ini.

## 2. Uji `r3_http`

- Asal: dirakit `docs/verification/e04-b1-r3/tests/gen.py` dari harness `tests/sessions.rs` dan `body_http.rs` (keduanya sudah di repo).
- Beda badan uji terhadap `body_http.rs` hanya dua, keduanya tercatat: 503→502 (E04.06 N2) dan hitungan antrean (E04.03).
- Kini di `backend/tests/r3_http.rs`, berfitur `historical`: `cargo test` biasa tidak menjalankannya.
- Jalankan: `cargo test --locked --features historical --test r3_http`.

## 3. Aksesibilitas HUD

`label-content-name-mismatch` ada di lebih banyak tombol daripada tiga yang terlihat di 1440 px. Semua diperbaiki: nama aksesibel kini memuat teks yang terlihat. `tests/a11y.cjs`: nol temuan serius pada 390, 768, 1024, 1280, 1440, dan 1920.

## 4. Label karakter

- Minimal 10 px di layar (terukur 10,1 px di 1280×800 dan 1440×900), sebelumnya sekitar 6 px.
- Satu baris di lantai bawah kaki. Nama lengkap bila muat; bila karakter berdekatan hanya nomornya (`07`). Nama lengkap tetap ada di kartu sorot, daftar `+N`, dan pembaca layar.
- `tests/labels.cjs`: 1, 10, 50, dan 40 agen mengantre; tidak ada plat nama menimpa plat, badan karakter lain, tanda perhatian, atau `+N`.

## 5. Rekaman gerak

`screenshots/movement-fixture.mp4` (H.264) dan `.webp` (animasi, 318 bingkai). `tests/play.cjs`: Chrome memuat MP4, waktunya berjalan, gambarnya berubah. Data contoh.

Tangkapan akhir: `screenshots/` (data contoh, 1440×900 dan 1280×800).

## 6. Verifikasi

| Pemeriksaan | Hasil |
| --- | --- |
| Backend, uji utama | 372/372 |
| Backend, regresi historis `r3_http` | 15/15 |
| `cargo fmt --check`, build, clippy | bersih / hanya peringatan lama |
| Frontend | 211/211 |
| tsc, build, `git diff --check` | bersih |
| Office, kasus tepi, HUD, akun | 57/57, 8/8, 40/40, 5/5 |
| Aksesibilitas, label | 6/6, 25/25 |
| Walkthrough tiruan, Batch 1, OpenCode asli | 23/23, 25/25, 21/21 |
| 1 / 10 / 50 karakter | 60 FPS (`logs/office.log`) |

Stack asli, 250 sesi (`logs/perf-real-stack.log`): daftar p95 80 ms (target ≤300), perhatian tampil p95 102 ms (≤300), keputusan terkonfirmasi tampil p95 172 ms (≤500).

## 7. Sisa

- Catatan Batch 3: pesan kuota dobel; "in progress" pada sesi selesai; ID sesi di header inspector; bahasa panel komunikasi.
- Posisi antrean turun sesaat selama kirim ulang (bagian 1).
- Belum ada layar untuk alias per sesi.
- Belum diukur di perangkat pengguna atau ponsel fisik.
- Salinan uji browser di `e05-batch-01` dan `e05-batch-02` memakai nama tombol lama; yang berlaku ada di `e05-batch-02-1/tests`.
