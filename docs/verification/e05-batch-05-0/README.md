# AHQ-E05 Batch 5.0 — Terminal Workspace: penemuan kemampuan dan keputusan arsitektur

Tanggal: 1 Januari 2027 · Baseline: `e05/living-office-realtime` @ `9d37825` · Runtime: OpenCode **2.5.1** (versi yang dipakai Agent HQ) · Model uji: `big-pickle` (gratis).

Batch ini tidak mengubah source aplikasi, endpoint, dependensi, konfigurasi host, blueprint, atau roadmap. Tidak ada commit.

## Ringkasan

1. Runtime **tidak punya terminal bawaan milik agen**. Agen berjalan di server. "Terminal agen" yang nyata hanyalah klien TUI (`opencode mini`) yang menempel ke server itu.
2. TUI bisa menempel ke sesi yang sudah ada dan tampil di browser (POC terbukti).
3. Input di TUI **melewati kendali Agent HQ**. Perintah `!` menjalankan shell tanpa permintaan izin.
4. Peran controller/observer pada PTY runtime **tidak ditegakkan**. Observer tetap bisa mengetik.
5. Kata sandi server tidak tercetak jika diberikan lewat `OPENCODE_PASSWORD`.
6. **Rekomendasi utama: opsi D.** Terminal hanya-baca dari event dan keluaran shell runtime. Input tetap lewat kontrol Agent HQ yang sudah ada.
7. Opsi D **tidak memenuhi** teks E05.08 ("PTY input/output/resize and authorized controller") secara penuh. Itu perlu keputusan PO.

Label: **RV** runtime verified · **SV** source verified · **DOC** documented · **INF** inferred · **UNV** unverified · **BLK** blocked · **UNS** unsupported.

## 1. Persyaratan resmi E05.08

| Sumber | Isi |
|---|---|
| Roadmap:161 | E05.08 "Native terminal interface": PTY input/output/resize dan authorized controller |
| Roadmap:158 | E05.05: transkrip native, terminal, atau state terstruktur yang didukung |
| System Blueprint:245 | Kanal terminal terotorisasi lewat Supervisor/IPC; scrollback terbatas; gap dinyatakan jelas |
| System Blueprint:249 | xterm.js kandidat; hak lihat dan kendali dibedakan; satu controller aktif per sesi; input CLI tidak boleh balapan dengan pesan atau permission otomatis; ganti tampilan tidak membuat sesi ganda |
| System Blueprint:251–253 | Klien lambat mendapat gap; reconnect = snapshot + batas; tidak ada kirim ulang otomatis |
| System Blueprint:255 | Pencabutan akses memutus langganan; validasi ulang saat kirim dan reconnect |
| System Blueprint:257 | Hipotesis: gateway terminal p95 ≤ 50 ms, reconnect ≤ 3 dtk. **Belum diukur** |
| System Blueprint:269 | Kendali escape sequence, batas laju dan ukuran |
| Gate G17 | Tidak ada langganan atau kendali terminal tanpa izin; klien lambat terisolasi |
| Handbook:118 | Pertahankan fallback terminal; jangan memalsukan transkrip; jangan kirim pesan agen ke terminal yang menunggu izin |
| `e04-closure/E05-READINESS.md` | Terminal butuh keputusan desain lebih dulu |

Tujuan produk dari direktif: lihat keluaran, ikuti langsung, beri input bila didukung, ubah ukuran, sambung ulang, pindah mode tanpa kehilangan identitas sesi, eksekusi tetap di server.

## 2. Arsitektur runtime saat ini (SV, kecuali disebut lain)

- Executor menjalankan satu `opencode serve` per attempt di PTY 24×120 (`agent-hq-executor.rs:1756`). PTY ini adalah konsol server, **bukan** terminal agen.
- Executor membaca kata sandi dari banner di PTY itu (`:2612`). Executor tidak memberi kata sandi lewat env.
- Komunikasi memakai HTTP + SSE `/api/event` (`oc_api.rs`). Tidak ada rute PTY atau TUI yang dipakai.
- Sesi native dibuat dengan aturan `edit=ask`, `shell=ask` (`executor.rs:142-145`).
- Akhir giliran memanggil `finalize`: pohon proses server dimatikan (`:2568`). Lanjutan memakai server baru dengan id native yang sama.
- Sesi server hanya menerima input `permission_reply` (`:2865`). `pty_write_bounded` hanya untuk fixture (`:3507`).
- `resize_pty` ada (`session.rs:453`) tetapi tidak punya pemanggil dan tidak ada pesan IPC.
- Pembaca PTY menambah ke `String` tanpa batas dan mendekode UTF-8 lossy per potongan (`io.rs:180-296`).
- Spool event dibaca ulang utuh setiap append. Spool ini tidak cocok untuk aliran byte terminal.
- `/ws?session_id=` (`agent-hq-server.rs:2027-2106`) memeriksa pemilik saat upgrade. Sesudahnya hanya memeriksa pencabutan principal (`:2207`), bukan logout, kedaluwarsa, atau pencabutan grant.
- `/ws/workspace` mengautentikasi ulang sebelum setiap frame (`app_stream.rs:421-466`). Ini model yang lebih baik.
- Grant hanya-baca. Belum ada lease controller.

