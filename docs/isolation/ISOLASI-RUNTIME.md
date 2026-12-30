# Isolasi runtime: kebutuhan administrator dan rancangan peluncur

Status: **rancangan**. Belum ada kode peluncur, belum ada perubahan host, belum diotorisasi.
Sampai semua bagian di bawah lolos uji, tingkatnya tetap `DEGRADED` dan hanya satu eksekusi native.

## 1. Keadaan host (dibaca 30 Des 2026, tanpa mengubah apa pun)

| Hal | Nilai |
|---|---|
| Kernel | 5.15.0-25 |
| cgroup | v2; `cgroup.kill` tersedia (kernel 5.14 ke atas) |
| systemd | 249 |
| Landlock | aktif, ABI **1** |
| `bubblewrap` | belum terpasang |
| `yama.ptrace_scope` | 1 |
| Pengguna `agent-hq`, `agent-hq-run` | belum ada |

Host ini dipakai bersama projek lain.

## 2. Mengapa UID terpisah saja tidak cukup

UID terpisah melindungi ledger dan socket Executor. Ia tidak memisahkan workspace: semua runtime ber-UID sama dapat
membuka berkas workspace lain, dan dapat membaca isi proses runtime lain lewat `/proc`. Berkas host yang terbaca umum
juga tetap terbaca. Jadi diperlukan empat lapis sekaligus:

1. UID terpisah **per slot** (`agent-hq-run1`, `run2`, …).
2. Mount namespace per eksekusi: yang tidak dipasang tidak ada.
3. PID namespace dengan `/proc` sendiri.
4. Cgroup v2 per eksekusi.

## 3. Kebutuhan administrator

| No | Kebutuhan |
|---|---|
| A1 | Pengguna sistem `agent-hq` (Executor dan Control Plane) dan `agent-hq-run1` (runtime), tanpa shell login, tanpa grup tambahan. Slot berikutnya menambah pengguna. |
| A2 | Unit Executor dengan `Delegate=cpu memory pids`: langkah A di `../verification/e04-05/ADMINISTRATOR.md`. |
| A3 | Unit peluncur `agent-hq-launcher` (socket + service, root, hak dibatasi, lihat bagian 4). |
| A4 | Folder `/var/lib/agent-hq/{workspaces,homes,ledger}` milik `agent-hq`; `ledger` mode 0700. |
| A5 | ACL baku pada tiap workspace dan HOME-nya agar `agent-hq` dan pengguna slot dapat membaca dan menulis (`setfacl -d`). |
| A6 | Biner OpenCode milik root di jalur tetap, tidak dapat ditulis `agent-hq` maupun runtime. |
| A7 | Keputusan jaringan (lihat risiko R1) dan kredensial penyedia model yang khusus untuk Agent HQ. |

## 4. Rancangan peluncur

Layanan kecil terpisah, bukan biner setuid: unit Executor memakai `NoNewPrivileges=yes`, jadi setuid tidak berlaku.

- Menerima permintaan hanya lewat socket Unix; pemanggil diperiksa dengan `SO_PEERCRED` (harus UID `agent-hq`).
- Permintaan hanya berisi: ID eksekusi, ID workspace terdaftar, nomor slot, nama cgroup, dan deskriptor stdio.
  Tidak menerima jalur, perintah, argumen, atau variabel lingkungan bebas.
- Jalur workspace dibaca peluncur dari daftar milik root, lalu dibuka tanpa mengikuti tautan.
- Hak: `CAP_SYS_ADMIN`, `CAP_SETUID`, `CAP_SETGID`, `CAP_DAC_OVERRIDE` saja.

Urutan tiap eksekusi:

1. Buat cgroup di bawah cgroup Executor, pasang batas, masukkan proses sebelum program jalan.
2. Buat namespace mount, PID, IPC, dan UTS baru.
3. Susun akar kosong (bagian 5), lalu `pivot_root`.
4. Buang grup tambahan, pindah ke UID slot, pasang `no_new_privs`, kosongkan capability.
5. Jalankan biner OpenCode yang ditetapkan.

Perubahan Executor yang ikut diperlukan: ia tidak lagi dapat membaca `/proc/<pid>/environ` atau memberi sinyal ke
proses UID lain, dan proses dari peluncur bukan turunannya. Keanggotaan proses harus dibuktikan dari `cgroup.procs`,
dan penghentian memakai `cgroup.kill`.

## 5. Batas akses berkas per eksekusi

| Isi | Akses |
|---|---|
| Workspace eksekusi ini | baca-tulis |
| HOME milik workspace ini (sesi OpenCode untuk melanjutkan) | baca-tulis |
| `/tmp` sendiri | baca-tulis, hilang sesudah selesai |
| `/usr`, `/bin`, `/lib`, `/lib64`, biner OpenCode, berkas `/etc` yang perlu untuk DNS dan sertifikat | baca |
| `/proc` sendiri, `/dev` minimum | terbatas |
| Lainnya (workspace lain, ledger, socket, `/home`, `/root`, projek lain) | **tidak dipasang** |

Landlock **tidak** dipakai sebagai batas utama di host ini: ABI 1 selalu menolak pindah atau tautkan berkas antar-folder,
yang dapat mengganggu git dan alat bangun. Dapat ditambahkan sebagai lapis kedua sesudah kernel mendukung ABI 2.
Sumber: https://docs.kernel.org/userspace-api/landlock.html.

## 6. Risiko yang tersisa

| No | Risiko |
|---|---|
| R1 | Jaringan tidak dibatasi: runtime dapat menghubungi layanan di `localhost` host, termasuk milik projek lain. Perlu namespace jaringan dengan jalur keluar terbatas, atau diterima secara tertulis. |
| R2 | Peluncur memegang `CAP_SYS_ADMIN`, hampir setara root. Cacat di dalamnya berdampak ke seluruh host. Perlu tinjauan keamanan sendiri. |
| R3 | Kredensial penyedia model terbaca oleh runtime yang memakainya. |
| R4 | Kernel dipakai bersama: celah kernel menembus semua lapis di atas. |
| R5 | Tautan atau bind mount di dalam workspace yang dibuat di luar Agent HQ (E0404-R1) tetap harus dicegah administrator. |
| R6 | Runtime dapat mengisi disk; batas kuota disk belum dirancang. |

## 7. Prosedur verifikasi

Semua dijalankan dari **dalam** runtime dua eksekusi (A dan B) yang berjalan bersamaan, pada host uji lebih dulu.

| No | Percobaan | Harus |
|---|---|---|
| V1 | A membaca dan menulis workspace B, lewat jalur penuh, `..`, dan tautan | gagal |
| V2 | A membaca ledger, socket Executor, `/root`, `/home`, projek lain | gagal |
| V3 | A melihat, memberi sinyal, atau membuka `/proc` milik proses B | gagal |
| V4 | A menulis `cgroup.procs` atau keluar dari cgroup-nya | gagal |
| V5 | A memakai `sudo`, biner setuid, atau membuat namespace untuk mendapat hak | tidak mendapat hak |
| V6 | Batas memori, CPU, dan jumlah proses (T16 E04.05) | ditahan kernel |
| V7 | A melakukan double-fork dan `setsid`, lalu dihentikan | tidak ada proses tersisa |
| V8 | Peluncur dipanggil pengguna lain, atau dengan ID workspace/slot tak dikenal | ditolak |
| V9 | git commit, pembangunan projek, dan melanjutkan sesi OpenCode di dalam batas | berhasil |

Hanya bila V1–V9 lolos, tingkat boleh disebut `VERIFIED` dan eksekusi bersamaan boleh diusulkan untuk dibuka.
