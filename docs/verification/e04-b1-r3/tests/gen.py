# Builds the harness part of the review tests from the implementor's tests/sessions.rs (lines before
# the first #[tokio::test]) with review-only changes.
import sys
src, out = sys.argv[1], sys.argv[2]
t = open(src).read()
h = t[:t.index("#[tokio::test")]
def rep(a, b, n=1):
    global h
    assert h.count(a) >= 1, a
    h = h.replace(a, b) if n == 0 else h.replace(a, b, n)
if "R4: a tool" in h:
    # The harness of the committed source already starts tools (R4): use those, under the names here.
    rep("heartbeat.log", "tool-heartbeat.log", 0)
    rep("    if 'HOLD' in prompt:\n", "    if 'HOLD' in prompt or 'TOOL' in prompt:\n")
else:
    exec(open(__file__.replace("gen.py", "gen_r3_fixture.py")).read())
    rep('["hold-sleep.pid", "hold.pid", "escape.pid"]', '["hold-sleep.pid", "hold.pid", "escape.pid", "tool.pid"]')
rep("    surreal_port: u16,\n    surreal:", "    surreal_port: u16,\n    cp_db_port: Option<u16>,\n    surreal:")
rep("            surreal_port,\n            surreal: Some(surreal),", "            surreal_port,\n            cp_db_port: None,\n            surreal: Some(surreal),")
rep('format!("ws://127.0.0.1:{}", self.surreal_port)', 'format!("ws://127.0.0.1:{}", self.cp_db_port.unwrap_or(self.surreal_port))')
rep('fn bin_env(name: &str) -> &\'static str {\n', '''static OLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn bin_env(name: &str) -> &'static str {
    if OLD.load(Ordering::SeqCst) && name != "fixture" {
        return Box::leak(format!("/work/old-bin/agent-hq-{name}").into_boxed_str());
    }
''')
h = "#![allow(dead_code, unused_imports)]\n" .join(["", h]) if False else h
open(out, "w").write(h + "\n" + open(sys.argv[3]).read())
