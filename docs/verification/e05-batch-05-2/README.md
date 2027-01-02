# AHQ-E05 Batch 5.2 — Backend Terminal Viewer hanya-baca

Baseline: `e05/living-office-realtime` @ `249f136`. Belum di-commit. Tidak ada merge, deploy, atau perubahan host. Frontend tidak diubah.

## Ringkasan

| Hal | Hasil |
|---|---|
| Terminal hanya-baca (backend) | Selesai: snapshot, streaming langsung, cursor, gap, batas, otorisasi |
| Runtime asli (OpenCode 2.5.1, rute gratis) | Berjalan; keluaran sama dengan hasil akhir runtime |
| S4 (pengalihan workspace) | Antrean dan attempt aktif dibatalkan otomatis |
| Review independen | 2 pemblokir, 8 perlu diperbaiki, 10 catatan; lihat bagian 7 |
| Backend | 468 lulus di 30 suite, 0 tidak lulus |
| Uji historis `r3` | 15/15 pada dua run; run pertama 14/15 (bagian 5) |
| Frontend | 319/319, `tsc` bersih, build berhasil |
| `fmt` / `clippy` | bersih; 0 peringatan pada berkas yang diubah |

## 1. Aliran data

```mermaid
flowchart LR
  subgraph Server
    OC["opencode serve (per attempt)"]
    EX["Executor<br/>pembaca shell"]
    SP[("spool terminal per attempt<br/>berbatas")]
    CP["Control Plane<br/>GET + WS hanya-baca"]
  end
  OC -- "SSE: shell.created / shell.exited / session.tool.*" --> EX
  EX -- "GET /api/shell/{id}/output?cursor&limit" --> OC
  EX -- "saring escape, sensor, tulis" --> SP
  CP -- "IPC TerminalRead(after)" --> EX
  CP -- "record, cek login + pemilik tiap kali" --> V["Penonton"]
```

- Satu pembaca per attempt. Penonton hanya membaca spool.
- Pembacaan runtime hanya terjadi saat ada shell berjalan, tiap 500 ms.
- Sebelum server runtime dimatikan (selesai atau stop), Executor menghabiskan sisa keluaran, paling lama 3 detik.
- Kata sandi runtime tetap di Executor.
- Tidak ada daemon, supervisor, sesi native, atau proses agen baru.

Fakta runtime yang diukur sebelum desain: cursor berupa offset byte absolut; batas bawaan 65536; karakter UTF-8 yang belum lengkap ditahan runtime; `GET /api/shell` hanya memuat shell yang berjalan; keluaran tersedia selama server hidup; stdout dan stderr tergabung.

## 2. Kontrak API

Keduanya butuh cookie login. Hanya pemilik sesi, selama workspace masih miliknya. Grant baca eksekusi tidak memberi terminal.

| Jalur | Fungsi |
|---|---|
| `GET /sessions/{sid}/attempts/{attempt_id}/terminal?after=N` | ketersediaan, snapshot, lanjutan dari cursor |
| `GET /ws/terminal?session_id=&attempt_id=&after=N&principal=` | ikuti langsung |

Tidak ada metode tulis: `POST`, `PUT`, `PATCH`, `DELETE` menjawab 405. Pesan teks atau biner dari penonton menutup WebSocket.

Contoh jawaban (data sintetis). Frame WebSocket sama, ditambah `"kind": "terminal"`.

```json
{
  "session_id": "ses-0001",
  "attempt_id": "ses-0001-a1",
  "executor_instance_id": "exi-0001",
  "available": true,
  "reason": null,
  "state": "live",
  "first_seq": 1,
  "last_seq": 4,
  "next_after": 4,
  "has_more": false,
  "truncated": false,
  "records": [
    {"seq": 1, "at_ms": 1798800000000, "kind": "tool", "call_id": "c1", "tool": "bash"},
    {"seq": 2, "at_ms": 1798800000010, "kind": "shell_start", "call_id": "c1", "shell_id": "sh_1", "command": "echo STEP-1"},
    {"seq": 3, "at_ms": 1798800000500, "kind": "output", "call_id": "c1", "shell_id": "sh_1", "cursor": 7, "text": "STEP-1\n"},
    {"seq": 4, "at_ms": 1798800000900, "kind": "shell_end", "call_id": "c1", "shell_id": "sh_1", "status": "exited", "exit": 0}
  ]
}
```

