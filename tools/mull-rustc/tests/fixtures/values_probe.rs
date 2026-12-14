//! Prints `values.rs`'s results, as `operators_probe.rs` does.

use std::hint::black_box;
use std::io::Write;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use values::*;

fn print(line: String) {
    let mut stdout = std::io::stdout();
    writeln!(stdout, "{line}").unwrap();
    stdout.flush().unwrap();
}

macro_rules! probe {
    ($function:ident, $a:expr) => {
        print(format!(
            "{} = {:?}",
            stringify!($function),
            $function(black_box($a))
        ));
    };
}

#[test]
fn probe() {
    probe!(boolean, true);
    probe!(unsigned, 7);
    probe!(signed, 7);
    probe!(float, 7.5);
    probe!(text, "abc");
    probe!(string, "abc");
    probe!(option, 7);
    probe!(option_signed, 7);
    probe!(result, 7);
    probe!(vector, 7);
    probe!(set, 7);
    probe!(boxed, 7);
    probe!(nonzero_unsigned, 7);
    probe!(nonzero_signed, 7);
    probe!(array, 7);
    probe!(slice, &[7]);
    probe!(slice_mut, &mut [7]);
    probe!(reference, &7);
    probe!(reference_mut, &mut 7);
    probe!(pair, true);
    probe!(generic, &7u8);
    let mut log = vec![];
    unit(&mut log);
    print(format!("unit = {log:?}"));
    let mut future = pin!(asynchronous(black_box(7)));
    let Poll::Ready(value) = future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    else {
        panic!("asynchronous awaits nothing");
    };
    print(format!("asynchronous = {value:?}"));
    probe!(consume, Noisy);
    print(format!("new = {:?}", Counter::new(black_box(7)).0));
    print(format!("default = {:?}", Counter::default().0));
    // SAFETY: unsafe_function has no preconditions.
    print(format!("unsafe_function = {:?}", unsafe {
        unsafe_function(black_box(7))
    }));
    empty();
    print(format!("same = {:?}", same()));
}
