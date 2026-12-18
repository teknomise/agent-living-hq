# AHQ-E02.1-R1 — Browser Acceptance Remediation: Laporan Akhir

Tanggal: 15 Desember 2026. Wewenang: Aris (PM), GO AHQ-E02.1-R1.
Kelas bukti dibedakan: **TEST VERIFIED** (keluaran uji otomatis), **RUNTIME VERIFIED**
(diamati pada stack hidup di Chrome sungguhan), **SOURCE VERIFIED** (diperiksa dari kode),
**NOT RUN / UNVERIFIED** (tidak dijalankan atau belum terbukti).

## 1. Executive verdict

Keempat temuan browser acceptance **sudah diperbaiki dan terbukti** di Chrome sungguhan.
Walkthrough browser 20 langkah lulus penuh (18 kelompok asersi, 0 gagal), tanpa satu pun
respons 403. Uji frontend 79/79, `tsc --noEmit` bersih, build berhasil, backend `cargo test`
5/5 (foundation) + 16/16 (streaming).

Satu hal **tidak** saya tutup dan dikembalikan ke PM sebagai keputusan (bagian 15, butir 1):
figur karakter yang duduk di meja Development Room adalah bagian gambar karya seni, bukan
data. Menghapusnya berarti menggambar ulang karya seni (redesign), yang dilarang mandat.

Rekomendasi: **E02.1 diterima dengan satu keputusan terbuka** (bagian 16). Tidak ada commit,
push, merge, atau pekerjaan E03.

## 2. Git baseline dan final state

Jalur target di mandat (`/Users/aris/Documents/agent-hq-2`) adalah jalur laptop. **Konflik
dilaporkan:** di server ini repo yang sama ada di `/usr/local/share/ai-projects/agent-living-hq`
(remote `teknomise/agent-living-hq`), dan itulah yang dikerjakan.

| | Sebelum | Sesudah |
|---|---|---|
| Cabang | `main` | `main` |
| HEAD | `ba0cf015288a7d6ae7cd08c742693875d60c6cef` | tidak berubah (tanpa commit) |
| Stash | tidak ada | tidak ada |
| Proses / port tertinggal | tidak ada (3000, 18002, 18080, 18081 kosong) | tidak ada |

Preflight: tiga dokumen (E02.0 work package, handoff, laporan E02.1) dan `backend/Cargo.lock`
checksum sama dengan yang tercatat; `poc/` tidak berubah (tidak ada berkas yang lebih baru dari
serah terima). Perubahan pengguna dan berkas untracked tidak dihapus.

Status akhir (`git status --short`):

- Berubah (tracked): `src/App.tsx`, `src/components/CommunicationWorkspace.tsx`,
  `src/components/InlineRequestCards.tsx`, `src/components/MultiAgentWorkspace.tsx`,
  `src/components/OfficeFloorplan.tsx`, `src/components/SecondaryViews.tsx`,
  `src/components/UnifiedHUD.tsx`, `src/lib/workspace.ts`, `vite.config.ts`.
- Untracked baru dari task ini: `public/assets/office-floorplan-standby.png`,
  `tests/dev-proxy.test.ts`, `tests/standby-state.test.ts`, `docs/verification/e02-1-r1/`,
  dan laporan ini. `backend/tests/foundation.rs` (untracked sejak E02.1) bertambah tes F05.
- Kode sumber backend (`backend/src/`) **tidak diubah**.

## 3. Root cause