| Medan | Arti |
|---|---|
| `state` | `live`, `complete`, `incomplete` (pengumpulan tidak sampai akhir), `unknown` (Executor tidak bisa ditanya) |
| `reason` | `NOT_STARTED`, `NOT_RETAINED`, `EXECUTOR_UNAVAILABLE` |
| `kind` | `tool`, `shell_start`, `output`, `shell_end`, `tool_end`, `gap`, `end` |
| `gap.reason` | `output_too_large`, `output_unreadable`, `output_gone`, `output_incomplete`, `binary_output`, `event_stream_lost`, `ended_while_running`, `runtime_unavailable` |
| `source` | `final_result`: keluaran diambil dari hasil akhir tool karena shell tidak terbaca |
| `truncated` | record tertua sudah dibuang oleh retensi |

Penolakan: 403 (bukan pemilik atau workspace dialihkan), 404 (attempt bukan milik sesi), 409 (akun di halaman beda), 429 `TOO_MANY_VIEWERS`.

## 3. Batas dan retensi

| Batas | Nilai |
|---|---|
| Spool per attempt | 2 MiB (`AHQ_TERMINAL_MAX_BYTES`, 64 KiB–16 MiB), 8 segmen; yang tertua dibuang |
| Semua attempt | 64 MiB dan 7 hari; dipangkas saat eksekusi baru dimulai |
| Teks per record | 8 KiB |
| Satu jawaban | ± 128 KiB |
| Satu permintaan ke runtime | 64 KiB, paling banyak 4 per shell per putaran |
| Tertinggal lebih dari 1 MiB | bagian tengah dilewati, dicatat sebagai `output_too_large` |
| Baris belum selesai yang ditahan | 4 KiB |
| Stream per akun | 8 |
| Penonton yang tidak menerima frame | diputus sesudah 10 detik |
| Pesan dari penonton | 1 KiB |

Berkas spool berizin 0600 di folder 0700.

## 4. Matriks T01–T22

Semua di `backend/tests/terminal.rs` (runtime palsu yang meniru perilaku 2.5.1 hasil ukur).

| T | Isi | Uji | Hasil |
|---|---|---|---|
| T01, T02 | tanpa sesi dan spawn baru | `watching_starts_nothing_…` | Lulus; asli: 1 sesi |
| T03, T04 | bertahap dan lengkap | sama | Lulus; asli lulus |
| T05, T06 | reconnect dan cursor, tanpa ganda | `coming_back_with_a_cursor_…` | Lulus |
| T07 | dua penonton sama | `viewers_see_the_same_…` | Lulus; asli lulus |
| T08 | penonton lambat | sama, dan uji performa | Lulus |
| T09 | tutup membersihkan | sama, dan 300 buka-tutup | Lulus |
| T10 | attempt tidak tercampur | `each_attempt_has_its_own_output` | Lulus |
| T11, T12, T13 | pengguna lain, logout, pengalihan | `others_are_refused_…` | Lulus |
| T14 | Executor restart | `an_executor_restart_invents_nothing` | Lulus |
| T15 | runtime mati, keluaran tak terbaca, event hilang, exit 3 | `a_runtime_that_dies_…` | Lulus |
| T16 | besar dan retensi | `a_large_output_stays_within_its_bounds` | Lulus |
| T17 | Unicode terpotong | `characters_cut_in_two_arrive_whole` | Lulus |
| T18, T19 | escape dan kredensial sintetis | `dangerous_sequences_…`, uji unit `terminal.rs` | Lulus |
| T20 | tidak ada input | `nothing_can_be_sent_into_a_terminal` | Lulus |
| T21 | S4 antrean | `a_takeover_cancels_what_waits_in_the_queue` | Lulus |
| T22 | S4 aktif dan menunggu izin | `a_takeover_stops_work_that_runs_or_asks` | Lulus |
| S4 | tidak terbukti → claim ditahan; database diam → tidak membatalkan | `a_takeover_never_releases_…` | Lulus |
| S4 | stop tidak terkirim dicoba lagi | `a_takeover_stop_that_was_never_sent_…` | Lulus |

