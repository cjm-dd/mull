use crate::{FilterDecision, MutantFilter};
use mull_core::config::Shard;
use mull_core::diag_debug;
use mull_core::diagnostics::MullDiagnostics;
use mull_state::Mutant;

/// Filter that keeps only one shard's mutants, so that several runners can split a test's
/// mutants between them. Each runner runs and reports only its own shard.
///
/// A mutant's shard depends only on its identifier. Runners that share a binary therefore agree
/// on every mutant's shard in every run. C and C++ identifiers embed the source path, which is
/// usually absolute. The same code built in a checkout at another path shards differently.
pub struct ShardFilter {
    shard: Shard,
    debug: bool,
}

impl ShardFilter {
    pub fn new(shard: Shard, debug: bool) -> Self {
        Self { shard, debug }
    }

    fn keeps(&self, identifier: &str) -> bool {
        shard_of(identifier, self.shard.count) == self.shard.index
    }
}

/// FNV-1a, stable across runs and platforms. Its low bits depend only on the low bits of each
/// byte, so the high half is folded into them.
fn shard_of(identifier: &str, count: u64) -> u64 {
    let hash = identifier
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325, |hash: u64, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    (hash ^ (hash >> 32)) % count
}

impl MutantFilter for ShardFilter {
    fn filter_decision(
        &self,
        mutant: &Mutant,
        diag: &MullDiagnostics,
        _debug: bool,
    ) -> FilterDecision {
        if self.keeps(&mutant.identifier) {
            return FilterDecision::Keep;
        }
        if self.debug {
            diag_debug!(
                diag,
                "ShardFilter: skipping mutant {} of another shard",
                mutant.identifier
            );
        }
        FilterDecision::Skip
    }

    fn name(&self) -> &str {
        "shard"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identifiers() -> Vec<String> {
        (1..=200)
            .map(|line| format!("cxx_add_to_sub:/src/a.cpp:{line}:12:{line}:13"))
            .collect()
    }

    #[test]
    fn test_every_mutant_is_in_exactly_one_shard() {
        let count = 3;
        let filters: Vec<_> = (0..count)
            .map(|index| ShardFilter::new(Shard { index, count }, false))
            .collect();
        for identifier in identifiers() {
            let shards = filters.iter().filter(|f| f.keeps(&identifier)).count();
            assert_eq!(shards, 1, "{identifier}");
        }
    }

    #[test]
    fn test_shards_split_the_mutants() {
        let count = 4;
        for index in 0..count {
            let filter = ShardFilter::new(Shard { index, count }, false);
            let kept = identifiers().iter().filter(|i| filter.keeps(i)).count();
            assert!(
                (25..=75).contains(&kept),
                "shard {index} kept {kept} of 200"
            );
        }
    }

    #[test]
    fn test_one_shard_keeps_every_mutant() {
        let filter = ShardFilter::new(Shard { index: 0, count: 1 }, false);
        assert!(identifiers().iter().all(|i| filter.keeps(i)));
    }

    #[test]
    fn test_the_shard_depends_only_on_the_identifier() {
        // Shards must not move between runs or machines.
        assert_eq!(shard_of("cxx_add_to_sub:/src/a.cpp:2:12:2:13", 7), 5);
        // Without the fold, this one would be in shard 0.
        assert_eq!(shard_of("cxx_add_to_sub:/src/a.cpp:4:12:4:13", 4), 1);
    }
}
