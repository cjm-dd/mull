//! Which operators are mutated, into what, and how mull-runner names a mutant.

use rustc_hir::BinOpKind;
use rustc_middle::mir::BinOp;
use rustc_middle::ty::Ty;

/// One way to mutate an operator, named like Mull's C++ mutators.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Mutator {
    pub(crate) name: &'static str,
    /// The source text the mutant has in place of the operator.
    pub(crate) replacement: &'static str,
    pub(crate) op: BinOp,
}

/// Operand types an operator's mutations are defined for.
#[derive(Clone, Copy)]
enum Operands {
    Numbers,
    Bits,
    Integers,
    Comparable,
}

impl Operands {
    fn accepts(self, ty: Ty<'_>) -> bool {
        match self {
            Operands::Numbers => ty.is_integral() || ty.is_floating_point(),
            Operands::Bits => ty.is_integral() || ty.is_bool(),
            Operands::Integers => ty.is_integral(),
            Operands::Comparable => {
                ty.is_integral() || ty.is_floating_point() || ty.is_bool() || ty.is_char()
            }
        }
    }
}

/// A struct literal, which unlike a `const fn` call is promoted to `'static`.
macro_rules! mutator {
    ($name:literal, $replacement:literal, $op:ident) => {
        Mutator {
            name: $name,
            replacement: $replacement,
            op: $op,
        }
    };
}

