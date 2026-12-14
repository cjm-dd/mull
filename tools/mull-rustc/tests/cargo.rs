//! Checks the driver as Cargo's `RUSTC_WORKSPACE_WRAPPER`, which builds a
//! package's tests with mutants for `mull-runner` to run.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::{fixtures, mutants, scratch, section, Mutant, DRIVER};

/// The rustc the driver was built with, which must build the crates it doesn't
/// mutate.
fn rustc() -> PathBuf {
    let output = Command::new(DRIVER)
        .args(["--print", "sysroot"])
        .output()
        .unwrap();
    assert!(output.status.success());
    Path::new(String::from_utf8(output.stdout).unwrap().trim()).join("bin/rustc")
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &to.join(entry.file_name()));
        } else {
            std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
        }
    }
}

/// The package's test binaries, by target name, as
/// `cargo test --no-run` builds them with the driver.
fn build(package: &Path) -> Vec<(String, PathBuf)> {
    let output = Command::new(env!("CARGO"))
        .args(["test", "--no-run", "--offline", "--message-format=json"])
        .current_dir(package)
        .env("RUSTC", rustc())
        .env("RUSTC_WORKSPACE_WRAPPER", DRIVER)
        .env("CARGO_TARGET_DIR", package.join("target"))
        .env_remove("RUSTC_BOOTSTRAP")
        .env_remove("RUSTFLAGS")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| {
            let message: serde_json::Value = serde_json::from_str(line).ok()?;
            let executable = message["executable"].as_str()?;
            let name = message["target"]["name"].as_str()?;
            Some((name.to_owned(), PathBuf::from(executable)))
        })
        .collect()
}

fn caught(binary: &Path, package: &Path, mutant: &Mutant) -> bool {
    let status = Command::new(binary)
        .current_dir(package)
        .env(&mutant.identifier, "1")
        .output()
        .unwrap()
        .status;
    !status.success()
}

#[test]
fn cargo_builds_the_workspace_with_mutants() {
    let package = scratch("cargo").join("smoke");
    copy(&fixtures().join("smoke"), &package);
    let binaries = build(&package);
    let binary = |name: &str| {
        binaries
            .iter()
            .find(|(target, _)| target == name)
            .map(|(_, path)| path.clone())
            .unwrap_or_else(|| panic!("no {name} in {binaries:?}"))
    };

    // Cargo names the workspace's sources by paths relative to its root.
    let strong = binary("strong");
    let found = mutants(&strong);
    assert!(
        found.iter().all(|mutant| mutant.file == "src/lib.rs"),
        "{found:?}"
    );
    for mutant in &found {
        let function = match mutant.line {
            3..=5 => "add",
            7..=9 => "is_positive",
            12..=14 => "uncovered",
            16..=18 => "answer",
            _ => panic!("unexpected mutant {}", mutant.identifier),
        };
        // No test calls `uncovered`.
        assert_eq!(
            caught(&strong, &package, mutant),
            function != "uncovered",
            "{}",
            mutant.identifier
        );
    }
    assert!(found.iter().any(|mutant| mutant.line == 4));
    assert!(found.iter().any(|mutant| mutant.line == 8));

    // The library's unit tests list the same mutants and none in test code.
    let unit = mutants(&binary("smoke"));
    assert!(unit.iter().all(|mutant| mutant.line < 21), "{unit:?}");

    // The build script is built without mutants.
    let scripts: Vec<_> = std::fs::read_dir(package.join("target/debug/build"))
        .unwrap()
        .flat_map(|entry| std::fs::read_dir(entry.unwrap().path()).unwrap())
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name == "build-script-build")
        })
        .collect();
    assert!(!scripts.is_empty());
    for script in scripts {
        assert!(
            section(&script, ".mull_mutants").is_empty(),
            "{}",
            script.display()
        );
    }
}
