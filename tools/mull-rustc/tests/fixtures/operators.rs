//! One function per operator, which `operators_probe.rs` prints the results of.
//! The `w` and `s` functions use the operators of `Wrapping` and `String`.

use std::num::Wrapping;

pub fn add(a: i32, b: i32) -> i32 {
    a + b
}

pub fn sub(a: i32, b: i32) -> i32 {
    a - b
}

pub fn mul(a: i32, b: i32) -> i32 {
    a * b
}

pub fn div(a: i32, b: i32) -> i32 {
    a / b
}

pub fn rem(a: i32, b: i32) -> i32 {
    a % b
}

pub fn fmul(a: f64, b: f64) -> f64 {
    a * b
}

pub fn and(a: u8, b: u8) -> u8 {
    a & b
}

pub fn or(a: u8, b: u8) -> u8 {
    a | b
}

pub fn xor(a: u8, b: u8) -> u8 {
    a ^ b
}

pub fn shl(a: u8, b: u32) -> u8 {
    a << b
}

pub fn shr(a: u8, b: u32) -> u8 {
    a >> b
}

pub fn eq(a: i32, b: i32) -> bool {
    a == b
}

pub fn ne(a: i32, b: i32) -> bool {
    a != b
}

pub fn lt(a: i32, b: i32) -> bool {
    a < b
}

pub fn gt(a: i32, b: i32) -> bool {
    a > b
}

pub fn le(a: i32, b: i32) -> bool {
    a <= b
}

pub fn ge(a: i32, b: i32) -> bool {
    a >= b
}

pub fn add_assign(mut a: i32, b: i32) -> i32 {
    a += b;
    a
}

pub fn sub_assign(mut a: i32, b: i32) -> i32 {
    a -= b;
    a
}

pub fn mul_assign(mut a: i32, b: i32) -> i32 {
    a *= b;
    a
}

pub fn div_assign(mut a: i32, b: i32) -> i32 {
    a /= b;
    a
}

pub fn rem_assign(mut a: i32, b: i32) -> i32 {
    a %= b;
    a
}

pub fn and_assign(mut a: u8, b: u8) -> u8 {
    a &= b;
    a
}

pub fn or_assign(mut a: u8, b: u8) -> u8 {
    a |= b;
    a
}

pub fn xor_assign(mut a: u8, b: u8) -> u8 {
    a ^= b;
    a
}

pub fn shl_assign(mut a: u8, b: u32) -> u8 {
    a <<= b;
    a
}

pub fn shr_assign(mut a: u8, b: u32) -> u8 {
    a >>= b;
    a
}

pub fn wadd(a: i32, b: i32) -> i32 {
    (Wrapping(a) + Wrapping(b)).0
}

pub fn wsub(a: i32, b: i32) -> i32 {
    (Wrapping(a) - Wrapping(b)).0
}

pub fn wmul(a: i32, b: i32) -> i32 {
    (Wrapping(a) * Wrapping(b)).0
}

pub fn wdiv(a: i32, b: i32) -> i32 {
    (Wrapping(a) / Wrapping(b)).0
}

pub fn wrem(a: i32, b: i32) -> i32 {
    (Wrapping(a) % Wrapping(b)).0
}

pub fn wand(a: u8, b: u8) -> u8 {
    (Wrapping(a) & Wrapping(b)).0
}

pub fn wor(a: u8, b: u8) -> u8 {
    (Wrapping(a) | Wrapping(b)).0
}

pub fn wxor(a: u8, b: u8) -> u8 {
    (Wrapping(a) ^ Wrapping(b)).0
}

pub fn wshl(a: u8, b: usize) -> u8 {
    (Wrapping(a) << b).0
}

pub fn wshr(a: u8, b: usize) -> u8 {
    (Wrapping(a) >> b).0
}

pub fn wadd_assign(a: i32, b: i32) -> i32 {
    let mut w = Wrapping(a);
    w += Wrapping(b);
    w.0
}

pub fn wsub_assign(a: i32, b: i32) -> i32 {
    let mut w = Wrapping(a);
    w -= Wrapping(b);
    w.0
}

pub fn wmul_assign(a: i32, b: i32) -> i32 {
    let mut w = Wrapping(a);
    w *= Wrapping(b);
    w.0
}

