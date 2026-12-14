//! Builds the fixtures with the driver and runs their probes against each
//! mutant, as `mull-runner` would.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use object::{Object, ObjectSection};

pub const DRIVER: &str = env!("CARGO_BIN_EXE_mull-rustc");

/// The directory the fixtures build in, so that the driver sees their paths as
/// relative and mutates them.
pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// A new, empty directory for one test's outputs.
pub fn scratch(name: &str) -> PathBuf {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "{name}-{}-{}",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

/// A command running the driver in the fixtures' directory. The fixtures build
/// as stable Rust would build them, without the driver's own `RUSTC_BOOTSTRAP`.
pub fn driver() -> Command {
    let mut command = Command::new(DRIVER);
    command
        .current_dir(fixtures())
        .env_remove("RUSTC_BOOTSTRAP")
        .args(["--edition", "2024"]);
    command
}

fn check(mut command: Command) {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{command:?} failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Builds the library `source` with mutants into `out`. Returns the `--extern`
/// flag that links it. Overflow checks are off, as in a release build, unless
/// `flags` turn them on.
pub fn library(out: &Path, source: &str, flags: &[&str]) -> String {
    let name = Path::new(source).file_stem().unwrap().to_str().unwrap();
    named_library(out, source, name, flags)
}

/// Builds the library `source` as the crate `name`, as `library` does.
pub fn named_library(out: &Path, source: &str, name: &str, flags: &[&str]) -> String {
    let rlib = out.join(format!("lib{name}.rlib"));
    let mut command = driver();
    command
        .args([
            "--mull-mutate",
            "--crate-type",
            "lib",
            "-Coverflow-checks=off",
        ])
        .arg(format!("--crate-name={name}"))
        .args([source, "-o"])
        .arg(&rlib)
        .args(flags);
    check(command);
    format!("--extern={name}={}", rlib.display())
}

/// Builds the test `source` with mutants into `out`, linking `externs`.
pub fn test(out: &Path, source: &str, externs: &[String], flags: &[&str]) -> PathBuf {
    let name = Path::new(source).file_stem().unwrap().to_str().unwrap();
    let binary = out.join(name);
    let mut command = driver();
    command
        .args(["--mull-mutate", "--test", source, "-o"])
        .arg(&binary)
        .args(externs)
        .args(flags);
    check(command);
    binary
}

/// A mutant the driver built: its identifier, its replacement and the
/// identifier's parts.
#[derive(Clone, Debug)]
pub struct Mutant {
    pub identifier: String,
    pub replacement: String,
    pub mutator: String,
    pub file: String,
    pub line: usize,
}

/// The mutants a binary lists in `.mull_mutants`, as `mull-runner` reads them.
pub fn mutants(binary: &Path) -> Vec<Mutant> {
    section(binary, ".mull_mutants")
        .into_iter()
        .map(|encoding| {
            let (identifier, replacement) = encoding
                .split_once('\x1f')
                .unwrap_or_else(|| panic!("no separator in {encoding:?}"));
            let mut parts = identifier.rsplitn(5, ':');
            let line = parts.nth(3).unwrap().parse().unwrap();
            let (mutator, file) = parts.next().unwrap().split_once(':').unwrap();
            Mutant {
                identifier: identifier.to_owned(),
                replacement: replacement.to_owned(),
                mutator: mutator.to_owned(),
                file: file.to_owned(),
                line,
            }
        })
        .collect()
}

/// The NUL-terminated strings in a section of `binary`.
pub fn section(binary: &Path, name: &str) -> Vec<String> {
    let data = std::fs::read(binary).unwrap();
    let file = object::File::parse(&*data).unwrap();
    let Some(section) = file.section_by_name(name) else {
        return Vec::new();
    };
    section
        .data()
        .unwrap()
        .split(|&byte| byte == 0)
        .filter(|entry| !entry.is_empty())
        .map(|entry| String::from_utf8(entry.to_vec()).unwrap())
        .collect()
}

/// Runs a test binary on one thread with `mutant` enabled, as `mull-runner`
/// enables it.
pub fn run(binary: &Path, mutant: Option<&Mutant>) -> Output {
    let mut command = Command::new(binary);
    command.arg("--test-threads=1").current_dir(fixtures());
    if let Some(mutant) = mutant {
        command.env(&mutant.identifier, "1");
    }
    command.output().unwrap()
}

/// The lines a probe printed, without libtest's `test <name> ... `, which a
/// single-threaded run prints before the first.
pub fn probe_lines(output: &Output) -> Vec<String> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| match line.strip_prefix("test ") {
            Some(rest) => rest.split_once(" ... ").map_or(line, |(_, rest)| rest),
            None => line,
        })
        .map(str::to_owned)
        .collect()
}

/// The function each line of `source` is in, by the last line before it that
/// declares one with a name `declaration` finds.
pub fn functions(source: &str, declaration: fn(&str) -> Option<&str>) -> BTreeMap<usize, String> {
    let text = std::fs::read_to_string(fixtures().join(source)).unwrap();
    let mut function = String::new();
    let mut lines = BTreeMap::new();
    for (index, line) in text.lines().enumerate() {
        if let Some(name) = declaration(line) {
            function = name.to_owned();
        }
        lines.insert(index + 1, function.clone());
    }
    lines
}

/// The name a line declares, as in `pub fn name(`, `pub async fn name(` or
/// `fn name(` after any indentation.
pub fn declared(line: &str) -> Option<&str> {
    let rest = line.trim_start();
    let rest = rest.strip_prefix("pub ").unwrap_or(rest);
    let rest = rest.strip_prefix("async ").unwrap_or(rest);
    let rest = rest.strip_prefix("unsafe ").unwrap_or(rest);
    let rest = rest.strip_prefix("fn ")?;
    let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
    Some(&rest[..end])
}

/// The name a line declares as `pub fn name(` at the start of the line.
pub fn declared_public(line: &str) -> Option<&str> {
    line.strip_prefix("pub ").and_then(declared)
}