| # | Temuan | Penyebab (terbukti) |
|---|---|---|
| 1 | Pilih workspace → 403 CSRF | `vite.config.ts` memakai `changeOrigin: true`: proxy menulis ulang Host menjadi `127.0.0.1:18080`, sedangkan browser mengirim Origin `127.0.0.1:3000`. `origin_ok()` di server menuntut Origin = Host, jadi semua mutasi berbasis cookie ditolak. Walkthrough HTTP lama lolos karena tidak mengirim header Origin, dan helper tes backend selalu memakai `Host: localhost` tanpa Origin. |
| 2 | LIVE tanpa sesi | `UnifiedHUD.tsx` menulis tombol "LIVE" tanpa syarat apa pun pada data. |
| 3 | Identitas dan aktivitas seed di Office | Empat sumber: (a) sprite Claude di Waiting Area dan labelnya ("EIFS", "Claude · agent-hq") dirender tanpa syarat di `OfficeFloorplan.tsx`; (b) gambar latar `office-floorplan-clean.png` memuat di dalam pikselnya angka "Development Room 1" dan "Waiting Area 1", pill "MrE agent-hq #9ab1", dan tulisan pada pelat meja; (c) `App.tsx` masih memuat dataset seed (nama `risdyanto`) sebagai state awal dan meneruskan `dataset.account` ke HUD; (d) tampilan Organization membawa nama dan "lead" tertanam (`risdyanto`, "Claude · agent-hq", "MrE · agent-hq 49ab1"). |
| 4 | Attention Center terbuka sendiri | `App.tsx`: `useState<boolean>(true)` untuk `attentionOpen`, dan `selectedRequestId` diambil dari request pertama dataset seed. |

## 4. Source changes

- `vite.config.ts`: `changeOrigin: false` (+ komentar akar masalah); target proxy boleh diganti lewat
  `AHQ_CP_URL` (hanya konfigurasi dev, bawaan tetap `http://127.0.0.1:18080`).
- `src/lib/api.ts`: `api.health()`, tipe `BackendStatus`, `backendStatusFrom()`.
- `src/lib/workspace.ts`: `accountFromPrincipal()`, `createEmptyDataset()`, `countConnectedSessions()`
  (fungsi murni, dengan tes).
- `src/App.tsx`: tidak lagi mengimpor data seed; dataset awal kosong; akun berasal dari principal hasil
  `/me`; `attentionOpen` awal `false`; `selectedRequestId` awal `null`; panel Multi-Agent awal kosong;
  polling `/healthz` tiap 15 dtk; bar status memberi label jelas ("Profil agen: …" dan "Sesi native: N").
- `src/components/UnifiedHUD.tsx`: lihat bagian 7.
- `src/components/OfficeFloorplan.tsx`: gambar latar → versi standby; sprite Claude, label, dan animasi
  jalan hanya untuk sesi Waiting Area yang benar-benar ada (label diturunkan dari sesi itu);
  tooltip hitbox generik; hitungan dinamis untuk Development dan Waiting; komentar dirapikan.
- `src/components/SecondaryViews.tsx`: prop `currentUsername`; kartu departemen karangan dihapus
  (tersisa satu kartu pemilik workspace = principal terautentikasi); teks "risdyanto" diganti.
- `src/components/InlineRequestCards.tsx`: fallback `?? 'risdyanto'` → `?? 'unknown'` (hanya tampil
  untuk request, yang belum ada di E02).
- `public/assets/office-floorplan-standby.png`: aset turunan baru (bagian 6). Aslinya tidak diubah.
- `backend/tests/foundation.rs`: helper boleh mengganti header `host`; tes baru F05.

## 5. Koreksi CSRF / proxy (FIX-01)

Dengan `changeOrigin: false`, proxy meneruskan Host asli browser, sehingga Origin = Host sampai
ke Control Plane. Perlindungan CSRF tidak dilonggarkan: kebijakan server **tidak diubah**; tidak
ada wildcard, tidak ada pelonggaran Origin, tidak ada `rewriteWsOrigin`, dan Host tidak berhenti
divalidasi.

**TEST VERIFIED**
- `tests/dev-proxy.test.ts` (3 tes) menyalakan **Vite sungguhan** dengan `vite.config.ts` repo ini
  terhadap upstream tiruan yang merekam header. Hasil: Host diteruskan tanpa diubah, Origin utuh,
  cookie dan `x-ahq-csrf` lewat, prefiks `/api` dibuang; Origin asing tetap asing; konfigurasi tidak
  memuat `changeOrigin: true` atau `rewriteWsOrigin`.
