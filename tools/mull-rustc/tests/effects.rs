//! Checks the call, store and struct field mutants, as `tests/operators.rs`
//! checks the operator mutants.

mod common;

use std::collections::BTreeSet;

use common::{declared, functions, library, mutants, probe_lines, run, scratch, test};

const SOURCE: &str = "effects.rs";
const MUTATORS: &[&str] = &[
    "rust_remove_void_call",
    "rust_replace_scalar_call",
    "rust_assign_const",
    "rust_init_const",
    "rust_delete_struct_field",
];

fn settings(a: u8, name: &str) -> String {
    format!("Settings {{ a: {a}, b: 0, name: \"{name}\" }}")
}

#[test]
fn effect_mutants() {
    // For each function and mutator, the line the probe prints.
    let expected = [
        // log's push is removed, so record finds nothing logged.
        ("log", "rust_remove_void_call", "record = 0".to_owned()),
        ("record", "rust_remove_void_call", "record = 0".to_owned()),
        (
            "record",
            "rust_replace_scalar_call",
            "record = 42".to_owned(),
        ),
        (
            "length",
            "rust_replace_scalar_call",
            "length = 42".to_owned(),
        ),
        ("assign", "rust_assign_const", "assign = 42".to_owned()),
        // The assignment overwrites the initializer's 42.
        ("assign", "rust_init_const", "assign = 8".to_owned()),
        ("init", "rust_init_const", "init = 42".to_owned()),
        ("init_call", "rust_init_const", "init_call = 42".to_owned()),
        (
            "init_call",
            "rust_replace_scalar_call",
            "init_call = 42".to_owned(),
        ),
        (
            "settings_a",
            "rust_delete_struct_field",
            format!("settings_a = {}", settings(0, "")),
        ),
        (
            "settings_name",
            "rust_delete_struct_field",
            format!("settings_name = {}", settings(0, "")),
        ),
        (
            "rename",
            "rust_delete_struct_field",
            "rename = (Settings { a: 7, b: 8, name: \"y\" }, \"x\")".to_owned(),
        ),
        // Skipping consume leaves the value to drop at the end of drops.
        ("drops", "rust_remove_void_call", "drops".to_owned()),
    ];

    let out = scratch("effects");
    let library = library(&out, SOURCE, &[]);
    let probe = test(&out, "effects_probe.rs", &[library], &[]);
    let lines = functions(SOURCE, declared);
    let found = mutants(&probe);
    let mut seen = BTreeSet::new();
    for mutant in found.iter().filter(|mutant| mutant.file == SOURCE) {
        let function = lines[&mutant.line].as_str();
        if !MUTATORS.contains(&mutant.mutator.as_str()) || function == "drop" {
            continue;
        }
        let key = (function, mutant.mutator.as_str());
        let Some((_, _, line)) = expected.iter().find(|(f, m, _)| (*f, *m) == key) else {
            panic!("unexpected mutant {key:?}");
        };
        seen.insert(key);
        let output = probe_lines(&run(&probe, Some(mutant)));
        assert!(output.contains(line), "{key:?}: {output:?}");
        // Both Noisy values drop exactly once.
        let dropped = output.iter().filter(|line| *line == "dropped").count();
        assert_eq!(dropped, 2, "{key:?}: {output:?}");
    }
    let missing: Vec<_> = expected
        .iter()
        .map(|(function, mutator, _)| (*function, *mutator))
        .filter(|key| !seen.contains(key))
        .collect();
    assert!(missing.is_empty(), "no mutants for {missing:?}");
}
