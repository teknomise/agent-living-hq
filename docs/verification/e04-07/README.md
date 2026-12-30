# AHQ-E04.07 — Attention Manager + perbaikan keandalan antrean (bukti)

Tanggal: 30 Des 2026. Baseline `b6af4aa4a6f4692a6d121c531c6d7ecdfb2c6425`, cabang `e04/e04-01-session-registry`.
Belum di-commit. Eksekusi native tetap satu per satu.

## A. Keandalan antrean E04.03

| Butir | Hasil | Uji |
|---|---|---|
| E0403-R1 penolakan Executor | Penolakan sementara yang pasti belum menjalankan apa pun (`RUNTIME_BUSY`, `EXECUTOR_CLOSING`, `CAPACITY_INSUFFICIENT`, `POLICY_CHANGED`, `LEDGER_CHANGED`) kembali ke antrean dengan jeda berlipat (2 dtk s.d. 30 dtk). Identitas, urutan, dan perintah tetap; reservasi dan kunci workspace dilepas. Penolakan permanen: `FAILED`, tidak diulang. Hasil tidak jelas: hanya ditanyakan ulang, tidak dikirim ulang | `r1_a_refusal_that_will_pass_keeps_the_work`, `r1_backing_off_keeps_the_order_and_can_be_cancelled`, `r1_a_permanent_or_unclear_refusal_is_not_repeated` |
| E0403-R2 kesinambungan permintaan | Browser menyimpan `client_request_id` sebelum mengirim; sesudah reload ia bertanya `GET /requests/{id}`. Yang tidak ditemukan ditawarkan "Kirim ulang (permintaan yang sama)". Teks yang sama yang dikirim sengaja tetap permintaan baru | `r2_a_request_is_found_again_by_its_id`, `tests/request-continuity.test.ts`, walkthrough 10–13 |
| Saklar konkurensi | Executor build biasa menolak start bila `AHQ_UNSAFE_CONCURRENT_NATIVE` diisi. Saklar hanya berlaku pada build uji (fitur `test-support`) | `a_normal_build_refuses_the_concurrency_switch`; binary build biasa dijalankan, keluar 1 |

### E0403-R3 dan R4

| Butir | Fungsi yang belum ada | Pemilik |
|---|---|---|
| R3 | Menahan antrean karena kuota penyedia. `provider_hold` di `queue_api.rs` selalu kosong | E04.10 (roadmap: "Quota-aware execution control") |
| R4 | Menaikkan prioritas. Antrean sudah mengurutkan prioritas lalu waktu, tetapi semua bernilai 0. Tidak ada API atau wewenang untuk mengubahnya | **Belum ada pemilik.** Kriteria E04.03 ("Resource, authority and availability admission") tidak memintanya. System Blueprint menyebut *priority* sebagai syarat scheduler, tetapi tidak ada paket roadmap yang menyebutnya. Catatan E04.03 yang menunjuk E04.10 keliru: E04.10 soal kuota |

## B. Attention Manager

- `backend/src/attention.rs`: tabel `attention_item` (schema v12), unik per `dedupe_key`.
- `backend/src/attention_api.rs`: aturan dan API. Jawaban izin memakai Command Ledger, satu perintah per permintaan.
- Jenis, status, siklus, persistensi, dan kontrak API: `backend/README.md`, bagian "Attention Manager".
- Untuk E05: `counts.active` dan item `active: true` dari `GET /attention`.

### T01–T20

| T | Hasil | Uji (`backend/tests/attention.rs`) |
|---|---|---|
| 01, 02, 04, 06, 18 | lulus | `t01_t02_t04_t06_t18_one_request_one_item_one_effect` |
| 03 | lulus | `t03_two_open_requests_are_two_items` |
| 05 | lulus | `t05_reject_closes_that_request` |
| 07 | lulus | `t07_approve_and_reject_together_are_one_decision` |
| 08, 19 | lulus | `t08_t19_only_the_owner_sees_and_answers`, `t08_no_csrf_and_revoked_decide_nothing` |
| 09, 10 | lulus | `t09_t10_it_survives_the_control_plane`, walkthrough 3–4 |
| 11 | sebagian | Attention tidak dikirim lewat WebSocket; browser menanyakannya tiap 3 dtk. Pengamatan berulang tidak menggandakan item (T02). Skenario sambung ulang WS tidak diuji tersendiri |
| 12 | lulus | `t03_two_requests_stay_apart` |
| 13, 14, 15 | lulus | `t13_t14_t15_an_executor_gone_is_told_as_it_is` (Executor hilang; batas waktu izin di runtime tidak diuji tersendiri) |
| 16 | lulus | `t16_a_stop_cancels_what_was_asked` |
| 17 | lulus | `t17_an_ordinary_queue_is_no_attention` |
| 20 | lulus | seluruh uji backend |

## Walkthrough nyata

Chrome → UI → Control Plane → Executor → **OpenCode 2.5.1** (rute model bawaan gratis, HOME kosong) di kontainer
sekali pakai. 13 cek dan nol error halaman: `logs/native-walkthrough.txt`. Gambar: `screenshots/`.
Log server dan Executor: `logs/native-server.txt`, `logs/native-executor.txt`.

Percobaan pertama memakai `opencode-ai` 1.19.6 dari npm dan instruksinya gagal di runtime. Adaptor dibuat untuk 2.5.1.

## Regresi

| Pemeriksaan | Hasil |
|---|---|
| Backend (`cargo test --locked`, per kelompok) | 296/296 (baseline 278) — `logs/backend-suite.txt` |
| Uji tambahan `r3_http` (tidak di repo) | 14/15; gagal `r3_n1` = R3-04 yang sudah tercatat |
| `cargo fmt --check`, `cargo build --locked` | lulus |
| `cargo clippy` | hanya peringatan lama (lib 7, foundation 7, streaming 10) |
| `npm test` | 131/131 (baseline 120) |
| `npx tsc --noEmit`, `npm run build`, `git diff --check` | lulus |

## Uji mutasi (deduplikasi, jawaban basi, otorisasi)

9 mutan. Putaran pertama 6 tertangkap, 3 lolos (kunci tanpa ID izin, tanpa CSRF, tanpa cek akun dicabut).
Sesudah `t03_two_open_requests_are_two_items` dan `t08_no_csrf_and_revoked_decide_nothing` ditambah, ketiganya
tertangkap. `logs/mutations.txt`, mutan: `tests/mut.py`.

## Sisa

| ID | Sisa | Pemilik |
|---|---|---|
| E0407-R1 | Attention dan antrean belum didorong ke browser; masih ditanya berkala | E05 |
| E0407-R2 | Sambung ulang WebSocket (T11) tidak diuji tersendiri | E04.11 |
| E0407-R3 | Batas waktu izin di sisi runtime (T14) tidak diuji tersendiri | E04.11 |
| E0407-R4 | Tombol "Sudah saya lihat" dan "Tandai sudah ditangani" belum dilalui di walkthrough nyata | E05.04 |
| E0403-R3 | Kuota penyedia | E04.10 |
| E0403-R4 | Prioritas antrean | belum ditunjuk |
| R3-04 | Tampilan sesi dibaca dari beberapa pertanyaan database | E04.09/E05.02 |

Di luar paket ini: notifikasi desktop, pusat notifikasi, dan alur approval (E05). Runtime tidak memberi
permintaan input bebas (UNVERIFIED di adaptor), jadi tidak ada jenis attention untuk itu.
