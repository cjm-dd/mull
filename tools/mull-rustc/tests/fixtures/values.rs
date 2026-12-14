//! One function per return type, whose results `values_probe.rs` prints.

use std::collections::HashSet;
use std::io::Write;
use std::num::{NonZero, NonZeroU8};

pub fn boolean(a: bool) -> bool {
    a
}

pub fn unsigned(a: u8) -> u8 {
    a
}

pub fn signed(a: i8) -> i8 {
    a
}

pub fn float(a: f64) -> f64 {
    a
}

pub fn text(a: &str) -> &str {
    a
}

pub fn string(a: &str) -> String {
    a.to_owned()
}

pub fn option(a: u8) -> Option<u8> {
    Some(a)
}

pub fn option_signed(a: i8) -> Option<i8> {
    Some(a)
}

pub fn result(a: u8) -> Result<u8, String> {
    Ok(a)
}

pub fn vector(a: u8) -> Vec<u8> {
    vec![a]
}

pub fn set(a: u8) -> HashSet<u8> {
    HashSet::from([a])
}

pub fn boxed(a: u8) -> Box<u8> {
    Box::new(a)
}

pub fn nonzero_unsigned(a: u8) -> NonZeroU8 {
    NonZeroU8::new(a).unwrap()
}

pub fn nonzero_signed(a: i8) -> NonZero<i8> {
    NonZero::new(a).unwrap()
}

pub fn array(a: u8) -> [u8; 2] {
    [a, a]
}

pub fn slice(a: &[u8]) -> &[u8] {
    a
}

pub fn slice_mut(a: &mut [u8]) -> &mut [u8] {
    a
}

pub fn reference(a: &u8) -> &u8 {
    a
}

pub fn reference_mut(a: &mut u8) -> &mut u8 {
    a
}

pub fn pair(a: bool) -> (bool, u8) {
    (a, 2)
}

pub fn generic<T: Default + Clone>(a: &T) -> T {
    a.clone()
}

pub fn unit(log: &mut Vec<u8>) {
    log.push(1);
}

pub async fn asynchronous(a: u8) -> u8 {
    a
}

/// Prints when dropped, so that a mutant shows it drops its arguments once.
pub struct Noisy;

impl Drop for Noisy {
    fn drop(&mut self) {
        writeln!(std::io::stdout(), "dropped").unwrap();
    }
}

pub fn consume(_noisy: Noisy) -> u8 {
    5
}

// The code cargo-mutants leaves alone, and a value equal to the body.
#[derive(PartialEq)]
pub struct Derived(pub u8);

pub struct Counter(pub u8);

impl Counter {
    pub fn new(a: u8) -> Self {
        let add = |b: u8| a + b;
        Counter(add(1))
    }
}

impl Default for Counter {
    fn default() -> Self {
        Counter(std::hint::black_box(1) + 1)
    }
}

///
/// # Safety
///
/// None needed.
pub unsafe fn unsafe_function(a: u8) -> u8 {
    let add = |b: u8| a + b;
    add(3)
}

pub fn empty() {}

pub fn same() -> bool {
    true
}
