# AHQ-E04-B1-R4 — Process Termination Safety (bukti)

Lingkup: menutup R3-01 dan R3-02. Dasar: working tree R2C di atas `cddcec1` (`source-before.sha256`).
Hasil: `source-after.sha256`. Tidak di-commit. Rancangan: `backend/README.md`, bagian R4.

**Putusan: PASSED WITH OBSERVATIONS.** Penutupan dan pemilik residual: `E04.01-CLOSURE.md`. Diperiksa oleh pelaksana sendiri, bukan reviewer terpisah.

## 1. Akar masalah

| Temuan | Akar masalah | Perbaikan |
|---|---|---|
| R3-01 | Exit runtime diterima sebagai bukti selesai. Jalur keluar sendiri, hasil native, dan Stop memakai aturan berbeda. | Satu finalisasi untuk semua jalur. Registry menolak laporan akhir tanpa bukti semua proses berhenti. |
| R3-02 | Proses dicari sekali di akhir lewat rantai induk. Proses yang induknya sudah mati diadopsi init dan hilang dari pencarian. | Executor menjadi child subreaper, menyapu tiap 250 ms, dan mengenali pemilik tiap proses. Yang tidak jelas pemiliknya memblokir. |

## 2. Reproducer sebelum dan sesudah

| Uji | Sumber R3 | Sumber R4 |
|---|---|---|
| `r3_i1`, `r3_i4` (runtime berakhir, tool hidup) | claim lepas, follow-up 201 | `UNKNOWN`, claim tetap, 409, tanpa spawn |
| `r3_j1` (Stop, proses latar) | `stop_verified=true` | `CANCEL_UNVERIFIED`, `stop_verified=false` |
| `r3_j2` (selesai, proses latar) | `COMPLETED` | `UNKNOWN`, claim tetap |
| 6 uji HTTP `r4_*` | 0 dari 6 lulus | 6 dari 6 lulus |
| Pengulangan skenario utama | — | 10 putaran, 105/105 (`logs/repeat-*.log`) |

Log: `logs/before-on-r3-source.log`, `logs/r3-tests-on-final.log`.

### Dua uji R3 yang tidak lulus pada sumber akhir

- **`r3_i2`**: uji menuntut follow-up diblokir setelah runtime mati. Pada R4 tool di sesi runtime dimatikan dulu dan
  terbukti mati (`tool_alive=false`, `two_executions_at_once=false`), baru claim dilepas. Ini diizinkan aturan A.
  Asersinya tidak diubah. Syarat keselamatannya dijaga `r4_t01_…_cleaned_up_first`.
- **`r3_n1`**: ini R3-04, dialihkan ke E05.02. Hasilnya sama dengan R3 (6 dari 3200 pembacaan) dan tidak terkait R4.

### `r3_j3` dan server tiruan

`r3_j3` sempat tidak lulus pada R4. Pada sumber R3 ia juga tidak lulus 4 dari 5 kali (`logs/r3_j3-on-r3-source.log`).
Sebabnya server tiruan: 12 server berbagi satu berkas keadaan tanpa kunci, sehingga sesi hilang dan prompt dijawab 404.
Server tiruan kini memakai kunci berkas (`tests/fixfake.py`; juga di `backend/tests/sessions.rs`). Asersi tidak diubah.
Setelah itu lulus 6 dari 6.

## 3. T01–T14

| ID | Uji |
|---|---|
| T01 | `r4_t01_runtime_dies_while_its_tool_still_runs`, `r4_t01_runtime_dies_and_its_session_is_cleaned_up_first` |
| T02 | `r4_t02_normal_exit_with_a_leftover_is_not_completed`, `r4_t02_a_finished_root_does_not_hide_its_session` |
| T03 | `r4_t03_stop_with_…`, `r4_t03_success_with_…` |
| T04, T11 | `r4_t04_t11_orphans_are_found_and_never_mixed_up`; T04 juga `r4_t03_*` |
| T05 | uji late-escape di `tests/ancestry.rs` |
| T06 | `r4_t06_an_orphan_of_unknown_origin_is_ambiguous`, `r4_t03_stop_with_…` |
| T07, T08 | `r4_blocked` di empat uji `r4_t01`–`r4_t03`: 9 follow-up serentak, semua 409, tanpa spawn |
| T09 | `r4_t01_runtime_dies_while_…`, `r4_t03_stop_with_…` (Control Plane dimatikan lalu dinyalakan) |
| T10 | `an_exit_without_proof_that_everything_stopped_ends_nothing` |
| T12, T14 | `r4_settles_and_continues` di tiga uji; T14 juga dijaga uji R2B |
| T13 | `r4_t13_a_runtime_that_never_started_…`, `r4_t13_a_missing_program_…`, `a_recorded_non_spawn_…` |