Bukti fondasi lama: A07 membuktikan primitif PTY dan resize 120×40 dengan fixture. POC03 membuktikan CLI di bawah PTY. POC07 membuktikan aliran dan pemulihan dengan potongan PTY terbatas; riwayat di luar ekor 16 KiB tidak diputar ulang.

## 3. Matriks kemampuan terminal

Lima sumber yang berbeda:

1. **PTY `opencode serve`**: konsol proses server.
2. **TUI agen** (`opencode mini --server --session`): klien interaktif.
3. **Keluaran tool shell**: `/api/shell` dan `/api/shell/{id}/output`.
4. **Shell workspace umum**: `/api/pty` dan PTY persisten per sesi.
5. **Transkrip native**: `/api/session/{id}/message` dan SSE.

| Kemampuan | 1 PTY serve | 2 TUI agen | 3 Keluaran tool | 4 Shell workspace | 5 Transkrip |
|---|---|---|---|---|---|
| Terminal native | UNS (konsol server) | RV | UNS | RV (shell, bukan agen) | UNS |
| PTY | SV | RV (PTY dibuat klien) | UNS (bukan PTY untuk penonton) | RV | UNS |
| Tempel ke sesi berjalan | UNS | RV (sesi idle; TUI tetap menampilkan giliran dari API) · menempel di tengah giliran UNV | RV | RV (shell baru berlabel sesi) | RV |
| Tempel ke proses berjalan | SV (hanya oleh Executor) | UNS | RV (baca saja) | UNS (hanya spawn baru) | — |
| Input keyboard | tidak relevan | RV | UNS | RV | UNS (lewat prompt API) |
| Resize | SV (tanpa pemanggil) | RV | UNS | RV | — |
| Streaming | SV | RV | RV (polling cursor, ±1 dtk); SSE tidak membawa keluaran | RV | RV (SSE) |
| Reconnect | UNS (master hanya di Executor) | RV (klien baru memuat riwayat) | RV selama server hidup | RV | RV |
| Riwayat keluaran | memori saja, tidak disimpan | dari transkrip | hasil akhir di `session.tool.success`; sesudah shell keluar via `/api/shell` UNV | ada sampai server mati | RV, bertahan lintas restart |
| Identitas | proses per attempt | sama dengan id sesi native | `callID` + `sessionID` | `ptyID` (+ `sessionID` untuk persisten) | `sessionID` |
| Prompt interaktif | — | RV (TUI) | UNV (tool yang menunggu stdin) | RV | — |
| Permission | — | RV: tampil, Enter memutuskan, ada "Always allow" | event permission (dipakai Agent HQ) | **tidak ada** | RV |
| Executor restart | SV: berhenti normal mengakhiri runtime; crash kehilangan master dan kata sandi | INF: ikut kehilangan server | INF | INF | RV bertahan (data sesi di runtime) |
| Runtime restart (`kill -9`) | RV hilang | RV: klien **tidak keluar**, terus berputar | INF hilang | RV: terminal dan riwayat hilang | RV: sesi dan pesan bertahan |
| Sesi selesai | SV: server dimatikan | INF: klien harus dimatikan Executor | INF | RV ikut mati bersama server | RV |

"Tempel ke proses agen yang sedang berjalan" tidak ada di kontrak `/openapi.json` (SV terhadap kontrak): **UNS**.

## 4. Hasil pembuktian runtime

Lingkungan: kontainer sekali pakai, `/work` di tmpfs, data sintetis, tanpa port ke host. Skrip ada di `probes/`, keluaran di `logs/`.

### 4.1 POC browser (`logs/poc.log`, `screenshots/`)

Chrome + xterm.js 6.0.0 ↔ jembatan stdio ↔ `opencode mini` di PTY ↔ server yang sudah ada.

