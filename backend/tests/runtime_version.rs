//! OpenCode 2.5.1 is the runtime Agent HQ was verified with. Any other one is said to be
//! unverified. The binary is named in configuration, never looked up.

#![allow(dead_code)]
include!("support/session_harness.rs");
include!("support/lab.rs");

/// `asked`: wait until the runtime has said its version.
async fn runtime(lab: &Lab, asked: bool) -> Value {
    until("the runtime is known", 20, || async {
        let (s, v) = lab
            .h
            .call(&lab.cookie, "GET", "/executor/status", None)
            .await;
        assert_eq!(s, 200, "{v}");
        let said = !asked || v["runtime"]["version"].is_string();
        (v["runtime"].is_object() && said).then(|| v["runtime"].clone())
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_reference_version_is_verified() {
    let lab = lab_with(&[("FAKE_OC_VERSION", "2.5.1")]).await;
    let r = runtime(&lab, true).await;
    assert_eq!(r["version"], "2.5.1", "{r}");
    assert_eq!(r["reference"], "2.5.1", "{r}");
    assert_eq!(r["compatibility"], "verified", "{r}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn another_version_is_unverified() {
    let lab = lab_with(&[("FAKE_OC_VERSION", "2.7.0")]).await;
    let r = runtime(&lab, true).await;
    assert_eq!(r["version"], "2.7.0", "{r}");
    assert_eq!(r["compatibility"], "unverified", "{r}");
}

/// The name given for Agent HQ wins over the older one; a name that is not a full path is refused,
/// so nothing is taken from PATH.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_binary_is_named_in_full() {
    let lab = lab_with(&[("AHQ_OPENCODE_BIN", "opencode")]).await;
    let r = runtime(&lab, false).await;
    assert_eq!(r["version"], Value::Null, "{r}");
    let (s, v) = lab.try_create(&lab.wid, ONE, "req-ver-0001").await;
    assert_eq!((s, code(&v)), (502, "NOT_SPAWNED"), "{v}");
    assert_eq!(lab.h.spawn_count(), 0);
    assert!(!lab.file_exists("A.txt"));
}
