# Serah Terima ke Claude — Status Agent HQ (E02.1 selesai, menunggu PM)

Untuk sesi Claude berikutnya. Baca ini dulu sebelum menyentuh apa pun.
Repository: clone `teknomise/agent-living-hq` di
`/usr/local/share/ai-projects/agent-living-hq` (jalur `agent-hq-2` di
mesin Aris). Branch `main`, HEAD
`ba0cf015288a7d6ae7cd08c742693875d60c6cef` — **tidak ada commit dari
semua pekerjaan ini**; semua hasil kerja masih uncommitted/untracked.

## Status pekerjaan

E01 Gate A diterima PM (PASS with carried residuals). E02.0 work
package direvisi oleh R1 sesuai keputusan final PM H1–H4, lalu E02.1
diimplementasikan sampai selesai dan diverifikasi lokal:

- **Backend** di `backend/` (promosi crate POC07 + fondasi E02):
  migrasi SurrealDB versioned, autentikasi nyata (Argon2id, opaque
  session token ter-hash di DB, cookie HttpOnly+SameSite, CSRF,
  expiry/rotation/revocation, rate limiting, provisioning owner awal
  fail-closed dari env), workspace registry di bawah satu root
  terkonfigurasi (validasi kanonik/symlink/traversal), Agent Profile
  dari DB. Executor/IPC dibiarkan persis POC07 (Option B); jalur spawn
  OpenCode ada di kode **tetapi tidak di-wire ke UI E02** (H1: E03).
- **Frontend:** `src/lib/api.ts` (cookie client + CSRF + error mapping
  + dedupe helper), auth gate + status bar workspace/profile +
  logout di `src/App.tsx`, empty-state jujur di Communication/
  Multi-Agent, permukaan sesi/request/work-item/evidence/task
  seeded **tidak lagi ditampilkan sebagai aktivitas** (app mengoper
  daftar kosong), proxy `/api` Vite. Visual baseline tidak diubah.
- **Bukti:** backend foundation 4/4 + streaming 16/16 dalam satu run
  `cargo test` lokal; frontend 61 tests + lint + build hijau;
  walkthrough HTTP login→register→select→persist→profile→logout→401
  terhadap stack hidup (SurrealDB+CP+Vite) lulus.
- **Belum:** browser visual walkthrough (**NOT RUN** — tidak ada
  browser terhubung di environment sesi sebelumnya; lakukan bila
  browser tersedia, langkahnya di laporan §10). Keputusan penerimaan
  akhir ada di PM.

Dokumen kunci (root repo): `AHQ-E02.0-IMPLEMENTATION-WORK-PACKAGE.md`
(R1, sha256 `a66899d0…`), `AHQ-E02.1-IMPLEMENTATION-COMPLETION-REPORT.md`
(sha256 `22a249c1…`), `backend/README.md` (runbook), dan bukti di
`poc/e01/` (POC01.1 `bec5e670…`, POC02.2 `8aa1d639…`, POC03 closeout
`7fc21a3d…`, POC07.1 source + POC07.2 runtime `31680868…`).

## Git status saat serah terima

- Modified (tracked, belum commit): `src/App.tsx`,
  `src/components/CommunicationWorkspace.tsx`,
  `src/components/MultiAgentWorkspace.tsx`, `vite.config.ts`.
- Untracked baru: `backend/` (termasuk `Cargo.lock` `b5e29833…`),
  `src/lib/api.ts`, `tests/api-client.test.ts`, kedua dokumen di atas.
- Pre-existing untracked yang **jangan disentuh/dihapus**:
  `poc/` (seluruh bukti E01) dan work package E02.0.
- Jangan commit/push tanpa mandat eksplisit.

## Menjalankan lokal (tanpa Docker)

Toolchain sesi sebelumnya ada di host ini: cargo/rustc 1.100.1 di
`/tmp/opencode/cargo/bin` (rustup home `/tmp/opencode/rustup`),
binary SurrealDB 4.0.2 di `/tmp/opencode/surreal-bin/surreal-bin`.
Node 22 tersedia; `node_modules` sudah ter-install.

