//! A crate that `tests/unsafe_lints.rs` builds at each lint level
//! `unsafe_code` can have, which the runtime's constructor must survive.

pub fn double(value: i32) -> i32 {
    value * 2
}
