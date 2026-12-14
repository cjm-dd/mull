//! Calls `double` only in a child process, as the test of a command-line tool
//! would.

use std::process::Command;

#[test]
fn child() {
    if std::env::var_os("SUBPROCESS_CHILD").is_some() {
        println!("double={}", subprocess::double(std::hint::black_box(21)));
    }
}

#[test]
fn parent() {
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child", "--nocapture"])
        .env("SUBPROCESS_CHILD", "1")
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&output.stdout).contains("double=42\n"));
}
