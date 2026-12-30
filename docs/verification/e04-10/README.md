# E04.10 — Quota-Aware Execution Control (bukti)

Dasar: `7918aa2`. Belum di-commit. Runtime diukur: **OpenCode 2.5.1**. Containment tetap DEGRADED.

## 1. Apa yang diberikan runtime

Cara ukur: provider tiruan yang deterministik, di kontainer tanpa jaringan (`probe/`, `logs/probe-2.5.1.txt`).
Tidak ada kuota model asli yang dihabiskan.

| Kemampuan | Status | Dasar | Kelas bukti |
| --- | --- | --- | --- |
| Identitas provider dan model | SUPPORTED | sesi native membawa `providerID/model` | RUNTIME VERIFIED |
| Pemakaian token | SUPPORTED | `session.usage.updated` | RUNTIME VERIFIED |
| Jendela konteks | SUPPORTED | `Model.Info.limit` (context, input, output) | SOURCE VERIFIED |
| Biaya | DEGRADED | harga per juta token; `cost 0` tidak berarti tanpa batas | RUNTIME VERIFIED |
| Batas laju | SUPPORTED | `provider.rate-limit`, `retryAfterMs` bila provider mengirimnya | RUNTIME VERIFIED (tiruan) |
| Kuota habis | SUPPORTED | `provider.quota` (429/402), `provider.free-limit` | RUNTIME VERIFIED (tiruan) |
| Provider tidak tersedia | SUPPORTED | `provider.internal` | RUNTIME VERIFIED (tiruan) |
| Gagal autentikasi | SUPPORTED | `provider.auth` | RUNTIME VERIFIED (tiruan) |
| Waktu coba lagi / reset | DEGRADED | hanya dari `retryAfterMs` atau jadwal ulang runtime | RUNTIME VERIFIED (tiruan) |
| Sisa kuota | UNSUPPORTED | `/api/experimental/usage/limits` menjawab `data: null` tanpa login Console | RUNTIME VERIFIED |
| Header batas rute gratis asli | UNVERIFIED | batas asli tidak pernah dipicu | UNVERIFIED |

Jenis galat lain (`go-limit`, `budget-limit`, `model-budget-limit`, `chatgpt-limit`, `transport`, `timeout`) dipetakan
dari daftar jenis galat runtime. Kelasnya SOURCE VERIFIED, tidak dipicu satu per satu.

Perilaku runtime yang memengaruhi desain:

- Kuota, batas gratis, pembayaran, dan autentikasi gagal seketika.
- Batas laju dan 503 dicoba ulang sendiri oleh runtime, sekitar 10 kali dalam 80–90 detik.
- Dengan `retry-after` 3600 detik, percobaan berikut dijadwalkan sekitar 900 detik. Slot tetap terpakai selama itu.

## 2. Keadaan kuota

Tabel `quota_limit` (skema v14), satu baris per model. Isinya: model, penanda rute bawaan, status, jenis galat,
alasan, sumber waktu (`provider`, `runtime`, `backoff`, atau kosong), waktu coba lagi, waktu pengamatan,
jumlah kegagalan, attempt, event, dan siapa yang membuka.

- Keadaan hanya berasal dari galat atau keberhasilan yang benar-benar diamati. Tanpa pengamatan: `unknown`.
- Kegagalan satu model tidak menahan model lain.
- Laporan event yang sama tidak dihitung dua kali.
- Pengamatan dianggap segar selama 15 menit.
- Tanpa waktu dari provider: mundur bertahap 30 detik, berlipat, paling lama 30 menit.
- Autentikasi tidak pernah dibuka oleh waktu.

## 3. Scheduler, attention, dan tampilan

- Pekerjaan yang terkena ditahan di antrean dengan kode `PROVIDER_*`. Tidak ada slot atau reservasi yang dipegang.
- Pekerjaan lain tetap jalan.
- Tidak ada pergantian model atau provider otomatis, dan tidak ada jalur berbayar cadangan.
- Perintah yang hasilnya tidak pasti tetap dilindungi ledger; tidak dikirim ulang.
- Attention `quota` hanya bila perlu orang: autentikasi, atau kuota habis tanpa waktu pulih. Aksinya `retry_now`.
- Panel sesi menampilkan model, status, waktu pengamatan, dan waktu coba lagi bila diketahui. Sisa kuota: tidak tersedia.

