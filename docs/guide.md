# Reonix user guide

## Run

Requires an Apple Silicon Mac, macOS 15 or later, stable Rust 1.98 or later, and Xcode with its command-line tools selected. GPUI renders with Metal. The native compiler uses `xcrun clang` and `xcrun llvm-objdump` from Xcode.

```sh
cargo run --release -p reonix
```

For a development build:

```sh
cargo run -p reonix
```

The first build downloads and compiles GPUI Kit. The application opens an empty workspace with the Project explorer visible. Choose **Open Project…** (`⌘⇧O`), **Open File…** (`⌘O`), or **New File** (`⌘N`) to get started. Files open in the full-width editor. **Compile**, **Run**, and **Inspect** invoke the corresponding tools on demand. Rust and Mini examples are available in the **Examples** menu.

Open **Settings** with the toolbar gear, **Reonix → Settings…**, or `⌘,`. Choose System, Light, or Dark appearance and an opaque, transparent, or blurred background; opacity is adjustable from 50% to 100% for transparent and blurred windows. Editor settings cover font size, line numbers, indentation width and tabs/spaces, word wrap, and automatic selection inspection. Workspace settings control the project sidebar at startup and replay speed. Changes apply immediately, except the startup preference, and save to `~/Library/Application Support/Reonix/settings.json`. **Reset to Defaults** restores the built-in preferences. To use a different file, set `REONIX_SETTINGS_PATH` before launching the app.

Rust inspection needs nightly with `rustc-dev`; formatting uses the stable `rustfmt` component. See the setup commands below. The app also searches `CARGO_HOME/bin` and `~/.cargo/bin`, so launching the bundle from Finder works when those tools are absent from Finder’s `PATH`.

To create a local application bundle:

```sh
sh scripts/bundle-macos.sh
open "target/release/Reonix.app"
```

Pass `debug` to the bundle script for a faster development build. Bundles are signed locally with an ad-hoc signature, suitable for this Mac. Distribution signing/notarization is not configured.

For layout verification, launch the bundled executable with `--window-size=1280x800` (or another size). Normal launches use 1440×900.

## AI agent access

Reonix exposes its analysis and Performance Lab as a local MCP server and a headless CLI. Agents can delegate code scanning, source inspection, profiling, tests, repeatable measurements and baseline comparison to the same engines used by the native app. They receive compact JSON reports with source locations, measured counters, and IDs for the full experiments. The original Lab and scan lists default to eight rows and accept `limit` (1–50) and `offset`; continue with `next_offset` when it is present.

### Find time and space hotspots from the terminal

[Reonix CLI guide for terminal users and AI agents](agent-cli.md)

Build once from the repository root and put the executable on this shell's PATH. The following commands run without opening a window.

```sh
cargo build -p reonix
export PATH="$PWD/target/debug:$PATH"
reonix help
reonix analyze --help
reonix analyze . --sort time --limit 10
reonix analyze . --sort space --query src
reonix agent analyze . --sort space --limit 5
reonix agent help inspect_code
```

`analyze` defaults to the current directory and time ranking. Use `--sort review` for the original loop-depth and finding-count ranking. Add `--json` for machine output or use `agent analyze`, which always emits JSON. Follow `next_offset` with `--offset N` until it is null. Check `issue_count` for incomplete scans. Errors go to stderr with a nonzero exit status.

For an agent, run time and space scans separately. Read each candidate's relative `file`, function `name`, line range `lines`, estimated `loop_o` and dominant `time_line`, plus `space.order`, `space.operation` and `space.line`. Use `inspect_code` on the relevant range before recommending edits. The same rankings are available via the `sort` argument of the MCP tool `analyze_project`, whose default remains `review`.

The estimates are local to each scope. O uses syntactic loop bounds and selected library calls. S models growth at the largest recognized collection site, including output storage. It assumes one retained item per insertion or Python comprehension iteration and n retained items per recognized collection materialization such as Rust `collect`. A buffer rebuilt and discarded each iteration can have much lower peak memory. Method names are matched without type resolution. Unknown sizes sort after known estimates. A dash (JSON null) means no recognized space site, so constant memory cannot be inferred. Check lifetimes, recursion, indirect calls and actual input sizes with a benchmark or heap profile.

### Connect an MCP client

Build the release binary with `cargo build --release -p reonix`, or use the bundled executable. In the desktop app, open **Settings → AI agents → Copy MCP config** and paste the configuration into your MCP client. Clients that use `mcpServers` JSON accept the following configuration.

```json
{
  "mcpServers": {
    "reonix": {
      "command": "/absolute/path/to/Compiler/target/release/reonix",
      "args": ["--mcp"]
    }
  }
}
```

Register Reonix with Codex from the repository using this command.

```sh
codex mcp add reonix -- "$PWD/target/release/reonix" --mcp
```

The client starts the local subprocess over stdio. Source analysis reads saved files. `run_lab` can build and execute the commands in a supplied recipe, so use trusted workloads and grant it through your client's tool permissions. Experiments use the same local Lab directory as the app, including the `REONIX_LAB_PATH` override. Open Lab or click the refresh button in **History** to view experiments created by an agent.

### Agent tools

| Tool | Purpose |
| --- | --- |
| `analyze_project` | Rank review candidates in a project, optionally filter by file, function or finding using `query`. Includes relative source paths, loop depth and complexity estimates. |
| `inspect_code` | Inspect a saved file or inclusive `start_line` / `end_line` range. Includes containing function, calls, structural metrics and findings. Set `machine_code: true` for mapped ARM64 instruction estimates where supported. |
| `run_lab` | Run `test`, `benchmark`, `cpu`, `heap`, `binary` or `compiler` with a Lab recipe object or recipe JSON path. Returns a compact result and saved `run_id`. |
| `list_lab_runs` | Discover completed runs, optionally filtered by workload directory (`project`). |
| `read_lab_run` | Read a saved run's summary by `run_id`, including top CPU/heap hotspots and raw artifact paths. |
| `heap_sites` | Rank allocation paths in a saved heap run, filter by stack text and inspect live, peak and freed bytes when available. |
| `read_lab_artifact` | Search individual lines of saved compiler remarks, assembly, IR, logs and other text artifacts with an optional `query`. |
| `compare_lab_runs` | Compare `baseline` and `current` run IDs. Checks workload compatibility using the Lab's existing comparison logic and returns median changes, elapsed speedup and regression flags, or changes in normalized stack share. |

