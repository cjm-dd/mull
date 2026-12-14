//! Runs `mull-runner` on test binaries the driver built. The tests need a
//! `mull-runner` from this checkout, named by `MULL_RUNNER`, and pass without
//! running anything when it is unset.

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use common::{library, scratch, test};

/// The status `mull-runner` reports for each mutant of `binary`, by identifier,
/// from its Mutation Testing Elements report.
fn statuses(binary: &Path, out: &Path) -> Option<BTreeMap<String, String>> {
    let Some(runner) = std::env::var_os("MULL_RUNNER") else {
        eprintln!("MULL_RUNNER is not set, skipping");
        return None;
    };
    let output = Command::new(runner)
        .current_dir(out)
        .args(["--no-cache", "--include-not-covered", "--allow-surviving"])
        .args(["--reporters", "Elements", "--report-name", "report"])
        .arg(binary)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(out.join("report.json")).unwrap()).unwrap();
    let mut statuses = BTreeMap::new();
    for file in report["files"].as_object().unwrap().values() {
        for mutant in file["mutants"].as_array().unwrap() {
            statuses.insert(
                mutant["id"].as_str().unwrap().to_owned(),
                mutant["status"].as_str().unwrap().to_owned(),
            );
        }
    }
    Some(statuses)
}

#[test]
fn mutants_no_test_reaches_are_not_covered() {
    let out = scratch("runner-paths");
    let unit_test = test(&out, "paths.rs", &[], &[]);
    let Some(statuses) = statuses(&unit_test, &out) else {
        return;
    };
    assert!(!statuses.is_empty());
    for (identifier, status) in &statuses {
        let line: usize = identifier.split(':').nth(2).unwrap().parse().unwrap();
        let expected = if line == 27 { "NoCoverage" } else { "Killed" };
        assert_eq!(status, expected, "{identifier}");
    }
}

#[test]
fn mutants_only_a_child_process_reaches_are_tested() {
    let out = scratch("runner-subprocess");
    let library = library(&out, "subprocess.rs", &[]);
    let subprocess_test = test(&out, "subprocess_test.rs", &[library], &[]);
    let Some(statuses) = statuses(&subprocess_test, &out) else {
        return;
    };
    assert!(!statuses.is_empty());
    for (identifier, status) in &statuses {
        assert_eq!(status, "Killed", "{identifier}");
    }
}
