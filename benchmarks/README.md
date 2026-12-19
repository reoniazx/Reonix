# Reonix 0.1.0 benchmark

Reonix ranked the nested loop in [pairs.py](pairs.py) as O(n²). A manual rewrite counts previous occurrences of each value in a dictionary. Reonix ranked that loop as O(n). Both count pairs of distinct indices holding equal values. The speedup comes from the algorithm change. Reonix identifies the candidate and measures the result.

## Performance Lab results

Each cell with two values shows the nested loop first and the dictionary second. Speedup uses unrounded elapsed medians.

| Items | Median ms | p95 ms | Speedup | Median peak RSS MiB |
| ---: | ---: | ---: | ---: | ---: |
| 2,000 | 49.64 → 23.03 | 51.13 → 25.31 | 2.16× | 12.81 → 12.84 |
| 4,000 | 146.10 → 23.09 | 147.63 → 23.99 | 6.33× | 12.95 → 12.97 |
| 8,000 | 530.98 → 21.94 | 546.56 → 23.87 | 24.20× | 12.95 → 12.95 |

The dictionary uses O(k) extra space for k distinct values, compared with constant auxiliary space for the nested loop. These inputs cycle through just 100 integers. Whole-process RSS includes Python and the input list, so similar RSS here says little about high-cardinality data. The static scan left dictionary space unranked. Lab flagged lower instructions per cycle (45–55% lower) in all three comparisons even as elapsed time fell.

## CLI scan

Running `target/release/reonix analyze crates --limit 10` took **116.64 ms median** for 62 files and 557 candidates. Wall time includes launching the CLI and collecting text output. This measures a warm local scan. It excludes GUI startup and compilation.

## Reproduce

From the repository root on macOS with the [build prerequisites](../README.md#run) and Python 3 on PATH, run

```sh
cargo build --release --locked -p reonix
python3 benchmarks/run.py
```

Measured on Apple M1 Pro, macOS 27.2, rustc 1.98.0 and Python 3.15.1. Each case and the scan used 3 warmups and 15 measured launches. The [runner](run.py) benchmarks the baseline first, then changes the function call in a temporary copy and repeats the same command. Times include interpreter startup and input construction. Each launch must print exactly 100 × r × (r − 1) / 2 pairs, where r is the number of repetitions of each integer. All comparisons verified stdout. The runner prints summaries and removes temporary Lab data on exit. Results describe this synthetic workload on one machine.
