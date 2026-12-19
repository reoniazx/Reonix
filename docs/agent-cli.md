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
- **Space complexity (S)** describes the largest recognized storage operation in a scope, including output storage. The model assumes each insertion retains an item and operations such as Rust's `collect` produce n items. Discarding a buffer each iteration or overwriting an existing key can reduce actual peak memory.
- **Unknown** means the analyzer could not estimate the bound. A dash in the table or `"space": null` in JSON means the analyzer found no recognized storage operation. Neither result establishes constant space usage.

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
