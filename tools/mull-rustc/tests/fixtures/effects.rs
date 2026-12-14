//! Calls, stores and struct literals, whose results `effects_probe.rs` prints.

use std::io::Write;

pub fn log(values: &mut Vec<u8>, value: u8) {
    values.push(value);
}

pub fn record(values: &mut Vec<u8>) -> usize {
    log(values, 1);
    values.len()
}

pub fn length(text: &str) -> usize {
    text.len()
}

pub fn assign(a: i32) -> i32 {
    let mut b = 0;
    b = a + 1;
    b
}

pub fn init(a: i32) -> i32 {
    let b = a * 2;
    b
}

pub fn init_call(a: &str) -> usize {
    let n = a.len();
    n
}

#[derive(Debug, Default)]
pub struct Settings {
    pub a: u8,
    pub b: u8,
    pub name: String,
}

pub fn settings_a(a: u8) -> Settings {
    Settings {
        a,
        ..Default::default()
    }
}

pub fn settings_name(text: &str) -> Settings {
    Settings {
        name: text.to_owned(),
        ..Default::default()
    }
}

/// The source still uses `base.name`, so only `a` is deleted.
pub fn rename(base: Settings) -> (Settings, String) {
    let renamed = Settings {
        name: "y".to_owned(),
        a: 1,
        ..base
    };
    (renamed, base.name)
}

/// Prints when dropped, so that a mutant shows it drops a value once.
pub struct Noisy;

impl Drop for Noisy {
    fn drop(&mut self) {
        writeln!(std::io::stdout(), "dropped").unwrap();
    }
}

pub fn consume(_noisy: Noisy) {}

pub fn drops() {
    let noisy = Noisy;
    consume(noisy);
}

/// Removing `drop` only moves the drop to the end of the scope.
pub fn dropping(noisy: Noisy) {
    drop(noisy);
}