```bash
# SurrealDB (sekali, background):
/tmp/opencode/surreal-bin/surreal-bin start --user root --pass <dev-pass> \
  --bind 127.0.0.1:18002 surrealkv:///tmp/opencode/e02-surreal-data &
# CP:
cd backend && AHQ_SURREAL_URL=ws://127.0.0.1:18002 AHQ_SURREAL_PASS=<dev-pass> \
  AHQ_INITIAL_OWNER_PASSWORD='<operator-chosen>' AHQ_WORKSPACE_ROOT=/tmp/opencode/e02-workspaces \
  cargo run --locked --bin agent-hq-server &
# Frontend:
npm run dev   # http://localhost:3000, /api ter-proxy ke CP :18080
```

Uji: `cd backend && POC07_SURREAL_BIN=/tmp/opencode/surreal-bin/surreal-bin cargo test --locked --offline -- --test-threads=1`
dan `npm test && npm run lint && npm run build` dari root.

## Proses tertinggal dari sesi sebelumnya (bersihkan dulu bila masih ada)

Lokal stack E2E sesi sebelumnya mungkin masih hidup: SurrealDB
(pid 643016, port 18002), CP lama salah-env (645725, port 18080),
CP kedua (716072, port 18081), Vite dev (port 3000), plus direktori
`/tmp/opencode/e02-*`. Karena sesi agent dibatasi TraderTekno Safety
Guard untuk mutasi Docker/proses, pembersihan dilakukan admin:

```bash
kill 643016 645725 716072 643010 645722 716068 645706 2>/dev/null; pkill -f 'vite --port 3000' 2>/dev/null; rm -rf /tmp/opencode/e02-surreal-data /tmp/opencode/e02-workspaces /tmp/opencode/e02-ipc /tmp/opencode/e02-state /tmp/opencode/e02-cookies.txt /tmp/opencode/e02-cookies2.txt /tmp/opencode/e02-register.json /tmp/opencode/e02-register2.json /tmp/opencode/e02-walkthrough.sh /tmp/opencode/e02-walkthrough2.sh /tmp/opencode/e02-*.log
```

## Batas yang mengikat (jangan dilanggar sesi berikutnya)

- **H1:** Tidak ada native OpenCode execution di E02 — tidak ada
  spawn, sesi native, pesan, resume, streaming native, transkrip,
  cancellation native, atau lifecycle native yang diimplementasikan
  atau diaktifkan. Itu scope E03.
- **H2:** Browser hanya mengirim workspace **ID**; path dipilih
  server dari registry di bawah root terkonfigurasi; validasi
  kanonik/symlink/traversal wajib; tidak ada picker.
- **H3:** Auth nyata minimal sesuai laporan §6 — Argon2id, token
  opaque ter-hash di DB, cookie HttpOnly, CSRF, expiry/rotation/
  revocation, rate limit; tidak ada password default/tertanam/plaintext;
  token tidak pernah di browser storage selain cookie.
- **H4 (E03):** model dari konfigurasi native yang diotorisasi;
  catat provider/model hanya dari bukti runtime aktual, selain itu
  UNVERIFIED; tidak ada paid inference/fallback/auth tidak resmi.
- A04–A09 dan POC01–03 **tidak boleh diubah**; arsitektur IPC A09
  Option B dipertahankan; Option A tetap ditunda.
- Agent tidak menjalankan Docker/build runtime melebihi yang
  diizinkan sesi — pola sebelumnya: runtime Docker dieksekusi
  administrator, agent memverifikasi read-only.

## Langkah berikutnya (menunggu PM)

1. PM acceptance atas laporan penyelesaian E02.1 (atau temuan revisi).
2. Browser visual walkthrough bila browser tersedia (langkah di
   `AHQ-E02.1-IMPLEMENTATION-COMPLETION-REPORT.md` §10).
3. Mandat implementasi E03 terpisah: aktifkan jalur spawn/sesi native
   yang sudah ada di backend POC07/POC03, sambungkan permukaan sesi
   frontend ke protokol streaming POC07 (klien di `src/lib/api.ts`
   sudah punya helper dedupe), tangkap model identity dari event
   native, dan kerjakan residual yang tercatat (distinct-UID
   lifecycle, isolasi workspace kernel-level, egress policy,
   hardening exposure CP).

Tidak ada pekerjaan yang sedang berjalan. Tunggu keputusan PM
berikutnya sebelum memulai E03.
