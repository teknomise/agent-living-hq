//! What state a session is in after something went wrong, what that means for the work, and what may
//! be done about it (E04.09). Pure: every fact comes from the registry, the command ledger, the
//! Executor's answer or the last checkpoint. Nothing here is stored.

use crate::liveness::Link;
use crate::session_state::AttemptPhase;

/// What is known about one session's last attempt.
#[derive(Debug, Clone)]
pub struct Facts<'a> {
    pub phase: Option<AttemptPhase>,
    pub link: Link,
    /// The attempt is bound to an Executor instance that is not the one answering.
    pub replaced: bool,
    /// Processes of it that the answering Executor still finds.
    pub leftovers: usize,
    /// The code of an active disturbance, or empty.
    pub disturbance: &'a str,
    /// The command that carries this instruction has no known outcome.
    pub command_uncertain: bool,
    pub bound_to_runtime: bool,
    pub native_known: bool,
    /// The runtime said it no longer has the native session.
    pub native_unavailable: bool,
    /// It was ended because the host booted again.
    pub rebooted: bool,
    /// An open request of the runtime cannot be confirmed.
    pub permission_unverified: bool,
    pub checkpoint: Checkpoint,
    pub workspace_held: bool,
    pub slot_free: bool,
    /// An unresolved attempt or claim keeps the session from taking a new instruction.
    pub blocked: bool,
    /// Something else than the agent changed the workspace since the last checkpoint.
    pub workspace_needs_review: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Checkpoint {
    None,
    Valid,
    /// The latest one does not match its digest; an older intact one may exist.
    LatestInvalid {
        older_valid: bool,
    },
}

