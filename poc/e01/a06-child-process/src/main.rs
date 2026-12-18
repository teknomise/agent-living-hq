use agent_hq_a06_poc::{collect, spawn_directed};

#[tokio::main]
async fn main() -> std::io::Result<()> {
    // The synthetic fixture ships next to this binary (src/bin/fixture.rs).
    let fixture = std::env::current_exe()?
        .parent()
        .expect("binary path has a parent directory")
        .join("fixture");

    let mut child = spawn_directed(&fixture, &["ok"])?;
    let pid = child.id().expect("spawned child must have a pid");
    let outcome = collect(&mut child).await?;

    println!("pid={pid}");
    println!("exit_code={:?}", outcome.status.code());
    print!("stdout={}", outcome.stdout);
    print!("stderr={}", outcome.stderr);
    Ok(())
}
