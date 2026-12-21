# Advanced performance tools

Build with `cargo build --locked --release -p reonix` and run from the repository root.
The CLI embeds [advanced.py](../scripts/advanced.py) and needs Python 3.9+ on PATH.
The script runs independently with the standard library, including on Linux.
Each invocation replaces `index.html` and `report.json` in the selected directory.
Give simultaneous sessions different directories. Reports may contain private symbols,
paths and identifiers. Keep them local and use only trusted inputs.

## Inspect Tokio, locks and Rust memory layout

```sh
cargo run --locked -p reonix-probe --example observe > target/observe.jsonl
target/release/reonix advanced --out target/probes probes target/observe.jsonl
open target/probes/index.html
```

Add a path dependency on [reonix-probe](../crates/reonix-probe) in the application
being measured. See the [working example](../crates/reonix-probe/examples/observe.rs).
Reserve stdout for probe JSONL. Send application logs to stderr. Use short stable names.
Recording serializes each event synchronously and can affect scheduling.

- Wrap a future with `tokio::spawn(reonix_probe::task("fetch", future))`.
  Dropping the wrapper emits its poll count, total and maximum poll wall time and
  time outside polls since wrapping. Outside time includes initial scheduling, waits
  and time until drop. Unfinished futures include cancellation. Results group by name.
  A still-running future emits nothing until dropped.
- Use `reonix_probe::locked("queue", &mutex, |q| q.pop())` for a standard Rust mutex.
  A failed try_lock followed by a blocking acquisition counts as contention.
  Wait includes acquisition overhead. The closure runs with the lock held.
  Poisoning panics and a panicking closure skips the event.
- Call `reonix_probe::layout!(Record, &record, flag, id, tag)` where fields are visible.
  Supply every field once for an ordinary non-packed struct with nonzero-sized fields.
  Missing fields count as padding. The report uses compiled offsets and alignment,
  includes tail padding and excludes heap storage behind pointers. Results depend
  on target, compiler, type parameters and representation.

## Scheduler and continuous profiles

```sh
target/release/reonix advanced --out target/scheduling offcpu capture.trace
target/release/reonix advanced --out target/live watch "$PID" --windows 0 --seconds 1 --interval 59 --keep 60
```

For scheduler durations, provide an Xcode trace containing the context-switch table
or its exported XML. For example, capture a trusted executable with
`xctrace record --template 'CPU Counters' --output capture.trace --launch -- /absolute/path/to/program`.
The parser reads run 1, measures complete intervals per thread and separates Blocked,
Runnable and Interrupted. Wait hints identify possible shared events or locks.
A hint alone cannot establish lock ownership. An incomplete final interval is omitted.

For continuous collection set PID to a process you own. The default is one window.
Zero windows runs until interrupted or the process exits. The collector checks the
process start time before each window and waits the interval after each capture.
The output retains the most recent windows and up to 40 hot stacks per window.
Refresh the HTML to see updates. No network service or background daemon is installed.
On macOS, sample collects all threads at 10 ms intervals. Stack names suggest sleep,
lock or I/O waits. Percentages are shares of thread samples. Unclassified stacks may
include blocked threads. On Linux, use `python3 scripts/advanced.py --out ./live watch "$PID" --windows 0`
with perf permissions and frame pointers for 49 Hz on-CPU stacks. Validate overhead
and disk usage on staging before attaching to a production service.

## Hardware dashboard

```sh
# Linux with access to perf events
python3 scripts/advanced.py --out ./hardware counters -- ./workload
# Import a saved Linux aggregate on macOS
target/release/reonix advanced --out target/hardware counters --input stat.csv
```

Create the file with
`LC_ALL=C perf stat --no-big-num -x ';' -o stat.csv -e cycles,instructions,cache-references,cache-misses,branches,branch-misses -- ./workload`.
The dashboard reports IPC, miss rates and misses per thousand instructions.
One aggregate per event is required. Unsupported events or zero denominators
produce blank rates. Compare identical event definitions on the same hardware.
The default macOS CPU Counters trace can contain unnamed event slots. This tool
does not assign cache or branch semantics to those slots.

## Find a performance regression

```sh
target/release/reonix advanced --out target/regression bisect GOOD BAD --limit 75 --runs 9 --build '["cargo","build","--release"]' -- ./target/release/workload --size 1000
```

Replace GOOD and BAD with trusted revisions on one first-parent chain, and the build
and workload with commands supported by all tested revisions. Run inside the repository.
The optional build takes a JSON argv array. Reonix creates a temporary clone with
a separate checkout per revision. It runs one warmup, uses the median of measured
process wall times in milliseconds, verifies the endpoints and binary searches for the
first median above the limit. A failing command aborts the search. The clone excludes
uncommitted changes. Commands still run with your account permissions and environment.
Allow space for several builds and avoid shared build output paths. The result assumes
a single stable transition. Recheck both adjacent commits when noise is significant.

## Microbenchmarks and ownership

```sh
python3 scripts/optimize.py benchmarks/micro-cpp.json
python3 scripts/optimize.py benchmarks/micro-node.json
```

[Clang C++17](../benchmarks/micro_demo.cpp) and [Node.js](../benchmarks/micro_demo.mjs)
share the [paired protocol](guide.md#optimize-a-workload). Use deterministic synchronous
scalar operations. The C++ driver uses a Clang/GCC assembly barrier. JIT warmup and
garbage collection can affect JavaScript results.

The existing Rust scan follows direct positional arguments into unique top-level
functions in the same file. It propagates recognized non-escaping uses for up to
16 passes. Returned values, storage, unknown calls, cycles and explicit captures
remain conservative. This is a syntax heuristic without full type, trait, macro,
alias or cross-crate resolution.
