# Mutation points of the Mull Rust driver

The driver builds the Rust counterparts of Mull's C++ mutators and the
mutants that `cargo-mutants` 27.1 builds, except those under
[Not mutated](#not-mutated). The sources compared are
`cargo-mutants`' `src/visit.rs` and `src/fnvalue.rs` and Mull's `lib/Mutators`
and `rust/mull-filters/src/mutator_groups.rs`. In the tables, **C** marks a
`cargo-mutants` mutation and **M** a Mull one.

## Binary operators

Primitive operands lower to MIR `BinaryOp`. Other operands lower to a call of
the operator's trait method (`PartialEq::eq`, `Add::add`,
`AddAssign::add_assign` and so on). Both forms get every replacement below. A
trait-method replacement exists only when the replacement trait is implemented
for the same operand types with the same output.

| Operator | Replacements | Origin |
| --- | --- | --- |
| `==` | `!=` | C, M |
| `!=` | `==` | C, M |
| `<` | `>=` (M), `<=` (C, M), `==` (C), `>` (C) | C, M |
| `>` | `<=` (M), `>=` (C, M), `==` (C), `<` (C) | C, M |
| `<=` | `>` (C, M), `<` (M) | C, M |
| `>=` | `<` (C, M), `>` (M) | C, M |
| `+` | `-` (C, M), `*` (C) | C, M |
| `-` | `+` (C, M), `/` (C) | C, M |
| `*` | `/` (C, M), `+` (C) | C, M |
| `/` | `*` (C, M), `%` (C) | C, M |
| `%` | `/` (C, M), `+` (C) | C, M |
| `&` | `\|` (C, M), `^` (C) | C, M |
| `\|` | `&` (C, M), `^` (C) | C, M |
| `^` | `\|` (C, M), `&` (C) | C, M |
| `<<`, `>>` | each other | C, M |
| `+=` | `-=` (C, M), `*=` (C) | C, M |
| `-=` | `+=` (C, M), `/=` (C) | C, M |
| `*=` | `/=` (C, M), `+=` (C) | C, M |
| `/=` | `*=` (C, M), `%=` (C) | C, M |
| `%=` | `/=` (C, M), `+=` (C) | C, M |
| `&=` | `\|=` (C, M) | C, M |
| `\|=` | `&=` (C, M) | C, M |
| `^=` | `\|=` (C, M), `&=` (C) | C, M |
| `<<=`, `>>=` | each other | C, M |

## Logical operators

| Point | Replacement | Origin |
| --- | --- | --- |
| `a && b` | `a \|\| b` | C |
| `a \|\| b` | `a && b` | C |

## Unary operators

| Point | Replacement | Origin |
| --- | --- | --- |
| `!x` on `bool` | `x` | C, M (`remove_negation`) |
| `!x` on integers | `x` | C, M (`bitwise_not_to_noop`) |
| `-x` | `x` | C, M (`minus_to_noop`) |
| overloaded `!x`, `-x` | `x`, when the output type is the operand's | C |

## Conditions

| Point | Replacement | Origin |
| --- | --- | --- |
| `if c`, `while c` | `if !c`, `while !c` | M (`negate_mutator`) |

## Match expressions

| Point | Replacement | Origin |
| --- | --- | --- |
| arm without a guard, when an unguarded `_` arm exists | arm deleted | C |
| guard `if g` | `if true`, `if false` | C |

## Function bodies

The driver replaces a body with each value `cargo-mutants` derives from the
return type, if the value has the body's type. `v` ranges over the element
type's values. The body of an `async fn` is replaced with values of its output
type.

| Return type | Replacements |
| --- | --- |
| `()` | `()` |
| `bool` | `true`, `false` |
| integers | `0`, `1`, and `-1` if signed |
| floats | `0.0`, `1.0`, `-1.0` |
| `NonZero` | `1.try_into().unwrap()`, and `(-1).try_into().unwrap()` if signed |
| `&str` | `""`, `"xyzzy"` |
| `String` | empty, `"xyzzy"` |
| `Option` | `None`, `Some(v)` |
| `Result` | `Ok(v)` |
| `Vec` | empty, `vec![v]` |
| tuples | the product of their elements' values |
| arrays of a `Copy` type | `[v; N]` |
| `&[T]`, `&mut [T]` | `Vec::leak(Vec::new())`, `Vec::leak(vec![v])` |
| other `&T`, `&mut T` | `Box::leak(Box::new(v))` |
| one-argument containers and collections | empty, `from(v)`, `from_iter([v])` |
| maps | empty, `from_iter([(k, v)])` |
| anything else | `Default::default()` |

As `cargo-mutants` does, the driver skips empty bodies and a replacement equal
to the body.

## Struct literals

| Point | Replacement | Origin |
| --- | --- | --- |
| field of a literal with `..base` | field deleted, so it comes from `base` | C |

A field whose type isn't `Copy` is deleted only when `base` is a temporary,
such as `Default::default()`. Taking the field from a variable would move it out
of a value the source may still use.

## Calls and assignments

| Point | Replacement | Origin |
| --- | --- | --- |
| call to a function returning `()` | call removed | M (`remove_void_call`) |
| call returning an integer or float | `42` | M (`replace_scalar_call`) |
| `a = b` with numeric `a` | `a = 42` | M (`assign_const`) |
| `let a: T = b` with numeric `T` | `let a: T = 42` | M (`init_const`) |

Calls of `drop`, `forget` and unsafe functions are never removed or replaced.
Removing `drop(x)` only moves the drop to the end of the scope. Removing the
others could drop a value the code gives away or leave memory uninitialized.

## Skipped code

As `cargo-mutants` does, the driver builds no mutants in test code, an
`unsafe fn`, an associated function named `new` or an `impl Default`, nor in
anything inside them, such as a closure. It also skips naked functions, whose
bodies may hold only inline assembly.

## Not mutated

- Mull's `++` and `--` mutators: Rust has no such operators. The binary
  operator mutators cover `+= 1`.
- `const fn` bodies, `const` and `static` initializers and const generic
  arguments (such as `8 << 20` in a `const`). `cargo-mutants` mutates them.
  They are evaluated at compile time, where no run-time switch can select a
  mutant.
- `impl Trait` return values of another type, such as `iter::empty()` for
  `-> impl Iterator`: type checking has fixed the hidden type before the driver
  sees the body. Values of the hidden type are still generated.
- `cargo-mutants`' unviable mutants, which fail to build. The driver builds only
  mutants that type-check.
- Code marked `#[mutants::skip]`, which `cargo-mutants` skips. The attribute's
  macro removes itself before the driver sees the code. Use `excludePaths`
  instead.
