# AHQ-E04.05 — Resource Manager (bukti)

Dasar: `d3848c4` + `138e8ae` (penutupan E04.02). Status: **DEGRADED**, T16 **BLOCKED**. Sidik berkas: `source-changed.sha256`.
Rancangan, kebijakan, API, kode alasan, matriks gangguan: `backend/README.md`, bagian "Resource Manager".
Kebutuhan administrator: `ADMINISTRATOR.md`.

## 1. Kapasitas yang terukur

| | Mesin | Batas kontainer uji | Dapat dipakai |
|---|---|---|---|
| CPU | 20 | 4 | 4 |
| Memori | 31 GiB | 6 GiB | 6 GiB (tersedia 5,9) |
| Proses/thread | 253.337 | 1.024 | 1.024 (tersedia 977) |

Kebijakan bawaan di lingkungan itu: disisihkan 1 CPU / 1,5 GiB / 256; anggaran 3 CPU / 4,5 GiB / 768; satu eksekusi
0,75 CPU / 1,1 GiB / 192; satu slot. Di host lain angkanya dihitung ulang dari kapasitas yang terukur di sana.

## 2. T01–T20

`R` = `backend/tests/resources.rs`, `U` = uji unit di `backend/src/resources.rs`.

| ID | Uji | Hasil |
|---|---|---|
| T01, T02 | U; R `t01_t02_the_capacity_of_this_environment` | lolos |
| T03 | R `t03_the_reservation_comes_before_the_dispatch`, `t03_nothing_is_sent_without_a_reservation` | lolos |
| T04 | R `t04_t05_t08_t11_…` (sepuluh serentak, ruang untuk tiga), `t04_a_message_needs_room_too`, `t04_no_answer_is_no_way_around_the_budget`, `t04_a_runtime_that_ends_gives_back_its_own_share_only`; `registry.rs` `e0405_admissions_on_the_same_picture_never_exceed_the_budget` (barrier) | lolos |
| T05, T11 | R `t04_t05_t08_t11_…` | lolos |
| T06, T13 | R `t06_t13_the_slot_and_a_control_plane_restart` | lolos |
| T07–T10, T19 | U; R `t07_t08_t09_t10_t15_t19_…` | lolos |
| T12 | R `t12_an_unknown_end_keeps_its_reservation` | lolos |
| T14 | R `t14_a_crash_of_the_executor_frees_nothing_by_itself` | lolos |
| T15 | R `t07_…` (`required`), `t15_no_program_without_its_cgroup`; `cgroup.rs` `a_limit_that_does_not_stick_is_no_limit` | lolos |
| **T16** | – | **BLOCKED**: tidak ada cgroup yang didelegasikan. Cara membuktikannya: `ADMINISTRATOR.md` bagian A |
| T17 | R `t17_usage_belongs_to_its_own_attempt` | lolos |
| T18 | R `t18_old_numbers_are_called_old` | lolos |
| T20 | seluruh uji E04.01, E04.06, E04.02, dan R3 | lolos, lihat bagian 3 |

Kebijakan yang berubah di antara keputusan dan start: `executor_identity.rs` `e0405_a_reservation_under_another_policy_…`.

## 3. Regresi pada sumber akhir backend

| Pemeriksaan | Hasil |
|---|---|
| `cargo test --locked` | 257/257 (dasar 228; 253 saat laporan pertama, 4 ditambah saat penutupan) |
| R3 | 14/15; `r3_n1` tetap (R3-04, E04.09/E05.02) |
| `npm test`, `tsc --noEmit`, build | 113/113 (dasar 107); 0; 0 |
| `cargo fmt --check`, `cargo build --locked`, `git diff --check` | bersih |
| clippy | hanya peringatan lama (7 lib, 7 foundation, 10 streaming) |
| Mutasi | 12/12 perlindungan yang dibuang tertangkap (`logs/mutations.log`) |

Sebelas mutasi pertama dijalankan sebelum perbaikan terakhir (bagian 5); mutasi ke-12 menguji perbaikan itu.
Sesudah regresi backend, yang berubah hanya tampilan frontend; frontend diuji ulang.

Uji lama yang disesuaikan: `hardening.rs` (skema sampai 10), `registry.rs` (satu cabang baru), harness (jatah kecil, karena
uji lama membuka banyak sesi sekaligus). `Lab` pindah dari `lifecycle.rs` ke `support/lab.rs` tanpa perubahan isi uji.

## 4. OpenCode asli

Chrome → UI → Control Plane → Executor → OpenCode, HOME kosong, jalur gratis.

- `logs/smoke-opencode-resources.log`: 10/10. Pemakaian yang dilaporkan sama dengan hitungan terpisah dari `/proc`:
  469.393.408 byte, 27 thread. Tangkapan layar: `logs/inspector.png`.