- **Uji mutasi:** `changeOrigin` sementara dikembalikan ke `true` → tes gagal dengan pesan
  `proxy rewrote Host to 127.0.0.1:45389`; sesudah dipulihkan, lulus. Jadi tes ini benar-benar
  menangkap cacat aslinya.
- `backend` F05 `f05_csrf_origin_host_contract` (header Origin + Host + `x-ahq-csrf` sungguhan):
  1. Origin + Host valid → registrasi 201.
  2. Pilih workspace 200; `GET /me` mengembalikan `workspace_id` yang sama (pembacaan ulang).
  3. Origin asing → 403 `CSRF_FAILED`, tidak ada perubahan.
  4. Host ditulis ulang (cacat asli) → 403.
  5. Origin tidak valid (`null`, `garbage`, kosong, `http://`, sufiks/port/userinfo/path palsu) → 403.
  6. Tanpa autentikasi → 401. 7. Sesi yang sudah dicabut tidak dapat memutasi → 401.
- F05 belum diuji-mutasi (server tidak diubah; F05 adalah tes kontrak, bukan penangkap cacat proxy).

**RUNTIME VERIFIED:** walkthrough langkah 11–15 (bagian 10).

## 6. Penghapusan data seed (FIX-02)

- Identitas pengguna kini hanya dari principal terautentikasi (`/me`). HUD, bar status, tampilan
  Organization, dan semua prop `currentUsername` memakainya. Dataset awal aplikasi kosong; data seed
  (`demoData.ts`) tetap ada **hanya untuk tes** dan tidak diimpor oleh kode aplikasi (dijaga tes
  sumber).
- Sprite Claude, label, dan animasinya hanya muncul untuk sesi Waiting Area nyata.
- Gambar latar: skrip `docs/verification/e02-1-r1/make-standby-floorplan.py` membuat aset turunan
  yang hanya mengoreksi piksel berklaim aktivitas: angka "1" → "0" di Development dan Waiting
  (glyph "0" disalin dari label Research), pill "MrE agent-hq #9ab1" dihapus (interpolasi dinding),
  dan tulisan pada pelat meja dikosongkan. Karya seni tiga lantai, ruangan, dan perabot tidak
  disentuh. Aset asli `office-floorplan-clean.png` utuh (checksum di bagian 14). Perbandingan:
  `docs/verification/e02-1-r1/artwork-before-after.png`.
- Saat sesi nyata ada (E03), hitungan Development dan Waiting menimpa angka "0" lewat overlay
  dinamis (pola yang sama dengan Research/Operations).

**TEST VERIFIED:** `tests/standby-state.test.ts` merender komponen sungguhan (react-dom/server):
Office tanpa sesi tidak memuat `MrE`, `EIFS`, `49ab1`, `Claude · agent-hq`, `risdyanto`, dan tidak
memuat sprite; memakai gambar standby; dengan sesi Waiting nyata, label diturunkan dari sesi itu;
HUD dan Organization tanpa identitas seed; pemindaian seluruh `src/` (kecuali `demoData.ts`) tanpa
teks identitas seed.
**RUNTIME VERIFIED:** langkah 3–5 dan tangkapan layar `02-office-standby.png`.

## 7. Koreksi status LIVE (FIX-03)

Dua indikator terpisah dengan arti berbeda:
- **BACKEND OK / DEGRADED / DOWN** (netral, bukan hijau): dari `GET /healthz` tiap 15 dtk.
  Artinya hanya Control Plane + jurnal database. Tooltip menyatakan "bukan sesi agent dan bukan LIVE".
- **LIVE**: tampil hanya bila ada ≥1 sesi yang benar-benar terhubung (bukan `historical` /
  `disconnected`). Profil agen dan backend sehat tidak pernah memunculkannya.
- "Agent configured" ditampilkan terpisah di bar status: "Profil agen: owner · revisi 1";
  "Sesi native: 0" menegaskan tidak ada sesi.

