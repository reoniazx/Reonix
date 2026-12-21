//! Copy this module into a Rust benchmark driver. Keep inputs outside the closures.
use std::{fmt::Debug, hint::black_box, time::Instant};

fn measure<T>(mut op: impl FnMut() -> T) -> [u64; 2] {
    let mut count = 1_u64;
    let mut batch = |iterations| {
        let start = Instant::now();
        for _ in 0..iterations {
            black_box(op());
        }
        start.elapsed().as_nanos() as u64
    };
    loop {
        let elapsed = batch(count);
        if elapsed >= 2_000_000 || count >= 1 << 28 {
            break;
        }
        count = (count * (3_000_000 / elapsed.max(1)).clamp(2, 16)).min(1 << 28);
    }
    [batch(count), count]
}

pub fn pair<T: Debug + PartialEq>(
    mut baseline: impl FnMut() -> T,
    mut candidate: impl FnMut() -> T,
) {
    let answer = baseline();
    assert_eq!(answer, candidate());
    let (a, b);
    if std::env::var("REONIX_ORDER").as_deref() == Ok("BA") {
        b = measure(&mut candidate);
        a = measure(&mut baseline);
    } else {
        a = measure(&mut baseline);
        b = measure(&mut candidate);
    }
    assert_eq!(answer, baseline());
    assert_eq!(answer, candidate());
    println!("[{a:?},{b:?}]\n{answer:?}");
}
