//! Checks that each function body mutant returns its value, as
//! `tests/operators.rs` checks the operator mutants.

mod common;

use std::collections::BTreeSet;

use common::{declared, functions, library, mutants, probe_lines, run, scratch, test, Mutant};

const SOURCE: &str = "values.rs";

/// For each function and mutator, what the probe prints for the function.
const EXPECTED: &[(&str, &str, &str)] = &[
    ("boolean", "rust_fn_value_true", "true"),
    ("boolean", "rust_fn_value_false", "false"),
    ("unsigned", "rust_fn_value_0", "0"),
    ("unsigned", "rust_fn_value_1", "1"),
    ("signed", "rust_fn_value_0", "0"),
    ("signed", "rust_fn_value_1", "1"),
    ("signed", "rust_fn_value_neg_1", "-1"),
    ("float", "rust_fn_value_0_0", "0.0"),
    ("float", "rust_fn_value_1_0", "1.0"),
    ("float", "rust_fn_value_neg_1_0", "-1.0"),
    ("text", "rust_fn_value_empty_string", "\"\""),
    ("text", "rust_fn_value_xyzzy", "\"xyzzy\""),
    ("string", "rust_fn_value_default", "\"\""),
    ("string", "rust_fn_value_xyzzy_into", "\"xyzzy\""),
    ("option", "rust_fn_value_none", "None"),
    ("option", "rust_fn_value_some_0", "Some(0)"),
    ("option", "rust_fn_value_some_1", "Some(1)"),
    ("option_signed", "rust_fn_value_none", "None"),
    ("option_signed", "rust_fn_value_some_0", "Some(0)"),
    ("option_signed", "rust_fn_value_some_1", "Some(1)"),
    ("option_signed", "rust_fn_value_some_neg_1", "Some(-1)"),
    ("result", "rust_fn_value_ok_0", "Ok(0)"),
    ("result", "rust_fn_value_ok_1", "Ok(1)"),
    ("vector", "rust_fn_value_default", "[]"),
    ("vector", "rust_fn_value_0_into_iter_collect", "[0]"),
    ("vector", "rust_fn_value_1_into_iter_collect", "[1]"),
    ("set", "rust_fn_value_default", "{}"),
    ("set", "rust_fn_value_0_into_iter_collect", "{0}"),
    ("set", "rust_fn_value_1_into_iter_collect", "{1}"),
    ("boxed", "rust_fn_value_default", "0"),
    ("boxed", "rust_fn_value_0_into", "0"),
    ("boxed", "rust_fn_value_1_into", "1"),
    ("nonzero_unsigned", "rust_fn_value_1_try_into_unwrap", "1"),
    ("nonzero_signed", "rust_fn_value_1_try_into_unwrap", "1"),
    (
        "nonzero_signed",
        "rust_fn_value_neg_1_try_into_unwrap",
        "-1",
    ),
    ("array", "rust_fn_value_0_2", "[0, 0]"),
    ("array", "rust_fn_value_1_2", "[1, 1]"),
    ("slice", "rust_fn_value_leak_new", "[]"),
    ("slice", "rust_fn_value_leak_vec_0", "[0]"),
    ("slice", "rust_fn_value_leak_vec_1", "[1]"),
    ("slice_mut", "rust_fn_value_leak_new", "[]"),
    ("slice_mut", "rust_fn_value_leak_vec_0", "[0]"),
    ("slice_mut", "rust_fn_value_leak_vec_1", "[1]"),
    ("reference", "rust_fn_value_leak_new_0", "0"),
    ("reference", "rust_fn_value_leak_new_1", "1"),
    ("reference_mut", "rust_fn_value_leak_new_0", "0"),
    ("reference_mut", "rust_fn_value_leak_new_1", "1"),
    ("pair", "rust_fn_value_true_0", "(true, 0)"),
    ("pair", "rust_fn_value_true_1", "(true, 1)"),
    ("pair", "rust_fn_value_false_0", "(false, 0)"),
    ("pair", "rust_fn_value_false_1", "(false, 1)"),
    ("generic", "rust_fn_value_default", "0"),
    ("unit", "rust_fn_value_unit", "[]"),
    ("asynchronous", "rust_fn_value_0", "0"),
    ("asynchronous", "rust_fn_value_1", "1"),
    ("consume", "rust_fn_value_0", "0"),
    ("consume", "rust_fn_value_1", "1"),
    // `same` returns `true`, so only `false` changes it.
    ("same", "rust_fn_value_false", "false"),
    // Noisy's `drop` returns early, so nothing prints "dropped".
    ("drop", "rust_fn_value_unit", ""),
];

/// The mutants of `SOURCE` in its probe, with the probe.
fn build() -> (std::path::PathBuf, Vec<Mutant>) {
    let out = scratch("values");
    let library = library(&out, SOURCE, &[]);
    let probe = test(&out, "values_probe.rs", &[library], &[]);
    let found = mutants(&probe)
        .into_iter()
        .filter(|mutant| mutant.file == SOURCE)
        .collect();
    (probe, found)
}

#[test]
fn skipped_code_has_no_mutants() {
    let (_, found) = build();
    let lines = functions(SOURCE, declared);
    let skipped: Vec<_> = found
        .iter()
        .filter(|mutant| {
            ["new", "default", "unsafe_function"].contains(&lines[&mutant.line].as_str())
        })
        .map(|mutant| &mutant.identifier)
        .collect();
    assert!(skipped.is_empty(), "{skipped:?}");
}

#[test]
fn body_mutants_return_their_values() {
    let (probe, found) = build();
    let lines = functions(SOURCE, declared);
    let mut seen = BTreeSet::new();
    for mutant in found
        .iter()
        .filter(|mutant| mutant.mutator.starts_with("rust_fn_value"))
    {
        let function = lines[&mutant.line].as_str();
        let key = (function, mutant.mutator.as_str());
        let Some(&(_, _, value)) = EXPECTED.iter().find(|(f, m, _)| (*f, *m) == key) else {
            panic!("unexpected mutant {key:?}");
        };
        seen.insert(key);
        let output = probe_lines(&run(&probe, Some(mutant)));
        let dropped = output.iter().filter(|line| *line == "dropped").count();
        if function == "drop" {
            assert_eq!(dropped, 0, "{output:?}");
            continue;
        }
        assert!(
            output.contains(&format!("{function} = {value}")),
            "{key:?}: {output:?}"
        );
        // Every mutant still drops consume's argument, once.
        assert_eq!(dropped, 1, "{key:?}: {output:?}");
    }
    let missing: Vec<_> = EXPECTED
        .iter()
        .map(|&(function, mutator, _)| (function, mutator))
        .filter(|key| !seen.contains(key))
        .collect();
    assert!(missing.is_empty(), "no mutants for {missing:?}");
}