- `logs/smoke-opencode-lifecycle.log`: 13/13, smoke E04.02 diulang.

## 5. Yang ditemukan dan diperbaiki saat pengujian

- Bila Control Plane baru mulai dan Executor belum pernah menjawab, attempt dapat dikirim kemudian **tanpa reservasi**.
  Sekarang reservasi wajib ada sebelum pengiriman.
- `/resources` menyebut kapasitas tidak diketahui sesaat setelah Executor kembali. Sekarang ia bertanya lagi.
- Baris pemakaian di inspector terpotong karena panelnya sempit. Sekarang dipecah menjadi baris pendek.

## 6. Status kemampuan

| | Status |
|---|---|
| Penemuan kapasitas, kebijakan, reservasi, penolakan beralasan, pemantauan lewat `/proc` | terbukti dengan uji dan OpenCode asli |
| Containment | `DEGRADED` (`CGROUP_NOT_DELEGATED`, `NO_CGROUP_BOUNDARY`) |
| Batas CPU, memori, proses | dicatat, **belum dipaksakan kernel** |
| Kode cgroup | ditulis; pada cgroup asli yang didelegasikan **belum pernah berjalan** |
| Eksekusi native bersamaan | tertutup |

## 7. Sisa

| Nomor | Isi | Tujuan |
|---|---|---|
| E0405-R1 | T16 dan kode cgroup dibuktikan sesudah administrator menjalankan bagian A | administrator |
| E0405-R2 | Pengguna terpisah untuk runtime dan peluncurnya; tanpa itu tidak ada `VERIFIED` | keputusan Aris |
| E0405-R3 | Penolakan tidak diantrekan. Attempt yang tercatat tanpa reservasi lalu ditolak akan diselesaikan sebagai tidak pernah berjalan | E04.03 |
| E0405-R4 | Sesudah Executor dan ledger hilang bersama, reservasi tidak pernah bebas sendiri | E04.09 |
| E0405-R5 | Tanpa cgroup, memori bersama dihitung per proses dan CPU proses yang berumur sangat pendek tidak terlihat | selesai dengan R1 |
| E0405-R6 | Ditutup, lihat bagian 8 | – |
| E0405-R7 | Disk host 96 % penuh, sisa 9,2 GB, dipakai bersama sesi lain. Pembersihannya bukan wewenang agen | administrator |

## 8. Disposisi T04 yang pernah jatuh sekali (reservasi 200, seharusnya 300)

**Bukan lost update dan bukan alokasi ganda.** Yang diperiksa, tanpa mengandalkan pengulangan:

| Kemungkinan | Cara memeriksa | Hasil |
|---|---|---|
| Reservasi serentak, lost update, retry transaksi | barrier: semua pemanggil membaca keadaan yang sama sebelum satu pun menulis (2 untuk 1 tempat, 4 untuk 3, 3 untuk 3) | tidak pernah melewati anggaran, tidak ada yang hilang atau ganda. Bila penjaga revisi dibuang, uji ini jatuh |
| Keadaan dibaca sebelum rekonsiliasi | fault injection: Executor tidak menjawab saat keputusan | **satu lubang ditemukan**: hanya slot yang diperiksa, anggaran tidak. Diperbaiki (`resources::within_policy`) |
| Fixture | satu runtime berakhir di tengah uji | 300 menjadi 200 secara sah: hanya jatah runtime yang berakhir yang kembali |

Sebab: runtime tidak mendapat port yang dipilihkan Executor, tidak mulai, dan jatahnya kembali. Log asli T04 sudah tertimpa,
jadi untuk kejadian itu ini kesimpulan. Mekanismenya sendiri terlihat saat penutupan: satu uji E04.06 jatuh dengan runtime
yang keluar berkode 1 saat mulai, laporan pembersihannya bersih, dan jatahnya kembali.

Dua perbaikan pada `pick_port`:

1. Port dipilih di bawah rentang yang dipakai kernel untuk koneksi keluar.
2. Titik awalnya diacak. Versi pertama menghitungnya dari nomor proses dan jam, sehingga dua Executor yang mulai bersamaan
   dapat menelusuri deret yang sama. Itulah yang menjatuhkan uji E04.06 di atas.

Celah kecil antara memilih dan memakai port tetap ada, karena OpenCode membuka portnya sendiri. Akibatnya paling buruk satu
attempt yang berakhir `FAILED` dengan bukti; tidak ada reservasi yang bocor.

Uji barrier semula dapat macet (ia menahan thread milik driver database). Kini tiap pemanggil memakai thread sendiri.