| Pertanyaan | Hasil |
|---|---|
| Sesi native tetap sama? | Ya. Jumlah sesi 11 → 11 |
| Proses agen bertambah? | Satu proses klien (`opencode mini`). Server tetap satu |
| Keluaran dari runtime? | Ya. Riwayat sesi yang sudah ada tampil |
| Input sampai ke sasaran benar? | Ya. Pesan masuk ke sesi yang sama |
| Resize? | 128×42 → 81×31, TUI menggambar ulang |
| Reconnect? | Riwayat kembali |
| Kredensial terkirim? | Kata sandi sintetis tidak ada di 39.436 byte ke browser |

Batas POC: tanpa otorisasi, tanpa gerbang controller/viewer, hanya Chrome desktop headless. Emoji tampil sebagai kotak di tangkapan layar (INF: font headless). CJK dan huruf beraksen tampil benar.

### 4.2 Kredensial (`logs/banner.log`, `logs/restart.log`)

| Cara memulai server | Baris banner kata sandi |
|---|---|
| Tanpa kata sandi (pipa atau TTY) | 1 |
| `OPENCODE_PASSWORD` (pipa atau TTY) | 0 |
| `OPENCODE_SERVER_PASSWORD` (pipa) | 0 |

- **Kapan muncul:** saat server membuat kata sandi sendiri (RV). Executor sekarang begitu, jadi PTY-nya memuat kata sandi (SV).
- **Jalur resmi tanpa cetak:** `OPENCODE_PASSWORD` (DOC di dokumen web OpenCode v2.5.1; RV: tanpa kredensial 401, salah 401, benar 200).
- **Relevan untuk pengguna:** tidak. PTY server bukan terminal agen. Jangan pernah dikirim ke browser.
- **Terminal agen terpisah:** ya, TUI di PTY sendiri (RV).
- **BLK:** apakah shell milik tool agen mewarisi variabel kata sandi server. Uji yang membaca env proses ditolak hook rahasia. Saya tidak mengakalinya. Uji ini wajib lulus sebelum Executor memberi kata sandi lewat env.

### 4.3 PTY umum dan PTY sesi (`logs/terminals.log`, `roles.log`, `framed.log`)

- `/api/pty` menerima perintah, argumen, cwd, dan env apa saja. Ini shell umum.
- Tiket WebSocket sekali pakai; pakai ulang 403.
- Dua klien sama-sama bisa mengetik. Reconnect memutar ulang; `cursor=-1` melewati riwayat.
- PTY persisten per sesi punya peran `controller`/`observer` dan `takeover`.
- **Peran tidak ditegakkan** (dibuktikan lewat berkas yang terbuat): observer bisa mengetik; controller lama tetap bisa mengetik sesudah diambil alih; frame dari observer ikut mengubah ukuran.
- Hanya PUT resize yang menolak non-controller (503).
- PTY persisten memakai daemon `opencode-pty` 0.6.0 yang muncul di cache saat pertama dipakai. Asal binernya UNV.
- Bagian "framed" di `roles.log` memakai bentuk frame yang salah (JSON). Abaikan; bukti frame biner ada di `framed.log`.

### 4.4 TUI melewati kendali (`logs/tui.log`, `tui2.log`)

- `!perintah` menjalankan shell **tanpa permintaan izin**, walau sesi memakai `shell=ask`.
- Dialog izin muncul di TUI; satu Enter memutuskan; tersedia "Always allow".
- Menu `/` dan Ctrl+P: sesi baru, ganti agen, ganti model, editor, compact.
- `--session` membuat sesi bila id belum ada (DOC, teks bantuan). Id salah bisa melahirkan sesi ganda.
- Apakah aturan `deny` ikut berlaku untuk `!`: UNV.

### 4.5 Keluaran tool (`logs/tool.log`)

Saat tool shell berjalan, `/api/shell` mencantumkannya dengan `sessionID` dan `callID`. Keluaran bertambah tiap ±2 detik sesuai perintah uji. SSE `session.tool.progress` tidak membawa teks. Executor harus mengambilnya dengan cursor dan menyimpannya.

### 4.6 Memori dan CPU (RV, satu sampel, bukan uji beban)

`opencode serve` ±265–270 MB RSS. Setiap TUI ±110–137 MB, CPU ±0 saat idle. TUI yang kehilangan server terus memakai CPU.

## 5. Perbandingan opsi