### Use the CLI from any coding agent

See [agent optimization tools](agent-cli.md#agent-optimization-tools) for session control, workload checks and capture analysis. Lab workflows, microbenchmarks, live counters and Git bisect can execute commands with your account permissions.

The `agent` command supports identical tools and arguments, using JSON output on stdout. Discover the input schemas with `agent tools`; pass a JSON object as one argument or use `-` to pipe the object on stdin.

```sh
./target/release/reonix agent analyze_project '{"root":"/path/to/project","limit":5}'
./target/release/reonix agent inspect_code '{"file":"/path/to/project/src/main.rs","start_line":20,"end_line":40}'
./target/release/reonix agent run_lab '{"action":"benchmark","recipe":"/path/to/workload.json"}'
./target/release/reonix agent compare_lab_runs '{"baseline":"run-baseline-id","current":"run-candidate-id"}'
```

For an optimization loop, measure a representative workload, capture CPU or heap hotspots, and inspect the relevant source range. Make a targeted change, run tests, then repeat the same benchmark and compare the two run IDs. The returned `recipe` path can be passed back to `run_lab` to repeat the exact configuration. Static findings and mapped ARM64 cost estimates guide investigation, while runtime reports provide measured evidence. Full samples, logs, compiler artifacts and profiles stay on disk for more detailed investigation.

## Edit files

- Open files from Project or the native file dialog. Each file has its own tab, undo/redo history, cursor selection, and word wrap setting. Reopening a file selects its existing tab. A dirty dot identifies unsaved changes.
- **New File** creates an empty UTF-8 document. Save with the desired extension to select the appropriate language and syntax highlighting. **File → New Rust file** creates a Rust template.
- **Find** and **Replace** open the editor search panel. The editor also provides line numbers, word wrap, native text selection and clipboard shortcuts. Rust, Mini and the supported external languages receive syntax coloring as you edit. JSON, TOML, YAML, Markdown, HTML, CSS, shell scripts, and SQL also have editor highlighting.
- By default, **Code inspection** opens after you finish selecting code with the mouse or keyboard. Jumping to a highlighted line leaves it closed. Drag the title bar to move the popup. You can turn automatic inspection off in Settings or use **Inspect** (`⌘⇧I`) explicitly. The floating popup analyzes the current buffer, including unsaved edits, and shows selected bindings, calls, syntax operations, loop depth, loop Big O, and optimization review flags. **Function** shows the containing function's metrics, and **Scopes** shows intersecting functions for a multi-function selection. Close the popup with `Esc` or its close button. Mini generates source-mapped ARM64 estimates locally. On Apple Silicon, **Generate ARM64** in the Machine code tab compiles the current single-file Rust, C, C++, or Swift buffer with the installed toolchain. The popup displays weighted cycles for emitted instructions that have source mapping. Actual hardware cycles are measured by the runtime profiler.
- Click **Compiler** in the tab bar to switch to compiler inspection. **Editor** returns to the full-width source view. Use the output-panel button or `⌘J` to show diagnostics and output while editing.
- Close tabs with their close buttons or `⌘W`. Closing a modified tab or quitting with unsaved tabs prompts for confirmation. Switching tabs preserves edits in memory. Compilation and profile results belong to the selected file and can be regenerated after switching tabs.

## Write Rust and inspect all seven stages

Rust mode uses **nightly rustc and its actual internal artifacts**, with the same phase rail, graph, inspector, trace, source selection, and runtime output as the Mini workspace.

Install the inspection toolchain once:

```sh
rustup toolchain install nightly
rustup component add rustc-dev --toolchain nightly
rustup component add rustfmt
```

The app itself still builds on stable Rust. Inspection was verified with `rustc 1.101.0-nightly (d080e7dff 2026-09-27)`. The adapter is compiled against the selected nightly sysroot on each build, so its lexer comes from that exact compiler. Nightly compiler internals can change; errors include the real tool output and the required setup command. No replacement data is generated if an inspection tool is unavailable.

| Phase | Actual data used |
| --- | --- |
| 1 Lexer | Tokens, kinds, and UTF-8 byte spans returned by `rustc_lexer`, linked from nightly `rustc-dev` |
| 2 Parser | The unexpanded AST emitted by `rustc -Zunpretty=ast-tree` |
| 3 Semantic | HIR from `-Zunpretty=hir-tree`, typed THIR from `-Zunpretty=thir-tree`, and actual compiler diagnostics |
| 4 IR | Built/lowered MIR snapshots emitted by `-Zdump-mir=all`, with real basic blocks, terminators, edges, and source comments; LLVM IR is also available in Raw output |
| 5 Optimize | Actual MIR optimization snapshots and final `runtime-optimized` MIR; Replay walks the emitted snapshots, and **MIR before** shows the original built MIR |
| 6 ARM64 | The assembly emitted by the rustc LLVM backend; source selections use emitted `.loc` line information where present |
| 7 Build | Actual rustc exit status, linked executable, command log, and instruction bytes read by `llvm-objdump` for symbols emitted for the current crate |

**6 ARM64 → Cycles** opens a source-to-assembly comparison for both Rust and Mini. Click either side to highlight the source, hover to read truncated text, or click **By line** to sort by estimated cost. The bar shows each line’s total relative to the most expensive mapped line. Gray means below 40%, muted rose means 40% to under 75%, and red means 75% or more. Unmapped instructions are counted separately. During replay the view includes only instructions reached so far.

Cycle estimates use a simple teaching model. Each emitted instruction counts once, including instructions on mutually exclusive paths. Divide and square root cost 12, loads 4, selected multiply and floating-point operations 3, stores 2, and other instructions 1. These weights are illustrative. They do not measure hardware cycles, execution frequency, cache effects, instruction overlap, or time inside function calls.

The graphs are projections of compiler records and emitted files. Inspector details retain those records and their provenance. **Raw output** shows the unmodified dump for the selected phase; the build folder contains the original files and MIR pass snapshots. Display IDs belong to the viewer; original rustc IDs remain in the raw dump and direct fields.

**Replay is recorded-artifact inspection**, not an instrumented debugger of rustc's internal instruction execution. AST records are visited in dump order; MIR snapshots follow their file/pass ordering, not a claim about interleaved compiler query execution. Seeking does not recompile or rerun external tools. Graphs show up to 4,000 nodes per tree/token view and at most 2,000 local MIR snapshots; full raw files remain available in the build folder. Individual frontend dumps have a 32 MiB inspection limit.

If compilation fails, successful earlier artifacts remain inspectable. Rust may emit error-recovery MIR despite a type error; the viewer preserves it exactly and keeps the build failed. Stages that emitted nothing show that fact. A failed build never becomes runnable.

- **File → New Rust file** creates an unsaved `.rs` document; **Open File** detects `.rs` files; Save suggests `program.rs`.
- Editing includes Tree-sitter Rust highlighting, line numbers, automatic indentation/pairing, undo/redo, and find (`⌘F`). Lifetime apostrophes remain unpaired.
- Type a word or press `⌃Space` for lexical keywords, standard names, macro names, and document identifiers. Semantic method completion and rust-analyzer integration are not implemented.
- **Format** (`⌘⇧F`) uses rustfmt with edition 2024 and preserves undo history.
- **Compile** (`⌘B`) collects all available stages and builds the executable. **Run** (`⌘R`) builds when necessary and streams stdout/stderr. **Stop** (`⌘.`) cancels compilation or execution.
- **Diagnostics** has red errors and muted rose warnings. Click a diagnostic to select its source span.
- Select a phase, then a graph node to inspect its actual fields and source. Use **Raw output**, Find, Copy, Fit overview, pan/zoom, and the inspector as needed. Optimization toggles rustc `opt-level` 0/2.

The seven-stage standalone Rust inspection compiles the current file as a binary with the standard library. For a saved Rust file inside a Cargo package, Compile uses `cargo build` with the package toolchain, dependencies and profile. The selected file’s lexer and unexpanded AST remain available when the nightly inspection tools are installed. Project builds show Cargo diagnostics and build artifacts; intermediate nightly rustc dumps are available for standalone files. Interactive stdin and debugger breakpoints are unavailable. Compiler/MIR debugging facilities are documented in the [Rust compiler guide](https://rustc-dev-guide.rust-lang.org/mir/debugging.html) and [unpretty reference](https://doc.rust-lang.org/unstable-book/compiler-flags/unpretty.html).

## Open a project folder

Choose **File → Open Project…** (`⌘⇧O`), or choose **Open Project…** from the toolbar's **Open** menu. The menu also offers **Open File…** (`⌘O`). Opening a folder shows the project tree beside the editor and retains the current document, including unsaved edits. Toggle the sidebar with `⌘⇧E` or the toolbar sidebar button; drag its divider to resize it from the default 220px within 180–360px.

Folders appear before files and load in the background when expanded. Click a folder to expand or collapse it, and click a file to edit it. With the tree focused, use `↑` / `↓` to select, `←` / `→` to navigate folders, and `Return` or `Space` to open the selection. **Refresh** rereads the listing while preserving expanded folders. Saving a file inside the project refreshes the tree; a new document's Save dialog starts in the project root.

The editor opens UTF-8 text files, including `.rs`, `.mini`, `Cargo.toml`, and `README.md`. Opening another file preserves open tabs and their unsaved edits. A failed read keeps the current document. Binary, non-UTF-8, and files larger than the **2 MiB editor limit** report an error. **Compile** builds saved Cargo projects using their manifests, including when a Rust module inside a package is selected. Save project edits before building. Standalone Rust and Mini inspection has a **64 KiB compiler source limit**.

When the opened folder contains `Cargo.toml`, **Cargo Run** (`⌘R`) runs `cargo run` from that folder with its manifest. Run directly from the project with no file selected, or select a saved Rust file or the manifest inside the project. Save edits before running. Opening the folder or a project file does not run Cargo. Run only trusted projects because Cargo can execute build scripts and project code. Cargo chooses the default target and prints any errors in **Output**. Cargo runs keep the 1 MiB output limit but have no 10-second deadline. Use **Stop** (`⌘.`) to end a build or long-running app.

### Project commands in the editor

In **Editor**, hover over a project action to see the command and working directory. **⌘B** and **⌘R** follow the toolbar. The **Test** menu can run the project suite directly or open a saved file, selection or function in Lab. Only invoke commands in trusted projects. Opening a file never starts a build or installs dependencies.

- Rust modules use their Cargo package. **Cargo Test** runs the package tests.
- JavaScript and TypeScript use the nearest `package.json` inside the open folder. The editor prefers `packageManager`, then Bun, pnpm or Yarn lockfiles, then npm. It offers declared scripts for build, dev (or start), and test.
- Go modules build and test `./...` and run the active main package. Swift packages use SwiftPM. CMake requires an existing `build/CMakeCache.txt` and offers CTest when `build/CTestTestfile.cmake` exists.
- Python offers `python3 -m pytest` for `pytest.ini` or pytest configuration in `pyproject.toml`.

For external languages, switch to **Compiler** for single-file Inspect and Run. Save project edits before starting a project command. Use **Refresh** after changing manifests or installing tools outside the editor. Project commands stream to Output and can be stopped with **⌘.**.

### Mixed-language support

**Open Project → Analyze Codebase → Languages** lists file, line, function, binding, loop and review counts by language. Select a language to filter the scope list. **All languages** clears the filter. **Rescan** shows signed changes since the last scan for languages present in both reports. **Calls & imports** lists potential callers, callees and file imports. Names are matched within a language, so overloads and identically named methods can produce multiple candidates. These links do not resolve dependencies across language boundaries.

Rust and Mini retain their original compiler views. For the other languages, source edits trigger local parsing for token colors. **Inspect** (⌘B) opens and refreshes the syntax tree. Compiler output tabs, Run and Profile require a saved file and a local toolchain. Single-file Run uses the source file’s parent directory. Only use trusted code for tool invocation. The project scanner does not install packages or launch compilers.

| Source | Extra inspection | Run tool |
| --- | --- | --- |
| C, C++ | ARM64 assembly | clang, clang++ |
| Swift | Assembly | swiftc |
| Go, Zig | Assembly | go, zig |
| Python | dis bytecode | python3 |
| JavaScript, TypeScript | V8 module bytecode for JS and erasable TS syntax | Node with built-in TypeScript support |
| JSX, TSX | Syntax tree, JSX syntax is outside the V8 bytecode adapter | bun |
| Java, Kotlin | javap bytecode for conventional entry classes | JDK, kotlinc for Kotlin |
| Ruby, Lua | VM instructions | ruby, lua and luac |
| PHP, Dart, C# | Syntax tree | php, dart, dotnet with file-based app support |

Headers and declaration-only files are for inspection. C# scripts (.csx), Kotlin project classpaths, build-system integration beyond Cargo, bundler transforms and browser environments are outside the single-file runner. A missing or incompatible tool reports a diagnostic. Tree-sitter grammars are bundled, so static inspection works without these tools.

### Explore file dependencies

Open a project and choose **Graph**. If no analysis is available, click **Analyze** to build the graph. Search by file name or path, then select a file. Read the arrows from left to right. **Used by** shows files that reference the selected file. **Uses** shows files it references. Click a neighbor to follow the connection, or choose **Open in Editor**. Use **Rescan** after changing files on disk.

The graph recognizes common Rust modules and use paths, Python imports, relative JavaScript and TypeScript imports, and quoted C/C++ includes. A **Possible** call matches a function name defined in only one file in the same language. Aliases, dynamic loading, package configuration and method dispatch can lead to missing or incorrect links. The graph shows one link per ordered pair of files and prioritizes imports over inferred calls.

### Analyze a codebase

Opening or refreshing a project leaves analysis idle. Click **Analyze** in the sidebar to start. The analysis panel and status bar show the percentage of eligible files processed, including files with errors. Progress stays below 100% until the graph and report are ready. The background scan reads saved source files in all supported languages, including collapsed folders. It skips symbolic links, version-control directories, `target` and `node_modules`. It does not run Cargo, build scripts or project binaries. **Issues** lists unreadable or unparseable inputs. **Analyze** reopens the existing snapshot. **Rescan** refreshes it after external edits.

Search by file, function, variable or finding. Sort by **Bindings** or **Loop O**. Select a scope to inspect line numbers, source excerpts, nesting, branch and call counts, and potential copying or allocation sites. Click a finding to open its saved line. Each Rust pattern name counts as a binding occurrence, including parameters, destructuring, shadowing and loop variables. Constants and statics are listed separately. Mini counts `let` declarations. Dynamic-language assignment targets are counted by distinct name per scope. The decision score adds one to the recognized branch and loop counts. It is a simplified structural indicator. Binding counts do not measure memory use.

Review prompts flag nested loops, common allocation operations, potentially unused names with one spelling occurrence in the file, and repeated function interior lines. These are conservative textual or syntax checks. Review the cited locations before making changes. They cannot establish that code is dead or that an allocation is wasteful.

**Big O availability** covers Rust, Python, C, C++, JavaScript, TypeScript (including TSX), Go, Java, C#, Dart, PHP, Swift, Kotlin, Ruby, Lua, Zig and Mini. **Unknown** means the language is supported but the analyzer could not determine the cost of a particular construct.

**Loop O** estimates how work grows with a single input size `n`. Nested work multiplies and sequential work takes the largest term. The findings show the assumption at each recognized loop or operation.

| Example | Estimate | Reason |
|---|---|---|
| Zig `for (0..n) \|i\| { use(i); }` | O(n) | The range grows with n. |
| Mini `while (n > 1) { n = n / 2; }` | O(log n) | Each step halves the counter. |
| Python `range(10, 0, -1)` | O(1) | All three arguments are literals. |
| C `for (int i = n; i > 0; i--)` | O(n) | The starting value scales with the input. |
| Rust `while n > 1 { n /= 2; }` | O(log n) | Each step halves the counter. |
| Python `for x in sorted(xs)` | O(n log n) | Sorting happens once before the scan. |
| Rust `for x in xs { ys.binary_search(x); }` | O(n log n) | Each iteration performs a logarithmic search. |
| Python `[(x,y) for x in xs for y in ys]` | O(n²) | Both collections are assumed to scale with n. |

Counter recognition assumes positive inputs, stable bounds, no overflow and no additional counter changes. It handles simple comparisons and constant steps, including single-update `while` bodies in supported grammars. Recognized sorts assume comparison sorting with constant-cost comparisons. Library calls are inferred from spelling without type resolution. Unknown bounds, suspected recursion, macros and unmodeled iterator operations can yield **Unknown**. Other calls are excluded. Rust closures are included in the enclosing scope. Selection estimates count only selected loop keywords and calls. Use **Function** for enclosing work and profile representative inputs to verify performance.

### Profile a running workload on macOS

Choose **Profile** in the toolbar. Check the target shown in the header. For a saved Cargo project, select **Dev** or **Release**. Reonix builds with line information and symbols and requires one binary target. Standalone Rust and Mini use the current compiled executable. Each capture launches the target once with no arguments or interactive input. Only profile trusted projects. Cargo may run build scripts. Captures have a 30-second run limit and a 1 MiB console limit. **Stop** cancels the operation.

- **Run CPU** obtains elapsed, user and system time plus available hardware counters and peak memory footprint from macOS `time -lp`. The separate `sample` recording samples thread stacks at a requested 2 ms interval. Waiting threads contribute samples. Programs that finish before sampling starts still show process metrics. Cycles cover the entire run. The ARM64 Cycles tab remains a static estimate.
- **Run Heap** for native binaries uses full malloc stack logging, `leaks --atExit` and `malloc_history -allEvents`. It counts malloc allocation and free events, cumulative bytes, peak live bytes and bytes remaining at exit, including runtime allocations. It excludes VM events and cannot see every custom allocator. Retained memory at exit alone does not establish a leak. Logging adds overhead and can consume significant temporary disk space. The temporary memory graph is captured without block contents and removed after processing.
- **Allocation paths** in Runtime Profiler and Performance Lab ranks heap usage by call path. Expand a row to see the stack and use **Source** where a file and line resolve. **Target only** keeps stacks containing the launched native executable when those frames are available. Paths with the same label can have different callers. The percentage always shows the path’s share of all recorded bytes. Bars scale to the largest visible ranking value across pages.
- For new native captures choose **Allocated** for cumulative traffic, **Live at exit** for memory still held, **Peak live** for the largest simultaneous total on that path, **Largest block** for a single request, **Blocks** for allocation count or **Freed** for bytes matched to free events. Peaks occur at different times and cannot be summed. A high exit value alone does not prove a leak. Heap bytes exclude VM events and differ from process RSS. See the [agent workflow](agent-cli.md#rank-heap-allocation-paths) for JSON queries.
- **Flame graph** reads from bottom to top. Width is inclusive thread sample count or cumulative allocated bytes, relative to the current view. Hover for details. Click to zoom, **Parent** to move up one frame, or **Reset** to restore the complete view. Narrow frames under 0.1% become visible when zooming into their parent. Self weight excludes children. Source locations appear when symbols provide them.

**Python** uses a sampling thread to read Python frames and tracemalloc for peak traced memory and live blocks immediately after the script. Sampling depends on the GIL. The wrapper can affect timings, module state and exit behavior. **Node** uses V8 CPU profiles and a sampled heap profile with a 4 KiB interval. V8 heap weights represent sampled bytes. Other runtimes use macOS process tools where supported. Hardened or system interpreters may reject stack sampling or heap logging. Process counters include runtime overhead.

**Prev.** compares the previous successful capture of the same mode in this document. Switching files or projects resets these values. Use the same input, build settings and environment for comparable runs.

Run `cargo test live_languages -- --ignored --nocapture` to exercise local Clang, Swift, Python, Node, Bun and Ruby adapters. To verify capture on a generated Rust workload, run `cargo test live_capture -- --ignored --nocapture`.

## Performance Lab

Open the **Lab** activity (also View → Performance Lab or `⌘⇧L`). The Lab stores reproducible experiments separately from the active editor and the quick Profile view. Use **Use project / file** to populate a Cargo or single-file workload. Edit its JSON recipe, click **Save workload** (`⌘S`), and select an experiment. **Benchmark** (`⌘R`) builds once, performs warmups, and runs independent measured processes. **Stop** cancels the active operation. Workload commands execute directly as argument arrays; a shell is used only if the recipe explicitly invokes one.

### Test and measure selected code

Save the source file, then use **Test** in the editor toolbar. Choose **Current file**, highlight code and choose **Selected code**, or put the cursor inside a function and choose **Containing function**. The Code inspection popup offers **Test selection** and **Test function** as well. Reonix opens the Lab with a workload for that scope. Use **Run tests** for pass/fail results, **Benchmark** for repeated timing and process counters, or **CPU** and **Heap** for runtime captures. All four actions use the same selected workload. Test reports are saved in History with the command, elapsed time, exit status and actual test output.

- **Rust tests.** A Cargo or standalone Rust test harness is built using the saved source. Reonix matches registered test names to declarations in the selected file, inline modules and ordinary out-of-line modules. It supplies exact qualified names to libtest. A range overlapping several test functions includes those tests. Tests marked `#[ignore]` are excluded by default. Set `rust_tests.include_ignored` to include them. Test runs cover all matching harnesses. For performance measurements with more than one matching harness, set `rust_tests.target` to one of the reported target labels. Cargo doctests, custom harnesses and tests generated solely by macros require an explicit runner command.
- **Ordinary Rust functions and code selections.** The recipe provides a `rust_tests.driver` test body. Edit it to provide arguments, setup and assertions. Standalone drivers compile a temporary test harness with the saved file. A Cargo driver builds a temporary package against the selected package's library. Use `target::` to call public functions and methods. For private or binary-only Cargo functions, write a unit test in the source module and select that test. Select `cargo.profile: "release"` or `rust_tests.optimized: true` for optimized measurements. The generated test recipes start in dev mode.
- **Python.** Source scopes select actual `unittest` cases defined in the file or fill a `python_tests.driver` body for ordinary functions and selected code. Supply inputs and assertions as needed. CPU and heap captures reuse the Python runtime adapters.
- **Other languages and frameworks.** The selected scope creates a named custom workload. Set `command` and optional `build` to your runner and its precise test selectors. **Run tests** checks the exit status and optional `expected_stdout`. The performance actions measure the same command.

Runtime measurements include the selected test harness, assertions, imports and process startup. For microbenchmarks, put representative repeated work and `black_box` (where appropriate) in the test or driver. Test runner output can include variable elapsed times, so generated scopes disable stdout fingerprint comparison by default. Explicit assertions and `expected_stdout` provide correctness checks. Save project edits before starting a run.

For example, with a Cargo project containing a `work` binary accepting an input size:

```json
{
  "name": "Workload scaling",
  "directory": "/absolute/path/to/project",
  "cargo": {
    "package": null,
    "bin": "work",
    "profile": "release",
    "features": [],
    "rustflags": ["-Copt-level=3", "-Ctarget-cpu=native"],
    "debug_info": 1,
    "strip": "none"
  },
  "command": [],
  "build": [],
  "args": ["{n}"],
  "sizes": [1000, 10000, 100000],
  "profile_size": 100000,
  "env": {},
  "build_env": {},
  "stdin": null,
  "expected_stdout": null,
  "verify_stdout": true,
  "warmups": 3,
  "runs": 30,
  "timeout_seconds": 60,
  "regression_percent": 5
}
```

Omitted fields get defaults. For an existing binary or other language, set `cargo` to null and supply `command` (for example `["python3", "work.py"]`), plus an optional `build` command and argument array. `args` append to that command. Use `binary` to name the native file to inspect if the launch command is an interpreter or wrapper. Relative paths are resolved from `directory`; use `./program` for a local executable. Cargo target selection accepts package, bin, profile, features, all_features, no_default_features, rustflags, debug_info and strip. Build flags are persisted with the result, so dev/release, LTO, PGO flags, SIMD target features and other compiler configurations can be compared by editing the recipe. The application does not automatically generate PGO training data.

- **Benchmark** reports median, mean, sample standard deviation, minimum, maximum, interpolated P95/P99 and per-launch elapsed time. Build time and warmups are excluded from measured elapsed summaries. The wall-clock measurement includes starting the timing wrapper and process; use a representative workload long enough to dominate process startup for micro-optimization. Available process counters include CPU times, retired instructions, cycles, IPC, peak footprint, RSS, page faults, context switches and block I/O operations. Missing counters remain absent. The OS timing tool rounds user/system CPU time.
- **Input scaling** replaces `{n}` in the command and arguments for each increasing positive size. It shows the observed local scaling exponent from elapsed medians. Profiles and traces use `profile_size` or the first size. The exponent describes observed behavior over those inputs.
- **Baseline** pins an immutable benchmark, CPU/heap capture, compiler artifact or size report. Run again with the same workload after changing code or build flags. Benchmark comparison checks machine/OS description, target, runtime arguments/environment, run counts, stdin fingerprint and, by default, stable identical stdout fingerprints; deliberate nondeterministic output can use `verify_stdout: false` on both runs. `expected_stdout` enforces exact output bytes on each launch, including warmups. The report displays elapsed speedup and evaluates median changes against the limits below. Keep the system idle and use enough samples for a stable distribution.
- **CPU / Heap** run the prepared target with the recipe arguments, environment, stdin and timeout. Python script mode and Node use runtime-aware profiles. Native stacks use macOS sampling; the first 60 seconds can contribute stacks while process counters cover the whole launch. A flat hotspot list ranks self weight, shows inclusive weight and opens a source location when supplied by the profiler. Flame graphs support zooming and normalized differential stack share, including removed and added paths. The native heap history charts live bytes and peaks over allocation/free event order.
- **Binary size** collects real ARM64 Mach-O section sizes, file bytes and ranked symbol spans. Mach-O symbol spans are estimated from adjacent symbol addresses and section boundaries and include padding. The namespace grouping is an estimate from demangled text symbol names, with ambiguous names grouped as unattributed.
- **Compiler IR** uses the actual Cargo package and selected target configuration to emit MIR, LLVM IR, ARM64 assembly and LLVM optimization remarks. Select a single bin if the project has several. Pin a compiler artifact or binary-size result and use **Compare with baseline** to produce unified diffs of corresponding files.
- **Record trace** integrates the installed Xcode Instruments templates for Time Profiler, CPU Counters, Allocations, System Trace, File Activity, Network, Power Profiler and Swift Concurrency. Leave `trace_attach_pid` null to launch the workload, or specify a running process ID to attach. The selected template controls which event tables/counters are available; hardware, OS and permissions determine recording support. The saved `.trace` opens in Instruments for timeline analysis, including cache/branch counters where provided, memory history, concurrency, I/O and energy. Select **Export** beside a table to save its actual XML. The Lab retains the table of contents and reports the real tool error if recording or export fails.

The Lab stores recipes, results, logs and native trace bundles in `~/Library/Application Support/Reonix/Lab` (override with `REONIX_LAB_PATH`). Every experiment has its own directory. History restores completed reports across launches; **Load workload** restores their recipe and **Reveal files** opens the result directory in Finder. Benchmarks include raw JSON and long-format CSV; profiles include the call tree and underlying tool output where available. Trace and malloc histories can use substantial disk space. Recipes contain the environment overrides you enter and are saved locally. Use saved, trusted code and keep the workload, input data, toolchain and system conditions consistent between measurements.

Verify end-to-end features with `cargo test --workspace`, `cargo test -p reonix live_lab_profile_arguments_environment_and_stdin -- --ignored --nocapture`, and `cargo test -p reonix live_lab_trace_and_export -- --ignored --nocapture`. The last two use the installed runtime and macOS recording tools.

### Optimize a workload

From the repository root, build once with `cargo build --release --locked -p reonix`. Each command below runs a separate example. Review workload commands before running them. The runner stores experiments in Lab History and returns the exit status from `reonix check`.

```sh
python3 scripts/optimize.py benchmarks/profile.json --profiles
python3 scripts/optimize.py benchmarks/micro.json
python3 scripts/optimize.py benchmarks/micro-python.json
```

To run your own workload, copy a recipe, set an absolute `directory`, choose representative inputs and set budgets. Use `--baseline RUN_ID` to compare with a compatible saved report. A recipe without budgets requires a baseline. The optional `--profiles` flag executes two additional launches of a regular workload. Use it only when repetition is safe. Profile one implementation at a time. The Python adapter expects the script directly after the interpreter.

In the app, paste the JSON into **Performance Lab → Workload** and choose **Benchmark**, **CPU** or **Heap**. Set the directory to the repository root when starting the app from Finder. Open saved results from **History**. The Rust example requires a writable `target` directory.

#### In-process A/B benchmarks

[The Rust driver](../benchmarks/micro_demo.rs) imports [micro.rs](../benchmarks/micro.rs). [The Python driver](../benchmarks/micro.py) provides the same `pair(baseline, candidate)` interface. Use deterministic, repeatable functions. Prepare input outside the calls. For Rust, apply `black_box` to inputs. Both helpers check equality before and after measurement. The timing includes call, loop and result disposal costs. Mutable state, compiler transformations and shared caches can affect results. Use separate correctness tests as well.

Set `performance.microbenchmark` to true. Each independent launch measures both variants inside one process. The driver calibrates each batch to roughly 2 ms or more, up to 2²⁸ iterations. Calibration warms the code before a separate measured batch. Measured launches alternate AB and BA. Warmup launches are discarded. The first stdout line must be JSON `[[baseline_batch_ns,iterations],[candidate_batch_ns,iterations]]` in logical A/B order. Remaining bytes count as output for verification. The total limit is 16 KiB. Custom drivers must respect `REONIX_ORDER` and provide accurate timings.

Elapsed time, scaling and time budgets use candidate time per invocation. Leave `operations_per_launch` unset and `size_is_operations` false. The median of paired A/B ratios gives speedup. Values above 1 favor B. The 95% sign-test interval requires six pairs and assumes independent, similarly distributed ratios. The optional `min_paired_speedup` budget checks the point estimate. Inspect the interval and drift before claiming a speedup. Process counters and RSS cover both variants, calibration and runtime startup. CSV and JSON keep batch sizes, durations and launch time. Comparing a regular benchmark with a microbenchmark is rejected.

#### Optimization opportunities

New CPU and heap captures rank source functions by measured weight. Each stack contributes its self weight once at the nearest frame with a project source location. A library call can therefore contribute to its caller. The app shows up to 12 functions and eight weighted line links per function. Select a line to open the current file. Weights describe the recorded samples or heap bytes. CPU samples may include waits. Python heap captures represent live traced bytes and V8 uses sampled bytes.

Coverage shows how much recorded weight maps to saved rows. Analysis considers the 128 heaviest mapped files and retains up to 1,000 functions. Missing symbols, unsupported files, parser errors, generated code and stale line data can reduce accuracy. Older captures require a new recording for this view. Keep sources and binaries in sync. See [agent commands](agent-cli.md#rank-functions-and-track-revisions) to join CPU and heap results.

Static estimates are heuristic. Rust scans recognize direct traversal of disjoint slice chunks and distinguish a directly bound loop-local `collect` or `to_vec` with simple read-only uses from potentially retained collections. JSON `space.basis` records the assumption. `space.cumulative_items` estimates total items at the same site across iterations. Other uses, shadowing, macros, unresolved method types and implicit captures can obscure lifetimes. The analyzer follows selected same-file Rust calls and cannot prove peak memory. See [advanced tools and ownership limits](advanced.md).

### Performance budgets and measurement quality

Add an optional `performance` object to the workload. The example below assumes each process performs 10,000 operations. Replace the limits with values for your workload. Omit any check you do not need.

```json
{
  "performance": {
    "operations_per_launch": 10000,
    "max_median_ms": 50,
    "max_p95_ms": 80,
    "max_peak_rss_mib": 128,
    "min_ops_per_second": 200000,
    "max_cv_percent": 10,
    "rss_regression_percent": 10
  }
}
```

For variable workloads where each item represents one operation, replace `operations_per_launch` with `"size_is_operations": true` and provide `sizes`. Both ops/s and ns/op use the median launch time including startup. They estimate amortized cost. They cannot tell you the latency of individual calls.

**Budgets** apply to each input independently. Peak RSS takes the largest observed RSS over all measured launches. A missing required measurement fails its budget. The sample coefficient of variation (CV) is standard deviation divided by mean, expressed as a percentage. **Second half** compares the last half's median to the first half's median for six or more launches, skipping the middle launch for odd counts. From eight samples, the chart highlights values beyond the quartiles by more than 1.5 interquartile ranges. Every sample stays in the results. Use **Copy summary** for a Markdown table of all inputs or **Reveal files** to open the saved `summary.md` for new benchmarks.

**Baseline** evaluates elapsed time using `regression_percent` (default 5). Set `performance.rss_regression_percent` to also compare median RSS. Other counters such as IPC help diagnose changes and do not trigger regressions. The current recipe sets the limits. Operation counts must match.

The median interval uses a two-sided binomial sign test with at least 95% coverage under independent, identically distributed launches. It needs six observations. The change interval combines two 97.5% median intervals using the lowest and highest possible ratios within those bounds. It needs at least seven observations per report. A regression requires the whole change interval to exceed the limit. An interval crossing the limit or too few samples gives an inconclusive result. Coverage applies per comparison. Check for drift or background activity before interpreting results.

See [automated checks](agent-cli.md#automated-performance-checks) for CI usage.

## Explore the Mini pipeline

1. Edit the source or choose an example, then **Compile** (`⌘B`).
2. Select a phase to inspect the state at the end of that phase.
3. Use **Replay**, previous/next operation, phase jumps, or the position slider to explore the trace. Native tool invocations are recorded at tool boundaries.
4. Select a graph node or instruction to highlight its source and inspect its provenance. Phase views start at a readable scale. Use **Focus selected node** to read a large graph at 100%, **Fit overview** to show its full extent, drag to pan, and `⌘` + scroll to zoom. Fitted views follow window resizing; manual pan and zoom preserve your camera.
5. Use **Text** and the Find field for a searchable artifact list. The semantic view switches between scopes and a typed AST; optimization offers before/after IR; ARM64 offers instructions and stack slots.
6. **Run** (`⌘R`) executes the current source revision's native binary. Output and exit status appear below. **Stop** (`⌘.`) cancels execution or compilation.

Editing invalidates the previous compilation and executable. Backward stepping restores recorded compiler state and does not rerun the program or repeat tool invocations. The interface shows build readiness separately from the trace position.

**Open File** and **Save** operate on UTF-8 text files; `.mini` and `.rs` enable their respective compiler modes. Unsaved edits are protected when replacing the document or closing the window. In **Build log**, use **Export executable** to keep a standalone native program, or the folder button to inspect the generated assembly, object, runtime helper, and executable. Temporary build files are removed when their build is released.

| Shortcut | Action |
| --- | --- |
| `⌘B` / `⌘R` / `⌘.` | Compile / Run / Stop |
| `F5` | Play or pause the trace |
| `F10` / `⇧F10` | Next / previous operation |
| `⌥→` / `⌥←` in graph | Next / previous phase |
| `Space` in graph | Play or pause; Space still types normally in the editor |
| `↑` / `↓` in graph | Inspect previous / next artifact |
| `Return` in graph | Focus the selected artifact |
| `⌘O` / `⌘⇧O` | Open File / Open Project |
| `⌘⇧E` | Toggle the project explorer |
| `↑` / `↓`, `←` / `→`, `Return` / `Space` in project tree | Select, navigate folders, open selection |
| `⌘S` / `⌘⇧S` | Save / Save As |
| `⌘N` / `⌘W` | New File / Close Tab |
| `⌃Tab` / `⌃⇧Tab` | Next / Previous tab |
| `⌘F` | Find in the active file |
| `⌘⇧B` / `⌘J` | Toggle compiler / output view |
| `⌘I` | Toggle the inspector |
| `⌘,` | Open or close Settings |
| `` ⌃` `` | Toggle the integrated Terminal |

**Terminal** opens an interactive login shell in the project root, the active file’s directory, or your home directory. Use the toolbar terminal icon or the Terminal tab in the lower panel. Drag the panel divider to resize it, scroll to see previous output, select text to copy with `⌘C`, paste with `⌘V`, and interrupt shell commands with `⌃C`. Hiding the Terminal keeps its shell session alive. Restart opens a fresh shell in the current project directory.

The app defaults to a black and red theme, with Light and System appearance options. At narrow widths, Diagram and Inspector become tabs.

## Mini language

```c
let n = 5;
let result = 1;
while (n > 1) {
    result = result * n;
    n = n - 1;
}
print(result);
```

Declarations, assignments, and `print` end with a semicolon. `if (condition) { ... } else { ... }` and `while (condition) { ... }` require braces. Declarations require an initializer; variable types are inferred and remain fixed. A nested block may shadow an outer name, and its initializer can refer to the outer binding.

| Category | Supported |
| --- | --- |
| Values | Decimal signed 64-bit integers, `true`, `false` |
| Arithmetic | `+`, `-`, `*`, `/`, `%`, unary `-` |
| Comparison | `<`, `<=`, `>`, `>=` for integers; `==`, `!=` for values of the same type |
| Boolean | `!`, short-circuit `&&` and `||`; conditions require `bool` |
| Output | `print(expression);` prints one decimal integer or boolean per line |
| Comments | `// line comment` and non-nesting `/* block comment */` |
| Names | ASCII letters, digits, and `_`, beginning with a letter or `_` |

Arithmetic wraps as signed 64-bit two's-complement arithmetic. Division truncates toward zero; the remainder has the dividend's sign. `i64::MIN / -1` wraps to `i64::MIN`. Division and remainder by zero report a runtime error and exit with status 1. Integer/boolean conversions are not implicit. Unicode is supported in comments, and source locations use UTF-8 byte spans internally.

User-defined functions, strings, floats, arrays, pointers, imports, SSA, register allocation, and native debugger stepping are outside this version.

## Implementation

`compiler-core` contains the handwritten lexer, recursive-descent/Pratt parser, scope/type checking, non-SSA three-address IR, optimizations, ARM64 backend, and typed trace. Checkpoints every 128 events use persistent maps so replay can seek without copying every artifact at every checkpoint. Public entry point: `compiler_core::compile(source, &CompileOptions)` returns a `CompilationReport`, including partial artifacts and diagnostics on failure.

`reonix` (in `crates/compiler-app`) owns the GPUI editor, deterministic diagram layouts, source decorations, playback, document state, native subprocesses, and application packaging. Compiler and process work runs off the UI thread; generation checks reject stale results. Local variables and temporaries use stack slots, with explicit caller-saved scratch registers. A small bundled C helper handles printing and runtime errors using fixed-signature calls.

Limits: 2 MiB per file opened in the editor; compiler limits are 64 KiB source, 256 syntax/expression nesting levels, 100,000 compiler events, 10-second execution, and 1 MiB combined stdout/stderr. Reaching a compiler limit returns a diagnostic and retains the partial trace.

## Verify

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
cargo doc --workspace --no-deps
cargo build --release
```

Tests cover syntax, types, lexical scopes, control flow, wrapping arithmetic, short-circuiting, optimization correctness, source spans, trace determinism and seeking, native ARM64 execution, runtime failures, process limits, and GPUI interaction/state. Native execution tests require the macOS toolchain. The GUI tests use GPUI's headless test platform.

GPUI Kit is pinned to 0.9.0 with its matching upstream GPUI snapshot; the Cargo lockfile is part of the project.
