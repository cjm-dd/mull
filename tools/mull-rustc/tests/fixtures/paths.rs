//! Code the Mull driver reaches by different paths through the compiler.

/// Generic, so each crate that calls it builds its mutants itself.
pub fn offset<const N: i32>(value: i32) -> i32 {
    value + N
}

/// MIR builds an async body as a coroutine.
pub async fn halved(value: u32) -> u32 {
    value / 2
}

/// A closure has a body of its own.
pub fn total(values: &[i32]) -> i32 {
    values.iter().fold(0, |sum, value| sum + *value)
}

/// Macros keep the spans of the tokens passed to them.
pub fn small(value: i32) -> bool {
    assert!(value < 100, "too big");
    true
}

/// No unit test calls this. rustc gives an unused coroutine no coverage
/// regions, so only the runtime can tell its mutants are not covered.
pub async fn unreached(value: i32) -> i32 {
    value + 1
}

// Test code is never mutated.
#[cfg(test)]
mod tests {
    fn doubled(value: i32) -> i32 {
        value * 2 + 1
    }

    #[test]
    fn offsets() {
        assert_eq!(super::offset::<1>(doubled(1)), 4);
    }

    #[test]
    fn halves() {
        use std::task::{Context, Poll, Waker};
        let mut halved = std::pin::pin!(super::halved(8));
        let poll = halved
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()));
        assert_eq!(poll, Poll::Ready(4));
    }

    #[test]
    fn totals() {
        assert_eq!(super::total(&[1, 2, 3]), 6);
    }

    #[test]
    fn small() {
        assert!(super::small(99));
    }

    #[test]
    #[should_panic(expected = "too big")]
    fn not_small() {
        super::small(100);
    }
}