**TEST VERIFIED:** tanpa sesi tidak ada LIVE pada ketiga keadaan backend; dengan sesi `live`
muncul; sesi `historical` tidak memunculkannya. **RUNTIME VERIFIED:** langkah 6 (LIVE=0, chip
"BACKEND OK").

## 8. Koreksi Attention Center (FIX-04)

`attentionOpen` awal `false`; `selectedRequestId` awal `null`; popover terbuka hanya lewat klik
"Needs you". Tidak ada request karangan: daftar request aplikasi kosong, popover menampilkan
"No unresolved requests". Sistem notifikasi baru tidak dibuat.

**TEST VERIFIED:** popover tidak dirender saat tertutup, dirender saat diminta, tanpa request
palsu; tes sumber untuk nilai awal. **RUNTIME VERIFIED:** langkah 7 (tertutup saat Office
pertama tampil; terbuka tepat satu kali setelah klik).

## 9. Hasil regression test

| Perangkat | Hasil | Bukti |
|---|---|---|
| `npm test` | **79/79 lulus**, 0 gagal (61 dasar + 3 `dev-proxy` + 15 `standby-state`) | `npm-test-output.txt` |
| `tsc --noEmit` | bersih (EXIT 0) | `tsc-output.txt` |
| `npm run build` | berhasil (1684 modul, JS 428,58 kB) | `build-output.txt` |
| Backend foundation | **5/5** (F01–F04 + F05 baru) | `cargo-test-output.txt` |
| Backend streaming | **16/16** (T01–T16) | `cargo-test-output.txt` |

Catatan: `npm run lint` dijalankan lewat `tsc --noEmit` langsung. Pembungkus `rtk` pada mesin ini
menampilkan galat "ESLint output (JSON parse failed)" yang berasal dari penyaring `rtk`, bukan dari
kode; perintah `lint` projek adalah `tsc --noEmit`. Semua uji dijalankan dengan batas memori 8 GB.
Tes `standby-state` dan F05 belum diuji-mutasi terhadap kode lama; hanya tes proxy yang diuji-mutasi.

## 10. Hasil browser E2E

Google Chrome 154.0.8037.57 headless, digerakkan `playwright-core` yang dipasang sementara di luar
repo (sudah dihapus; tidak ada dependency baru di project). Stack sekali pakai di loopback:
SurrealDB 4.0.2 baru, Control Plane lokal, Vite dev; data sintetis; kredensial owner acak untuk satu
kali jalan (tidak disimpan, tidak masuk skrip). Tanpa production. Docker tidak dipakai.

Skrip: `docs/verification/e02-1-r1/browser-e2e.cjs`. Hasil: **18 kelompok asersi mencakup 20
langkah mandat, 18 PASS, 0 FAIL.** Status respons API selama uji: 200×18, 201×1, 401×3 (login
anonim awal dan dua pemeriksaan cookie lama); **403×0**.

| Langkah mandat | Hasil | Bukti |
|---|---|---|
| 1 Buka Agent HQ | PASS | layar login |
| 2 Login owner | PASS | |
| 3 Identitas terautentikasi | PASS | `/me` = owner; HUD "Account menu (owner)" |
| 4 Buka Office | PASS | |
| 5 Tanpa identitas seed | PASS | teks dan SVG bebas semua istilah terlarang; sprite 0; gambar `office-floorplan-standby.png` |
| 6 LIVE tidak muncul | PASS | LIVE=0; chip "BACKEND OK" |
| 7 Attention Center tertutup | PASS | tertutup saat dimuat; terbuka 1× setelah klik; "No unresolved requests" |
| 8–9 Communication kosong | PASS | "Belum ada sesi" |
| 10–11 Multi-Agent kosong | PASS | "Belum ada sesi" |
| 12 Pilih workspace aktual | PASS | pemilih berisi `proj-a`; registrasi dari browser lewat proxy = 201 |
| 13 Tanpa CSRF 403 | PASS | 0 respons 403; tidak ada teks CSRF di UI |
| 14 Server menyimpan pilihan | PASS | `/me.workspace_id` = id `proj-a` |
| 15–16 Reload, workspace sama | PASS | label dan nilai pemilih sama |
| 17 Agent Profile | PASS | "Profil agen: owner · revisi 1" dan "Sesi native: 0" |
| 18 Logout | PASS | kembali ke layar login |
| 19–20 Cookie lama → 401 | PASS | `GET /me` = 401; `PUT /me/workspace` = 401 |

