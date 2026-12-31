# E05 Batch 3.2 — Control Dock dan pengendalian sesi (E05.07)

Diterima dengan catatan; ditutup dan di-commit bersama Batch 3.3. Baseline Git `da01794`.

## Apa yang dibuat

Satu komponen, `src/components/ControlDock.tsx`, tepat di atas kotak instruksi. Dipakai oleh Comms
dan inspector Office. Logika status dan tindakan ada di `src/lib/controls.ts` (fungsi murni, diuji di `tests/controls.test.ts`).
Dock kamera Office (lantai, zoom, ruangan) tidak diubah.

Dock menampilkan empat hal terpisah: **Eksekusi**, **Koneksi**, **Data**, **Perhatian**.

## Matriks status dan tindakan

| Status | Tampilan "Eksekusi" | Tindakan di dock | Kirim instruksi |
|---|---|---|---|
| Mengantre | Mengantre | Batalkan antrean | tertutup, ada alasan |
| Terhambat (resource, penyedia) | alasan antrean | Batalkan antrean; "Coba lagi" bila ada | tertutup |
| Memulai | Memulai | Hentikan (mati + alasan bila belum ada proses), Periksa lagi | tertutup |
| Berjalan | Berjalan | Hentikan | tertutup |
| Menunggu izin | Menunggu izin | Izinkan sekali, Tolak, Hentikan | tertutup |
| Sedang dihentikan | Sedang dihentikan | Hentikan (mati + alasan), Periksa lagi | tertutup |
| Penghentian belum terverifikasi | sama | Ulangi penghentian, Periksa lagi, Detail & pemulihan | tertutup |
| Executor terputus | Belum pasti, proses mungkin masih berjalan | Hentikan (mati + alasan), Periksa lagi | tertutup |
| Data lama (browser terputus) | status terakhir + "(terakhir diketahui)" | Hentikan dan Tolak tetap bisa; Izinkan sekali mati + alasan | tertutup |
| Status belum pasti | Status belum pasti | Periksa lagi, Hentikan bila didukung, Detail & pemulihan | tertutup |
| Selesai | Selesai | Info sesi | terbuka |
| Gagal | Gagal | Tandai sudah ditangani, Sudah saya lihat | terbuka |
| Dibatalkan | Dibatalkan | Info sesi | terbuka |
| Kuota habis | Kuota habis | tindakan perhatian | terbuka; instruksi baru mengantre sampai "Coba lagi" |

## Matriks dukungan backend

| Kemampuan | Rute yang ada | Ikatan sasaran | Perlindungan ganda | Di dock |
|---|---|---|---|---|
| Kirim instruksi / lanjutan | `POST /sessions/{id}/messages` | `attempt_id` (**baru**) | `client_request_id` | ya |
| Izinkan sekali / Tolak | `POST /sessions/{id}/permissions/{req}/reply` | `attempt_id` + id permintaan | satu keputusan per permintaan | ya |
| Hentikan / ulangi | `POST /sessions/{id}/cancel` | `attempt_id` | `client_request_id` + Command Ledger | ya |
| Batalkan antrean | rute yang sama | `attempt_id` | sama | ya |
| Periksa lagi | `POST /sessions/{id}/recovery` (`check_again`) | `attempt_id` + fase | hanya membaca | ya |
| Hentikan sisa proses, mulai dari checkpoint | rute pemulihan | `attempt_id` + fase | ledger | di panel Detail |
| Perhatian: coba lagi, tangani, lihat | `/attention/{id}/…` | id perhatian | server | ya |
| Pause, Resume, Restart, Force Kill | **tidak ada** | — | — | tidak ditampilkan |

## Penutupan Batch 3.1

1. **Retry ganda** — diverifikasi ulang dengan server asli (T08a–d): jawaban hilang, lalu kirim lagi,
   tetap satu eksekusi.
2. **Nama tool** — Executor membuang `session.tool.input.started`, satu-satunya kejadian OpenCode yang
   memuat nama. Sekarang disimpan. Tool asli tampil `shell: …`, `write: …`.
3. **Izin ditolak** — dibaca dari `permission.replied` dengan `reply: reject`. Tool ditandai "ditolak".
4. **Informasi gagal berulang** — kalimat kegagalan hanya di percakapan; dock hanya memuat tombol.

## Celah yang ditemukan dan ditutup

Instruksi dari tab yang basi sebelumnya **ikut dijalankan** (uji backend: eksekusi ketiga terjadi).
`MessageRequest` sekarang menerima `attempt_id`; bila sudah ada attempt lebih baru → 409
`STALE_COMMAND`. Pengulangan permintaan yang sudah diterima tetap dijawab dengan hasil semula.
Uji: `backend/tests/workspace_stream.rs`.

## Hasil

Dua jenis bukti dipisahkan.

**Runtime tiruan** (`logs/fake.log`, `screenshots/fake/`): Chrome, UI hasil build, Control Plane,
Executor dan SurrealDB asli; hanya OpenCode yang diganti runtime deterministik uji backend.
Gangguannya nyata: jawaban diputus, server dimatikan, Executor dijeda, akun kedua, tab kedua.
Jumlah eksekusi dihitung di server (spawn, Command Ledger, log runtime, berkas, proses). 58/58.

