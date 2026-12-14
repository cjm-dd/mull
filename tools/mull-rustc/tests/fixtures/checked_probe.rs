//! Prints `checked.rs`'s results, as `operators_probe.rs` does.

use std::hint::black_box;
use std::io::Write;

fn print(line: String) {
    let mut stdout = std::io::stdout();
    writeln!(stdout, "{line}").unwrap();
    stdout.flush().unwrap();
}

#[test]
fn probe() {
    for (a, b) in [(7, 3), (i32::MAX, 1), (5, 0)] {
        print(format!(
            "sub {a:?} {b:?} = {:?}",
            checked::sub(black_box(a), black_box(b))
        ));
    }
    for (a, b) in [(7, 3), (i32::MAX, 1), (5, 0)] {
        print(format!(
            "mul {a:?} {b:?} = {:?}",
            checked::mul(black_box(a), black_box(b))
        ));
    }
}
