use crate::{FilterDecision, MutantFilter};
use mull_core::diag_debug;
use mull_core::diagnostics::MullDiagnostics;
use mull_state::{ExecutionStatus, Mutant};
use std::collections::HashSet;
use std::path::Path;

/// The mutators of Mull's Rust frontend, whose runtime records the mutants it reaches.
pub const RUST_MUTATOR_PREFIX: &str = "rust_";

/// Filter that skips the Rust mutants that the warm-up run never reached, or reports them as
/// not covered with `--include-not-covered`.
///
/// During the warm-up run, the runtime that mull-rustc adds to each crate records the hash of
/// each mutant whose code runs, in every process the test starts, in a directory of files with
/// one hash per line. Mutants of other frontends are kept.
pub struct RustTraceFilter {
    reached: HashSet<u64>,
    include_not_covered: bool,
    debug: bool,
}

impl RustTraceFilter {
    /// Reads the hashes the runtime recorded in `trace`. A file that cannot be read is skipped.
    pub fn from_trace_dir(trace: &Path, include_not_covered: bool, debug: bool) -> Self {
        let mut reached = HashSet::new();
        for entry in std::fs::read_dir(trace).into_iter().flatten().flatten() {
            if let Ok(text) = std::fs::read_to_string(entry.path()) {
                // A process killed mid-write leaves its last line without the newline
                let complete = text.rfind('\n').map_or("", |end| &text[..end]);
                reached.extend(complete.lines().filter_map(|line| line.parse::<u64>().ok()));
            }
        }
        Self {
            reached,
            include_not_covered,
            debug,
        }
    }

    fn reached(&self, mutant: &Mutant) -> bool {
        !mutant.mutator.starts_with(RUST_MUTATOR_PREFIX)
            || self.reached.contains(&rust_mutant_hash(&mutant.identifier))
    }
}

/// Whether any process created a trace file in `trace`. The runtime's constructor creates each
/// process's file at startup. An empty directory therefore means that no runtime traced, as with
/// crates from a mull-rustc that predates the trace. A crate that forbids `unsafe_code` has no
/// constructor and creates its file on first use. A test whose mutated crates all forbid
/// `unsafe_code` and that reaches none of their mutants leaves the directory empty. Every Rust
/// mutant then runs.
pub fn has_rust_trace(trace: &Path) -> bool {
    std::fs::read_dir(trace).is_ok_and(|mut entries| entries.next().is_some())
}

/// FNV-1a, which the runtime hashes mutant identifiers with.
pub fn rust_mutant_hash(identifier: &str) -> u64 {
    identifier
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325, |hash: u64, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
}

impl MutantFilter for RustTraceFilter {
    fn filter_decision(
        &self,
        mutant: &Mutant,
        diag: &MullDiagnostics,
        _debug: bool,
    ) -> FilterDecision {
        if self.reached(mutant) {
            return FilterDecision::Keep;
        }
        if self.debug {
            diag_debug!(
                diag,
                "RustTraceFilter: mutant {} not reached",
                mutant.identifier
            );
        }
        if self.include_not_covered {
            FilterDecision::ReportAs(ExecutionStatus::NotCovered)
        } else {
            FilterDecision::Skip
        }
    }

    fn name(&self) -> &str {
        "Rust trace"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mutant(identifier: &str) -> Mutant {
        Mutant::from_identifier(&MullDiagnostics::new(), identifier.into(), String::new())
    }

    fn trace(name: &str, files: &[&str]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mull-rust-trace-filter-{}-{}",
            std::process::id(),
            name
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (index, text) in files.iter().enumerate() {
            std::fs::write(dir.join(index.to_string()), text).unwrap();
        }
        dir
    }

    fn filter(dir: &Path, include_not_covered: bool) -> RustTraceFilter {
        RustTraceFilter::from_trace_dir(dir, include_not_covered, false)
    }

    const ADD: &str = "rust_add_to_sub:src/lib.rs:4:9:4:10";
    const SUB: &str = "rust_sub_to_add:src/lib.rs:8:9:8:10";

    #[test]
    fn test_the_hash_is_the_runtimes() {
        // The value the runtime in tools/mull-rustc/src/inject.rs computes.
        assert_eq!(rust_mutant_hash(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(rust_mutant_hash("a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn test_keeps_the_reached_mutants_of_any_process() {
        let dir = trace(
            "reached",
            &[
                &format!("{}\n", rust_mutant_hash(ADD)),
                &format!("{}\n{}\n", rust_mutant_hash(SUB), rust_mutant_hash(ADD)),
            ],
        );
        let filter = filter(&dir, false);
        assert!(filter.reached(&mutant(ADD)));
        assert!(filter.reached(&mutant(SUB)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn test_reports_unreached_mutants_as_not_covered() {
        let dir = trace("unreached", &[&format!("{}\n", rust_mutant_hash(ADD))]);
        let diag = MullDiagnostics::new();
        let skip = filter(&dir, false);
        assert!(matches!(
            skip.filter_decision(&mutant(SUB), &diag, false),
            FilterDecision::Skip
        ));
        let report = filter(&dir, true);
        assert!(matches!(
            report.filter_decision(&mutant(SUB), &diag, false),
            FilterDecision::ReportAs(ExecutionStatus::NotCovered)
        ));
        assert!(matches!(
            report.filter_decision(&mutant(ADD), &diag, false),
            FilterDecision::Keep
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn test_keeps_the_mutants_of_other_frontends() {
        let dir = trace("other", &[""]);
        let filter = filter(&dir, false);
        assert!(filter.reached(&mutant("cxx_add_to_sub:/src/a.cpp:2:12:2:13")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn test_a_trace_without_files_is_no_trace() {
        let empty = trace("empty", &[]);
        assert!(!has_rust_trace(&empty));
        let _ = std::fs::remove_dir_all(empty);
        let quiet = trace("quiet", &[""]);
        assert!(has_rust_trace(&quiet));
        let _ = std::fs::remove_dir_all(quiet);
        assert!(!has_rust_trace(Path::new("/nonexistent/mull-rust-trace")));
    }

    #[test]
    fn test_ignores_a_last_line_without_its_newline() {
        let sub = rust_mutant_hash(SUB).to_string();
        let cut = &sub[..sub.len() - 1];
        let dir = trace("partial", &[&format!("{}\n{cut}", rust_mutant_hash(ADD))]);
        let filter = filter(&dir, false);
        assert_eq!(filter.reached, HashSet::from([rust_mutant_hash(ADD)]));
        let _ = std::fs::remove_dir_all(dir);
    }
}
