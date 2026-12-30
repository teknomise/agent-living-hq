# E04 — Laporan konsolidasi (E04.01–E04.11)

> **Pembaruan 30 Des 2026:** dokumen ini keadaan sebelum penutupan. E04.10/11 sudah diterima PM dan di-commit; E0406-R2, E0410-R1, dan R2 sudah ditutup. Lihat `../e04-closure/README.md`.

Cabang `e04/e04-01-session-registry`. E04.10 dan E04.11 **belum di-commit**. Containment **DEGRADED**.

Kelas bukti: SOURCE VERIFIED, TEST VERIFIED, RUNTIME VERIFIED, UNVERIFIED, BLOCKED, NOT RUN.
"TEST VERIFIED" memakai proses asli (database, Executor, Control Plane) dengan runtime tiruan.

## 1. Verdict

| Pertanyaan | Jawaban |
| --- | --- |
| Implementasi rekayasa E04.01–E04.11 | selesai |
| Uji integrasi | selesai (fixture dan satu runtime native) |
| Konkurensi native | **BLOCKED** |
| Isolasi produksi | **UNVERIFIED** |
| Epic E04 diterima final | **belum**; gerbang G06, G22 belum terpenuhi |

## 2. Commit E04.08 dan E04.09

`55a73b8` (backend), `917444e` (tampilan), `7a36f22` (bukti), lalu penutupan sampai `7918aa2`. Sudah di-push.

## 3. Sebelas paket kerja

| Paket | Hasil wajib (roadmap) | Keadaan |
| --- | --- | --- |
| E04.01 Session Registry | identitas native stabil dan kepemilikan | diterima (`ab9b3a4`) |
| E04.02 Supervisor | generasi proses, pembersihan, penghentian berbatas | ditutup (`d3848c4`) |
| E04.03 Scheduler dan antrean | penerimaan menurut sumber daya, wewenang, ketersediaan | ditutup (`b6af4aa`); prioritas tetap 0 |
| E04.04 Reservasi workspace | tepat satu penulis terkelola | ditutup; bind mount dalam workspace tidak dikenali |
| E04.05 Resource Manager | batas terukur yang dipaksakan | ditutup **DEGRADED**; batas kernel BLOCKED |
| E04.06 Command Ledger | simpan sebelum kirim, tanpa ulang buta | selesai (`03ac1ec`) |
| E04.07 Attention Manager | permintaan native, tolak jawaban basi | ditutup |
| E04.08 Checkpoint | revisi, bukti, sisa kerja | diterima dengan catatan; sisa kerja tidak diketahui |
| E04.09 Recovery | kegagalan browser/API/executor/DB dibedakan | diterima dengan catatan |
| E04.10 Kuota | tahan pada batas teramati, tanpa biaya tambahan | diimplementasikan, menunggu PM ([bukti](../e04-10/README.md)) |
| E04.11 Konkurensi dan recovery | uji independen konkurensi dan kegagalan | fixture selesai; native BLOCKED |

## 4. Gerbang roadmap

Definisi dari System Blueprint.

| Gerbang | Definisi asli | Paket | Keadaan |
| --- | --- | --- | --- |
| G06 | Identitas stabil, **isolasi**, reservasi eksklusif, kirim tak pasti tidak diulang, permintaan basi ditolak | 01, 03, 04, 06, 07 | **sebagian**: semua TEST VERIFIED kecuali isolasi (UNVERIFIED) |
| G07 | Browser lepas dan ganti mode tidak mengubah sesi; restart Control Plane berdiri sendiri; kegagalan supervisor/DB/server direkonsiliasi jujur | 02, 08, 09, 11 | TEST VERIFIED; restart RUNTIME VERIFIED; ganti mode tidak diuji tersendiri |
| G17 | Snapshot/replay/gap, dedupe, revisi bersamaan, tanpa langganan atau kendali tak berwenang, klien lambat terisolasi | 06, 07, 11 | TEST VERIFIED; kendali terminal belum ada (E05.08) |
| G22 | Beban terukur, p95/p99/jejak, kelebihan beban yang anggun, batas dan kapasitas nyata, anggaran disepakati | 05, 11 | **NOT RUN**: p95/p99 dan anggaran belum ada |
| G16 (terkait) | Autentikasi, grant, **isolasi OS**, rahasia, uji negatif | 05, 07 | uji negatif wewenang TEST VERIFIED; isolasi OS UNVERIFIED |
| G18 (terkait) | Rilis dan rollback dapat diulang | – | NOT RUN; paket deploy uji coba belum lengkap |
| G09 (terkait) | Kesinambungan kerja dan bukti | 08 | TEST VERIFIED |

