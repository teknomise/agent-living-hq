# AHQ-E05 Batch 5.4.1 — Penyensoran nilai opsi dan penutupan Terminal hanya-baca

Cabang `e05/living-office-realtime`, di atas `e8d4008`. Tidak ada merge, deploy, atau perubahan host.
Semua kata sandi pada uji dan bukti adalah buatan. Tidak ada kuota model asli yang dipakai.

## 1. Penyebab

Di percakapan, nilai sesudah opsi `--…` hanya disensor bila memakai `=`, atau minimal 6 karakter
dan memuat angka atau huruf besar. Aturan itu menilai bentuk nilai, bukan nama opsinya. Akibatnya
`--password synthsandi` tetap terlihat.

## 2. Perbaikan

Penyaring (`backend/src/terminal.rs`) kini membaca setiap baris dua kali:

1. Pembacaan lama, sama dengan `e8d4008`.
2. Pembacaan opsi: nama yang menyatakan kredensial menentukan. Nilainya disembunyikan apa pun bentuknya.

Yang disembunyikan adalah gabungan keduanya. Pembacaan kedua hanya bisa menambah sensor.

Nama yang dikenali (akhiran nama opsi): `password`, `passwd`, `passphrase`, `pwd`, `storepass`,
`keypass`, `dbpass`, `secret`, `token`, `apikey`, `api-key`, `access-key`, `secret-key`,
`credential(s)`, serta `-pass`. Bukan: `--no-password`, `--password-stdin`, `--bypass`.

Agar kalimat tetap terbaca, kata sambung sesudah opsi tidak disensor (`to`, `option`, `untuk`, …),
begitu juga opsi lain dan penyebutan berpagar seperti ``the `--password` option``.

### Bukti bahwa tidak memperburuk

Uji banding acak sementara membandingkan penyaring `e8d4008` dengan yang baru pada 600.000 baris,
mode tool dan percakapan. Tidak ada nilai buatan yang dulu tersembunyi lalu terlihat. Arah balik
pemeriksaan itu gagal (aturan baru menyensor lebih banyak), jadi ujinya benar-benar mengukur.
Berkas uji banding tidak disimpan di repo.

## 3. Potongan keluaran 2 MiB

Batas penyimpanan tidak diubah.

| Keadaan | Penanda |
|---|---|
| Transkrip attempt terpotong, selesai | "Transkrip tersimpan tidak lengkap" di Comms, Office, Multi |
| Sama, status `CANCEL_UNVERIFIED` | **Sebelumnya tanpa penanda**; kini ada |
| Semua keluaran tidak muat, jadi teks kosong | `output_truncated` kini tetap tercatat |
| Snapshot sesi berjalan yang awalnya terbuang atau gagal dibaca | Server mengirim `output_cut`; tampil "Sebagian jawaban belum bisa ditampilkan" |
| Terminal | Penanda "terpotong" atau "tidak lengkap", tetap ada di teks biasa |

Kalimat "Lengkap setelah selesai" dihapus, karena tidak selalu benar.

## 4. Review independen

Satu peninjau, hanya membaca kode, dibatasi pada perubahan ini. Tidak ada pemblokir.

| Putaran | Hasil | Disposisi |
|---|---|---|
| 1 | 7 wajib, 6 kecil | Semua wajib diperbaiki |
| 2 | 2–5 dan 7b tertutup; 2 kebocoran baru dari perbaikan kutip; sisa 1, 6, 7a | Diperbaiki |
| 3 | Masih 4 masukan yang dulu tersembunyi lalu terlihat | Struktur diubah menjadi dua pembacaan |

Bentuk dua pembacaan **tidak ditinjau ulang** oleh peninjau. Buktinya uji banding di bagian 2 dan
uji dari setiap masukan peninjau.

## 5. Hasil uji pada source final

| Gerbang | Hasil |
|---|---|
| Backend, semua suite termasuk historis | 515 lulus, 0 gagal |
| `fmt` | bersih |
| `clippy` | 28 peringatan lama |
| Frontend unit, `tsc`, build | 346/346, bersih, berhasil |
| Uji browser baru (`tests/password.cjs`) | 18/18 |
| Keamanan Batch 5.4 (`hardening.cjs`) | 34/34 |
| Regresi browser | Office 57, HUD 40, akun 5, edges 8, labels 25, a11y 6, Comms 70, Multi 112 dan 125, Dock 58, integrasi 28, kontrol 52, loop 0 di atas batas, guard 20, walkthrough 20, auth 40 dan 30, Terminal 100, review 10: semua lulus |

Uji yang gagal lebih dulu ditulis untuk setiap perilaku. Bukti browser memakai runtime tiruan.
`password.cjs` memeriksa 149 jawaban HTTP dan 119 frame dari tiga WebSocket.

## 6. Residual

Penyensor hanya mengenali bentuk tertentu. Pada opsi, yang masih bisa terlihat:

- kata sandi tanpa kutip yang sama dengan kata sambung, misalnya `--password switch`;
- `--password: nilai` dan `**--password** nilai`;
- YAML berbentuk daftar, dan nilai berkutip yang melintasi dua baris;
- opsi pendek seperti `-p`, dan `curl -u user:pass`.

Penyensoran berlebihan yang diketahui:

- kata biasa di luar daftar sesudah opsi ikut disensor;
- nilai berkutip sesudah `=` yang terbelah dua potongan stream menyensor juga satu kata sesudahnya
  (sudah begitu di `e8d4008`).

Instruksi yang diketik pengguna sendiri ditampilkan apa adanya.

## 7. E05.08 yang masih terbuka

- Input PTY ke runtime.
- Resize PTY runtime (yang ada hanya ukuran tampilan).
- Controller tunggal yang berizin.
- Target blueprint p95 ≤ 50 ms (terukur sekitar 0,9 detik karena polling).

Keputusan PO: terminal tetap hanya baca. Terminal Viewer hanya-baca siap ditutup.

Sebelum deployment: setel `AHQ_STATE_DIR` (lihat laporan 5.4 bagian 10).
Papan PM Dashboard tidak diperbarui: tidak ada tiket, dan kredensialnya tidak boleh dibaca agen.
