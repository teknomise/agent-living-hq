# E05 — Kesiapan (belum ada implementasi)

Sumber: Master Implementation Roadmap (Roadmap), Master Product Blueprint (PB), Master System Blueprint (MSB),
Engineering Execution Handbook (EEH). Roadmap yang berlaku untuk penomoran epik; daftar "Phase 3" lama di PB baris 323
memakai penomoran lain dan tidak dipakai di sini.

## 1. Nama, tujuan, dependensi, gerbang

- Nama resmi: **E05 Living Office & Real-time Experience**, milestone M01.
- Tujuan (Roadmap): "Three modes share observed state, truthful Office and HUD, preserved artwork/UX, terminal and a11y".
- Dependensi: "E03 core; E04 state contracts for full integration".
- Gerbang epik: **G08** (UX truth, preserved design/a11y) dan **G17** (real-time integrity and scoped subscriptions).
- G08 menurut MSB: "Current office/HUD/dock/art preserved, responsive/a11y checks, actual status only, no fake LIVE or counters".
- G17 menurut MSB: "Snapshot/replay/gap, dedupe, concurrent revisions, no unauthorized subscription/terminal control, slow client isolation".
- Kriteria M01 terkait: M01-07 (Office, counter, attention jujur), M01-08 (tiga mode berbagi keadaan sesi).
- Kriteria PB terkait: A01 (tanpa data karangan), A05 (attention benar), A08 (kesinambungan antar mode, keyboard, reduced motion).

## 2. CP03

Roadmap: "CP03 — E04–E05 intelligent workspace — D02 concurrent sessions". EEH: "CP03 session/UX".

**Perlu diperhatikan PM:** D02 menyebut sesi bersamaan. Saat ini banyak sesi dapat dikelola bersamaan, tetapi hanya
satu yang dieksekusi. CP03 tidak bisa membuktikan eksekusi native bersamaan sebelum isolasi terbukti.

## 3. Matriks resmi paket kerja

Pelaksana utama semua paket: **OpenCode** (Roadmap). Kolom "Hasil wajib" dikutip apa adanya.
Menurut MSB §2.5C, review kode independen dipegang Claude Code, dan Anti-Slop dipegang Codex.

| ID | Paket kerja | Hasil wajib / fokus penerimaan | Sudah ada yang bisa dipakai | Gap sekarang |
| --- | --- | --- | --- | --- |
| E05.01 | Character & environment refinement | Verify existing work first; close remaining art/interaction gaps only | Office tiga lantai dan karakter | belum diverifikasi ulang |
| E05.02 | Unified application state projection | Same authoritative state across modes | registry sesi, antrean, attention, checkpoint dari server | hanya sesi aktif yang di-stream; lainnya ditarik berkala; keadaan seed lama masih tersimpan di `App` |
| E05.03 | Actual agent activity mapping | Observed states and honest unknowns | fase attempt, siklus hidup proses, keadaan provider, event native | semua sesi ditempatkan di ruang `development`; aktivitas tidak dipetakan ke ruang atau gerak |
| E05.04 | Unified HUD & Needs You integration | Actual counts, dedupe and attention resolution | attention server dengan dedupe dan penutupan | ditarik tiap 3 detik; Tasks dan Approvals kosong; E0407-R4 |
| E05.05 | Communication Mode integration | Native transcript/terminal or supported structured state | transkrip dari server, kirim lanjutan, jawab izin | belum ada terminal; transkrip terbatas 16 KiB awal |
| E05.06 | Multi-Agent Mode integration | Correct session selection and concurrent control | pilih sesi dan panel | hanya satu eksekusi native; aliran langsung untuk satu sesi |
| E05.07 | Adaptive Control Dock integration | Context-sensitive real controls | dock yang ada | kontrolnya belum dicocokkan dengan aksi server |
| E05.08 | Native terminal interface | PTY input/output/resize and authorized controller | PTY dan `input` di Executor, WebSocket berizin | belum ada tampilan terminal, resize, atau satu pengendali; sesi server tidak menyalin PTY ke spool |
| E05.09 | Responsive design & accessibility | One-row HUD, keyboard, reduced-motion, independent panels | HUD satu baris, aturan reduced motion | belum diverifikasi ulang |
| E05.10 | Visual & functional regression tests | Preserved three floors and real user journeys | uji `node:test`, walkthrough Playwright | belum ada regresi visual otomatis |

Kolom gap adalah hasil baca kode sekarang (SOURCE VERIFIED), bukan uji tampilan.

E05.08: eksekusi OpenCode memakai `opencode serve`. PTY-nya memuat kata sandi server, karena itu sengaja tidak
disalin. Terminal native untuk OpenCode memerlukan keputusan desain lebih dulu.

## 4. Komponen E04 yang dipakai ulang

| Komponen E04 | Dipakai oleh |
| --- | --- |
| Session Registry dan API tampilan sesi | E05.02, E05.05, E05.06 |
| Siklus hidup proses dan keadaan `unknown` | E05.03 |
| Antrean dan alasan tunggu | E05.03, E05.04 |
| Attention Manager | E05.04 |
| Command Ledger | E05.05, E05.07 |
| Snapshot WebSocket, celah, dedupe | E05.02, E05.05 |
| Checkpoint dan pemulihan | E05.05, E05.07 |
| Keadaan kuota dan versi runtime | E05.03, E05.04 |

## 5. Urutan batch yang disarankan

Semua batch hanya memakai isi paket resmi.

| Batch | Paket | Kemampuan yang dirasakan pemakai |
| --- | --- | --- |
| 1 | E05.02, lalu E05.04 | ketiga mode menampilkan keadaan yang sama; Needs You muncul segera dan hitungannya benar |
| 2 | E05.03 | Office menunjukkan apa yang benar-benar terjadi, termasuk "tidak diketahui" |
| 3 | E05.05, E05.07 | bercakap dan mengendalikan sesi penuh dari Communication dengan kontrol yang nyata |
| 4 | E05.06 | beberapa sesi berdampingan, sesuai batas satu eksekusi |
| 5 | E05.08 | terminal native dengan satu pengendali berizin |
| 6 | E05.01, E05.09, E05.10 | penyempurnaan visual, aksesibilitas, dan regresi penutup |

Pemeriksaan E05.09 dan E05.10 tetap dijalankan di tiap batch; batch 6 menutup sisanya.

### Batch pertama yang disarankan

E05.02 + E05.04:

- satu sumber keadaan untuk Office, Communication, dan Multi-Agent;
- pembaruan didorong ke browser untuk daftar sesi, antrean, dan attention (menutup E0407-R1);
- HUD menampilkan hitungan nyata, tanpa hitungan ganda (menutup E0407-R4);
- keadaan lama atau putus ditandai, bukan ditampilkan seolah baru.

Alasannya: batch lain bergantung pada proyeksi ini, dan baseline G22 menunjukkan jeda terbesar yang dirasakan
pemakai ada di penarikan berkala.

## 6. Di luar paket resmi

- PB AT-01 menyebut "local notifications". Tidak ada paket E05 yang menyebutnya. Tidak saya tambahkan ke scope; PM yang
  menentukan apakah masuk E05.04.
- Anggaran kinerja MSB §2.8 masih berstatus hipotesis.
