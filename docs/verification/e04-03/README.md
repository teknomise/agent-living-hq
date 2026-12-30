# AHQ-E04.03 — Session Scheduler & Queue (bukti)

Dasar: `eccee15` + `2019c26` (penutupan E04.05). Belum di-commit. Containment tetap **DEGRADED**, satu eksekusi native.
Rancangan, urutan, dan API: `backend/README.md`, bagian "Scheduler and queue". Workspace: `../e04-04/README.md`.

## 1. Kebijakan pelepasan

| Keadaan | Entri ini | Entri di belakangnya |
|---|---|---|
| Ada slot, anggaran, dan workspace bebas | dilepas: jatah + workspace + hak kirim dalam satu transaksi | dilihat lagi dengan keadaan baru |
| Slot/anggaran habis, tekanan, eksekusi belum terbukti berakhir, Executor tidak ada, pemeliharaan | menunggu | semua menunggu, urutan tetap |
| Workspace dipakai atau belum terbukti bebas | menunggu | workspace lain jalan; workspace sama/bertumpuk menunggu |
| Workspace hilang, akses pemilik dicabut | menunggu dengan alasan | tidak terhambat |
| Dilepas, pasti belum terkirim | kembali ke tempat semula, semua dikembalikan | – |
| Mungkin sudah terkirim | hanya dicari hasilnya, tidak dikirim ulang | reservasi tetap |
| Stop, batal antre, jawaban izin | tidak pernah diantrekan | – |

## 2. T01–T22

`Q` = `backend/tests/queue.rs`, `G` = `registry.rs`, `C` = `commands.rs`, `W` = `src/workspace.rs`.

| ID | Uji | Hasil |
|---|---|---|
| T01, T02, T21 | Q `t01_t02_t21_one_slot_and_a_line` | lolos |
| T03, T05, T18 | Q `t03_t05_t18_the_queue_outlives_the_control_plane`, `t18_let_go_and_never_sent`; G `e0403_what_was_sent_is_not_queued_again`; C `t01_t06_…` | lolos |
| T04 | Q `t04_cancelled_in_the_queue_never_starts` | lolos |
| T06, T07, T09, T10 | Q `t06_t07_t09_t10_one_writer_per_workspace`; G `e0404_…` (2 uji); W | lolos |
| T07 | Q `a_directory_replaced_by_a_link_is_judged_by_where_it_leads` | lolos |
| T08 | Q `t08_a_directory_inside_a_taken_one_is_taken`; W | lolos |
| T11 | Q `t11_both_reservations_or_none` | lolos |
| T12, T13, T15 | Q `t12_t13_t15_no_proof_no_workspace` | lolos |
| T14 | Q `t14_an_unproven_stop_keeps_the_workspace` | lolos |
| T16 | Q `t16_an_older_owner_releases_nothing` | lolos |
| T17 | Q `t17_cancel_and_letting_go_exclude_each_other` (berurutan pasti), `t17_cancel_at_the_moment_of_its_turn` | lolos |
| T19 | Q `t19_only_the_owner_cancels` | lolos |
| T20 | C `t08_…` | lolos |
| T22 | seluruh uji lama + R3 | lolos, lihat bagian 3 |

Tambahan: pemeliharaan (`a_paused_queue_…`), prioritas dan pemilik yang dicabut (`the_order_and_an_owner_without_access`).
T09 memakai runtime tiruan dan sakelar uji `AHQ_UNSAFE_CONCURRENT_NATIVE`; di pemakaian nyata tetap satu.

## 3. Regresi pada sumber akhir

| Pemeriksaan | Hasil |
|---|---|
| `cargo test --locked` | 278/278 (dasar 257) |
| R3 | 14/15; `r3_n1` tetap (R3-04, sudah ada sebelum tugas ini) |
| `npm test`, `tsc --noEmit`, `npm run build` | 120/120 (dasar 113); 0; berhasil |
| `cargo fmt --check`, `cargo build --locked`, `git diff --check` | bersih |
| clippy | hanya peringatan lama (7 lib, 7 foundation, 10 streaming) |

**Mutasi** (`logs/mutations.log`): 17 perlindungan dibuang satu per satu, semuanya tertangkap; satu (`room`) baru sesudah
uji berurutan pasti ditambahkan, satu (`release_other`) oleh T06, bukan T16. Tiga perusakan lain lolos sendirian karena
aturannya dijaga dua lapis; saat kedua lapis dirusak bersama, uji jatuh.
Mutasi E04.05 diulang (`../e04-04/logs/mutations-e0405.log`): 11 dari 12 tertangkap. `reserve` tidak: pemeriksaan di
`dispatch_attempt` kini hanya lapis cadangan, karena tidak ada jalan ke sana tanpa `admit_queued`.

Uji lama yang disesuaikan karena kontrak berubah: 409 `RUNTIME_BUSY`/`CAPACITY_INSUFFICIENT` saat membuat sesi atau mengirim
pesan menjadi 202 (antre); instruksi yang tercatat tetapi pasti belum terkirim kini dikirim tepat sekali sesudah restart.
R3 disesuaikan di satu tempat (`tests/r3_http.adapted.diff`).

## 4. OpenCode asli (Bagian F)

Chrome → UI → Control Plane → Executor → OpenCode, HOME kosong, jalur gratis: `logs/walkthrough-opencode.log`, 14/14.
Sesi dibuat dan antrean dibatalkan lewat tombol di halaman; permintaan izin OpenCode dijawab lewat API.

| Langkah | Terlihat |
|---|---|
| 1–4 | A berjalan; B (workspace lain) menunggu slot di posisi 1; C (workspace A) menunggu workspace di posisi 2; satu proses |
| 5–6 | sesudah muat ulang, posisi dan alasan sama |
| 7 | B dibatalkan lewat tombol; C naik ke posisi 1 |
| 8–9 | A berakhir terbukti; C berjalan sendiri |
| 10 | hasil benar, tiap instruksi terkirim sekali (B nol kali), tidak ada slot, jatah, atau workspace tertahan |

Paling banyak satu proses native pada satu saat, dihitung dari luar. Gambar: `logs/01…05-*.png`.

## 5. Ditemukan dan diperbaiki

- Instruksi yang masih mengantre diberi tanda "Delivered". Kini "Queued"; yang dibatalkan di antrean tanpa tanda kirim.
- "Menunggu izin" dapat terlihat sesaat sebelum pertanyaannya. Kini keduanya muncul bersama.
- Alat uji: port server uji diambil dari rentang koneksi keluar, sehingga sesekali direbut. Kini di atas rentang itu.

## 6. Sisa

| Nomor | Isi | Tujuan |
|---|---|---|
| E0403-R1 | Bila Executor menolak dengan pasti sesudah entri dilepas (kapasitas berubah di saat itu), attempt berakhir `FAILED` tanpa proses; tidak kembali ke antrean | E04.07 |
| E0403-R2 | Pendaftaran yang dijawab 5xx dapat tetap tercatat dan berjalan; pengulangan dengan ID yang sama menemukan sesi itu | E04.07 |
| E0403-R3 | Kuota penyedia: titik sambungnya ada (`provider_hold`), isinya kosong | E04.10 |
| E0403-R4 | Prioritas selalu 0; belum ada wewenang untuk meminta lebih | E04.10 |
| E0403-R5 | Tampilan sesi dibaca dari beberapa pertanyaan ke database (R3-04, `r3_n1`) | E04.09/E05.02 |
