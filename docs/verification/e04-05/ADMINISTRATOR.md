# E04.05: yang perlu dikerjakan administrator host

Agen tidak menjalankan satu pun langkah ini. Tanpa langkah A, Agent HQ tetap bekerja: satu eksekusi native pada satu waktu,
reservasi dan penolakan berlaku, tetapi batas CPU, memori, dan jumlah proses hanya **dicatat**, tidak dipaksakan kernel.

| Langkah | Hasilnya | Yang belum didapat |
|---|---|---|
| A. Delegasi cgroup | kernel memaksakan batas tiap eksekusi | containment tetap `DEGRADED` |
| B. Pengguna terpisah untuk runtime | runtime tidak dapat keluar dari cgroup-nya | butuh kode peluncur yang **belum ada**; lihat bagian B |

Lebih dari satu eksekusi native bersamaan tetap tertutup sesudah A dan B, sampai perlindungan workspace (E04.04) selesai.

## A. Delegasi cgroup untuk Executor

Syarat, sudah diperiksa di host ini (baca saja): kernel 5.15, cgroup v2, systemd 249. Executor harus berjalan langsung di
host sebagai layanan systemd, **bukan root**. Di dalam kontainer Docker 23 cgroup terpasang baca-saja; jangan memakai
`--privileged` untuk menggantinya.

1. Buat pengguna sistem, bila belum ada: `sudo useradd --system --home-dir /var/lib/agent-hq --create-home agent-hq`
2. Simpan sebagai `/etc/systemd/system/agent-hq-executor.service`. Ganti jalur biner dan workspace sesuai pemasangan.

   ```ini
   [Unit]
   Description=Agent HQ Executor
   After=network.target

   [Service]
   User=agent-hq
   Group=agent-hq
   ExecStart=/opt/agent-hq/bin/agent-hq-executor
   # Socket, ledger, workspace dan OpenCode: lihat backend/README.md
   EnvironmentFile=/etc/agent-hq/executor.conf
   Environment=AHQ_RESOURCE_ENFORCEMENT=required
   # Izin mengatur cgroup miliknya sendiri, tidak lebih
   Delegate=cpu memory pids
   # Batas untuk Executor dan semua runtime bersama-sama; sesuaikan
   CPUQuota=1200%
   MemoryMax=16G
   TasksMax=4096
   NoNewPrivileges=yes
   # Executor mengakhiri runtime sendiri, paling lama 40 detik
   KillMode=mixed
   TimeoutStopSec=60
   Restart=on-failure

   [Install]
   WantedBy=multi-user.target
   ```

   Control Plane harus berjalan dengan pengguna yang sama, karena socket Executor memeriksa pengguna pemanggil.
3. Jalankan: `sudo systemctl daemon-reload && sudo systemctl start agent-hq-executor`

### Pemeriksaan penerimaan (inilah T16 yang belum dapat dibuktikan di sini)

Setiap kali mulai, Executor sendiri mencoba ketiga batas pada proses kecil miliknya: terlalu banyak proses, memori 64 MiB di
cgroup 16 MiB, dan CPU terus-menerus. Batas baru disebut berlaku bila kernel terbukti menahannya.

1. `journalctl -u agent-hq-executor | grep "resource policy"` → harus berakhir dengan `enforcement=cgroup v2`.
   Bila tidak, baris itu menyebut yang kurang: `CGROUP_NOT_DELEGATED`, `NO_…_CONTROLLER`, `CGROUP_SETUP_FAILED`, `LIMITS_NOT_PROVEN`.
2. `GET /resources` → `enforcement.state` = `enforced`, dan `capacity.memory_bytes.limit` = nilai `MemoryMax`.
3. Mulai satu sesi, lalu `systemd-cgls -u agent-hq-executor` → proses OpenCode ada di bawah `ahq-exec-…`, Executor di `ahq-supervisor`.
4. Di sesi itu `resources.usage.source` = `cgroup` dan `limits_enforced` = `true`.
5. Hentikan sesi → folder `ahq-exec-…` hilang, reservasi `released`.

Dengan `AHQ_RESOURCE_ENFORCEMENT=required`, sesi ditolak (`LIMITS_NOT_ENFORCEABLE`) selama batas tidak terbukti.
Kembali ke keadaan semula: `sudo systemctl disable --now agent-hq-executor`, hapus berkas unit, `daemon-reload`.

## B. Pengguna terpisah untuk runtime

Runtime sekarang memakai pengguna yang sama dengan Executor, jadi secara teknis ia dapat memindahkan dirinya ke luar cgroup.
Karena itu tingkatnya tidak dinaikkan menjadi `VERIFIED`. Yang diperlukan, sebagai keputusan dan pekerjaan terpisah:

- pengguna kedua, mis. `agent-hq-run`, tanpa akses ke ledger, socket, dan berkas Executor;
- satu peluncur berhak terbatas (belum ditulis; perlu tinjauan keamanan sendiri). Hak paling kecil yang cukup: berganti ke
  pengguna itu saja, menjalankan satu biner OpenCode yang ditetapkan, menaruhnya di cgroup yang ditunjuk Executor. Tanpa
  shell, tanpa jalur biner dari pemanggil, tanpa hak root yang tetap;
- hak akses workspace: folder akar workspace milik grup bersama, `agent-hq-run` boleh membaca dan menulis di dalam workspace,
  tetapi tidak boleh mengganti nama atau menghapus folder workspace itu sendiri (folder akar hanya dapat ditulis `agent-hq`).

Belum ada otorisasi untuk mengubah konfigurasi host. Dokumen ini hanya menyebut kebutuhannya.
