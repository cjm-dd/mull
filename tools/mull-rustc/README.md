# mull-rustc

`mull-rustc` is a rustc driver that compiles Mull mutants into the Rust crates
it builds. Each crate builds once with every mutant behind a run-time switch.
`mull-runner` then runs a test binary once per mutant and turns that mutant on
by setting the environment variable named by its identifier, as it does for
C and C++.

The driver adds a small runtime to each crate it mutates, which reads the
environment once. The driver lists every mutant's encoding in the crate's
`.mull_mutants` section, where `mull-runner` finds it. It also lists the
function each mutant is in, as `<identifier> in <function>`, in
`.mull_rust_functions`. Mutant
identifiers and replacements use the same format as the C and C++ frontends.
[`MUTATORS.md`](MUTATORS.md) lists the mutators.

## Building

The driver links the compiler's own crates, which only the rustc release they
come from can load. [`rust-toolchain.toml`](rust-toolchain.toml) pins that
release, the one in `rust/Cargo.toml`, with rustup's `rustc-dev` component.
`.cargo/config.toml` sets `RUSTC_BOOTSTRAP` for the driver's own build. It is
the only way to use `#![feature(rustc_private)]` with a stable release. It
doesn't apply to the crates the driver mutates.

```sh
cd tools/mull-rustc
cargo build --release
cargo test
```

The tests build small crates with the driver and run their tests once per
mutant without `mull-runner`. `tests/runner.rs` also runs `mull-runner` on
them when `MULL_RUNNER` names one built from this checkout:

```sh
bazel build //rust/mull-tools:mull-runner
MULL_RUNNER=$PWD/../../bazel-bin/rust/mull-tools/mull-runner cargo test
```

Without `MULL_RUNNER`, `tests/runner.rs` passes without running `mull-runner`.

## Using it with Cargo

Build the tests with the driver as Cargo's `RUSTC_WORKSPACE_WRAPPER` and the
toolchain the driver was built with. Cargo runs the wrapper for the
workspace's own crates only. Dependencies therefore build without mutants. Build
scripts, proc macros and `no_std` crates are never mutated.

```sh
RUSTC_WORKSPACE_WRAPPER=/path/to/mull-rustc cargo +1.99.1 test --no-run
mull-runner target/debug/deps/my_crate-0123456789abcdef
```

Run `mull-runner` from the workspace root. Mutants name their sources by
paths relative to it. The runtime tells `mull-runner` which mutants the test
reaches, in every process the test starts. `mull-runner` skips the mutants
that the test doesn't reach, or reports them as not covered with
`--include-not-covered`. Rust tests need no `-C instrument-coverage` for that.
A mutant whose test passes without running its code is reported as not
covered, with or without `--include-not-covered`. Crates from a driver that
predates the trace record nothing. `mull-runner` then warns and runs every
Rust mutant.

## Using it with other build systems

A build system that runs the driver in place of rustc passes `--mull-mutate`
to each crate to mutate. The driver mutates only sources with paths relative
to its working directory, which leaves out the standard library and anything
named by an absolute path. `--mull-exclude-prefix=<path>` leaves out the
sources under a relative path as well, such as Bazel's `external`. The driver
expands `@file` arguments to find both flags.

## Limitations

The driver supports Linux only. Its runtime keeps the mutant lists in ELF
sections and sets its state from `.init_array`. The driver doesn't mutate code
evaluated at compile time, such as `const fn` bodies and `const` initializers.
No run-time switch can select a mutant there.
