//! Prints `effects.rs`'s results, as `operators_probe.rs` does.

use std::hint::black_box;
use std::io::Write;

use effects::*;

fn print(line: String) {
    let mut stdout = std::io::stdout();
    writeln!(stdout, "{line}").unwrap();
    stdout.flush().unwrap();
}

#[test]
fn probe() {
    let mut values = vec![];
    print(format!("record = {:?}", record(black_box(&mut values))));
    print(format!("length = {:?}", length(black_box("abc"))));
    print(format!("assign = {:?}", assign(black_box(7))));
    print(format!("init = {:?}", init(black_box(7))));
    print(format!("init_call = {:?}", init_call(black_box("abc"))));
    print(format!("settings_a = {:?}", settings_a(black_box(7))));
    print(format!(
        "settings_name = {:?}",
        settings_name(black_box("x"))
    ));
    let base = Settings {
        a: 7,
        b: 8,
        name: "x".to_owned(),
    };
    print(format!("rename = {:?}", rename(black_box(base))));
    drops();
    print("drops".to_owned());
    dropping(Noisy);
}