## 5. E04.10, T01–T18

T01–T18 lulus (TEST VERIFIED). Rincian, matriks kemampuan, dan hasil review: [../e04-10/README.md](../e04-10/README.md).
Sisa kuota: UNSUPPORTED. Batas rute gratis asli: UNVERIFIED.

## 6. S01–S25

| No | Skenario | Uji | Kelas |
| --- | --- | --- | --- |
| S01 | beberapa sesi serentak | `e04_integration::s01_s02` | TEST; RUNTIME (walkthrough, satu eksekusi) |
| S02 | antre menurut kapasitas | `e04_integration::s01_s02`, `queue::t01` | TEST; RUNTIME |
| S03 | dua penulis satu workspace | `e04_integration::s03_s04_s05`, `queue::t06` | TEST (fixture) |
| S04 | dua workspace bersamaan | `e04_integration::s03_s04_s05` | TEST (fixture); native BLOCKED |
| S05 | menghentikan satu tidak mengenai lain | `s03_s04_s05`, `lifecycle::t14` | TEST (fixture) |
| S06 | izin muncul, dijawab di browser | walkthrough langkah 6, 7 | RUNTIME |
| S07 | dua izin tidak tertukar | `attention::t03` | TEST |
| S08 | WebSocket putus saat attention menunggu | `e04_integration::s08`, `streaming::t03/t04` | TEST |
| S09 | jawaban izin tanpa balasan | `recovery::t18` | TEST |
| S10 | restart Control Plane dengan kerja, antrean, attention | `e04_integration::s10` | TEST; RUNTIME (langkah 9) |
| S11 | Executor gagal saat runtime bekerja | `lifecycle::t16`, `recovery::t13` | TEST |
| S12 | database habis waktu sebelum ack | `commands::t08`, `recovery::t16` | TEST |
| S13 | permintaan ganda dan reload | `sessions::r2c_t09`, `commands::t04` | TEST |
| S14 | tekanan sumber daya menahan kirim | `resources::t07…` | TEST |
| S15 | kuota habis menahan kerja terkait | `quota::t06`, `t11` | TEST |
| S16 | workspace berubah sesudah checkpoint | `recovery::t06` | TEST |
| S17 | follow-up tetap identitas native | `recovery::t03`, walkthrough 15 | TEST; RUNTIME |
| S18 | pulih dari checkpoint tanpa sesi native | `recovery::t26` | TEST |
| S19 | aksi pengguna tak berwenang | `attention::t08`, `recovery::t21_t22` | TEST |
| S20 | recovery berulang tanpa eksekusi tambahan | `recovery::t21_t22`, `t26` | TEST |
| S21 | batal saat scheduler mengirim | `queue::t17` | TEST |
| S22 | keturunan hidup sesudah runtime mati | `sessions::r4_t01` | TEST |
| S23 | reservasi tidak bocor | `all_settled` di `e04_integration.rs` | TEST; RUNTIME (langkah 17) |
| S24 | keadaan konsisten antar bagian | `recovery::t27`, `all_settled` | TEST |
| S25 | status browser sama dengan backend | walkthrough, `tests/*.test.ts` | RUNTIME |

E0407-R2 (sambung ulang WebSocket): ditutup oleh S08. E0407-R3 (batas izin di runtime): Agent HQ tidak lagi
menawarkan izin yang sudah dicabut diam-diam (uji gagal dulu, lalu lulus). Perilaku batas waktu izin OpenCode asli
sendiri: **UNVERIFIED**.

## 7. Walkthrough browser nyata

Chrome + OpenCode 2.5.1, rute gratis `opencode/big-pickle`, biner bukan uji, workspace sekali pakai.
16 pemeriksaan (mencakup langkah 1–17 direktif) semuanya PASS, termasuk tanpa galat halaman (`logs/walkthrough-nyata.txt`, `screenshots/`, `tests/`).
Dua putaran awal gagal karena skrip walkthrough sendiri.

## 8. Konkurensi: fixture dan native dipisah

| Tingkat | Isi | Status |
| --- | --- | --- |
| A | beberapa sesi native tersimpan | RUNTIME VERIFIED |
| B | beberapa sesi native antre | RUNTIME VERIFIED |
| C | beberapa eksekusi bersamaan dengan fixture | TEST VERIFIED |
| D | beberapa OpenCode native benar-benar bersamaan dengan isolasi terbukti | **BLOCKED** |

Membuka D memerlukan: pengguna terpisah per slot, delegasi cgroup v2, isolasi berkas per workspace, pembatasan
jaringan lokal, kode Executor yang memakai unit itu, lalu uji V1–V12. Lihat
[KEPUTUSAN-ISOLASI.md](../../isolation/KEPUTUSAN-ISOLASI.md).