- **A**: terminal lewat API resmi runtime (`/api/pty`, PTY persisten).
- **B**: TUI agen menempel ke server yang sudah ada.
- **C**: PTY agen dikelola Executor (Executor menjalankan TUI di PTY-nya sendiri dan menjadi satu-satunya perantara).
- **D**: tampilan terstruktur dari event runtime, hanya-baca.

| Aspek | A | B | C | D |
|---|---|---|---|---|
| Kemampuan | shell interaktif | TUI penuh | TUI penuh, kendali di Executor | transkrip, status, keluaran shell langsung |
| Keterbatasan | bukan terminal agen; API `experimental` untuk persisten | hidup hanya selama server attempt | sama dengan B | tanpa keyboard dan tanpa layar TUI |
| Sesi native | shell sampingan berlabel sesi | sesi yang sama (RV) | sesi yang sama (POC memakai jembatan uji, bukan Executor) | sesi yang sama |
| Proses/sesi ganda | proses shell bebas | `/new`, id salah | sama; bisa dibatasi satu klien per attempt | tidak ada |
| Command Ledger | tidak tercatat | prompt di luar ledger | controller acquire/release bisa dicatat; isi tetikan tidak | tidak berubah |
| Input / resize | ya / ya | ya / ya | ya / ya | tidak (aksi lewat composer dan tombol izin) / hanya tata letak browser |
| Reconnect | replay sampai server mati | klien baru memuat transkrip | buffer di Executor | dari spool per offset |
| Risiko kredensial | tinggi (shell di host runtime) | klien memegang kata sandi di env | sama, tetap di sisi server | rendah; keluaran tool tetap bisa memuat rahasia |
| Isolasi pengguna | lemah: shell umum, peran tidak ditegakkan | bergantung pada gerbang Agent HQ | bergantung pada gerbang Agent HQ | memakai pemeriksaan pemilik yang ada |
| CPU / memori | daemon kecil (RSS UNV) + shell | +110–137 MB per klien | sama dengan B | polling dan spool; tanpa proses baru (INF) |
| Cocok dengan arsitektur sekarang | tidak | tidak tanpa Executor | perlu spawn kedua, IPC aliran, resize, lease | paling dekat |
| Adaptor lain nanti | khusus OpenCode | khusus OpenCode | pola PTY cocok untuk CLI interaktif (Claude Code, INF) | butuh pemetaan event per adaptor |
| Melanggar batas direktif? | ya: shell umum ke browser | ya: lewati permission | ya selama `!` dan "Always allow" terbuka | tidak |

## 6. Desain keamanan terminal

Kontrak minimum. Butir 1–7 berlaku untuk D. Butir 8–14 hanya bila input interaktif disetujui.

1. **Lihat:** pemilik sesi atau pemegang grant baca yang masih berlaku. Transkrip dan terminal tetap privat secara default.
2. **Ikatan socket:** principal, sesi login, workspace, `session_id`, `attempt_id`, generasi Executor. Nilainya dikirim di handshake.
3. **Validasi ulang** sebelum setiap kiriman (pola `/ws/workspace`). Logout, kedaluwarsa, pencabutan grant, beda generasi: tutup socket.
4. **Keluaran dianggap tidak tepercaya:** tanpa `innerHTML`; `linkHandler` hanya http(s) dengan konfirmasi; `windowOptions` mati; OSC 52 tidak diaktifkan; judul terminal diabaikan.
5. **Batas:** ukuran frame, laju, backlog per klien, scrollback; klien lambat mendapat penanda gap.
6. **Bersih-bersih:** langganan dan buffer dilepas saat socket tutup, attempt selesai, atau akses dicabut.
7. **Redaksi** hanya lapisan tambahan, bukan satu-satunya pelindung.
8. **Input:** hanya pemilik. Grant baca tidak pernah memberi input.
9. **Satu controller** per attempt, ditegakkan di Agent HQ, bukan di runtime. Penonton lain hanya-baca.
10. **Ambil alih** eksplisit, dicatat di ledger, controller lama langsung ditolak.
11. **Byte input** tidak disimpan di log, ledger, analytics, atau bukti. Yang dicatat hanya siapa, kapan, dan acquire/release.
12. **Paste multiline:** bracketed paste, konfirmasi, batas ukuran.
13. **Permission otomatis** dan pesan antar agen ditahan selama controller manusia aktif.
14. **Tidak ada jalan pintas** atas permission, scheduler, kuota, atau reservasi workspace. Dengan TUI 2.5.1, syarat ini **belum bisa dipenuhi** (butir 4.4). Menyaring tetikan tidak andal.

