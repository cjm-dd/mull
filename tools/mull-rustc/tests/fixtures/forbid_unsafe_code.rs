//! A crate that forbids `unsafe_code` itself, which the runtime's constructor
//! must survive.

#![forbid(unsafe_code)]

pub fn double(value: i32) -> i32 {
    value * 2
}