Bukti merah sebelum implementasi: `logs/red.log` (14/14 tidak lulus). Bukti merah temuan review: `logs/red2.log`, `logs/red3.log`.

### S4: cara kerja

- Control Plane memeriksa tiap 2 detik semua attempt terbuka dan antrean.
- Workspace dianggap dialihkan hanya bila barisnya ada dan pemiliknya lain. Galat baca tidak membatalkan apa pun.
- Antrean dibatalkan dengan `cancelled_by = system:workspace_transfer`. Scheduler juga tidak mengirimnya.
- Attempt aktif dihentikan lewat jalur stop dan Command Ledger yang sama dengan tombol stop.
- Claim dan reservasi dilepas hanya sesudah penghentian terbukti.
- Audit internal: `recovery_audit`, aksi `WORKSPACE_TRANSFER_STOP`, memuat attempt, sesi Executor, instance, hasil.

Satu uji 5.1.1 (`a_workspace_taken_away_closes_it_and_nothing_else`) tadinya mengharapkan agen tetap berjalan. Harapannya diubah mengikuti keputusan S4: attempt di A dibatalkan, B tidak tersentuh.

## 5. Regresi

- `logs/backend-full.log`: 468 lulus, 30 suite.
- `logs/r3-first.log`: `r3_i3` tidak lulus, `server exited during startup`. Dua run berikutnya 15/15 (`logs/r3.log`). Penyebab keluarnya server uji tidak dipastikan.
- `logs/fe-test.log`, `fe-lint.log`, `fe-build.log`.
- Uji browser tidak diulang: tidak ada source frontend yang berubah.

## 6. Runtime asli dan performa

### OpenCode 2.5.1 (`logs/real-result.log`)

Perintah: enam baris bercap waktu berjeda 2 detik, satu baris ke stderr, workspace sekali pakai.

| Pemeriksaan | Hasil |
|---|---|
| Keluaran sama dengan hasil akhir runtime | Ya |
| Dua penonton sama, dan sama dengan snapshot | Ya |
| Baris pertama sampai sebelum perintah selesai | Ya |
| Dicetak → dicatat Executor | 29–513 ms |
| Dicetak → diterima klien | 261–695 ms |
| Exit status | 0, `exited` |

### Beban (`logs/perf.log`, runtime palsu, perintah ± 6 detik, dua run per baris)

| | 0 penonton | 1 | 8 |
|---|---|---|---|
| CPU Executor | 110–120 ms | 130 ms | 190 ms |
| CPU Control Plane | 150–160 ms | 160–170 ms | 250 ms |
| RSS Executor | 4,8–6,2 MB | 5,5–6,3 MB | 5,9–6,4 MB |
| Permintaan keluaran ke runtime | 13 | 13 | 13 |
| Spool terminal | 2,4 KB | 2,4 KB | 2,4 KB |
| Dicatat → diterima, p50 / p95 | — | 450–459 / 502–512 ms | 437–443 / 513–515 ms |

- Selama shell berjalan: ± 115 permintaan per menit per shell.
- Diam 60 detik: 0 permintaan keluaran; CPU Executor 60 ms, Control Plane 50 ms.
- Keluaran 3 MB dengan penonton yang tidak membaca: eksekusi selesai 0,6 detik; RSS Control Plane tetap.
- 300 buka-tutup: fd dan RSS tidak bertambah; CPU Control Plane ± 3 ms per siklus.
- Terminal tidak menulis ke database. Ukuran folder database tidak berubah selama uji.
- **Hipotesis blueprint p95 ≤ 50 ms tidak tercapai.** Rancangan ini memakai polling 500 ms.

