use crate::{FilterDecision, MutantFilter};
use mull_core::diagnostics::MullDiagnostics;
use mull_core::{diag_debug, diag_warning};
use mull_state::Mutant;
use regex::Regex;

/// Filter that skips the mutants whose identifiers match any of the patterns.
///
/// An identifier is `<mutator>:<file>:<line>:<column>:<end line>:<end column>`. A pattern
/// matches anywhere in it unless anchored with `^` or `$`. It can name one mutant, all of a
/// mutator's mutants or those on one line.
pub struct ExcludeMutantsFilter {
    patterns: Vec<Regex>,
    debug: bool,
}

impl ExcludeMutantsFilter {
    /// Invalid regex patterns are logged as warnings and skipped.
    pub fn new(diag: &MullDiagnostics, exclude_mutants: &[String], debug: bool) -> Self {
        let patterns = exclude_mutants
            .iter()
            .filter_map(|pattern| {
                if debug {
                    diag_debug!(diag, "ExcludeMutants: excluding: {}", pattern);
                }
                match Regex::new(pattern) {
                    Ok(regex) => Some(regex),
                    Err(e) => {
                        diag_warning!(
                            diag,
                            "Invalid regex for exclude-mutants: '{}' has been ignored. Error: {}",
                            pattern,
                            e
                        );
                        None
                    }
                }
            })
            .collect();
        Self { patterns, debug }
    }

    fn is_excluded(&self, identifier: &str) -> bool {
        self.patterns
            .iter()
            .any(|pattern| pattern.is_match(identifier))
    }
}

impl MutantFilter for ExcludeMutantsFilter {
    fn filter_decision(
        &self,
        mutant: &Mutant,
        diag: &MullDiagnostics,
        _debug: bool,
    ) -> FilterDecision {
        if !self.is_excluded(&mutant.identifier) {
            return FilterDecision::Keep;
        }
        if self.debug {
            diag_debug!(
                diag,
                "ExcludeMutantsFilter: skipping mutant {}",
                mutant.identifier
            );
        }
        FilterDecision::Skip
    }

    fn name(&self) -> &str {
        "exclude mutants"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter(patterns: &[&str]) -> ExcludeMutantsFilter {
        let patterns: Vec<String> = patterns.iter().map(|p| p.to_string()).collect();
        ExcludeMutantsFilter::new(&MullDiagnostics::new(), &patterns, false)
    }

    #[test]
    fn test_no_patterns_keep_every_mutant() {
        assert!(!filter(&[]).is_excluded("cxx_add_to_sub:/src/a.cpp:2:12:2:13"));
    }

    #[test]
    fn test_excludes_a_mutator() {
        let filter = filter(&["^cxx_add_to_sub:"]);
        assert!(filter.is_excluded("cxx_add_to_sub:/src/a.cpp:2:12:2:13"));
        assert!(!filter.is_excluded("cxx_sub_to_add:/src/a.cpp:2:12:2:13"));
    }

    #[test]
    fn test_excludes_one_mutant() {
        let filter = filter(&[r"^cxx_add_to_sub:/src/a\.cpp:2:12:2:13$"]);
        assert!(filter.is_excluded("cxx_add_to_sub:/src/a.cpp:2:12:2:13"));
        assert!(!filter.is_excluded("cxx_add_to_sub:/src/a.cpp:5:12:5:13"));
    }

    #[test]
    fn test_any_pattern_excludes() {
        let filter = filter(&["^cxx_add_to_sub:", r":5:\d+:\d+:\d+$"]);
        assert!(filter.is_excluded("cxx_add_to_sub:/src/a.cpp:2:12:2:13"));
        assert!(filter.is_excluded("cxx_sub_to_add:/src/a.cpp:5:12:5:13"));
        assert!(!filter.is_excluded("cxx_sub_to_add:/src/a.cpp:2:12:2:13"));
    }

    #[test]
    fn test_invalid_patterns_are_ignored() {
        let filter = filter(&["(", "^cxx_add_to_sub:"]);
        assert!(filter.is_excluded("cxx_add_to_sub:/src/a.cpp:2:12:2:13"));
        assert!(!filter.is_excluded("cxx_sub_to_add:/src/a.cpp:2:12:2:13"));
    }
}
