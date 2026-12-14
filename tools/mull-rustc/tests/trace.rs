//! Checks the runtime's records of the mutants a test reaches, which
//! `mull-runner` reads to tell which mutants the test can catch.

mod common;

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use common::{fixtures, library, mutants, run, scratch, test, Mutant};

/// The line of `paths.rs` that no test reaches.
const UNREACHED: usize = 27;

/// The hash the runtime records for a mutant, FNV-1a of its identifier.
fn hash(identifier: &str) -> u64 {
    identifier
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325, |hash: u64, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
}

/// The hashes the processes of an unmutated run of `binary` record.
fn traced(binary: &Path, out: &Path) -> BTreeSet<u64> {
    let trace = out.join("trace");
    std::fs::create_dir(&trace).unwrap();
    let output = Command::new(binary)
        .current_dir(fixtures())
        .env("MULL_RUST_TRACE", &trace)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let mut hashes = BTreeSet::new();
    for file in std::fs::read_dir(&trace).unwrap() {
        let text = std::fs::read_to_string(file.unwrap().path()).unwrap();
        hashes.extend(text.lines().map(|line| line.parse::<u64>().unwrap()));
    }
    hashes
}

/// Whether a run of `binary` with `mutant` enabled reaches its code.
fn reaches(binary: &Path, mutant: &Mutant, out: &Path) -> bool {
    let reached = out.join(format!("reached-{}", hash(&mutant.identifier)));
    Command::new(binary)
        .current_dir(fixtures())
        .env(&mutant.identifier, "1")
        .env("MULL_RUST_REACHED", &reached)
        .output()
        .unwrap();
    reached.exists()
}

fn hashes<'a>(mutants: impl IntoIterator<Item = &'a Mutant>) -> BTreeSet<u64> {
    mutants
        .into_iter()
        .map(|mutant| hash(&mutant.identifier))
        .collect()
}

#[test]
fn the_trace_lists_the_mutants_the_test_reaches() {
    let out = scratch("trace-paths");
    let library = library(&out, "paths.rs", &[]);
    let paths_test = test(&out, "paths_test.rs", &[library], &[]);
    let found = mutants(&paths_test);
    assert!(found.iter().any(|mutant| mutant.line == UNREACHED));
    let reached: Vec<_> = found
        .iter()
        .filter(|mutant| mutant.line != UNREACHED)
        .collect();
    assert_eq!(traced(&paths_test, &out), hashes(reached));
}

#[test]
fn a_run_with_a_mutant_tells_whether_it_reached_the_mutant() {
    let out = scratch("reached-paths");
    let unit_test = test(&out, "paths.rs", &[], &[]);
    let found = mutants(&unit_test);
    assert!(!found.is_empty());
    for mutant in &found {
        assert_eq!(
            reaches(&unit_test, mutant, &out),
            mutant.line != UNREACHED,
            "{}",
            mutant.identifier
        );
    }
}

#[test]
fn child_processes_record_the_mutants_they_reach() {
    let out = scratch("trace-subprocess");
    let library = library(&out, "subprocess.rs", &[]);
    let subprocess_test = test(&out, "subprocess_test.rs", &[library], &[]);
    let found = mutants(&subprocess_test);
    assert!(!found.is_empty());
    assert_eq!(traced(&subprocess_test, &out), hashes(&found));
    for mutant in &found {
        assert!(
            reaches(&subprocess_test, mutant, &out),
            "{}",
            mutant.identifier
        );
        let caught = !run(&subprocess_test, Some(mutant)).status.success();
        assert!(caught, "{}", mutant.identifier);
    }
}