Catatan gema: PTY menggemakan tetikan. Bila keluaran di-spool, rahasia yang diketik ikut tersimpan (INF). Aliran terminal interaktif tidak boleh di-spool mentah.

### 6.1 Risiko utama

| Risiko | Bukti | Penanganan |
|---|---|---|
| Kata sandi server di PTY | SV + RV | beri lewat env sesudah uji warisan; PTY server tidak pernah ke browser |
| Keluaran shell memuat rahasia pengguna | INF | hanya pemilik; redaksi tambahan; retensi pendek |
| Shell umum lewat API runtime | RV | tidak pernah diteruskan |
| Lewati permission lewat TUI | RV | input TUI tidak diaktifkan |
| Socket tetap aktif sesudah logout | SV | prasyarat 7 |
| Semua proses memakai user OS yang sama | INF | tetap andalkan gerbang kepemilikan; isolasi OS di luar lingkup batch ini |

## 7. Residual Batch 4 (SV, tidak diubah)

### 7.1 Logout gagal, browser menampilkan halaman login

- `handleLogout` menelan galat dan menampilkan halaman login (`App.tsx:750`).
- Cookie HttpOnly tetap berlaku sampai 24 jam. Reload masuk lagi.
- Server mengabaikan galat pencabutan dan tetap menjawab `logged_out:true` (`agent-hq-server.rs:1474-1478`). Logout tidak memeriksa CSRF.
- **Dampak terminal:** orang berikutnya di komputer itu bisa reload dan memegang kendali terminal.

### 7.2 Dua tab, akun tertukar

- Cookie dipakai bersama; identitas disimpan per tab. Tidak ada sinkronisasi antar tab.
- Socket tab A tetap membawa identitas saat upgrade, sementara HTTP memakai akun baru.
- Fallback 5 detik menggabungkan sesi dari cookie saat ini tanpa cek principal.
- **Dampak terminal:** ketikan diterima sebagai akun X, padahal browser sudah akun Y.

Server tetap menegakkan kepemilikan per permintaan HTTP.

### 7.3 Prasyarat sebelum terminal interaktif

1. Logout gagal tampil sebagai "belum terkonfirmasi"; socket dan kendali dilepas lebih dulu.
2. Server melaporkan kegagalan pencabutan; logout memeriksa CSRF.
3. Socket terikat ke sesi login, diperiksa pada setiap input dan keluaran.
4. Principal ada di handshake; klien menutup bila tidak cocok.
5. Sinkronisasi identitas antar tab.

Saya menyarankan butir 1–4 dikerjakan juga sebelum terminal hanya-baca (D), karena keluaran terminal bersifat privat.

## 8. Komponen frontend

| Hal | xterm.js |
|---|---|
| Versi | `@xterm/xterm` 6.0.0, rilis 22 Des 2025 |
| Lisensi / dependensi | MIT / tanpa dependensi |
| Pemeliharaan | 5.4.0 (Mar 2024), 5.5.0 (Apr 2024), 6.0.0 (Des 2025); registri diubah 27 Nov 2026 |
| Ukuran | mjs 345 KB (88 KB gzip); CSS 7,1 KB (2,5 KB gzip); `addon-fit` 0.11.0 ±0,8 KB gzip |
| Resize | RV di POC dengan `addon-fit` |
| Unicode / warna | RV CJK, aksen, warna ANSI; lebar emoji perlu `addon-unicode11`, UNV |
| Clipboard / paste | bracketed paste ada; `addon-clipboard` menambah `js-base64`, tidak disarankan |
| Browser desktop | RV Chrome headless; Firefox dan Safari UNV |
| Mobile | UNV. Anggap hanya-baca sampai diuji |
| Keamanan | dokumen resmi: anggap data terminal tidak tepercaya; perkuat terhadap XSS |

Alternatif `ghostty-web` 0.4.0 (MIT, 2,2 MB unpacked) lebih muda dan lebih besar. Tidak saya sarankan.

Saran: xterm.js, dimuat malas hanya di tampilan Terminal, `disableStdin` untuk D. Belum dipasang di aplikasi.

## 9. Arsitektur yang direkomendasikan