## 9. Regresi dan mutasi

| Pemeriksaan | Hasil |
| --- | --- |
| `cargo test --locked` + uji R3 (15) | 357 lulus, 0 gagal (dasar 336) |
| `cargo fmt --check`, `cargo build --locked` | lulus |
| `cargo clippy --all-targets` | hanya peringatan lama (lib 7, foundation 7, streaming 10) |
| `npm test` | 140 lulus, 0 gagal (dasar 135) |
| `npx tsc --noEmit`, `npm run build`, `git diff --check` | lulus |
| walkthrough browser | 16/16, diulang dengan biner sesudah perbaikan review |

Mutasi E04.10: 10 dari 10 tertangkap. Mutasi E04.11: hanya pembacaan ulang izin (uji gagal tanpa perbaikan).
Invarian integrasi lain bersandar pada mutasi paket asalnya; tidak diulang di sini.

## 10. Residual terbuka

| ID | Isi | Menunggu |
| --- | --- | --- |
| E0402-R1, E0405-R1, E0405-R2 | tanpa batas kernel dan pengguna terpisah | administrator, Aris |
| E0404-R1 | bind mount dan tautan di dalam workspace tidak dikenali; tidak diuji di E04.11 | administrator |
| E0404-R2 | runtime dapat menulis ke luar workspace | keputusan Aris |
| E0402-R2/R3/R4, E0404-R3, E0405-R4 | tuntas hanya sesudah host boot ulang | – |
| E0403-R4 | prioritas selalu 0 | pemilik belum ditunjuk |
| E0405-R7 | disk host bersama sempit | administrator |
| E0406-R1, R4 | pemulihan seluruh folder Executor; satu Control Plane per database | terbuka |
| E0406-R2 | pencabutan admin hilang saat restart | E05 |
| E0407-R1, R4 | attention tidak didorong; dua tombol belum dilalui nyata | E05, E05.04 |
| E0410-R1, R2 | rute bawaan lama; item attention baru sesudah pembatalan | terbuka |
| – | OpenCode host kini 2.7.0, tidak diuji | PM |
| – | OpenCode asli ikut mati bersama Executor yang dibunuh; workspace ditahan sampai boot ulang | – |

## 11. Keputusan Product Owner

1. Terima E04.10 dan izinkan commit E04.10/E04.11.
2. E04 ditutup sebagai "DEGRADED, satu eksekusi native", atau ditahan sampai D dan G22.
3. Tiga keputusan isolasi: cara peluncuran, kebijakan jaringan, host uji.
4. Beban dan anggaran untuk G22.
5. Pemilik prioritas antrean (E0403-R4).

## 12. Tindakan administrator

Langkah A di [../e04-05/ADMINISTRATOR.md](../e04-05/ADMINISTRATOR.md) (delegasi cgroup), pengguna dan unit sesuai
keputusan isolasi, serta kapasitas disk. Tidak ada satu pun dijalankan agen.

## 13. Kelayakan menutup E04

**Belum layak ditutup penuh.** G06 (isolasi) dan G22 belum terpenuhi. Layak dicatat sebagai selesai secara rekayasa
dengan batas satu eksekusi native.

## 14. Kelayakan masuk E05

Roadmap mensyaratkan E05: inti E03, dan kontrak keadaan E04 untuk integrasi penuh. Kontrak itu sudah ada dan teruji,
jadi E05 **layak dimulai** bila PM mengizinkan. E05 tidak boleh menganggap konkurensi native tersedia.
E06 mensyaratkan inti E04 dan Gate B; Gate B di luar laporan ini.

## 15. Git dan pembersihan

- HEAD lokal dan remote: `7918aa200c2e70d72d504f4ed64e50992a457975`. `main` tidak disentuh. Tidak ada deploy.
- Belum di-commit: kode, uji, dan bukti E04.10/E04.11, `docs/isolation/KEPUTUSAN-ISOLASI.md`.
- `deploy/` dari izin deploy uji coba sebelumnya: belum di-commit dan belum lengkap (`pasang.sh` tidak ada).
- `docs/verification/e02-1-r1/closure/` tidak disentuh.
- Dibersihkan: folder sementara sesi 3,6 GB (build, cargo, SurrealDB, OpenCode 2.5.1, walkthrough). Sisa 4 KB.
- Disk: 150 GB terpakai, 37 GB bebas → 146 GB terpakai, 41 GB bebas. Tidak ada kontainer tugas tersisa.
- Disisakan: `backend/target` (bukan buatan tugas ini) dan `dist/` (keluaran build tampilan).
