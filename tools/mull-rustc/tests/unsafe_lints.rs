//! Checks that the runtime builds into a crate at each lint level
//! `unsafe_code` can have. Its constructor's `allow(unsafe_code)` overrides
//! `deny`, and no `allow` overrides `forbid`, so the runtime then leaves the
//! constructor out.

mod common;

use common::{mutants, named_library, run, scratch, test};

fn check(name: &str, source: &str, flags: &[&str]) {
    let out = scratch(name);
    let library = named_library(&out, source, "unsafe_lints", flags);
    let lib_test = test(&out, "unsafe_lints_test.rs", &[library], &[]);
    assert!(run(&lib_test, None).status.success());
    let found: Vec<_> = mutants(&lib_test)
        .into_iter()
        .filter(|mutant| mutant.file == source)
        .collect();
    assert!(!found.is_empty());
    for mutant in &found {
        assert!(
            !run(&lib_test, Some(mutant)).status.success(),
            "{}",
            mutant.identifier
        );
    }
}

#[test]
fn deny_unsafe_code() {
    check(
        "deny-unsafe-code",
        "unsafe_lints.rs",
        &["--deny=unsafe_code"],
    );
}

#[test]
fn forbid_unsafe_code() {
    check(
        "forbid-unsafe-code",
        "unsafe_lints.rs",
        &["--forbid=unsafe_code"],
    );
}

#[test]
fn forbid_unsafe_code_attribute() {
    check("forbid-unsafe-code-attribute", "forbid_unsafe_code.rs", &[]);
}
