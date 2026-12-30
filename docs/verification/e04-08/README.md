# E04.08 — Context Checkpointing

Status: diimplementasikan dan diuji, **belum di-commit** (menunggu keputusan PM).
Baseline: `195f49d` di `e04/e04-01-session-registry`.

## Arsitektur

- Kode: `backend/src/checkpoint.rs` (data, sidik), `backend/src/continuity_api.rs` (kapan diambil, API). Schema v13.
- Tabel: `context_checkpoint`, `workspace_snapshot` (nama, ukuran, hash berkas; bukan isinya).
- Isi: checkpoint id + revisi, sesi HQ, sesi native, profil agen + revisi, attempt, instance Executor, workspace,
  objective, scope, acceptance, revisi tugas, instruksi terakhir, yang sudah dikerjakan, attention yang menunggu,
  perintah terakhir, urutan event, rujukan bukti eksekusi, waktu, alasan.
- Tidak mengarang: `remaining` selalu `null` (HQ tidak punya sumbernya). `scope` dan `acceptance` `null` bila tidak dicatat.
- Tidak menyalin transkrip.

## Kapan diambil

| Alasan | Pemicu |
|---|---|
| `accepted` | instruksi diterima (antre) |
| `before_dispatch` | sebelum perintah dikirim ke Executor |
| `context_changed` | sesi native, instance Executor, atau fase attempt berubah |
| `attention_requested` | ada permintaan yang menunggu manusia |
| `instruction_completed` / `execution_failed` / `execution_stopped` | instruksi berakhir |
| `runtime_disturbed` | ada gangguan |
| `shutdown` | Control Plane berhenti dengan baik (SIGINT/SIGTERM) |
| `before_recovery` | sebelum tindakan pemulihan |
| `workspace_reviewed` | pengguna menyatakan sudah memeriksa workspace |

Tidak ada checkpoint per token. Yang isinya sama dengan checkpoint utuh terakhir tidak ditulis ulang.

## Integritas

- Revisi naik satu per satu, dijaga indeks unik; baris lama tidak ditimpa.
- Checkpoint dan potret workspace membawa sidik isinya. Yang tidak cocok tidak dipakai, dan ditampilkan sebagai `CHECKPOINT_INVALID`.

## Perubahan workspace

Status: `unchanged`, `agent`, `external`, `undetermined`, `unavailable`. HQ tidak menghapus, menimpa,
me-reset, atau men-stash apa pun. `undetermined` dipakai bila: ada pekerjaan berjalan, daftar terpotong,
ada berkas besar yang tidak di-hash, atau ada eksekusi yang berakhir tanpa bukti.

Di luar pengamatan: berkas berawalan titik, `node_modules`, `target`, `__pycache__`, symlink.

## Kesinambungan sesi native

`reconnect`, `follow_up_native`, `resume_native`, `new_from_checkpoint`, `blocked_unresolved`, `not_recoverable`
(juga `none`, `waiting`). Eksekusi baru dari checkpoint hanya membawa catatan HQ; ingatan model tidak ikut.

## API dan tampilan

- `GET /sessions/{sid}/continuity`
- Panel "Kontinuitas sesi" di inspector Communication (Overview).

## Uji dan walkthrough

Lihat [../e04-09/README.md](../e04-09/README.md) (satu paket uji untuk E04.08 dan E04.09).
