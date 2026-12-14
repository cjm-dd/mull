use std::hint::black_box;

use smoke::{add, answer, is_positive};

#[test]
fn kills_every_covered_mutant() {
    assert_eq!(add(black_box(-2), black_box(2)), 0);
    assert_eq!(add(black_box(1), black_box(1)), 2);
    assert!(is_positive(black_box(1)));
    assert!(!is_positive(black_box(0)));
    assert!(!is_positive(black_box(-1)));
    assert_eq!(answer(), "42");
}
