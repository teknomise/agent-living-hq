# Penutupan E04.07 — ACCEPTED WITH OBSERVATIONS (keputusan PM, 30 Des 2026)

Rincian bukti: [README.md](README.md).

## Yang ditutup

| Butir | Keadaan |
|---|---|
| E0403-R1 penolakan saat dispatch | ditutup: penolakan sementara diantrekan ulang dengan jeda; permanen gagal; yang tidak jelas tidak dikirim ulang |
| E0403-R2 kesinambungan permintaan | ditutup: `client_request_id` disimpan browser, dicari lewat `GET /requests/{id}` |
| Saklar eksekusi native serentak | ditutup: build biasa menolak `AHQ_UNSAFE_CONCURRENT_NATIVE`; hanya build uji (`test-support`) |
| E04.07 Attention Manager | diterima, schema v12 |

## Residual

| ID | Isi | Pemilik |
|---|---|---|
| E0407-R1 | belum ada dorongan attention/antrean ke browser | E05 |
| E0407-R2 | sambung ulang WebSocket belum diuji tersendiri | E04.09 |
| E0407-R3 | batas waktu izin di sisi runtime belum diuji | E04.11 |
| E0407-R4 | dua tombol attention belum dilalui di walkthrough nyata | E05.04 |
| E0403-R4 | menaikkan prioritas antrean: **enhancement Scheduler**, bukan syarat E04.03 | enhancement Scheduler |

## Kompatibilitas OpenCode

| Versi | Hasil | Catatan |
|---|---|---|
| 2.5.1 | **lulus**: 13 cek walkthrough (`logs/native-walkthrough.txt`) | satu-satunya versi yang didukung |
| 1.19.6 (`opencode-ai`, npm `latest`) | **tidak lulus**: instruksi berakhir `FAILED` di runtime, sesi native tidak teramati | akar penyebab tidak diselidiki |
| versi lain | **belum diuji** | jangan dianggap kompatibel |