```mermaid
flowchart LR
  subgraph Server pusat
    OC["opencode serve (per attempt)"]
    EX["Executor"]
    SP[("Spool terminal per attempt<br/>berbatas, ber-offset")]
    CP["Control Plane<br/>WS terminal hanya-baca"]
  end
  OC -- "SSE /api/event" --> EX
  EX -- "GET /api/shell/{id}/output?cursor" --> OC
  EX -- "tulis potongan" --> SP
  CP -- "IPC baca dari offset" --> EX
  CP -- "frame + gap, validasi ulang" --> BR["Browser: xterm.js disableStdin"]
  BR -- "prompt, izin, batal<br/>(API dan ledger yang sudah ada)" --> CP
```

**Rekomendasi utama: D.**

Alasan:

- Tidak membuka jalan pintas atas permission, ledger, scheduler, atau reservasi.
- Tidak menambah proses, sesi, daemon, atau kredensial baru.
- Cocok dengan daur hidup server per attempt: spool tetap bisa dibaca sesudah server mati.
- Semua bahan bacanya sudah terbukti di runtime (`/api/shell`, SSE, pesan).

Yang **tidak** diberikan D: keyboard ke proses, layar TUI asli, resize PTY, dan pengendali input. D harus disebut "Terminal (hanya-baca)" di UI, bukan terminal native.

Yang belum terbukti untuk D: pengambilan keluaran oleh Executor di bawah beban, keluaran besar, dan keluaran tool selain shell.

## 10. Perubahan yang diperlukan

**Backend**

- Executor: ambil keluaran shell dengan cursor; spool byte-aman, berbatas, ber-offset, terpisah dari spool event.
- Executor: kata sandi server lewat env, sesudah uji warisan lulus.
- IPC: baca terminal dari offset.
- Control Plane: WS terminal dengan pola validasi ulang `/ws/workspace`; penanda gap.
- Perbaikan logout dan ikatan socket (butir 7.3).

**Frontend**

- Tampilan Terminal: identitas sesi dan attempt, status langsung / putus / selesai, sambung ulang dari offset.
- xterm.js dimuat malas.
- Sinkronisasi identitas antar tab dan status logout belum terkonfirmasi.

## 11. Pembagian kerja Batch 5.1–5.4

Ukuran relatif. Saya tidak punya dasar untuk angka jam.

| Batch | Isi | Ukuran | Selesai bila |
|---|---|---|---|
| 5.1 | Prasyarat keamanan (7.3); uji warisan env; kata sandi lewat env | sedang | logout gagal dan dua tab lulus uji browser; banner hilang dari PTY |
| 5.2 | Pengambilan keluaran, spool, IPC, WS | besar | keluaran langsung, gap, reconnect, pencabutan akses teruji |
| 5.3 | Tampilan Terminal hanya-baca | sedang | pindah mode tanpa ganti sesi; reload menyambung ulang |
| 5.4 | Penutupan: beban, klien lambat, escape sequence jahat, restart, ukur latensi dan bundle | sedang | G17 untuk langganan terminal terbukti |

Input interaktif **tidak** masuk 5.1–5.4.

## 12. Keputusan yang diperlukan dari Product Owner

1. Setujui D sebagai lingkup E05.08 tahap ini. Saran saya: setuju.
2. Bagian "input, resize, authorized controller" pada E05.08: ditunda sebagai butir terbuka, atau persyaratannya diubah oleh PO. Saran saya: tunda. Dibuka lagi bila runtime bisa mematikan `!`, "Always allow", `/new`, dan ganti model, dengan bukti.
3. Izinkan uji warisan variabel kata sandi di kontainer sekali pakai. Uji ini hanya mencetak ada/tidak, bukan nilai.
4. Setujui perbaikan logout dan dua tab masuk Batch 5.1.
5. Setujui xterm.js sebagai dependensi baru pada 5.3.

## Yang belum terbukti

- Warisan kata sandi ke shell agen (BLK).
- Executor restart secara runtime (hanya SV/INF).
- Menempel TUI di tengah giliran.
- Aturan `deny` terhadap `!`.
- Firefox, Safari, mobile.
- Keluaran `/api/shell` sesudah shell keluar.
- Latensi, beban, dan banyak penonton.

## Catatan bukti

- `probes/` berisi skrip uji; `logs/` keluaran; `screenshots/` tiga layar POC. Semua data sintetis.
- Kata sandi yang tampak di skrip dan log adalah penanda buatan untuk kontainer uji yang sudah dihapus.
- `*.log` diabaikan `.gitignore`. Bila nanti di-commit, log harus ditambahkan paksa.
- `probes/browser.cjs` butuh `playwright-core`, paket xterm, dan kontainer uji; bukan bagian dari `npm test`.
- Papan PM Dashboard tidak diperbarui: kredensialnya tidak boleh dibaca.