**OpenCode 2.5.1 asli** (`logs/real.log`, `screenshots/real/`, `real-opencode-control-dock.mp4`):
rute gratis, satu eksekusi native. 11/11.

| Uji | Isi | Hasil | Juga pada OpenCode asli |
|---|---|---|---|
| T01 | kirim instruksi | lolos, 1 spawn | R1 |
| T02 | hentikan saat bekerja | lolos, proses hilang | R5 |
| T03 | hentikan saat tool berjalan | lolos, tool mati | R2, R4 |
| T04 | izinkan sekali | lolos, 1 keputusan | R1 |
| T05 | tolak | lolos, berkas tidak ditulis | R3 |
| T06 | batalkan antrean | lolos, tidak pernah jalan | — |
| T07 | Stop berulang | lolos, 1 permintaan, 1 perintah | R4 (klik ganda) |
| T08 | jawaban server hilang (kirim, kirim ulang, stop, izin, sesi baru, dua tab) | lolos, tidak ada eksekusi ganda | R6 |
| T09 | reload saat stop diproses | lolos | — |
| T10 | koneksi putus, Executor diam | lolos | R7 |
| T11 | tindakan dari tab basi | lolos, 409 `STALE_COMMAND` | — |
| T12 | tanpa hak, tanpa login, tanpa CSRF | lolos, 403/401 | — |
| T13 | penghentian belum terverifikasi | lolos | — |
| T14 | UNKNOWN | lolos | — |
| T15 | instruksi lanjutan | lolos, sesi native sama | R3, R6 |
| T16 | kuota habis | lolos | — |
| T17 | pindah Office dan Comms | lolos | — |
| T18 | dua tab | lolos | — |

Ukuran layar 1024, 768 dan 390 px serta keyboard juga diperiksa pada run tiruan.

| Regresi | Hasil |
|---|---|
| Frontend `tsc`, `npm test`, build | bersih, 254/254, sukses |
| Backend utama | 374 lolos, 1 gagal pada run penuh pertama; ulangan paruh pertama 265/265 (paruh kedua 110/110) |
| Backend historis `r3_http` | 15/15 |
| `cargo fmt --check`, clippy | bersih |
| Alur Comms batch 3.1 | 70/70 |
| Enam skrip Office batch 2.1 | 57, 8, 40, 5, 6, 25 lolos |

Uji backend yang gagal sekali: `a_list_of_250_sessions_does_not_cost_250_queries` (jendela stream
berisi 250, harapan 50). Sendirian 4/4 lolos, bersama berkasnya 3/3 lolos. Sebabnya belum dipastikan.

## Pemeriksaan terarah: eksekusi ganda dan salah sasaran

Pemeriksa terpisah membaca kode (tanpa menjalankan) dan menemukan sepuluh cacat di sisi browser.

| Temuan | Perbaikan | Bukti |
|---|---|---|
| "Sesi baru" bisa jalan dua kali setelah jawaban hilang | sesi yang sudah jadi dibuka | T08e |
| Tab lain menghapus pelindung, lalu reload | tiap tab mengingat kirimannya sendiri | T08f |
| "Instruksi berhenti" diklaim sebelum terbukti | hanya untuk attempt yang berakhir | uji unit |
| Koneksi putus tidak dikenali sebagai jawaban hilang | status 0 dan 408 dihitung hilang | uji unit |
| "Kirim ulang" melewati penjagaan attempt | attempt ikut disimpan | uji unit |
| "Ulangi penghentian" bisa tidak berbuat apa-apa | perintah baru tiap ulangan | T13 (ulangan tercatat) |
| Jawaban terlambat memindahkan sesi | pindah hanya bila pengguna belum beranjak | dibaca saja |
| Penjaga memakai attempt yang belum tampil | attempt di percakapan didahulukan | T11 |
| Sasaran keputusan izin tidak dikirim server | `command.target` | T04 |
| Jawaban lambat menimpa data lebih baru | `keepNewer` | dibaca saja |

Perbaikan ini tidak diperiksa ulang oleh pemeriksa.

## Keterbatasan

- Dock ada di Comms dan inspector Office. Multi-Agent tidak disentuh dan tidak diuji.
- Kuota habis, penghentian belum terverifikasi, UNKNOWN dan Executor diam hanya diuji dengan runtime tiruan.
- "Coba lagi" pada kuota membuka tahanan untuk semua sesi pada model itu.
- "Hentikan sisa proses" dan "Mulai dari checkpoint" ada di panel Detail; batch ini tidak menguji keduanya di browser.
- Nama tool asli hanya untuk eksekusi setelah Executor baru; transkrip lama tetap "tool:".
- Saat penghentian belum terbukti, tool yang terbuka ditandai "tidak selesai".
- Setelah reload di tengah eksekusi, hanya 16 KiB terakhir keluaran yang tampil (dari 3.1).
- Saat halaman baru dibuka, sesi terbaru bisa tampil sebentar sebelum sesi yang dipulihkan termuat.
