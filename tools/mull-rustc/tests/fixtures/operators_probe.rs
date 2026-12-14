//! Prints each operator function's results, which `tests/operators.rs` reads
//! back for each mutant. It writes to stdout directly, which the test harness
//! does not capture, and stops at the first panic.

use std::hint::black_box;
use std::io::Write;

use operators::*;

fn print(line: String) {
    let mut stdout = std::io::stdout();
    writeln!(stdout, "{line}").unwrap();
    stdout.flush().unwrap();
}

macro_rules! probe {
    ($function:ident, $($a:expr, $b:expr);+) => {
        $(print(format!(
            "{} {:?} {:?} = {:?}",
            stringify!($function),
            $a,
            $b,
            $function(black_box($a), black_box($b)),
        ));)+
    };
}

macro_rules! probe_unary {
    ($function:ident, $a:expr) => {
        print(format!(
            "{} {:?} = {:?}",
            stringify!($function),
            $a,
            $function(black_box($a))
        ));
    };
}

#[test]
fn probe() {
    probe!(add, 7, 3);
    probe!(sub, 7, 3; 5, 0; i32::MIN, -1);
    probe!(mul, 7, 3; i32::MIN, -1; 5, 0);
    probe!(div, 7, 3);
    probe!(rem, 7, 3);
    probe!(fmul, 7.0, 2.0);
    probe!(and, 0b1100, 0b1010);
    probe!(or, 0b1100, 0b1010);
    probe!(xor, 0b1100, 0b1010);
    probe!(shl, 0b0110, 1);
    probe!(shr, 0b0110, 1);
    probe!(eq, 1, 2; 2, 2; 3, 2);
    probe!(ne, 1, 2; 2, 2; 3, 2);
    probe!(lt, 1, 2; 2, 2; 3, 2);
    probe!(gt, 1, 2; 2, 2; 3, 2);
    probe!(le, 1, 2; 2, 2; 3, 2);
    probe!(ge, 1, 2; 2, 2; 3, 2);
    probe!(add_assign, 7, 3);
    probe!(sub_assign, 7, 3; 5, 0);
    probe!(mul_assign, 7, 3; 5, 0);
    probe!(div_assign, 7, 3);
    probe!(rem_assign, 7, 3);
    probe!(and_assign, 0b1100, 0b1010);
    probe!(or_assign, 0b1100, 0b1010);
    probe!(xor_assign, 0b1100, 0b1010);
    probe!(shl_assign, 0b0110, 1);
    probe!(shr_assign, 0b0110, 1);
    probe!(wadd, 7, 3);
    probe!(wsub, 7, 3; 5, 0; i32::MIN, -1);
    probe!(wmul, 7, 3; i32::MIN, -1; 5, 0);
    probe!(wdiv, 7, 3);
    probe!(wrem, 7, 3);
    probe!(wand, 0b1100, 0b1010);
    probe!(wor, 0b1100, 0b1010);
    probe!(wxor, 0b1100, 0b1010);
    probe!(wshl, 0b0110, 1);
    probe!(wshr, 0b0110, 1);
    probe!(wadd_assign, 7, 3);
    probe!(wsub_assign, 7, 3; 5, 0);
    probe!(wmul_assign, 7, 3; 5, 0);
    probe!(wdiv_assign, 7, 3);
    probe!(wrem_assign, 7, 3);
    probe!(wand_assign, 0b1100, 0b1010);
    probe!(wor_assign, 0b1100, 0b1010);
    probe!(wxor_assign, 0b1100, 0b1010);
    probe!(wshl_assign, 0b0110, 1);
    probe!(wshr_assign, 0b0110, 1);
    probe!(seq, "1", "2"; "2", "2"; "3", "2");
    probe!(sne, "1", "2"; "2", "2"; "3", "2");
    probe!(slt, "1", "2"; "2", "2"; "3", "2");
    probe!(sgt, "1", "2"; "2", "2"; "3", "2");
    probe!(sle, "1", "2"; "2", "2"; "3", "2");
    probe!(sge, "1", "2"; "2", "2"; "3", "2");
    probe!(concat, "a", "b");
    probe_unary!(neg, 5);
    probe_unary!(fneg, 2.5);
    probe_unary!(not, 0b1100);
    probe_unary!(wneg, 5);
    probe_unary!(wnot, 0b1100);
    probe!(land, false, false; false, true; true, false; true, true);
    probe!(lor, false, false; false, true; true, false; true, true);
    probe_unary!(lnot, false);
    probe_unary!(lnot, true);
    probe_unary!(branch, false);
    probe_unary!(branch, true);
    probe_unary!(lnot_branch, false);
    probe_unary!(lnot_branch, true);
    probe_unary!(while_loop, false);
    probe_unary!(while_loop, true);
    probe!(guarded_wild, false, false; false, true; true, false; true, true);
    probe_unary!(guard, 0);
    probe_unary!(guard, 1);
    probe_unary!(guard, 2);
    for a in [0, 2] {
        let mut runs = 0;
        let arm = effect_guard(black_box(a), |x| {
            runs += 1;
            x > 1
        });
        print(format!("effect_guard {a} = {arm} after {runs} runs"));
    }
    probe_unary!(arm, 0);
    probe_unary!(arm, 1);
    probe_unary!(lnot_macro, None::<u8>);
    probe_unary!(lnot_macro, Some(1));
    probe!(assign_eq, 1, 2; 2, 2);
    probe!(assign_add, 7, 3);
    probe_unary!(assign_neg, 5);
}
