//! Checks that each operator mutant computes its replacement.
//!
//! The probes print each function's results. Running a probe once per mutant
//! therefore shows what each mutated function computed.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::{declared_public, functions, library, mutants, probe_lines, run, scratch, test};

const DIVIDE_BY_ZERO: &str = "attempt to divide by zero";
const DIVIDE_OVERFLOW: &str = "attempt to divide with overflow";
const MIN: &str = "-2147483648";
const MAX: &str = "2147483647";

/// For each function and mutator, the lines the mutated function prints, and
/// the panic that stops it, if any.
type Expected = BTreeMap<(String, String), (Vec<String>, Option<&'static str>)>;

fn insert(
    expected: &mut Expected,
    function: &str,
    mutator: &str,
    lines: &[&str],
    panic: Option<&'static str>,
) {
    expected.insert(
        (function.to_owned(), mutator.to_owned()),
        (lines.iter().map(|line| line.to_string()).collect(), panic),
    );
}

/// What each mutant of `operators.rs` computes for the inputs of
/// `operators_probe.rs`.
fn operators() -> Expected {
    let mut expected = Expected::new();
    let min_minus_one = format!("{MIN} -1 = {MAX}");
    for (function, mutator, lines, panic) in [
        ("add", "rust_add_to_sub", vec!["7 3 = 4"], None),
        ("add", "rust_add_to_mul", vec!["7 3 = 21"], None),
        (
            "sub",
            "rust_sub_to_add",
            vec!["7 3 = 10", "5 0 = 5", &min_minus_one],
            None,
        ),
        (
            "sub",
            "rust_sub_to_div",
            vec!["7 3 = 2"],
            Some(DIVIDE_BY_ZERO),
        ),
        (
            "mul",
            "rust_mul_to_div",
            vec!["7 3 = 2"],
            Some(DIVIDE_OVERFLOW),
        ),
        (
            "mul",
            "rust_mul_to_add",
            vec!["7 3 = 10", &min_minus_one, "5 0 = 5"],
            None,
        ),
        ("div", "rust_div_to_mul", vec!["7 3 = 21"], None),
        ("div", "rust_div_to_rem", vec!["7 3 = 1"], None),
        ("rem", "rust_rem_to_div", vec!["7 3 = 2"], None),
        ("rem", "rust_rem_to_add", vec!["7 3 = 10"], None),
        ("fmul", "rust_mul_to_div", vec!["7.0 2.0 = 3.5"], None),
        ("fmul", "rust_mul_to_add", vec!["7.0 2.0 = 9.0"], None),
        ("and", "rust_and_to_or", vec!["12 10 = 14"], None),
        ("and", "rust_and_to_xor", vec!["12 10 = 6"], None),
        ("or", "rust_or_to_and", vec!["12 10 = 8"], None),
        ("or", "rust_or_to_xor", vec!["12 10 = 6"], None),
        ("xor", "rust_xor_to_or", vec!["12 10 = 14"], None),
        ("xor", "rust_xor_to_and", vec!["12 10 = 8"], None),
        ("shl", "rust_lshift_to_rshift", vec!["6 1 = 3"], None),
        ("shr", "rust_rshift_to_lshift", vec!["6 1 = 12"], None),
        (
            "add_assign",
            "rust_add_assign_to_sub_assign",
            vec!["7 3 = 4"],
            None,
        ),
        (
            "add_assign",
            "rust_add_assign_to_mul_assign",
            vec!["7 3 = 21"],
            None,
        ),
        (
            "sub_assign",
            "rust_sub_assign_to_add_assign",
            vec!["7 3 = 10", "5 0 = 5"],
            None,
        ),
        (
            "sub_assign",
            "rust_sub_assign_to_div_assign",
            vec!["7 3 = 2"],
            Some(DIVIDE_BY_ZERO),
        ),
        (
            "mul_assign",
            "rust_mul_assign_to_div_assign",
            vec!["7 3 = 2"],
            Some(DIVIDE_BY_ZERO),
        ),
        (
            "mul_assign",
            "rust_mul_assign_to_add_assign",
            vec!["7 3 = 10", "5 0 = 5"],
            None,
        ),
        (
            "div_assign",
            "rust_div_assign_to_mul_assign",
            vec!["7 3 = 21"],
            None,
        ),
        (
            "div_assign",
            "rust_div_assign_to_rem_assign",
            vec!["7 3 = 1"],
            None,
        ),
        (
            "rem_assign",
            "rust_rem_assign_to_div_assign",
            vec!["7 3 = 2"],
            None,
        ),
        (
            "rem_assign",
            "rust_rem_assign_to_add_assign",
            vec!["7 3 = 10"],
            None,
        ),
        (
            "and_assign",
            "rust_and_assign_to_or_assign",
            vec!["12 10 = 14"],
            None,
        ),
        (
            "or_assign",
            "rust_or_assign_to_and_assign",
            vec!["12 10 = 8"],
            None,
        ),
        (
            "xor_assign",
            "rust_xor_assign_to_or_assign",
            vec!["12 10 = 14"],
            None,
        ),
        (
            "xor_assign",
            "rust_xor_assign_to_and_assign",
            vec!["12 10 = 8"],
            None,
        ),
        (
            "shl_assign",
            "rust_lshift_assign_to_rshift_assign",
            vec!["6 1 = 3"],
            None,
        ),
        (
            "shr_assign",
            "rust_rshift_assign_to_lshift_assign",
            vec!["6 1 = 12"],
            None,
        ),
    ] {
        insert(&mut expected, function, mutator, &lines, panic);
    }

    // The comparisons print `(1, 2)`, `(2, 2)` and `(3, 2)`.
    let comparisons = [
        ("eq", "rust_eq_to_ne", ["true", "false", "true"]),
        ("ne", "rust_ne_to_eq", ["false", "true", "false"]),
        ("lt", "rust_lt_to_ge", ["false", "true", "true"]),
        ("lt", "rust_lt_to_le", ["true", "true", "false"]),
        ("lt", "rust_lt_to_eq", ["false", "true", "false"]),
        ("lt", "rust_lt_to_gt", ["false", "false", "true"]),
        ("gt", "rust_gt_to_le", ["true", "true", "false"]),
        ("gt", "rust_gt_to_ge", ["false", "true", "true"]),
        ("gt", "rust_gt_to_eq", ["false", "true", "false"]),
        ("gt", "rust_gt_to_lt", ["true", "false", "false"]),
        ("le", "rust_le_to_gt", ["false", "false", "true"]),
        ("le", "rust_le_to_lt", ["true", "false", "false"]),
        ("ge", "rust_ge_to_lt", ["true", "false", "false"]),
        ("ge", "rust_ge_to_gt", ["false", "false", "true"]),
    ];

    // Wrapping's operators compute what the primitive ones do, except that its
    // division wraps `MIN / -1` instead of panicking.
    let primitive: Vec<_> = expected.clone().into_iter().collect();
    for ((function, mutator), value) in primitive {
        if function != "fmul" {
            expected.insert((format!("w{function}"), mutator), value);
        }
    }
    let min_by_minus_one = format!("{MIN} -1 = {MIN}");
    insert(
        &mut expected,
        "wmul",
        "rust_mul_to_div",
        &["7 3 = 2", &min_by_minus_one],
        Some(DIVIDE_BY_ZERO),
    );

    for (function, mutator, results) in comparisons {
        let lines: Vec<String> = [1, 2, 3]
            .iter()
            .zip(results)
            .map(|(a, result)| format!("{a} 2 = {result}"))
            .collect();
        let quoted: Vec<String> = [1, 2, 3]
            .iter()
            .zip(results)
            .map(|(a, result)| format!("\"{a}\" \"2\" = {result}"))
            .collect();
        expected.insert((function.to_owned(), mutator.to_owned()), (lines, None));
        expected.insert((format!("s{function}"), mutator.to_owned()), (quoted, None));
    }

    // Deleting a unary operator leaves its operand.
    for (function, mutator, line) in [
        ("neg", "rust_minus_to_noop", "5 = 5"),
        ("fneg", "rust_minus_to_noop", "2.5 = 2.5"),
        ("not", "rust_bitwise_not_to_noop", "12 = 12"),
        ("wneg", "rust_minus_to_noop", "5 = 5"),
        ("wnot", "rust_bitwise_not_to_noop", "12 = 12"),
    ] {
        insert(&mut expected, function, mutator, &[line], None);
    }

    // The mutants rustc's THIR has the structure for.
    let bools = ["false false", "false true", "true false", "true true"];
    let truth = |results: [&str; 4]| -> Vec<String> {
        bools
            .iter()
            .zip(results)
            .map(|(inputs, result)| format!("{inputs} = {result}"))
            .collect()
    };
    expected.insert(
        ("land".into(), "rust_logical_and_to_or".into()),
        (truth(["false", "true", "true", "true"]), None),
    );
    expected.insert(
        ("lor".into(), "rust_logical_or_to_and".into()),
        (truth(["false", "false", "false", "true"]), None),
    );
    expected.insert(
        ("guarded_wild".into(), "rust_match_guard_to_true".into()),
        (truth(["2", "2", "1", "1"]), None),
    );
    expected.insert(
        ("guarded_wild".into(), "rust_match_guard_to_false".into()),
        (truth(["3", "3", "1", "1"]), None),
    );
    for (function, mutator, lines) in [
        (
            "lnot",
            "rust_remove_negation",
            &["false = false", "true = true"][..],
        ),
        (
            "branch",
            "rust_negate_condition",
            &["false = 1", "true = 2"],
        ),
        (
            "lnot_branch",
            "rust_negate_condition",
            &["false = 2", "true = 1"],
        ),
        (
            "lnot_branch",
            "rust_remove_negation",
            &["false = 2", "true = 1"],
        ),
        (
            "while_loop",
            "rust_negate_condition",
            &["false = 1", "true = 2"],
        ),
        (
            "guard",
            "rust_match_guard_to_true",
            &["0 = 1", "1 = 1", "2 = 1"],
        ),
        (
            "guard",
            "rust_match_guard_to_false",
            &["0 = 2", "1 = 2", "2 = 2"],
        ),
        ("guard", "rust_gt_to_le", &["0 = 1", "1 = 1", "2 = 2"]),
        ("guard", "rust_gt_to_ge", &["0 = 2", "1 = 1", "2 = 1"]),
        ("guard", "rust_gt_to_eq", &["0 = 2", "1 = 1", "2 = 2"]),
        ("guard", "rust_gt_to_lt", &["0 = 1", "1 = 2", "2 = 2"]),
        // Neither constant runs the guard.
        (
            "effect_guard",
            "rust_match_guard_to_true",
            &["0 = 1 after 0 runs", "2 = 1 after 0 runs"],
        ),
        (
            "effect_guard",
            "rust_match_guard_to_false",
            &["0 = 2 after 0 runs", "2 = 2 after 0 runs"],
        ),
        ("arm", "rust_delete_match_arm", &["0 = 12", "1 = 12"]),
        // A macro call as the operand.
        (
            "lnot_macro",
            "rust_remove_negation",
            &["None = false", "Some(1) = true"],
        ),
        // Operators assigned to an existing place, with assign_const on the
        // same statement.
        ("assign_eq", "rust_eq_to_ne", &["1 2 = true", "2 2 = false"]),
        ("assign_add", "rust_add_to_sub", &["7 3 = 4"]),
        ("assign_add", "rust_add_to_mul", &["7 3 = 21"]),
        ("assign_add", "rust_assign_const", &["7 3 = 42"]),
        ("assign_neg", "rust_minus_to_noop", &["5 = 5"]),
        ("assign_neg", "rust_assign_const", &["5 = 42"]),
    ] {
        insert(&mut expected, function, mutator, lines, None);
    }
    expected
}

/// `checked.rs` with overflow checks: a replacement keeps the original's check,
/// or pairs a division's value with no overflow.
fn checked() -> Expected {
    let max_by_one = format!("{MAX} 1 = {MAX}");
    let mut expected = Expected::new();
    insert(
        &mut expected,
        "sub",
        "rust_sub_to_add",
        &["7 3 = 10"],
        Some("with overflow"),
    );
    insert(
        &mut expected,
        "sub",
        "rust_sub_to_div",
        &["7 3 = 2", &max_by_one],
        Some(DIVIDE_BY_ZERO),
    );
    insert(
        &mut expected,
        "mul",
        "rust_mul_to_add",
        &["7 3 = 10"],
        Some("with overflow"),
    );
    insert(
        &mut expected,
        "mul",
        "rust_mul_to_div",
        &["7 3 = 2", &max_by_one],
        Some(DIVIDE_BY_ZERO),
    );
    expected
}

fn check(name: &str, source: &str, probe: &str, flags: &[&str], expected: &Expected) {
    let out = scratch(name);
    let library = library(&out, source, flags);
    let probe = test(&out, probe, &[library], &[]);
    let lines = functions(source, declared_public);
    let mut seen = BTreeSet::new();
    // The probes' own helpers are mutated too, and `values.rs` checks the
    // function body mutants.
    for mutant in mutants(&probe)
        .iter()
        .filter(|mutant| mutant.file == source && !mutant.mutator.starts_with("rust_fn_value"))
    {
        let function = &lines[&mutant.line];
        let key = (function.clone(), mutant.mutator.clone());
        let Some((printed, panic)) = expected.get(&key) else {
            panic!("unexpected mutant {key:?}");
        };
        seen.insert(key.clone());
        let output = run(&probe, Some(mutant));
        let prefix = format!("{function} ");
        let results: Vec<_> = probe_lines(&output)
            .iter()
            .filter_map(|line| line.strip_prefix(&prefix).map(str::to_owned))
            .collect();
        assert_eq!(&results, printed, "{key:?}");
        // libtest prints a failing test's panic with its output, on stdout.
        if let Some(panic) = panic {
            let text =
                String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
            assert!(text.contains(panic), "{key:?}: {text}");
        }
    }
    let missing: Vec<_> = expected.keys().filter(|key| !seen.contains(*key)).collect();
    assert!(missing.is_empty(), "no mutants for {missing:?}");
}

#[test]
fn operator_mutants_compute_their_replacements() {
    check(
        "operators",
        "operators.rs",
        "operators_probe.rs",
        &[],
        &operators(),
    );
}

#[test]
fn checked_operator_mutants_keep_their_checks() {
    check(
        "checked",
        "checked.rs",
        "checked_probe.rs",
        &["-Coverflow-checks=on"],
        &checked(),
    );
}