/// The mutations of a binary operator on operands of type `ty`, or of a
/// compound assignment when `assign` is set: the union of cargo-mutants' and
/// Mull's replacements.
/// For an overloaded operator, `ty` is None and every mutator is returned:
/// whether its trait method applies is the caller's to check.
pub(crate) fn mutators(op: BinOpKind, assign: bool, ty: Option<Ty<'_>>) -> &'static [Mutator] {
    use BinOp::*;
    let (operands, plain, assigning): (Operands, &'static [Mutator], &'static [Mutator]) = match op
    {
        BinOpKind::Add => (
            Operands::Numbers,
            &[
                mutator!("rust_add_to_sub", "-", Sub),
                mutator!("rust_add_to_mul", "*", Mul),
            ],
            &[
                mutator!("rust_add_assign_to_sub_assign", "-=", Sub),
                mutator!("rust_add_assign_to_mul_assign", "*=", Mul),
            ],
        ),
        BinOpKind::Sub => (
            Operands::Numbers,
            &[
                mutator!("rust_sub_to_add", "+", Add),
                mutator!("rust_sub_to_div", "/", Div),
            ],
            &[
                mutator!("rust_sub_assign_to_add_assign", "+=", Add),
                mutator!("rust_sub_assign_to_div_assign", "/=", Div),
            ],
        ),
        BinOpKind::Mul => (
            Operands::Numbers,
            &[
                mutator!("rust_mul_to_div", "/", Div),
                mutator!("rust_mul_to_add", "+", Add),
            ],
            &[
                mutator!("rust_mul_assign_to_div_assign", "/=", Div),
                mutator!("rust_mul_assign_to_add_assign", "+=", Add),
            ],
        ),
        BinOpKind::Div => (
            Operands::Numbers,
            &[
                mutator!("rust_div_to_mul", "*", Mul),
                mutator!("rust_div_to_rem", "%", Rem),
            ],
            &[
                mutator!("rust_div_assign_to_mul_assign", "*=", Mul),
                mutator!("rust_div_assign_to_rem_assign", "%=", Rem),
            ],
        ),
        BinOpKind::Rem => (
            Operands::Numbers,
            &[
                mutator!("rust_rem_to_div", "/", Div),
                mutator!("rust_rem_to_add", "+", Add),
            ],
            &[
                mutator!("rust_rem_assign_to_div_assign", "/=", Div),
                mutator!("rust_rem_assign_to_add_assign", "+=", Add),
            ],
        ),
        BinOpKind::BitAnd => (
            Operands::Bits,
            &[
                mutator!("rust_and_to_or", "|", BitOr),
                mutator!("rust_and_to_xor", "^", BitXor),
            ],
            &[mutator!("rust_and_assign_to_or_assign", "|=", BitOr)],
        ),
        BinOpKind::BitOr => (
            Operands::Bits,
            &[
                mutator!("rust_or_to_and", "&", BitAnd),
                mutator!("rust_or_to_xor", "^", BitXor),
            ],
            &[mutator!("rust_or_assign_to_and_assign", "&=", BitAnd)],
        ),
        BinOpKind::BitXor => (
            Operands::Bits,
            &[
                mutator!("rust_xor_to_or", "|", BitOr),
                mutator!("rust_xor_to_and", "&", BitAnd),
            ],
            &[
                mutator!("rust_xor_assign_to_or_assign", "|=", BitOr),
                mutator!("rust_xor_assign_to_and_assign", "&=", BitAnd),
            ],
        ),
        // MIR shifts wrap the offset, so swapping them cannot overflow.
        BinOpKind::Shl => (
            Operands::Integers,
            &[mutator!("rust_lshift_to_rshift", ">>", Shr)],
            &[mutator!("rust_lshift_assign_to_rshift_assign", ">>=", Shr)],
        ),
        BinOpKind::Shr => (
            Operands::Integers,
            &[mutator!("rust_rshift_to_lshift", "<<", Shl)],
            &[mutator!("rust_rshift_assign_to_lshift_assign", "<<=", Shl)],
        ),
        BinOpKind::Eq => (
            Operands::Comparable,
            &[mutator!("rust_eq_to_ne", "!=", Ne)],
            &[],
        ),
        BinOpKind::Ne => (
            Operands::Comparable,
            &[mutator!("rust_ne_to_eq", "==", Eq)],
            &[],
        ),
        BinOpKind::Lt => (
            Operands::Comparable,
            &[
                mutator!("rust_lt_to_ge", ">=", Ge),
                mutator!("rust_lt_to_le", "<=", Le),
                mutator!("rust_lt_to_eq", "==", Eq),
                mutator!("rust_lt_to_gt", ">", Gt),
            ],
            &[],
        ),
        BinOpKind::Gt => (
            Operands::Comparable,
            &[
                mutator!("rust_gt_to_le", "<=", Le),
                mutator!("rust_gt_to_ge", ">=", Ge),
                mutator!("rust_gt_to_eq", "==", Eq),
                mutator!("rust_gt_to_lt", "<", Lt),
            ],
            &[],
        ),
        BinOpKind::Le => (
            Operands::Comparable,
            &[
                mutator!("rust_le_to_gt", ">", Gt),
                mutator!("rust_le_to_lt", "<", Lt),
            ],
            &[],
        ),
        BinOpKind::Ge => (
            Operands::Comparable,
            &[
                mutator!("rust_ge_to_lt", "<", Lt),
                mutator!("rust_ge_to_gt", ">", Gt),
            ],
            &[],
        ),
        // Short-circuiting operators are control flow in MIR; `thir.rs`
        // mutates them.
        BinOpKind::And | BinOpKind::Or => return &[],
    };
    if ty.is_some_and(|ty| !operands.accepts(ty)) {
        return &[];
    }
    if assign {
        assigning
    } else {
        plain
    }
}

/// Whether the MIR operator `mir` computes the source operator `op`. Overflow
/// checks compute `+`, `-` and `*` with the `WithOverflow` forms.
pub(crate) fn computes(mir: BinOp, op: BinOpKind) -> bool {
    use BinOp::*;
    matches!(
        (unchecked(mir), op),
        (Add, BinOpKind::Add)
            | (Sub, BinOpKind::Sub)
            | (Mul, BinOpKind::Mul)
            | (Div, BinOpKind::Div)
            | (Rem, BinOpKind::Rem)
            | (BitXor, BinOpKind::BitXor)
            | (BitAnd, BinOpKind::BitAnd)
            | (BitOr, BinOpKind::BitOr)
            | (Shl, BinOpKind::Shl)
            | (Shr, BinOpKind::Shr)
            | (Eq, BinOpKind::Eq)
            | (Lt, BinOpKind::Lt)
            | (Le, BinOpKind::Le)
            | (Ne, BinOpKind::Ne)
            | (Ge, BinOpKind::Ge)
            | (Gt, BinOpKind::Gt)
    )
}

fn unchecked(op: BinOp) -> BinOp {
    use BinOp::*;
    match op {
        AddWithOverflow => Add,
        SubWithOverflow => Sub,
        MulWithOverflow => Mul,
        other => other,
    }
}

/// How a mutant computes its replacement operator.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Computation {
    /// The operator, in place of the original.
    Plain(BinOp),
    /// The original was a `WithOverflow` form, whose `(value, overflowed)`
    /// result its check reads: this one's.
    Checked(BinOp),
    /// The original was a `WithOverflow` form and the replacement has none:
    /// the operator's value, paired with `false`.
    Unchecked(BinOp),
}