## 4. Penutupan pada sumber akhir

| Pemeriksaan | Hasil |
|---|---|
| Suite backend penuh | 146/146 |
| Semua uji R3 (`r3_*`) | 13/15, lihat bagian 2 |
| `cargo fmt --check`, `cargo build --locked` | bersih |
| `cargo clippy --all-targets` | exit 0; hanya peringatan lama |
| `npm test`, `tsc --noEmit`, `npm run build`, `git diff --check` | 96/96, 0, lulus, bersih |
| OpenCode 2.5.1 asli lewat Chrome | lulus (`logs/native-smoke.log`, `logs/native-smoke-background.log`) |

Smoke test asli: alur normal, follow-up, Stop saat `sleep 47` berjalan (tool ikut mati, terverifikasi), lanjut kerja
sesudahnya, dan `sleep 47 &` (`UNKNOWN`, follow-up 409, lalu selesai sendiri). Jalur gratis, HOME kosong, tanpa kredensial.
Skrip `background` dijalankan dua kali: pertama, satu baris menerima 422 karena skrip salah mengisi field.

Fixture laporan bersih di uji lama ditambah `subtree_verified` dan `unattributed`, sebab laporan tanpa keduanya kini
ditolak. Uji late-escape menunggu prasyaratnya sebelum berjalan. Tidak ada asersi yang dilonggarkan.

## 5. Kriteria penerimaan

| AC | Hasil | Bukti |
|---|---|---|
| AC01 exit runtime tidak melepas claim | terpenuhi | T01, T02, T10 |
| AC02 tidak ada follow-up saat proses lama aktif/tidak jelas | terpenuhi | T07, T08 |
| AC03 tidak ada verified stop palsu | terpenuhi, dalam batas bagian 6 | T03, T06, smoke |
| AC04 proses latar R3-02 terdeteksi | terpenuhi | T03, T04, smoke dengan runtime asli |
| AC05 pembersihan tidak mengenai attempt lain | terpenuhi | T11 |
| AC06 R3-01/R3-02 tidak terulang | terpenuhi | bagian 2 |
| AC07 eksekusi normal tetap berjalan | terpenuhi | T12, suite, smoke |
| AC08 regresi relevan lulus | terpenuhi, dengan dua catatan di bagian 2 | bagian 4 |
| AC09 batas tanpa cgroup dinyatakan | terpenuhi | bagian 6 |

## 6. Batas dan residual

| Batas | Dampak | Pemilik |
|---|---|---|
| Pekerjaan diserahkan ke proses di luar Executor (daemon, `at`, container engine), atau program yang memalsukan token | **dapat tidak terlihat; laporan bisa tetap bersih** | E04.02 / E04.05: cgroup terverifikasi |
| Executor mati atau diganti saat attempt terbuka | tetap terblokir | E04.02 / E04.09 |
| Proses di luar sesi runtime ditemukan tetapi tidak dimatikan | sesi terblokir sampai proses selesai, mis. `npm run dev &` | E04.05 |
| Sisa proses memegang terminal | finalisasi menunggu IO sampai 10 detik | E04.05 |
| R3-03 | tidak berubah | E04.09 |
| R3-04 | tidak berubah; sumbernya `full_view` di `sessions_api.rs`, bukan perubahan R4 | E04.09 (backend), E05.02 (tampilan) |

Eksekusi native serentak tetap tidak diaktifkan dan tetap membutuhkan batas cgroup terverifikasi.

## Berkas

`tests/`: penjalan kontainer (`run.sh`, `suite.sh`, `fmt.sh`), `fixfake.py`, `stack.sh`, dan dua skrip smoke. Uji `r3_*`
dirakit oleh `../e04-b1-r3/tests/gen.py`.
