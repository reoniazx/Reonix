# Reonix CLI guide for terminal users and AI agents

Use Reonix to find functions whose running time or memory use may grow quickly as inputs get larger. Save your changes before scanning. Reonix reads files from disk. See the [system requirements](../README.md#run) before building.

## Get started

Run these commands from the Reonix repository root.

```sh
cargo build -p reonix
export PATH="$PWD/target/debug:$PATH"
reonix help
```

The PATH change applies to the current shell. If an agent starts a fresh shell, it can use the absolute path to the Reonix executable at `target/debug/reonix`. To scan another project, change to its directory or replace `.` with its path.

| Command | Purpose |
| --- | --- |
| `reonix analyze --help` | Show scan options and examples |
| `reonix agent help` | List available tools and their descriptions |
| `reonix agent tools` | Print JSON schemas for all tools |
| `reonix agent help inspect_code` | Show the arguments for a single tool |

## Agent optimization tools

The CLI and MCP expose the same 25 tools. Use `reonix agent tools` for JSON schemas and
`reonix agent help TOOL` for individual arguments. Refresh the MCP connection after updating
the executable. For a persistent user install on macOS with `~/.local/bin` on PATH,
build with `cargo build --locked --release -p reonix` and install the binary with
`install -m 755 target/release/reonix ~/.local/bin/reonix`. Repeat after a rebuild.
MCP clients can use the absolute installed path with `--mcp`. Their working directory
and PATH may differ from the terminal. Use absolute file paths and recipe directories
in that case. Examples below assume the Reonix repository root.

### Check the host and measure a workload

```sh
reonix agent system_capabilities
reonix agent ownership_analysis '{"file":"crates/reonix-probe/src/lib.rs"}'
reonix agent microbenchmark '{"recipe":"benchmarks/micro-python.json"}'
reonix agent run_optimization_workflow '{"recipe":"benchmarks/profile.json","scan":true,"tests":true,"profiles":true}'
reonix agent check_performance_budget '{"current":"CURRENT_ID","baseline":"BASELINE_ID"}'
```

The capability check reports dependency paths and platform prerequisites. It cannot guarantee
event availability or permission to attach to a process. Ownership estimates cover simple
Rust identifier parameters of free functions in one file. Use `limit` and `offset` to page.
The microbenchmark driver must emit the paired protocol. See [driver examples](advanced.md).

The workflow takes a trusted recipe object or path. Supply a budget in the recipe or a
`baseline` run ID or benchmark.json path. Enable `scan` for time and space rankings,
`tests` for a Lab correctness run before timing, and `profiles` for separate CPU and heap
runs with cross-referenced hotspots. All three options default to false. A failed test
stops the workflow. Profile a single implementation separately when measuring paired
drivers. Read the returned `status` (`passed`, `failed`, `inconclusive` or `tests_failed`).
A valid JSON verdict is a successful tool invocation even when a budget fails.
For CI exit codes use `reonix check`. Save the returned `benchmark.run_id`, make a change
and run the workflow again with that ID as `baseline`. The workflow does not edit source.

### Analyze captures and trusted revisions

The embedded advanced tools require Python 3.9+ on PATH. The
[capture guide](advanced.md) explains how to instrument Rust and gather trace data.

```sh
cargo run --locked -p reonix-probe --example observe > target/observe.jsonl
reonix agent tokio_profile '{"input":"target/observe.jsonl"}'
reonix agent lock_contention '{"input":"target/observe.jsonl"}'
reonix agent struct_layout '{"input":"target/observe.jsonl"}'
reonix agent offcpu_analysis '{"input":"capture.trace"}'
reonix agent hardware_counters '{"input":"stat.csv"}'
reonix agent performance_bisect '{"directory":".","good":"GOOD","bad":"BAD","limit_ms":75,"runs":9,"build":["cargo","build","--release"],"command":["./target/release/workload"]}'
```

Hardware counters accept a saved semicolon export or a trusted `command` argv array on
Linux with perf. Off-CPU accepts Xcode context-switch XML or a trace directory.
Bisect runs commands in temporary checkouts with your permissions. Use trusted
revisions on one first-parent chain with a stable performance threshold.
Reports include section counts, up to 50 rows per section, and full JSON and HTML paths
in a new directory under the Lab storage root's `advanced` folder. Keep reports private.

### Manage a sampling session across calls

```sh
reonix agent start_profiling '{"pid":1234,"seconds":1,"interval":59,"windows":0,"keep":60}'
reonix agent profiling_status '{"session_id":"SESSION_ID"}'
reonix agent read_profiling_window '{"session_id":"SESSION_ID"}'
reonix agent stop_profiling '{"session_id":"SESSION_ID"}'
```

Replace 1234 with a process you own. Save the returned `session_id` and use the same
Lab root across calls, including any `REONIX_LAB_PATH` override. The local collector
continues after disconnect. It samples one window by default. Zero requests continuous
collection. The interval is the wait in seconds after each sample. Status lists retained
`windows` as timestamp strings. Pass one as `start_ns` to read that window or omit it
for the latest. Stop requests allow the current sample to finish. Poll until `stopped`,
`completed`, `failed` or `interrupted`. Check `error` and collector.log on failure.
Retention limits windows within one session. Reports persist across sessions.

## Find functions to review

Run separate scans for time and space so you can see the highest-ranked candidates for each. These commands print tables in the terminal.

```sh
reonix analyze . --sort time --limit 10
reonix analyze . --sort space --limit 10
```

For an AI agent or script, use the following commands to receive JSON on stdout.

```sh
reonix agent analyze . --sort time --limit 10
reonix agent analyze . --sort space --limit 10
```

| Option | Behavior |
| --- | --- |
| `--sort time` | Rank by estimated time complexity, highest first. This is the default for `analyze`. |
| `--sort space` | Include only scopes with recognized storage operations and rank them by estimated space complexity. |
| `--sort review` | Prioritize loop depth and finding count. This is the default for the `analyze_project` tool. |
| `--query parse` | Match file paths, function names, or findings containing `parse`. |
| `--limit 10` | Return up to 10 rows per page. The default is 8 and the allowed range is 1–50. |
| `--offset 10` | Skip the first 10 rows. |
| `--json` | Make `reonix analyze` emit the same JSON as `reonix agent analyze`. |

## Read the results and inspect the code

1. Check the exit status before parsing JSON. On failure, read stderr. If the command succeeds but `issue_count` is greater than zero, check `issues` and flag any gaps in scan coverage.
2. For each entry in `candidates`, resolve `file` relative to `root`. Use `name` and `lines` to locate the function or scope.
3. Check `loop_o` and `time_line` for time estimates. For space estimates, check `space.order`, `space.operation`, and `space.line` when `space` is present. Line numbers start at 1.
4. To fetch another page, pass `next_offset` as `--offset` and keep the same path, filters, and sort order. Stop when `next_offset` is null.
5. Read the surrounding code. Check loop bounds and how long data stays in memory before recommending a change.

For example, run the following commands from the Reonix repository root. The scan reports `src/ir.rs` relative to `crates/compiler-core`, so the inspection command includes both path components. The line range includes both endpoints.

```sh
reonix agent analyze crates/compiler-core --sort space --query optimize
reonix agent inspect_code '{"file":"crates/compiler-core/src/ir.rs","start_line":544,"end_line":575}'
```

Tools that accept JSON arguments can also read from stdin. Pass `-` in place of the JSON argument.

```sh
echo '{"root":".","sort":"time","limit":5}' | reonix agent analyze_project -
```

### Interpret O and S estimates

- **Time complexity (O)** comes from loop bounds and selected library calls. Define what n represents. For example, if an outer loop visits each block and an inner loop visits each instruction in that block once, the total iteration count equals the number of instructions. The scanner may report O(n²) because it treats both loop bounds as growing with n.
- **Space complexity (S)** describes the largest recognized storage operation in a scope, including output storage. By default each insertion retains an item and a collection has n items. Recognized fixed Rust sources use a constant bound. Discarding a buffer each iteration or overwriting an existing key can reduce actual peak memory.
- **Unknown** means the analyzer could not estimate the bound. A dash in the table or `"space": null` in JSON means the analyzer found no recognized storage operation. Neither result establishes constant space usage.

### Rust estimates in project scans

The Rust analyzer reads syntax without executing project code. Estimates use one input scale n, including when a caller and callee both process proportional amounts of data. Look at the line and reason in CLI output, Agent `findings` or the code inspector. The project summary shows up to eight findings per row. Use `--query` to prioritize a matching reason or inspect a line range for local evidence.

- **Loops** recognize simple monotone counters, leading exit guards and destructive drains. These estimates assume positive geometric inputs, stable bounds, finite sources and no overflow. A possible queue refill, conditional update or pointer walk can leave the bound unknown. Constant integer expressions and fixed arrays preserve factors such as 21 × n² before reducing to O(n²).
- **Collections** use syntactic receiver hints from annotations and constructors. The model assumes standard implementations and unit element costs. Vec and VecDeque growth uses amortized cost. BinaryHeap push uses the amortized bound for arbitrary insertion order. HashMap and HashSet assume uniform hashing. Findings show average, amortized and worst cases for supported operations.
- **Iterators** charge a recognized lazy chain at consumption. For example, `xs.iter().filter(pred).take(2).collect::<Vec<_>>()` can inspect n items while storing at most two. The model follows simple immutable bindings, zip, chain and inline flat_map closures. Unknown sources, escaping iterators and callbacks passed by name can hide work. The standard `vec![value; n]` model assumes constant cost per clone. Arbitrary macros remain opaque.
- **Calls** follow explicit module paths, grouped imports, aliases and methods with recognizable receiver or trait names. Multiple matching implementations and recursive chains stay unknown. This is a partial syntax model. Glob imports, conditional compilation, dynamic dispatch, generics and external calls can leave edges missing. Selected source regions use local estimates only.

The JSON field `time_confidence` qualifies `loop_o`. A value of `heuristic` means the scanner modeled work, `unknown` indicates an unresolved bound, and `no_modeled_work` means the default O(1) lacks a modeled work site. These labels carry no statistical probability.

For `buf.clear()` followed by `buf.extend(xs.iter().copied())`, `space.basis` can be `possible_buffer_reuse`. Independent literal or iterator bindings can occur between these statements. With n refills of n elements each, `space.order` and `space.peak_items` can be S(n) while `space.cumulative_items` reaches O(n²). The model tracks simple moves, returns and field stores. `space.retained_items` gives the largest modeled retained order, including output, with S(1) for temporary-only storage. Unknown sites can coexist with ranked ones. These estimates describe item counts per site. Capacity and allocator behavior require profiling, so `space.allocation_count` remains `unknown`.

## Verify findings with Performance Lab

Run `reonix agent help <tool>` to check the arguments for each tool.

| Tool | Purpose |
| --- | --- |
| `run_lab` | Run a test, benchmark, CPU profile, heap profile, binary analysis, or compiler analysis. Review recipes first because they can execute local commands. Use only trusted workloads. |
| `list_lab_runs` | Find saved experiments. |
| `read_lab_run` | Read a summary by run ID. |
| `heap_sites` | Rank allocation paths in a saved heap run, filter by stack text and inspect live, peak and freed bytes when available. |
| `read_lab_artifact` | Search saved files such as assembly listings or logs. |
| `compare_lab_runs` | Compare runs of the same workload before and after a change. |

### Rank heap allocation paths

Run a trusted workload once, then pass the resulting `run_id` to the read-only `heap_sites` command. A saved Performance Lab heap run works too. MCP accepts the same tool names and JSON arguments.

```sh
reonix agent run_lab '{"action":"heap","recipe":{"directory":"/path/to/project","command":["./target/debug/my-app"]}}'
reonix agent heap_sites '{"run_id":"RUN_ID","limit":10}'
reonix agent heap_sites '{"run_id":"RUN_ID","sort":"live","target_only":true}'
reonix agent heap_sites '{"run_id":"RUN_ID","query":"parse","sort":"blocks","offset":0,"limit":5}'
```

Check `basis`, `available_sorts` and `note` before interpreting results. Each row counts allocations ending at one stack path once. The row’s `id` is a frame index in that capture only. `stack` lists up to 16 frames ending at the allocation. Use the saved `report` for deeper stacks. The case-insensitive `query` searches the whole recorded path. Use `location` with `inspect_code` when available. Follow `next_offset` for the next page.

| Basis | Supported ranking and interpretation |
| --- | --- |
| `allocated` | New native captures support cumulative `bytes`, allocation count `blocks`, `live` bytes at exit, per-path `peak` live bytes, `largest` individual block and matched `freed` bytes. Use `target_only` to require a frame from the executable. Older captures may only have bytes and counts. |
| `python_live` | Rank by `bytes` or `blocks` still traced after the script. Only the largest 5,000 tracebacks are stored. |
| `v8_sampled` | Rank by sampled `bytes` at shutdown. |
| `recorded` | Older captures without a recognized runtime basis. Check the capture note. |

Unavailable measurements are null. `matched_bytes` includes all matching pages. `percent_of_recorded_bytes` uses the unfiltered total regardless of sort. For native captures use `native_peak_bytes` for the whole recorded heap and `native_live_bytes` for the final live total. Per-path peaks can occur at different times. High allocated and freed totals indicate turnover. Investigate high live totals across comparable workloads before concluding that memory leaks.

## Example prompt for an AI agent

> Use the Reonix CLI to scan this project twice, once with --sort time and once with --sort space. Review the top 10 results from each scan. Check issue_count, then use inspect_code to examine the relevant functions. Define n for each finding and check whether each iteration retains or discards data. Summarize the file, line, function, estimated O and S, supporting code evidence, and suggested improvement in a table. Keep estimates separate from measurements and flag anything you could not verify.

## Automated performance checks

From the repository root after `cargo build -p reonix`, run the included Python workload. Each operation here means one input item. The example limits are illustrative.

```sh
target/debug/reonix agent run_lab '{"action":"benchmark","recipe":"benchmarks/performance.json"}'
target/debug/reonix check CURRENT
target/debug/reonix check CURRENT BASELINE
```

Replace each argument with a saved Lab run ID or the path to its `benchmark.json`. The check reads saved reports and executes no workload. With one argument, configure at least one absolute [performance budget](guide.md#performance-budgets-and-measurement-quality). With two, Reonix also checks elapsed time and optional median RSS changes. The JSON includes every input, check and compared metric across the entire report. The exit status is 0 for passed, 1 for invalid or incompatible input, 2 for any failed budget or confirmed regression, and 3 when no check failed but a comparison is inconclusive. A failed budget takes precedence over uncertainty.

The MCP benchmark response also includes per-case `insights`. Each comparison row includes `verdict`, `threshold_percent` and `change_ci95_percent`. Diagnostic counters have no threshold. The totals `regression_count` and `inconclusive_count` cover all pages.

## Rank functions and track revisions

Run [the profile example](guide.md#optimize-a-workload) and substitute the printed run IDs. CLI and MCP use the same tool names and arguments.

```sh
reonix agent optimization_opportunities '{"run_id":"CPU_ID","related":"HEAP_ID","limit":10}'
reonix agent optimization_opportunities '{"run_id":"HEAP_ID","limit":10}'
reonix agent benchmark_history '{"run_id":"BENCHMARK_ID","limit":10}'
```

The first capture sets the ranking. Each row includes function bounds, hottest line, up to eight line/weight pairs, percent of recorded weight and static time and space estimates. An optional opposite-mode capture must match workload and input. A related row also requires matching file content fingerprints and function bounds. Missing matches are null. Inspect both rankings to find functions that appear in only one capture.

History lists project benchmarks newest first and compares each compatible report to the reference. Check `skipped` for mismatches, `revision` for Git HEAD at measurement time and `next_offset` for pagination. Uncommitted changes can share a revision. A null revision means Git metadata was unavailable. Microbenchmarks use candidate seconds per operation for history. The complete benchmark records and paired intervals are accessible through `read_lab_run`.