Transparansi: registrasi workspace tidak punya UI di E02 (keputusan H2), sehingga dilakukan lewat
`fetch` same-origin dari halaman browser (Origin + Host + CSRF sungguhan lewat proxy Vite);
pemilihannya lewat UI.

## 11. Bukti tangkapan layar

Folder `docs/verification/e02-1-r1/` (1440×900, hasil uji 2×):
`01-login.png`, `02-office-standby.png`, `03-attention-opened-by-click.png`,
`04-communication-empty.png`, `05-multiagent-empty.png`, `06-workspace-selected.png`,
`07-after-reload.png`, `08-after-logout.png`, dan `artwork-before-after.png` (gambar latar
sebelum dan sesudah). Semua sudah saya lihat; `02` menunjukkan semua hitungan ruangan 0, tanpa pill
"MrE", tanpa sprite Claude, tanpa LIVE, popover tertutup, pengguna "owner".

## 12. Hasil build / typecheck / test

Lihat bagian 9. Tidak ada tes yang dilemahkan; tidak ada tes yang dihapus; fixture seed tetap
dipakai tes lama (`DEMO_WORKSPACE_SEED` tidak diubah).

## 13. Pembersihan sumber daya

SurrealDB, Control Plane, dan Vite buatan task ini dimatikan (port 3000/18002/18080 kosong, tidak
ada proses sisa). Dihapus: data SurrealDB sementara, folder workspace dan IPC, berkas kredensial
sementara, `playwright-core`, tangkapan mentah 2×, direktori build `cargo` (1,7 GB), cache Vite uji,
dan semua log sementara. Tidak ada berkas tersisa di `/tmp` dari task ini. Bukti terkurasi
disimpan di `docs/verification/e02-1-r1/`.

## 14. Perubahan berkas dan checksum (sha256, 16 karakter pertama)

Tidak berubah (diverifikasi): `AHQ-E02.0-IMPLEMENTATION-WORK-PACKAGE.md` `a66899d09a141a39`,
`AHQ-E02.1-HANDOFF-TO-CLAUDE.md` `1252b402b81a4ef8`, `AHQ-E02.1-IMPLEMENTATION-COMPLETION-REPORT.md`
`22a249c13e247fec`, `backend/Cargo.lock` `b5e298338aab1ef9`, `public/assets/office-floorplan-clean.png`
`4a587d79eb438188`, seluruh `poc/` dan `backend/src/`.

Diubah atau baru:

| Berkas | sha256 |
|---|---|
| `vite.config.ts` | `1432bb91ec8af026` |
| `src/App.tsx` | `84aca7b194022d42` |
| `src/components/OfficeFloorplan.tsx` | `71f421517049b4ab` |
| `src/components/UnifiedHUD.tsx` | `fede41bccb741719` |
| `src/components/SecondaryViews.tsx` | `1f41acbff985d5e9` |
| `src/components/InlineRequestCards.tsx` | `c7be3cb4e399ca6d` |
| `src/lib/workspace.ts` | `3be83e193efea3ab` |
| `src/lib/api.ts` | `272e5de9ae9a4c7e` |
| `backend/tests/foundation.rs` | `4118859e340c0fc5` |
| `tests/dev-proxy.test.ts` (baru) | `4eadca601b290603` |
| `tests/standby-state.test.ts` (baru) | `0abb84cf81079a98` |
| `public/assets/office-floorplan-standby.png` (baru) | `a66afa8f85afbeb8` |
| `docs/verification/e02-1-r1/make-standby-floorplan.py` (baru) | `3497eeb2f8c287d5` |
| `docs/verification/e02-1-r1/browser-e2e.cjs` (baru) | `a2f6bd40d1e3df4d` |

