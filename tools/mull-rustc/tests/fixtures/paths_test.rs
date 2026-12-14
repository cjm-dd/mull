use std::hint::black_box;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

#[test]
fn generic() {
    // Test code is never mutated.
    assert_eq!(paths::offset::<2>(black_box(3)), 2 + 3);
}

#[test]
fn coroutine() {
    let mut halved = pin!(paths::halved(black_box(8)));
    let Poll::Ready(half) = halved
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    else {
        panic!("halved awaits nothing");
    };
    assert_eq!(half, 4);
}

#[test]
fn closure() {
    assert_eq!(paths::total(black_box(&[1, 2, 3])), 6);
}

#[test]
fn macro_argument() {
    assert!(paths::small(black_box(99)));
}

#[test]
#[should_panic(expected = "too big")]
fn macro_argument_bound() {
    paths::small(black_box(100));
}
