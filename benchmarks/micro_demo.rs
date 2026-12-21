mod micro;
use std::hint::black_box;

fn main() {
    let n: usize = std::env::args().nth(1).unwrap().parse().unwrap();
    let data: Vec<u32> = (0..n).map(|i| (i % 100) as u32).collect();
    micro::pair(
        || {
            let mut pairs = 0_u64;
            let values = black_box(&data);
            for (i, value) in values.iter().enumerate() {
                for previous in &values[..i] {
                    pairs += u64::from(previous == value);
                }
            }
            pairs
        },
        || {
            let mut counts = [0_u64; 100];
            let mut pairs = 0;
            for &value in black_box(&data) {
                pairs += counts[value as usize];
                counts[value as usize] += 1;
            }
            pairs
        },
    );
}
