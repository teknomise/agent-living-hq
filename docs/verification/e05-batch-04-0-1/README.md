# E05 Batch 4.0.1 — Penutupan isolasi antar-akun

Branch `e05/living-office-realtime`, di atas Batch 4.0, baseline `a7a157d`. Belum merge, belum deploy.

## 1. Perubahan

### M3 — sesi baru dan konfigurasi yang berubah

Dulu tahanan untuk sesi tanpa model hanya berlaku bila sidik konfigurasi masih sama. Perubahan apa pun meloloskannya.

Sekarang keputusan dibuat tiap putaran antrean, dari:

- model yang disebut konfigurasi saat itu (urutan prioritas OpenCode; agen dengan model sendiri membuat jawabannya "tidak diketahui");
- model yang terakhir terlihat dipakai konfigurasi itu;
- bila keduanya tidak ada: setiap model yang pernah jadi bawaan tetap tertahan, sampai satu percobaan "Coba lagi" dijawab.

### M7 — health check

`GET /healthz` hanya berisi `status`, `service`, `journal`. Hitungan pindah ke `GET /diagnostics`, khusus pemilik (`AHQ_INITIAL_OWNER_PRINCIPAL`, `AHQ_OWNER_PRINCIPALS`). Pemeriksa kesehatan yang ada hanya membaca kode 200 dan `status`/`journal`, jadi tetap jalan.

### Posisi antrean

- Posisi dihitung di antara antrean milik akun itu, pada daftar, detail, dan event.
- Label: "Posisi dalam antrean Anda". Teks slot penuh: "Sedang digunakan pekerjaan lain".
- Urutan dispatch tidak berubah (`priority DESC, seq ASC` untuk semua akun).
- Angka `available` dibuang dari alasan antrean dan admission, karena menunjukkan pemakaian akun lain.

## 2. Hasil T01–T10

Fixture runtime. Kuota OpenCode asli tidak dipakai.

| Uji | Hasil | Uji otomatis |
|---|---|---|
| T01 sesi baru tidak melewati tahanan | Lulus | `quota::a_changed_configuration_does_not_open_the_hold`, `a_configuration_that_names_the_held_model_is_held` |
| T02 konfigurasi berubah saat mengantre | Lulus | `a_changed_configuration_…` |
| T03 restart tidak menghapus perlindungan | Lulus | `a_changed_configuration_…` |
| T04 health tanpa hitungan akun | Lulus | `health_counts_no_account` |
| T05 dua akun, antrean masing-masing | Lulus | `each_account_counts_its_own_line` |
| T06 posisi pribadi benar | Lulus | `each_account_…`, `queue::the_order_and_an_owner_without_access` |
| T07 urutan global benar | Lulus | `each_account_…` |
| T08 API dan event tanpa posisi global | Lulus | `each_account_…`, `workspace_stream::the_events_count_the_callers_own_line` |
| T09 tanpa eksekusi ganda | Lulus | hitungan spawn pada T01, T05–T07, `a_trial_settles_an_unknown_default` |
| T10 regresi Office, Comms, Control Dock | lihat bagian 4 | skrip batch 2.1, 3.1, 3.2, 3.3 |

## 3. Pemeriksaan ulang terarah

Pemeriksa terpisah, tiga putaran, hanya membaca kode.

| ID | Putaran 1 | Akhir |
|---|---|---|
| B1 login bersama bisa dielakkan | belum tertutup untuk kunci di konfigurasi global | tertutup |
| B2 kunci host memecah jatah | tertutup | tertutup |
| B3 rate limit membuka tahanan "habis" | dua varian terbuka | tertutup |
| B4 percobaan tak terbukti memblokir | terbuka bila ledger hilang | tertutup |
| B5 hitungan akun lain | tertutup, sisa `available` | tertutup |
| M1 dua percobaan | tertutup | tertutup |
| M2 tahanan akun lain tampil | terbuka | tertutup |
| M3 sesi baru lolos | terbuka (berkas agen, `array::difference`) | tertutup |
| M4 berkas konfigurasi tanpa batas | terbuka | tertutup |
| M5 baris lama terhapus | tertutup | tertutup |
| M6 sidik kunci ke peramban | tertutup | tertutup |
| M7 `/healthz` | tertutup | tertutup |
| N1 tahanan menetap sesudah login operator diganti | pemblokir baru | tertutup |
| N2 baris lama menahan folder independen | kecil | tertutup |
| N3 konfigurasi satu folder memacetkan semua akun | pemblokir (putaran 2) | tertutup |
| N4 gangguan folder tercatat sebagai login bersama | putaran 2 | tertutup |

Sesudah putaran 3 satu perbaikan kecil ditambah (waktu buatan runtime tidak lagi dianggap waktu penyedia). Ada ujinya, tetapi tidak direview ulang.

## 4. Regresi pada sumber akhir

| Pemeriksaan | Hasil |
|---|---|
| Backend | 425/425 (299 + 111 + historis `r3_http` 15); fmt, clippy, build lulus |
| Frontend | 266/266; lint dan build lulus |
| Communication (`comms.cjs`) | 70/70 |
| Control Dock (`dock.cjs`) | 6 jalan penuh berturut-turut 58/58 |
| Integrasi (`integrate.cjs`) | 28/28 |
| Office (6 skrip batch 2.1) | 141/141 |

### Control Dock T11

Skenario ini gagal pada 3 dari beberapa jalan penuh (1 di 4.0, 2 di 4.0.1): klik "Hentikan" di tab lama habis waktu. Diagnostik menunjukkan tombolnya sudah nonaktif karena tab lama tahu ada instruksi baru yang belum dimuat ("Tombol aktif setelah percakapan menampilkannya"). Itu pelindung yang benar; kode kontrol tidak diubah di 4.0/4.0.1. Skrip kini menerima dua penolakan yang sah (tombol nonaktif, atau server menjawab usang) dan tetap menuntut instruksi baru tidak tersentuh. Enam jalan sesudahnya semuanya lewat cabang "diklik lalu ditolak"; cabang "tombol nonaktif" belum teramati lagi.

Skrip yang disesuaikan: `comms.cjs` (teks slot penuh), `dock.cjs` (T11).

## 5. Residual

| Risiko | Catatan |
|---|---|
| Folder dengan kunci asal-asalan, sebelum ada catatan bersama, bisa mendapat satu permintaan tambahan per perubahan | penyedia tetap menolaknya |
| Kunci yang sama dengan nilai env Executor apa pun dihitung login bersama | butuh konfigurasi sengaja; pulih lewat "Coba lagi" |
| Total byte berkas kunci yang dibaca per folder tidak dibatasi | memperlambat sementara, tidak memblokir |
| `Bearer {env:..}` di dalam teks tidak diurai | hanya berpengaruh pada folder terdaftar |
| Balapan sempit antara laporan terlambat dan tanda percobaan | paling banyak satu percobaan tambahan |
| Konfigurasi berubah dalam milidetik antara keputusan dan spawn | tidak dijaga di Executor |
| Kode `UNRESOLVED_EXECUTION` dan kapasitas host menunjukkan ada pekerjaan lain | tanpa identitas; informasi kapasitas bersama |
| Folder beralamat sendiri tanpa kunci tertahan tahanan bersama dan tidak bisa membukanya | disengaja |
| Semua akun berbagi satu login penyedia | keputusan produk |
| Kunci folder belum dibuktikan pada penyedia asli | `AHQ_INDEPENDENT_WORKSPACES` tetap kosong |

Konfigurasi host tidak diubah.