`src/components/CommunicationWorkspace.tsx` dan `MultiAgentWorkspace.tsx` hanya berubah pada E02.1
dan tidak disentuh task ini. Tidak ada dependency baru (frontend maupun backend).

## 15. Keterbatasan yang tersisa

1. **Keputusan PM (figur karya seni).** Gambar Development Room memuat empat figur yang duduk dan
   satu figur di meja pimpinan (lima figur; catatan awal "lima duduk + satu berdiri" salah hitung, dikoreksi di bagian 17). Mereka menyatu dengan kursi dan meja dalam gambar bitmap
   924×537 yang dihasilkan AI. Menghapusnya berarti menggambar ulang karya seni, yang dilarang
   ("tanpa redesign besar"). Mereka tidak membawa nama, hitungan, atau status; semua label dan angka
   yang mengklaim aktivitas sudah dibersihkan. Namun kesan "ruang kerja berpenghuni" tetap ada.
   Perlu keputusan PM: terima sebagai dekorasi lingkungan, atau minta versi karya seni tanpa figur.
2. *(Ditutup di bagian 17.)* **Bingkai kuning Waiting Area** tertanam di gambar sebagai tanda ruang terpilih awal. Itu keadaan
   pilihan antarmuka, bukan klaim aktivitas; tidak diubah. Bila ruang lain dipilih, bingkai dinamis
   muncul di samping bingkai tertanam itu (perilaku warisan, bukan temuan task ini).
3. **Overlay hitungan Development/Waiting untuk nilai > 0 belum diverifikasi secara visual**, karena
   tidak ada sesi nyata sebelum E03. Posisinya dihitung dari piksel gambar; tes hanya membuktikan
   sprite dan label turun dari data sesi. Verifikasi visual perlu dilakukan di E03.
4. **Perubahan tampilan Organization di luar Office/HUD:** kartu departemen karangan dihapus (tersisa
   kartu pemilik workspace). Perlu dilaporkan karena terlihat oleh pengguna.
5. **Perilaku baru:** polling `/healthz` tiap 15 dtk selama login (satu permintaan ringan).
6. Label tetap umum yang tidak membawa identitas: "Claude Code Sessions" pada dropdown Sessions.
7. Tes `standby-state` dan F05 belum diuji-mutasi (bagian 9).
8. Registrasi workspace belum punya UI (keputusan H2); itu di luar E02.
9. Residual E01/E02.1 yang dibawa (distinct-UID lifecycle, isolasi kernel, hardening eksposur CP,
   kredensial token statis kompatibilitas) tidak disentuh.

## 16. Rekomendasi penerimaan E02.1

**Terima E02.1**, dengan satu keputusan PM atas butir 1 bagian 15.

Dasar: keempat temuan tertutup dan terbukti di browser sungguhan; kriteria selesai (DoD) 1–10 di
mandat terpenuhi seperti dirinci di bagian 5–13, kecuali DoD butir 4 yang terpenuhi untuk seluruh
**identitas dan klaim aktivitas** tetapi bergantung pada keputusan butir 1 untuk figur karya seni.
Perubahan terbatas pada empat temuan (plus tampilan Organization yang membawa identitas seed yang
sama). Tidak ada commit, push, merge, deploy, atau kerja E03.

### Pelacakan implementasi AHQ-E02.1-R1

| ID | Temuan | Status |
|---|---|---|
| R1-F1 | Pilih workspace gagal (CSRF 403 lewat proxy Vite) | **RUNTIME VERIFIED** (+ TEST VERIFIED, uji mutasi) |
| R1-F2 | Identitas dan aktivitas seed di Office/HUD | **RUNTIME VERIFIED** (+ TEST VERIFIED); figur karya seni: **CLOSED — bagian 17** |
| R1-F3 | Badge LIVE tanpa sesi | **RUNTIME VERIFIED** (+ TEST VERIFIED) |
| R1-F4 | Attention Center terbuka otomatis | **RUNTIME VERIFIED** (+ TEST VERIFIED) |

