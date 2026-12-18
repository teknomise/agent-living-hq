# AHQ-E03 — Adaptor OpenCode native (server API) dan batas kemampuan

Kelas bukti: SOURCE / TEST / RUNTIME VERIFIED, ADMIN ATTESTATION, UNVERIFIED, BLOCKED, NOT RUN.

## Keputusan arsitektur
- Jalur utama: **API server resmi OpenCode 2.5.1** (`opencode serve`, HTTP Basic, SSE `/api/event`). Jalur CLI/PTY POC03 hanya cadangan (DEGRADED) dan dasar uji dengan runtime palsu.
- Executor yang sudah ada menjalankan `opencode serve` di port loopback bebas sebagai proses milik sesi (A06–A08). Tidak ada supervisor, daemon, atau protokol IPC baru.
- Penggerak (driver) di dalam Executor berbicara HTTP/SSE ke anaknya sendiri lewat klien kecil `backend/src/oc_api.rs` (tanpa dependensi baru).
- Event native masuk spool POC07 sebagai `opencode.event` (NATIVE; DURABLE untuk `session.execution.*` dan `permission.*`). PTY tidak pernah disimpan (memuat sandi server).
- Browser hanya mengirim `workspace_id`, teks instruksi, `client_request_id`, dan opsional `task{scope,acceptance}`. Direktori ditentukan server.

## Matriks kemampuan (diuji pada OpenCode 2.5.1 di kontainer terisolasi)
| Kemampuan | Status | Bukti |
|---|---|---|
| Start/siap server | SUPPORTED | RUNTIME: `serve`, `/api/info` |
| Koneksi klien (Basic auth) | SUPPORTED | RUNTIME |
| Buat sesi native | SUPPORTED | RUNTIME: `POST /api/session` |
| Prompt | SUPPORTED | RUNTIME: `POST /api/session/{id}/prompt` |
| Event terstruktur | SUPPORTED | RUNTIME: SSE, `durable.seq` |
| ID sesi native | SUPPORTED | RUNTIME: `ses_…` |
| Temukan sesi | SUPPORTED | RUNTIME: `GET /api/session/{id}` |
| Permintaan izin | SUPPORTED | RUNTIME: `permission.asked` (id `per_…`) |
| Jawab izin | SUPPORTED | RUNTIME: reply `once`/`reject` → 204 |
| Input manusia bebas (pertanyaan) | UNVERIFIED | tidak ada endpoint yang diuji |
| Interupsi | SUPPORTED | RUNTIME: `interrupt` → `session.execution.interrupted` |
| Lanjut sesi sama (proses baru) | SUPPORTED | RUNTIME + E2E: follow-up memakai native id yang sama |
| Sambung ulang SSE | SUPPORTED | uji palsu + `poll_outcome` cadangan |
| Pilihan `always` pada izin | DEGRADED (sengaja ditolak HQ) | HQ hanya `once`/`reject` |
| `--auto` | TIDAK DIPAKAI | tidak ada di API server |

## Kebijakan izin dan celah isolasi (diungkap)
- Tanpa aturan, OpenCode **mengizinkan semuanya**: tulis di luar workspace dan shell berjalan tanpa tanya (RUNTIME VERIFIED).
- HQ mengirim aturan `edit=ask` dan `shell=ask` saat membuat sesi (env `AHQ_OC_PERMISSION_RULES`). Nama aksi lain belum diuji (UNVERIFIED).
- Setiap permintaan izin dijawab manusia lewat kartu di browser; tidak ada kartu karangan.

## Identitas
Sesi HQ ≠ sesi native ≠ eksekusi (attempt/Executor) ≠ profil agen. PID bukan identitas. Follow-up = spawn Executor baru dengan native id yang sama.

## Konteks kerja dan bukti (E03.07)
- Migrasi v3: `work_context_json`, `baseline_json`, `evidence_json`.
- Baseline manifes berkas diambil saat dispatch; bukti (ditambah/diubah/dihapus + SHA-256) dicatat **sebelum** status terminal.
- Selesai eksekusi ≠ diterima: `acceptance.status = NOT_ASSESSED` sampai manusia menilai.

## Batas yang tersisa
- `POC01_ALLOW_UNVERIFIED_CGROUP=1` dipakai (pin identitas cgroup kosong di lingkungan uji).
- Executor yang mati membuat server/driver hilang → status UNKNOWN (di luar lingkup).
- UID berbeda untuk Executor/agen belum diuji; Opsi A tidak diklaim; tidak ada klaim isolasi produksi.
- Cache izin tertunda ada di memori Control Plane.
- Manifes melewati berkas tersembunyi, `.git`, `node_modules`, `target`.
- Hitungan "Needs you" HUD belum memuat izin runtime (lingkup E05).