## 7. Disposisi review

Satu review independen. Tidak ditemukan kebocoran lintas pengguna atau attempt.

| Temuan | Disposisi |
|---|---|
| B1 baris panjang berspasi Unicode membuat pengumpul panic | Diperbaiki; penanda "sedang dibaca" kini dilepas juga saat panic |
| B2 stop S4 yang tidak terkirim tidak dicoba lagi | Diperbaiki |
| S1 token di URL/path tidak dikenali | Diperbaiki |
| S2 nilai bocor sebagian (`,`, kutip, `Authorization: token`, angka) | Diperbaiki |
| S3 pemotongan baris panjang menghilangkan konteks | Diperbaiki |
| S4 keluaran terpotong batas waktu dianggap lengkap | Diperbaiki (`output_incomplete`) |
| S5 jeda pengurasan bisa mengubah hasil eksekusi | Diperbaiki; stop yang diminta dalam jeda itu tetap tercatat dibatalkan |
| S6 lompatan mulai di tengah baris atau kunci | Diperbaiki |
| S7 shell selesai saat stream putus tetap terbuka | Diperbaiki |
| S8 medan runtime tidak dibatasi | Diperbaiki |
| N1–N6, N8 | Diperbaiki, kecuali `curl -u user:pass` |
| N7 `BEGIN PRIVATE KEY` tanpa `END` menyembunyikan sisa keluaran | Dibiarkan (sisi aman) |
| N9 pemangkasan hanya saat eksekusi baru | Dibiarkan |
| N10 audit antrean bisa tidak tertulis bila database gagal | Dibiarkan |

Perbaikan review sudah melewati regresi penuh, tetapi **belum direview ulang**. S4, S5, S7, S8, N2–N4 dan N6 tidak punya uji khusus.

## 8. Risiko tersisa

- **Rahasia:** penyensor hanya mengenali bentuk tertentu. Rahasia tanpa nama atau awalan, yang disandikan, atau dipecah akan lolos. Pemilik harus menganggap terminal bisa memuat data sensitif.
- **Jalur lama di luar batch ini:** stream eksekusi `/ws` dan medan `attempts[].output` sudah sejak dulu memuat isi tool mentah untuk pemilik, tanpa saringan. Frontend Terminal tidak boleh memakainya. Saya sarankan disaring pada batch tersendiri.
- Shell milik sub-sesi (sub-agen) tidak dikumpulkan. Hasil tool selain shell tidak ditampilkan.
- Transport CLI tidak punya terminal.
- Bila Executor atau runtime mati, keluaran yang belum terbaca hilang. Statusnya `incomplete`.
- Pengalihan hanya bisa lewat perubahan database. Deteksinya butuh ± 2 detik. Stop yang tidak terbukti tidak diulang.
- Eksekusi lama di `/executions` (tanpa sesi) tidak dibatalkan otomatis.
- Tiap penonton memeriksa kepemilikan ke database tiap 500 ms.

## 9. Kesiapan frontend xterm.js

Siap dipakai Batch berikutnya:

- Muat snapshot dengan `GET`, lalu buka WebSocket dengan `after = next_after`.
- Tulis hanya `records[kind=output].text`. Teks sudah bersih, hanya warna SGR.
- Keluaran memakai `\n`: aktifkan `convertEol`. Pakai `disableStdin`.
- Tetap matikan OSC 52, `windowOptions`, dan tautan otomatis.
- `command` ditampilkan sebagai teks biasa, bukan lewat `innerHTML`.
- Tampilkan `gap`, `truncated`, dan `state` apa adanya.
- Proxy Vite yang ada (`/api`, `ws: true`) sudah meneruskan `/api/ws/terminal`.

Papan PM Dashboard tidak diperbarui: tidak ada tiket, dan kredensialnya tidak boleh dibaca agen.
