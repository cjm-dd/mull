//! Functions whose mutants the smoke test kills or lets survive.

pub fn add(lhs: i32, rhs: i32) -> i32 {
    lhs + rhs
}

pub fn is_positive(value: i64) -> bool {
    value > 0
}

/// No test calls this, so its mutants survive.
pub fn uncovered(value: i32) -> i32 {
    value + 3
}

pub fn answer() -> &'static str {
    env!("SMOKE_ANSWER")
}

// Test code is never mutated.
#[cfg(test)]
mod tests {
    #[test]
    fn adds() {
        assert_eq!(super::add(2, 3), 2 + 3);
    }
}