impl Computation {
    pub(crate) fn op(self) -> BinOp {
        match self {
            Computation::Plain(op) | Computation::Checked(op) | Computation::Unchecked(op) => op,
        }
    }
}

pub(crate) fn computation(mir: BinOp, mutator: &Mutator) -> Computation {
    use BinOp::*;
    if !matches!(mir, AddWithOverflow | SubWithOverflow | MulWithOverflow) {
        return Computation::Plain(mutator.op);
    }
    match mutator.op {
        Add => Computation::Checked(AddWithOverflow),
        Sub => Computation::Checked(SubWithOverflow),
        Mul => Computation::Checked(MulWithOverflow),
        other => Computation::Unchecked(other),
    }
}

/// Whether the mutant needs the checks MIR building emits before an integer
/// division: the original was no division, so nothing checked its divisor.
pub(crate) fn needs_division_checks(mir: BinOp, mutator: &Mutator, ty: Ty<'_>) -> bool {
    use BinOp::*;
    ty.is_integral() && matches!(mutator.op, Div | Rem) && !matches!(unchecked(mir), Div | Rem)
}

/// A mutant's location: a source path and 1-based line and column of its first
/// and one past its last byte, as Mull records C++ mutants.
#[derive(Clone)]
pub(crate) struct Location {
    pub(crate) file: String,
    pub(crate) begin: (usize, usize),
    pub(crate) end: (usize, usize),
}

/// mull-runner's identifier for a mutant. It enables the mutant by setting the
/// environment variable of this name to `1`.
pub(crate) fn identifier(name: &str, location: &Location) -> String {
    format!(
        "{}:{}:{}:{}:{}:{}",
        name, location.file, location.begin.0, location.begin.1, location.end.0, location.end.1,
    )
}

/// Separates a mutant's identifier from its replacement in its encoding. The
/// file path and the replacement can contain `:` but not this control
/// character.
const SEPARATOR: char = '\x1f';

/// The `.mull_mutants` entry mull-runner reads: the identifier and the
/// replacement text.
pub(crate) fn encoding(name: &str, replacement: &str, location: &Location) -> String {
    format!("{}{SEPARATOR}{replacement}", identifier(name, location))
}

/// The identifier `encoding` begins with.
pub(crate) fn identifier_of(encoding: &str) -> &str {
    encoding
        .split_once(SEPARATOR)
        .map_or(encoding, |(identifier, _)| identifier)
}

/// The mutator deleting a unary operator on operands of type `ty`, as Mull's
/// `minus_to_noop` and `bitwise_not_to_noop` do. `!` on `bool` is mutated in
/// THIR, because MIR building folds it into conditions.
pub(crate) fn unary_mutator(op: rustc_hir::UnOp, ty: Option<Ty<'_>>) -> Option<&'static str> {
    match op {
        rustc_hir::UnOp::Neg if ty.is_none_or(|ty| ty.is_integral() || ty.is_floating_point()) => {
            Some("rust_minus_to_noop")
        }
        rustc_hir::UnOp::Not if ty.is_none_or(|ty| ty.is_integral()) => {
            Some("rust_bitwise_not_to_noop")
        }
        _ => None,
    }
}

/// FNV-1a, which the runtime in `inject.rs` computes for each enabled mutant.
pub(crate) fn hash(identifier: &str) -> u64 {
    identifier
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
}

/// The MIR operator for a source operator.
pub(crate) fn mir_op(op: BinOpKind) -> Option<BinOp> {
    use BinOp::*;
    Some(match op {
        BinOpKind::Add => Add,
        BinOpKind::Sub => Sub,
        BinOpKind::Mul => Mul,
        BinOpKind::Div => Div,
        BinOpKind::Rem => Rem,
        BinOpKind::BitXor => BitXor,
        BinOpKind::BitAnd => BitAnd,
        BinOpKind::BitOr => BitOr,
        BinOpKind::Shl => Shl,
        BinOpKind::Shr => Shr,
        BinOpKind::Eq => Eq,
        BinOpKind::Lt => Lt,
        BinOpKind::Le => Le,
        BinOpKind::Ne => Ne,
        BinOpKind::Ge => Ge,
        BinOpKind::Gt => Gt,
        BinOpKind::And | BinOpKind::Or => return None,
    })
}
