# AHQ-E03 — Laporan Penyelesaian: Integrasi OpenCode Native (CP02, sesi browser nyata pertama)

Kelas bukti: SOURCE / TEST / RUNTIME VERIFIED, ADMIN ATTESTATION, UNVERIFIED, BLOCKED, NOT RUN.

## 1. Vonis eksekutif
Semua kriteria E03-AC01–AC20 terpenuhi pada lingkungan uji sekali pakai. Satu sesi OpenCode native nyata dibuat, diberi instruksi, dipantau, diizinkan, dilanjutkan, dan dihentikan dari browser. Tugas teknis nyata (perbaikan `average()`) selesai dan diperiksa independen. Tidak ada klaim isolasi produksi. Kelemahan tersisa di bagian 15.

## 2. Revisi sumber dan git
- HEAD `ba0cf015288a7d6ae7cd08c742693875d60c6cef`, cabang `main`. **Tidak ada commit, push, merge, reset, clean, stash, atau deploy.** Semua perubahan belum di-commit; `backend/` dan `poc/` berstatus untracked.
- Aset `public/assets/office-floorplan-clean.png` tidak diubah (sha256 `4a587d79eb438188…`). `poc/` dan dokumen blueprint/roadmap tidak saya sentuh.

## 3. Berkas berubah (E03)
- Backend (baru): `backend/src/oc_api.rs` (klien HTTP/SSE loopback tanpa dependensi baru), perluasan `bin/agent-hq-executor.rs` (penggerak server-API), `sessions_api.rs` (izin, konteks kerja, bukti), `session_store.rs`/`journal.rs` (migrasi v3), `bin/agent-hq-server.rs` (rute), `tests/sessions.rs`.
- Frontend: `src/lib/opencodeEvents.ts`, `liveStream.ts`, `api.ts`, `runtimeSessions.ts`, `components/RuntimePermissionCards.tsx`, `NewSessionPanel.tsx`, `CommunicationWorkspace.tsx`, `ConversationTimeline.tsx`, `src/types/agentHq.ts`, `App.tsx`, `tests/e03-runtime.test.ts`.
- Dokumen/bukti: `docs/verification/e03/` (adaptor + matriks kemampuan, skrip E2E, log, screenshot, diff).

## 4. Keputusan arsitektur dan API native
API server resmi OpenCode 2.5.1 (`opencode serve`, HTTP Basic, SSE) dipakai; jalur CLI/PTY POC03 hanya cadangan DEGRADED. Executor yang ada menjalankan server di port loopback sebagai proses milik sesi; tidak ada supervisor/IPC baru. Rincian + matriks SUPPORTED/UNSUPPORTED/UNVERIFIED/DEGRADED: `docs/verification/e03/NATIVE-OPENCODE-ADAPTER.md`.

## 5. Disposisi E03.01–E03.09
| Paket | Hasil | Bukti |
|---|---|---|
| 01 penemuan runtime | selesai | RUNTIME: v2.5.1, 171 path OpenAPI |
| 02 adaptor native | selesai | TEST + RUNTIME |
| 03 pemetaan identitas | selesai | HQ ≠ native ≠ attempt ≠ profil; PID bukan identitas |
| 04 pesan/event | selesai | spool POC07, WS mulai tepat sesudah `head_seq` snapshot |
| 05 izin/input | selesai (izin); input bebas UNVERIFIED | izin nyata `per_…`, `once`/`reject` |
| 06 browser | selesai | Communication utama, kartu izin, form tugas |
| 07 konteks kerja + bukti | selesai | migrasi v3, manifes sebelum/sesudah, SHA-256 |
| 08 kontinuitas | selesai | reload, restart Control Plane, follow-up id sama |
| 09 tugas nyata | selesai | bagian 12 |

## 6. Runtime/provider/model
OpenCode 2.5.1. Rute bawaan gratis tanpa kredensial; tanpa override, tanpa fallback berbayar. Model dibaca dari pesan asisten runtime: `opencode/big-pickle`, biaya 0 (RUNTIME VERIFIED). Bila runtime tidak menyebut model, UI menulis UNVERIFIED.

## 7. Identitas native
Contoh sesi tugas teknis: `ses_d854ba20effe185sKk76xTqVWP`. Follow-up memakai id native yang sama lewat proses server baru; dua eksekusi, dua spawn, satu sesi native (E2E C).

## 8. Bukti pesan/event
Teks delta, tool (read/shell/edit), `step.ended`, `session.execution.*`, `permission.*` diterima dan tersimpan; transkrip tidak berganda setelah reload (E2E B). Parser memakai format API resmi dan format CLI lama.

## 9. Izin / input manusia
- Aturan HQ saat membuat sesi: `edit=ask`, `shell=ask`. Setiap `permission.asked` nyata menjadi kartu; keputusan `once` atau `reject` dikirim ke API native. `always` ditolak HQ. Tidak ada kartu karangan.
- Uji tolak: berkas tidak ditulis, hasil dilaporkan apa adanya (status failed).
- **Temuan dan perbaikan:** dua izin paralel membuat kartu yang sudah dijawab masih tampil dari cache server, sehingga klik kedua menjawab 404. Diperbaiki: server membuang izin yang dijawab dari cache; kartu punya `data-request-id`. Terbukti ulang oleh E2E dasar dan tugas teknis.

