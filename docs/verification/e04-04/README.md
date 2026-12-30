# AHQ-E04.04 — Workspace Write Reservation (bukti)

Dasar: `2019c26`. Belum di-commit. Rancangan: `backend/README.md`, bagian "Workspace reservation".
Regresi, browser, dan tabel T01–T22 lengkap: `../e04-03/README.md`.

## 1. Aturan dan buktinya

| Aturan | Dijaga oleh | Uji |
|---|---|---|
| Satu penulis per tempat, apa pun namanya | path kanonis + `device:inode` direktori dan semua induknya | T06, T07, T08; `workspace.rs` |
| Dinilai saat gilirannya, bukan saat diantrekan | `place_of` | `a_directory_replaced_by_a_link_…` |
| Diambil bersama jatah host, atau tidak sama sekali | satu transaksi `admit_queued` | T11 |
| Dua keputusan atas gambaran lama | penjaga revisi + `held_key` unik | `e0404_…` (serentak dan berurutan pasti) |
| Dilepas hanya bersama akhir attempt-nya sendiri | transaksi `apply_report`, menurut ID attempt | T16, T06 |
| `UNKNOWN`, `CANCEL_UNVERIFIED`, Executor mati, waktu berlalu: tetap dipegang | tidak ada jalur pelepasan lain, tidak ada masa sewa | T12–T15 |
| Pemilik baru selalu bertoken lebih tinggi | `generation` | T16, T18 |
| Path tidak dari browser, tidak ditampilkan ke browser | ID terdaftar; Executor memeriksa ulang direktori | T19, `a_directory_…` |

Log: `logs/workspace-tests.log`, `logs/backend.log`, `../e04-03/logs/mutations.log`.

## 2. Status

| | Status |
|---|---|
| Identitas, reservasi atomik, pelepasan dengan bukti, token | terbukti dengan uji; jalur dasarnya juga dengan OpenCode asli |
| Dua workspace berjalan bersamaan | hanya dengan runtime tiruan |
| Runtime tidak dapat menulis di luar workspace-nya | **tidak dijamin** (`DEGRADED`): runtime memakai pengguna Executor |

## 3. Sisa

| Nomor | Isi | Tujuan |
|---|---|---|
| E0404-R1 | Subdirektori yang dipasang lagi di tempat lain (bind mount) dan tautan *di dalam* workspace tidak dikenali | administrator / E04.11 |
| E0404-R2 | Runtime yang sengaja menulis ke luar hanya dapat ditahan dengan pengguna terpisah (E0405-R2) | keputusan Aris |
| E0404-R3 | Workspace dari attempt `UNKNOWN` tidak punya jalan pemulihan; sengaja tetap tertutup | E04.09 |