impl Checkpoint {
    fn usable(self) -> bool {
        matches!(
            self,
            Self::Valid | Self::LatestInvalid { older_valid: true }
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Condition {
    pub code: &'static str,
    pub reason: &'static str,
    /// Where it is known from.
    pub evidence: &'static str,
    pub impact: &'static str,
}

fn condition(
    code: &'static str,
    reason: &'static str,
    evidence: &'static str,
    impact: &'static str,
) -> Condition {
    Condition {
        code,
        reason,
        evidence,
        impact,
    }
}

const HELD: &str = "Workspace dan jatah host tetap ditahan; instruksi baru ditolak.";

pub fn conditions(f: &Facts<'_>) -> Vec<Condition> {
    let mut out = Vec::new();
    let open = f.phase.is_some_and(|p| !p.is_ended());
    let started = open && f.phase != Some(AttemptPhase::Queued);
    let mut add = |c: Condition| out.push(c);
    if started {
        match f.link {
            Link::Disconnected => add(condition(
                "EXECUTOR_UNREACHABLE",
                "Executor tidak bisa dihubungi.",
                "heartbeat",
                "Keadaan proses tidak diketahui. Tidak dianggap selesai.",
            )),
            Link::Unresponsive => add(condition(
                "EXECUTOR_HUNG",
                "Executor menerima koneksi tetapi tidak menjawab tepat waktu.",
                "heartbeat",
                "Keadaan proses tidak diketahui. Tidak ada yang dikirim ulang.",
            )),
            _ => {}
        }
        if f.replaced {
            add(condition(
                "EXECUTOR_REPLACED",
                "Executor yang menjalankan pekerjaan ini sudah diganti.",
                "identitas instance Executor",
                "Executor baru tidak bisa membuktikan bagaimana pekerjaan berakhir.",
            ));
        }
        if f.leftovers > 0 {
            add(condition(
                "LEFTOVER_PROCESSES",
                "Proses dari Executor lama masih berjalan.",
                "token eksekusi pada proses",
                "Selama hidup, proses ini memakai satu-satunya slot eksekusi.",
            ));
        }
    }
    let by_disturbance = match f.disturbance {
        "LEDGER_NOT_COMPARABLE" => Some((
            "Ledger Executor hilang atau bukan ledger yang sama.",
            "ledger Executor",
            "Tidak bisa dibuktikan apakah perintah pernah berjalan.",
        )),
        "START_INTERRUPTED" => Some((
            "Executor berhenti saat sedang memulai runtime.",
            "ledger Executor",
            "Mungkin ada proses; tidak ada yang dimulai ulang.",
        )),
        "STOP_NOT_VERIFIED" => Some((
            "Penghentian tidak terbukti bersih.",
            "laporan penghentian Executor",
            "Sebagian proses mungkin masih hidup.",
        )),
        "RUNTIME_END_UNVERIFIED" => Some((
            "Runtime berakhir, tetapi proses turunannya tidak terbukti habis.",
            "laporan pembersihan Executor",
            "Hasil kerja belum bisa dianggap selesai.",
        )),
        _ => None,
    };
    if let Some((reason, evidence, impact)) = by_disturbance.filter(|_| open) {
        let code = match f.disturbance {
            "LEDGER_NOT_COMPARABLE" => "LEDGER_NOT_COMPARABLE",
            "START_INTERRUPTED" => "START_INTERRUPTED",
            "STOP_NOT_VERIFIED" => "STOP_NOT_VERIFIED",
            _ => "RUNTIME_END_UNVERIFIED",
        };
        add(condition(code, reason, evidence, impact));
    }
    if open && f.command_uncertain {
        add(condition(
            "DISPATCH_UNCONFIRMED",
            "Perintah sudah dikirim, jawabannya hilang.",
            "Command Ledger",
            "Hanya ditanyakan ulang ke Executor; tidak pernah dikirim ulang.",
        ));
    }
    if open && f.permission_unverified {
        add(condition(
            "PERMISSION_UNVERIFIED",
            "Ada permintaan izin yang belum bisa dipastikan ke runtime.",
            "daftar attention",
            "Tidak bisa dijawab sampai runtime mengonfirmasi.",
        ));
    }
    if f.rebooted {
        add(condition(
            "HOST_REBOOTED",
            "Server menyala ulang saat pekerjaan berjalan.",
            "boot id host",
            "Prosesnya pasti sudah tidak ada; hasil kerjanya belum diperiksa.",
        ));
    }
    if f.native_unavailable {
        add(condition(
            "NATIVE_SESSION_UNAVAILABLE",
            "Runtime tidak lagi punya sesi native ini.",
            "jawaban runtime",
            "Sesi native tidak bisa dilanjutkan; checkpoint tetap bisa dipakai.",
        ));
    }
    if matches!(f.checkpoint, Checkpoint::LatestInvalid { .. }) {
        add(condition(
            "CHECKPOINT_INVALID",
            "Checkpoint terakhir tidak cocok dengan sidiknya.",
            "digest checkpoint",
            "Tidak dipakai; yang dipakai checkpoint utuh sebelumnya bila ada.",
        ));
    }
    if open && f.blocked && f.phase.is_some_and(unresolved) {
        if f.workspace_held {
            add(condition(
                "WORKSPACE_HELD",
                "Workspace masih terkunci oleh attempt yang belum pasti.",
                "reservasi workspace",
                HELD,
            ));
        }
        if !f.slot_free {
            add(condition(
                "RESOURCE_HELD",
                "Jatah host masih ditahan attempt yang belum pasti.",
                "reservasi sumber daya",
                HELD,
            ));
        }
    }
    if f.workspace_needs_review {
        add(condition(
            "WORKSPACE_CHANGED_OUTSIDE",
            "Ada perubahan workspace yang tidak terbukti dari pekerjaan agen.",
            "perbandingan dengan potret checkpoint",
            "Periksa dulu sebelum melanjutkan pekerjaan. Tidak ada yang diubah HQ.",
        ));
    }
    out
}

fn unresolved(p: AttemptPhase) -> bool {
    matches!(
        p,
        AttemptPhase::Unknown | AttemptPhase::CancelUnverified | AttemptPhase::ReconciledRunning
    )
}

/// Only what can really be done now.
pub fn actions(f: &Facts<'_>) -> Vec<&'static str> {
    let mut out = Vec::new();
    let Some(phase) = f.phase else {
        return out;
    };
    let reachable = f.link == Link::Responsive;
    if !phase.is_ended() && phase != AttemptPhase::Queued {
        out.push("check_again");
        if reachable && !f.replaced && f.bound_to_runtime {
            out.push("stop");
        }
        if reachable && f.replaced && f.leftovers > 0 {
            out.push("stop_leftovers");
        }
    }
    if phase.is_ended() && !f.blocked {
        if f.native_known && !f.native_unavailable && reachable {
            out.push("send_follow_up");
        }
        if f.checkpoint.usable() {
            out.push("start_from_checkpoint");
        }
    }
    if f.workspace_needs_review {
        out.push("review_workspace");
    }
    out
}

/// How the work can be taken up again. None of these restores what a model had in mind: only what
/// the native session itself keeps, or what a checkpoint recorded.
pub fn continuity(f: &Facts<'_>) -> (&'static str, &'static str) {
    let Some(phase) = f.phase else {
        return ("none", "Belum ada instruksi.");
    };
    if phase == AttemptPhase::Queued || phase == AttemptPhase::Requested {
        return ("waiting", "Instruksi belum dijalankan.");
    }
    if !phase.is_ended() {
        return if !unresolved(phase) && f.link == Link::Responsive && !f.replaced {
            ("reconnect", "Eksekusi masih berjalan dan terhubung.")
        } else {
            (
                "blocked_unresolved",
                "Keadaan eksekusi belum pasti; belum bisa dilanjutkan.",
            )
        };
    }
    if f.blocked {
        return (
            "blocked_unresolved",
            "Sesi ditahan oleh riwayat yang belum pasti.",
        );
    }
    if f.native_known && !f.native_unavailable {
        return if phase == AttemptPhase::Completed {
            (
                "follow_up_native",
                "Instruksi berikutnya masuk ke sesi native yang sama.",
            )
        } else {
            ("resume_native", "Sesi native yang sama bisa dilanjutkan.")
        };
    }
    if f.checkpoint.usable() {
        (
            "new_from_checkpoint",
            "Eksekusi baru dengan konteks dari checkpoint. Ingatan model tidak ikut.",
        )
    } else {
        ("not_recoverable", "Tidak ada yang bisa dipulihkan.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts<'static> {
        Facts {
            phase: Some(AttemptPhase::Running),
            link: Link::Responsive,
            replaced: false,
            leftovers: 0,
            disturbance: "",
            command_uncertain: false,
            bound_to_runtime: true,
            native_known: true,
            native_unavailable: false,
            rebooted: false,
            permission_unverified: false,
            checkpoint: Checkpoint::Valid,
            workspace_held: true,
            slot_free: false,
            blocked: true,
            workspace_needs_review: false,
        }
    }

    fn codes(f: &Facts<'_>) -> Vec<&'static str> {
        conditions(f).iter().map(|c| c.code).collect()
    }

    #[test]
    fn a_healthy_run_has_nothing_to_recover() {
        let f = facts();
        assert!(codes(&f).is_empty());
        assert_eq!(actions(&f), ["check_again", "stop"]);
        assert_eq!(continuity(&f).0, "reconnect");
    }

    #[test]
    fn a_silent_executor_offers_only_another_look() {
        for (link, code) in [
            (Link::Disconnected, "EXECUTOR_UNREACHABLE"),
            (Link::Unresponsive, "EXECUTOR_HUNG"),
        ] {
            let f = Facts { link, ..facts() };
            assert_eq!(codes(&f), [code]);
            assert_eq!(actions(&f), ["check_again"]);
            assert_eq!(continuity(&f).0, "blocked_unresolved");
        }
    }

    #[test]
    fn a_replaced_executor_offers_to_stop_what_it_left_and_nothing_that_starts() {
        let f = Facts {
            phase: Some(AttemptPhase::Unknown),
            replaced: true,
            leftovers: 2,
            ..facts()
        };
        assert_eq!(
            codes(&f),
            [
                "EXECUTOR_REPLACED",
                "LEFTOVER_PROCESSES",
                "WORKSPACE_HELD",
                "RESOURCE_HELD"
            ]
        );
        assert_eq!(actions(&f), ["check_again", "stop_leftovers"]);
    }

    #[test]
    fn what_has_ended_is_taken_up_by_what_is_really_there() {
        let ended = Facts {
            phase: Some(AttemptPhase::Failed),
            blocked: false,
            ..facts()
        };
        assert_eq!(continuity(&ended).0, "resume_native");
        assert_eq!(actions(&ended), ["send_follow_up", "start_from_checkpoint"]);
        let lost = Facts {
            native_unavailable: true,
            ..ended.clone()
        };
        assert_eq!(continuity(&lost).0, "new_from_checkpoint");
        assert_eq!(actions(&lost), ["start_from_checkpoint"]);
        let nothing = Facts {
            checkpoint: Checkpoint::LatestInvalid { older_valid: false },
            ..lost
        };
        assert_eq!(continuity(&nothing).0, "not_recoverable");
        assert!(actions(&nothing).is_empty());
    }
}