## 10. Konteks kerja dan bukti
Tujuan, lingkup, kriteria, revisi tugas, profil agen tersimpan saat pembuatan. Baseline manifes diambil saat dispatch; bukti (ditambah/diubah/dihapus + SHA-256) dicatat sebelum status terminal. `acceptance = NOT_ASSESSED`: selesai eksekusi bukan penerimaan.

## 11. Walkthrough browser
Chrome 1440×900, DPR 2. Screenshot di `docs/verification/e03/shots/` (form sesi baru, kartu izin, inspektor, setelah reload, setelah stop, setelah restart CP, `e09-*` tugas teknis). Skrip: `browser-e03.cjs` (32 cek), `browser-e03-eng.cjs` (15 cek).

## 12. Tugas teknis nyata (E03.09)
Workspace sekali pakai `e03-eng`: `mathlib.py` (bug di `average`: `len(values) - 1`) + `test_mathlib.py`. Instruksi dari browser dengan lingkup dan kriteria. Awal: 1 uji gagal. Tiga izin dijawab lewat kartu (shell, edit `mathlib.py`, shell). Hasil:
```
-    return sum(values) / (len(values) - 1)
+    return sum(values) / len(values)
```
Diperiksa independen di kontainer: `python3 -m unittest` OK (3 uji); SHA-256 `test_mathlib.py` tidak berubah (`3636d8fa…`); tidak ada berkas lain; bukti server mencatat tepat `mathlib.py` termodifikasi. Tanpa commit/push/deploy.

## 13. Reconnect / resume
Reload saat berjalan: tetap LIVE, id native sama. Stop lewat UI: Executor membatalkan, pohon proses diverifikasi bersih, tanpa proses yatim. Control Plane dimatikan paksa lalu dinyalakan ulang: sesi direkonsiliasi dari Executor, jumlah spawn tetap (5→5), tanpa eksekusi ganda.

## 14. Perintah uji dan hasil
- `cargo fmt --all -- --check`: bersih.
- `cargo test` (via `uji_terbatas.sh`): unit 3, foundation 5, sessions 6, streaming 16, semua lulus.
- `npm test`: 96/96. `npx tsc --noEmit`: bersih. `npm run build`: sukses. `git diff --check`: bersih.
- E2E browser dasar: 32/32. E2E tugas teknis: 15/15 (stack bersih tiap putaran).
- Dua kegagalan awal E2E adalah cacat skrip (`pgrep` menghitung dirinya sendiri; probe berisi backtick), diperbaiki dan dijalankan ulang.

## 15. Batas keamanan/isolasi (diungkap)
- Tanpa aturan HQ, OpenCode mengizinkan semua; tulis di luar workspace dan shell berjalan tanpa tanya (RUNTIME VERIFIED). Mitigasi: aturan ask untuk `edit` dan `shell`; nama aksi lain UNVERIFIED.
- `POC01_ALLOW_UNVERIFIED_CGROUP=1` dipakai (pin identitas cgroup kosong).
- Executor mati → server/driver hilang → UNKNOWN (di luar lingkup). UID berbeda belum diuji. Opsi A tidak diklaim. Tidak ada klaim produksi.
- Cache izin tertunda ada di memori Control Plane. Manifes melewati berkas tersembunyi, `.git`, `node_modules`, `target`.
- Hitungan "Needs you" HUD belum memuat izin runtime (lingkup E05).
- Runtime palsu di tes backend bukan bukti runtime. Panggilan model nyata hanya di kontainer sekali pakai, rute gratis, biaya 0.

## 16. Sumber daya
Batas kontainer: 2 CPU, 4 GiB RAM, swap 4 GiB, PID 128, non-root (1000), rootfs read-only, tanpa docker.sock, tanpa port terbit. Terukur: puncak memori ≈131 MB, PID maksimal terlihat 56 (batas 128), CPU 6,5% saat diam.

## 17. Pembersihan
Hanya sumber daya sesi ini: kontainer `agent-hq-e03-app`, volume `agent-hq-e03-work`, Vite milik sesi, biner stage, `/tmp/claude-0/ahq-*`. Status akhir dicatat di respons penutup.

## 18. Pemetaan penerimaan
AC01 runtime: 6. AC02–03 koneksi/sesi: 4–5. AC04 pemetaan: 7. AC05–07 prompt/output/event: 8. AC08 izin: 9. AC09 Chrome: 11. AC10–11 konteks/bukti: 10. AC12 kontinuitas: 13. AC13 tanpa eksekusi ganda: 13. AC14 status jujur: 13 (UNKNOWN tidak ditampilkan sebagai selesai/gagal). AC15 siklus aman: 13. AC16 otorisasi workspace: server menetapkan direktori dari id terdaftar; uji negatif sessions (0 spawn saat ditolak). AC17 regresi: 14. AC18 tugas nyata: 12. AC19 POC utuh: 2. AC20 git: 2.

## 19. TODO terbarui
- Selesai: E03.01–E03.09.
- Berikutnya (di luar E03, tidak dimulai): E04 (rencana/tugas), E05 (hitungan izin di HUD + persetujuan), pengerasan UID/cgroup terverifikasi, pemetaan semua nama aksi izin native, input manusia bebas, pemulihan Executor yang mati.
