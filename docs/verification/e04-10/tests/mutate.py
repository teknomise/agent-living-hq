import os, sys
Q = 'src/quota.rs'; S = 'src/queue_api.rs'; P = 'src/sessions_api.rs'
M = {
 'Q1-kuota-habis-tidak-menahan': (Q, 'EXHAUSTED => self.retry_at_ms == 0 || now_ms < self.retry_at_ms,', 'EXHAUSTED => false,'),
 'Q2-semua-model-diblokir': (Q, '            self.model == session_model\n', '            true\n'),
 'Q3-penjadwal-tidak-menahan': (S, 'Ok(limits.iter().find(|l| l.holds(now) && l.applies(&model)))', 'Ok(None)'),
 'Q4-laporan-ganda-dihitung': (Q, 'if before.is_some_and(|l| l.event_id == report.event_id) {', 'if false {'),
 'Q5-tidak-pernah-minta-orang': (Q, 'self.status == AUTH_REQUIRED || (self.status == EXHAUSTED && self.retry_at_ms == 0)', 'false'),
 'Q6-backoff-tidak-tumbuh': (Q, '1 << (failures - 1).clamp(0, 16)', '1'),
 'Q7-rute-bawaan-diabaikan': (Q, '            self.default_route\n', '            false\n'),
 'Q8-semua-galat-berarti-habis': (Q, '        _ => return None,\n    })', '        _ => EXHAUSTED,\n    })'),
 'Q9-retry-after-diabaikan': (Q, '(Some(ms), _) if timed && ms > 0 =>', '(Some(ms), _) if false && ms > 0 =>'),
 'Q10-sukses-tidak-membuka': (P, 'if report["ok"] == true {\n        return journal', 'if false {\n        return journal'),
}
if sys.argv[1] == 'list': print(' '.join(os.environ.get('ONLY', '').split() or M)); sys.exit()
f, a, b = M[sys.argv[1]]
t = open(f).read()
assert t.count(a) == 1, (sys.argv[1], t.count(a))
open(f, 'w').write(t.replace(a, b))