`AHQ_QUOTA_BACKOFF_MS` mengubah jeda awal (bawaan 30000).

## 4. T01–T18

| Uji | Isi | Tempat | Hasil |
| --- | --- | --- | --- |
| T01–T03 | tersedia, tidak diketahui, tidak didukung | `quota.rs::t01_t02_t03_…` | lulus |
| T04, T10 | batas laju dengan waktu; pulih tanpa kirim ganda | `t04_t10_…` | lulus |
| T05, T13 | tanpa waktu; tanpa badai percobaan | `t05_t13_…` | lulus |
| T06, T14, T15 | kuota habis; tanpa jalur berbayar; attention seperlunya | `t06_t14_t15_…` | lulus |
| T07 | gagal autentikasi | `t07_…` | lulus |
| T08 | tidak tersedia sementara | `t08_…` | lulus |
| T09 | restart saat ditahan | `t09_…` | lulus |
| T11 | model lain tidak terblokir | `t11_…` | lulus |
| T12 | ditahan tanpa kebocoran sumber daya | `nothing_held` di `quota.rs` | lulus |
| T16 | perintah ambigu tidak dikirim ulang | uji ledger yang sudah ada (`commands.rs`, `recovery.rs`) | lulus |
| T17 | tampilan hanya info terverifikasi | `tests/continuity.test.ts` (+3), `quota.rs::t17_…` | lulus |
| T18 | semua perlindungan E04 sebelumnya | regresi penuh | lulus |

Kelas: TEST VERIFIED. Runtime provider di uji ini tiruan.

## 5. Uji mutasi

10 perlindungan dirusak satu per satu (`tests/mutate.py`, `logs/mutasi.txt`). Ke-10 tertangkap.
Tanda TDD "gagal dengan alasan yang benar" berasal dari uji mutasi ini: kegagalan pertama `quota.rs` hanyalah
kegagalan start harness akibat migrasi.

## 6. Review terpisah

Pemeriksa terpisah membaca kodenya saja. Enam temuan diperbaiki; tiap uji barunya gagal dulu, lalu lulus.

| Temuan | Disposisi |
| --- | --- |
| Laporan lama menimpa keadaan baru (tinggi) | diperbaiki: tulisan dengan pengamatan lebih lama diabaikan |
| `retry_now` membaca lalu menulis tanpa penjaga | diperbaiki: satu pernyataan atomik |
| Model sesi hanya ditulis sekali | diperbaiki: model sesi mengikuti yang menjawab terakhir |
| Pesan "terbaru atau terlama dulu" | bukan cacat: 2.5.1 mengurutkan terbaru dulu (RUNTIME VERIFIED) |
| Gagal menulis keadaan menahan akhir attempt | diperbaiki: dicatat di log, attempt tetap diselesaikan |
| Alasan attention tidak berubah saat habis menjadi login ditolak | diperbaiki |
| Membatalkan antrean satu per satu membuat item attention baru | **terbuka** (E0410-R2) |
| Teks layar tidak benar | diperbaiki |
| Rute bawaan lama menahan sesi baru sesudah operator mengganti model bawaan | **terbuka** (E0410-R1) |
| Pembacaan ulang izin mungkin tak jalan | bukan cacat: detak stream berupa komentar (RUNTIME VERIFIED) |

Bukti dua baris "bukan cacat": `probe/order.py`, `logs/order-heartbeat.txt`.

## 7. Batas yang diketahui

- Keadaan hanya lahir dari kegagalan atau keberhasilan yang diamati; tidak ada peringatan dini.
- Lingkupnya per model. Batas akun yang mengenai semua model dipelajari model demi model.
- Model sesi yang kosong dianggap memakai rute bawaan terakhir yang diamati.
- Eksekusi yang sedang berjalan memegang slot selama runtime mencoba ulang sendiri.
- Batas rute gratis asli tidak diuji.
- E0410-R1: sesudah model bawaan diganti, sesi baru masih ditahan oleh keadaan model lama. Jalan keluarnya
  `retry_now`, atau waktu tunggu lewat.
- E0410-R2: item attention `quota` terikat ke entri antrean pertama. Entri itu dibatalkan, item baru muncul.
- OpenCode di host kini 2.7.0. Versi itu **tidak diuji**; semua ukuran memakai 2.5.1.