Sesuai mandat, tidak dibuat tiket di papan eksternal dan tidak ditulis ke memori project terpisah;
pelacakan ada di tabel ini. Dokumen E02 yang ada tidak diubah.

## 17. Penutupan artwork (AHQ-E02.1-R1-FINAL-ARTWORK-CLOSURE) dan rekonsiliasi jumlah figur

**Keputusan PM:** retus lokal pada bitmap standby; bingkai pilihan 100% dinamis.

**Jumlah figur pada artwork asli (`office-floorplan-clean.png`): LIMA** — bukan enam, dan bukan
"lima duduk + satu berdiri" seperti tertulis di bagian 15 versi awal (itu salah hitung). Semuanya di
barisan meja Development Room (koordinat piksel gambar 924×537):

| # | Figur | Lokasi (x, y) | Keterangan |
|---|---|---|---|
| 1 | duduk | x 503–523, y 296–321 | jaket kuning-hijau, di depan monitor 1 |
| 2 | duduk | x 548–568, y 296–324 | baju merah, di depan monitor 2 |
| 3 | duduk | x 594–610, y 296–318 | rambut cokelat, di depan monitor 3 |
| 4 | di meja pimpinan | x 637–663, y 288–317 | jaket hijau, di belakang meja oranye |
| 5 | duduk | x 685–703, y 296–319 | di depan monitor kanan |

Cara membuktikan jumlahnya (tanpa asumsi): (a) selisih piksel asli vs standby hanya menghasilkan
tujuh area; lima di antaranya figur (area 3, 4, 5 dan dua figur yang menyatu dengan pil label), sisanya
pil label "MrE agent-hq", pelat meja, angka hunian, dan bingkai kuning; (b) pindai warna kulit/rambut/baju di
baris meja Development Room asli menemukan figur hanya di lima lokasi di atas; (c) pada standby final
tersisa hanya meja oranye dan laci kayu (perabot), tidak ada warna figur. Tidak ada figur keenam;
tidak ada figur di ruangan lain.

**Konfirmasi: seluruh figur sudah hilang.** Tes otomatis `standby artwork has no human figures …`
memeriksa kelima zona (0 piksel berwarna figur; berkas asli >15 per zona sebagai kontrol).
Crop sebelum/sesudah: `docs/verification/e02-1-r1/closure/development-room-before-after.png`
(atas = asli, bawah = standby final); keseluruhan: `closure/artwork-before-after-full.png`.

**Bingkai kuning Waiting Area:** dihapus dari bitmap. `OfficeFloorplan.tsx` kini menggambar bingkai
untuk ruang yang benar-benar terpilih, termasuk Waiting Area (kondisi `selectedRoom !== 'waiting'`
dihapus). Peramban Chrome 1440×900 dan 1280×800: 16/16 lulus (satu bingkai, pindah mengikuti pilihan,
tidak ganda saat ganti lantai/ruang, navigasi mode normal, tanpa respons API ≥400).

**Kualitas retus pada ukuran aplikasi normal (1440×900 dan 1280×800): DITERIMA sebagai residual minor.**
Tambalan hanya terlihat pada pembesaran: persegi dinding sedikit lebih terang di belakang meja,
tepi bawah papan tulis terpotong rata (bekas pil label), garis tipis di bawah jendela Waiting Area.
Tidak terlihat pada tampilan normal; tidak dilakukan retus ulang (keputusan PM).

**Regresi:** `npm test` 82/82, `tsc --noEmit` bersih, `npm run build` berhasil, `git diff --check`
bersih. Backend tidak disentuh dan tidak diuji ulang. `office-floorplan-clean.png` tetap
`4a587d79eb438188`; standby final `d55cab3f13cf1e55`. Tidak ada commit, push, merge, deploy, atau E03.

**AHQ-E02.1 — FINAL ACCEPTANCE READY.**