pub fn wdiv_assign(a: i32, b: i32) -> i32 {
    let mut w = Wrapping(a);
    w /= Wrapping(b);
    w.0
}

pub fn wrem_assign(a: i32, b: i32) -> i32 {
    let mut w = Wrapping(a);
    w %= Wrapping(b);
    w.0
}

pub fn wand_assign(a: u8, b: u8) -> u8 {
    let mut w = Wrapping(a);
    w &= Wrapping(b);
    w.0
}

pub fn wor_assign(a: u8, b: u8) -> u8 {
    let mut w = Wrapping(a);
    w |= Wrapping(b);
    w.0
}

pub fn wxor_assign(a: u8, b: u8) -> u8 {
    let mut w = Wrapping(a);
    w ^= Wrapping(b);
    w.0
}

pub fn wshl_assign(a: u8, b: usize) -> u8 {
    let mut w = Wrapping(a);
    w <<= b;
    w.0
}

pub fn wshr_assign(a: u8, b: usize) -> u8 {
    let mut w = Wrapping(a);
    w >>= b;
    w.0
}

pub fn seq(a: &str, b: &str) -> bool {
    a.to_owned() == b.to_owned()
}

pub fn sne(a: &str, b: &str) -> bool {
    a.to_owned() != b.to_owned()
}

pub fn slt(a: &str, b: &str) -> bool {
    a.to_owned() < b.to_owned()
}

pub fn sgt(a: &str, b: &str) -> bool {
    a.to_owned() > b.to_owned()
}

pub fn sle(a: &str, b: &str) -> bool {
    a.to_owned() <= b.to_owned()
}

pub fn sge(a: &str, b: &str) -> bool {
    a.to_owned() >= b.to_owned()
}

/// `String` has no `Sub` or `Mul`, so `+` has no mutants.
pub fn concat(a: &str, b: &str) -> String {
    a.to_owned() + b
}

pub fn neg(a: i32) -> i32 {
    -a
}

pub fn fneg(a: f64) -> f64 {
    -a
}

pub fn not(a: u8) -> u8 {
    !a
}

pub fn wneg(a: i32) -> i32 {
    (-Wrapping(a)).0
}

pub fn wnot(a: u8) -> u8 {
    (!Wrapping(a)).0
}

pub fn land(a: bool, b: bool) -> bool {
    a && b
}

pub fn lor(a: bool, b: bool) -> bool {
    a || b
}

pub fn lnot(a: bool) -> bool {
    !a
}

pub fn branch(a: bool) -> u8 {
    if a {
        1
    } else {
        2
    }
}

pub fn lnot_branch(a: bool) -> u8 {
    if !a {
        1
    } else {
        2
    }
}

pub fn guard(a: u8) -> u8 {
    match a {
        x if x > 1 => 1,
        _ => 2,
    }
}

#[allow(clippy::never_loop)]
pub fn while_loop(a: bool) -> u8 {
    while a {
        return 1;
    }
    2
}

// The probe's `guard` counts its calls. A guard mutant is constant and skips them.
pub fn effect_guard(a: u8, mut guard: impl FnMut(u8) -> bool) -> u8 {
    match a {
        x if guard(x) => 1,
        _ => 2,
    }
}

// A guarded `_` is not a catch-all, so no arm is deleted.
pub fn guarded_wild(a: bool, b: bool) -> u8 {
    match a {
        true => 1,
        _ if b => 2,
        false => 3,
    }
}

pub fn arm(a: u8) -> u8 {
    match a {
        0 => 10,
        _ => 12,
    }
}

pub fn lnot_macro(a: Option<u8>) -> bool {
    !matches!(a, Some(_))
}

// Assignments to an existing place, which MIR stores the operator's result into
// with the assignment's span.
#[allow(clippy::needless_late_init)]
pub fn assign_eq(a: i32, b: i32) -> bool {
    let equal;
    equal = a == b;
    equal
}

#[allow(clippy::needless_late_init)]
pub fn assign_add(a: i32, b: i32) -> i32 {
    let sum;
    sum = a + b;
    sum
}

#[allow(clippy::needless_late_init)]
pub fn assign_neg(a: i32) -> i32 {
    let negated;
    negated = -a;
    negated
}
