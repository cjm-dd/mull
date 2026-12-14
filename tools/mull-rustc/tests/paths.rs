//! Checks the code the driver reaches by different paths through the compiler.

mod common;

use std::collections::BTreeSet;

use common::{library, mutants, run, scratch, test};

const SOURCE: &str = "paths.rs";

/// Mutants of whole bodies, calls and stores, which `tests/values.rs` and
/// `tests/effects.rs` check.
const NOT_OPERATORS: &[&str] = &[
    "rust_fn_value",
    "rust_remove_void_call",
    "rust_replace_scalar_call",
    "rust_assign_const",
    "rust_init_const",
];

/// The line of `unreached`, which no test calls.
const UNREACHED: usize = 27;

/// The line the test module starts on.
const TESTS: usize = 31;

#[test]
fn the_driver_mutates_each_kind_of_body() {
    let out = scratch("paths");
    let library = library(&out, SOURCE, &[]);
    let paths_test = test(&out, "paths_test.rs", &[library], &[]);
    let found: Vec<_> = mutants(&paths_test)
        .into_iter()
        .filter(|mutant| mutant.file == SOURCE)
        .collect();
    let sites: BTreeSet<_> = found
        .iter()
        .filter(|mutant| {
            !NOT_OPERATORS
                .iter()
                .any(|prefix| mutant.mutator.starts_with(prefix))
        })
        .map(|mutant| mutant.identifier.split_once(':').unwrap().1)
        .collect();
    assert_eq!(
        sites,
        BTreeSet::from([
            // A generic function, which the test's crate instantiates.
            "paths.rs:5:11:5:12",
            // An async body.
            "paths.rs:10:11:10:12",
            // A closure.
            "paths.rs:15:44:15:45",
            // A macro's arguments.
            "paths.rs:20:19:20:20",
            // Code no test runs, which the binary lists all the same.
            "paths.rs:27:11:27:12",
        ])
    );

    assert!(run(&paths_test, None).status.success());
    for mutant in &found {
        let caught = !run(&paths_test, Some(mutant)).status.success();
        assert_eq!(caught, mutant.line != UNREACHED, "{}", mutant.identifier);
    }
}

#[test]
fn the_driver_skips_test_code() {
    let out = scratch("paths-unit");
    let unit_test = test(&out, SOURCE, &[], &[]);
    let found = mutants(&unit_test);
    assert!(!found.is_empty());
    let in_tests: Vec<_> = found.iter().filter(|mutant| mutant.line >= TESTS).collect();
    assert!(in_tests.is_empty(), "{in_tests:?}");
}
