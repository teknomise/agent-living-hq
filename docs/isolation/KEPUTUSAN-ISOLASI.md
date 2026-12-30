# Keputusan teknis: isolasi runtime Agent HQ (E04.11)

Status: **usulan untuk diputuskan**. Tidak ada yang dipasang atau diubah di host.
Dasar: [ISOLASI-RUNTIME.md](ISOLASI-RUNTIME.md) (kebutuhan, batas berkas, risiko, uji V1–V9).

## 1. Sudah tersedia di host (dibaca 30 Des 2026)

| Hal | Nilai |
|---|---|
| Kernel 5.15.0-25 | cgroup v2 murni, `cgroup.kill` |
| Controller cgroup | `cpuset cpu io memory hugetlb pids rdma misc` |
| systemd 249 | `ProtectSystem`, `TemporaryFileSystem`, `BindPaths`, `ProtectProc`, `PrivateUsers`, `MemoryMax`, `TasksMax`, socket `Accept=yes` |
| LSM | AppArmor, Landlock (ABI 1), Yama |
| Alat | `setpriv`, `unshare`, `setfacl`; user namespace tak berhak diizinkan |

## 2. Belum tersedia

- Pengguna sistem untuk Agent HQ dan runtime.
- Unit dengan `Delegate=` untuk Executor.
- `bubblewrap` (tidak terpasang; usulan di bawah tidak memerlukannya).
- Aturan polkit per nama unit: polkit di host ini **0.105**, tidak mendukung aturan JavaScript, jadi izin
  "hanya boleh menyalakan unit `agent-hq-run@*`" tidak bisa dibuat.

## 3. Usulan

**Biarkan systemd menjadi peluncurnya.** Tidak ada biner berhak tinggi buatan sendiri.

- Administrator membuat, per workspace, satu pasang unit `agent-hq-run-<ws>.socket` (`Accept=yes`,
  `SocketUser=agent-hq`, mode 0600) dan `agent-hq-run-<ws>@.service`.
- Executor tidak meminta apa pun kepada systemd. Ia hanya membuka socket itu; systemd yang menjalankan runtime
  dengan identitas dan batas yang tertulis di unit milik root.
- Jalur, perintah, dan batas ditentukan unit, bukan oleh pemanggil.

| Alternatif | Kenapa tidak dipilih |
|---|---|
| Peluncur sendiri dengan `CAP_SYS_ADMIN` (rancangan lama) | cacat di dalamnya setara root; kode baru yang harus diaudit |
| setuid | unit Executor memakai `NoNewPrivileges` |
| `bubblewrap` tanpa hak | paket baru; tidak memisahkan UID, jadi ledger tetap terbaca |
| polkit/sudo untuk `systemctl start` | polkit 0.105 tidak bisa membatasi nama unit; sudo terlalu lebar |

Harga usulan: menambah workspace menjadi **langkah administrator**. Peluncur sendiri tetap cadangan bila itu tidak
dapat diterima.

## 4. Identitas

| Identitas | Menjalankan | Dapat |
|---|---|---|
| `agent-hq` | Control Plane, Executor | ledger, journal, socket sendiri, workspace (ACL) |
| `agent-hq-run1` … | runtime, satu UID per slot | hanya workspace dan HOME eksekusinya |

## 5. Delegasi cgroup v2

Unit Executor: `Delegate=cpu memory pids`. Runtime berada di cgroup unitnya sendiri dengan `MemoryMax`, `CPUQuota`,
`TasksMax`. Penghentian dibuktikan dari `cgroup.events` (`populated 0`) sesudah unit berhenti.

## 6. Isolasi berkas per workspace

`ProtectSystem=strict`, `TemporaryFileSystem=/var/lib/agent-hq /home /root /srv /var/www`,
`BindPaths=<workspace> <HOME workspace>`, `PrivateTmp=yes`, `ProtectProc=invisible`, `ProcSubset=pid`,
`InaccessiblePaths=` untuk socket Executor dan database. Isi dan alasan: bagian 5 dokumen dasar.

## 7. Layanan internal

Runtime tidak boleh menjangkau database, Control Plane, atau layanan projek lain di `localhost`.
`PrivateNetwork=yes` memutusnya, tetapi juga memutus jalur ke penyedia model dan dari Executor ke server OpenCode.
`IPAddressDeny=` menyaring per alamat, bukan per port. Pilihan yang harus dibuktikan di purwarupa:
namespace jaringan dengan veth dan aturan keluar. **UNVERIFIED.** Sebelum terbukti, risiko R1 tetap terbuka.

## 8. Perubahan kode yang diperlukan

1. Executor: menjalankan runtime lewat socket, bukan `spawn`; keanggotaan proses dari cgroup, bukan turunan dan token.
2. Executor: menghubungi server OpenCode tanpa membaca stdout anak (kata sandi server lewat socket).
3. Penghentian: menghentikan unit dan membuktikan cgroup kosong.
4. Tingkat `VERIFIED` hanya bila pemeriksaan saat start menemukan semua sifat di atas pada unit yang berjalan.
5. Pendaftaran workspace: tolak yang belum punya unit.

Belum diketahui (purwarupa dulu): apakah OpenCode 2.5.1 berjalan penuh di bawah `ProtectProc=invisible` dan
`ProtectSystem=strict`, dan apakah server-nya dapat dicapai lewat namespace jaringan terpisah.

## 9. Pengujian menuju `VERIFIED`

V1–V9 dokumen dasar, dua eksekusi bersamaan, di host uji lalu di host ini. Ditambah:

| No | Percobaan | Harus |
|---|---|---|
| V10 | runtime membuka port database dan Control Plane | gagal |
| V11 | Executor memanggil socket workspace yang tidak terdaftar | tidak ada socket |
| V12 | host boot ulang saat eksekusi berjalan | attempt ditutup `HOST_REBOOTED`, tidak diulang |

## 10. Rollback

1. `systemctl disable --now` semua unit `agent-hq-*`, hapus berkasnya, `systemctl daemon-reload`.
2. Kembalikan Executor ke versi sebelumnya (`DEGRADED`, satu eksekusi native).
3. Hapus ACL (`setfacl -b`) lalu pengguna `agent-hq*`. Workspace dan database tidak dihapus.

Cadangan database dan ledger dibuat sebelum langkah pertama pemasangan.

## 11. Risiko terhadap layanan lain di host ini

| Risiko | Penangkal |
|---|---|
| runtime menghabiskan memori atau CPU bersama | batas unit dan satu slice `agent-hq.slice` dengan `MemoryMax` total |
| runtime menjangkau layanan `localhost` projek lain | bagian 7; belum terbukti |
| runtime mengisi disk bersama | belum ada kuota; perlu partisi atau kuota tersendiri |
| salah ubah nginx atau systemd | berkas baru saja, `nginx -t` sebelum muat ulang, tidak menyentuh unit lain |

## Keputusan yang diminta

1. Menerima usulan bagian 3 (workspace ditambah oleh administrator), atau meminta peluncur sendiri.
2. Kebijakan jaringan runtime.
3. Host uji untuk purwarupa.
