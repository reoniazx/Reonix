# RustPiler

A native Rust + GPUI workbench for writing Rust and inspecting all seven compiler stages using actual nightly rustc artifacts. It also retains the handwritten Mini compiler and its linked operation trace.

## Run

Requires an Apple Silicon Mac, macOS 15 or later, stable Rust 1.98 or later, and Xcode with its command-line tools selected. GPUI renders with Metal. The native compiler uses `xcrun clang` and `xcrun llvm-objdump` from Xcode.

```sh
cargo run --release -p rustpiler
```

For a development build:

```sh
cargo run -p rustpiler
```

The first build downloads and compiles GPUI Kit. The application opens a Rust hello-world example and builds it with `rustc`. **Run** executes it. Choose **New Rust** (`⌘N`) to start a file, or select Rust factorial/ownership examples from **Examples**. The same menu also contains the original Mini examples.

Rust inspection needs nightly with `rustc-dev`; formatting uses the stable `rustfmt` component. See the setup commands below. The app also searches `CARGO_HOME/bin` and `~/.cargo/bin`, so launching the bundle from Finder works when those tools are absent from Finder’s `PATH`.

To create a local application bundle:

```sh
sh scripts/bundle-macos.sh
open "target/release/RustPiler.app"
```

Pass `debug` to the bundle script for a faster development build. Bundles are signed locally with an ad-hoc signature, suitable for this Mac. Distribution signing/notarization is not configured.

For layout verification, launch the bundled executable with `--window-size=1280x800` (or another size). Normal launches use 1440×900.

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

**6 ARM64 → Cycles** opens a source-to-assembly comparison for both Rust and Mini. Click either side to highlight the source, hover to read truncated text, or click **By line** to sort by estimated cost. The bar shows each line’s total relative to the most expensive mapped line. Blue means below 40%, amber means 40% to under 75%, and red means 75% or more. Unmapped instructions are counted separately. During replay the view includes only instructions reached so far.

Cycle estimates use a simple teaching model. Each emitted instruction counts once, including instructions on mutually exclusive paths. Divide and square root cost 12, loads 4, selected multiply and floating-point operations 3, stores 2, and other instructions 1. These weights are illustrative. They do not measure hardware cycles, execution frequency, cache effects, instruction overlap, or time inside function calls.

The graphs are projections of compiler records and emitted files. Inspector details retain those records and their provenance. **Raw output** shows the unmodified dump for the selected phase; the build folder contains the original files and MIR pass snapshots. Display IDs belong to the viewer; original rustc IDs remain in the raw dump and direct fields.

**Replay is recorded-artifact inspection**, not an instrumented debugger of rustc's internal instruction execution. AST records are visited in dump order; MIR snapshots follow their file/pass ordering, not a claim about interleaved compiler query execution. Seeking does not recompile or rerun external tools. Graphs show up to 4,000 nodes per tree/token view and at most 2,000 local MIR snapshots; full raw files remain available in the build folder. Individual frontend dumps have a 32 MiB inspection limit.

If compilation fails, successful earlier artifacts remain inspectable. Rust may emit error-recovery MIR despite a type error; the viewer preserves it exactly and keeps the build failed. Stages that emitted nothing show that fact. A failed build never becomes runnable.

- **New Rust** (`⌘N`) creates an unsaved `.rs` document; **Open File** detects `.rs` files; Save suggests `program.rs`.
- Editing includes Tree-sitter Rust highlighting, line numbers, automatic indentation/pairing, undo/redo, and find (`⌘F`). Lifetime apostrophes remain unpaired.
- Type a word or press `⌃Space` for lexical keywords, standard names, macro names, and document identifiers. Semantic method completion and rust-analyzer integration are not implemented.
- **Format** (`⌘⇧F`) uses rustfmt with edition 2024 and preserves undo history.
- **Compile** (`⌘B`) collects all available stages and builds the executable. **Run** (`⌘R`) builds when necessary and streams stdout/stderr. **Stop** (`⌘.`) cancels compilation or execution.
- **Diagnostics** has red errors and amber warnings. Click a diagnostic to select its source span.
- Select a phase, then a graph node to inspect its actual fields and source. Use **Raw output**, Find, Copy, Fit overview, pan/zoom, and the inspector as needed. Optimization toggles rustc `opt-level` 0/2.

Rust mode compiles the current file as a single-file binary with the standard library. You can browse a project folder and edit its files, but Cargo workspace builds, external dependencies, and multi-file module builds are outside this version, along with interactive stdin, semantic IDE services, and native program debugger breakpoints. Compiler/MIR debugging facilities are documented in the [Rust compiler guide](https://rustc-dev-guide.rust-lang.org/mir/debugging.html) and [unpretty reference](https://doc.rust-lang.org/unstable-book/compiler-flags/unpretty.html).

## Open a project folder

Choose **File → Open Project…** (`⌘⇧O`), or choose **Open Project…** from the toolbar's **Open** menu. The menu also offers **Open File…** (`⌘O`). Opening a folder shows the project tree beside the editor and retains the current document, including unsaved edits. Toggle the sidebar with `⌘⇧E` or the toolbar sidebar button; drag its divider to resize it from the default 220px within 180–360px.

Folders appear before files and load in the background when expanded. Click a folder to expand or collapse it, and click a file to edit it. With the tree focused, use `↑` / `↓` to select, `←` / `→` to navigate folders, and `Return` or `Space` to open the selection. **Refresh** rereads the listing while preserving expanded folders. Saving a file inside the project refreshes the tree; a new document's Save dialog starts in the project root.

The editor opens UTF-8 text files, including `.rs`, `.mini`, `Cargo.toml`, and `README.md`. Switching files protects unsaved edits with a Cancel/Discard prompt; save first to retain them. A failed read keeps the current document. Binary, non-UTF-8, and files larger than the **2 MiB editor limit** report an error. **Compile** inspects a single Rust or Mini file with a **64 KiB compiler source limit**. This inspection cannot resolve Cargo dependencies.

When the opened folder contains `Cargo.toml`, **Cargo Run** (`⌘R`) runs `cargo run` from that folder with its manifest. Select a saved Rust file or the manifest inside the project, or leave the initial unedited Rust example open. Save edits before running. Opening the folder or a project file does not run Cargo. Run only trusted projects because Cargo can execute build scripts and project code. Cargo chooses the default target and prints any errors in **Output**. Cargo runs keep the 1 MiB output limit but have no 10-second deadline. Use **Stop** (`⌘.`) to end a build or long-running app.

### Analyze a codebase

Use **Analyze Codebase** in the Project sidebar. The background scan reads saved Rust and Mini files, including collapsed folders. It skips symbolic links, version-control directories, `target` and `node_modules`. It does not run Cargo, build scripts or project binaries. **Issues** lists unreadable or unparseable inputs. **View analysis** reopens the snapshot. **Rescan** refreshes it after external edits.

Search by file, function, variable or finding. Sort by **Bindings** or **Loop O**. Select a scope to inspect line numbers, source excerpts, nesting, branch and call counts, and potential copying or allocation sites. Click a finding to open its saved line. Each Rust pattern name counts as a binding occurrence, including parameters, destructuring, shadowing and loop variables. Constants and statics are listed separately. Mini counts `let` declarations. A binding count does not tell you how much memory a program uses.

**Loop O** models explicit loop nesting. Each variable-size iteration is assumed to run n times, literal ranges and arrays have fixed length, and sequential loops use the maximum degree. Individual loop labels estimate how often their bodies run across enclosing loops. Unbounded loops, suspected recursion, macros and common iterator or sorting calls can make a scope **Unknown**. This syntactic estimate excludes callee costs and does not resolve types, conditional compilation, macro expansion or cross-file call graphs. Closures are included in their enclosing scope. Check suspected hot spots against representative runtime measurements.

### Profile a running workload on macOS

Choose **Profile** in the toolbar. Check the target shown in the header. For a saved Cargo project, select **Dev** or **Release**. RustPiler builds with line information and symbols and requires one binary target. Standalone Rust and Mini use the current compiled executable. Each capture launches the target once with no arguments or interactive input. Only profile trusted projects. Cargo may run build scripts. Captures have a 30-second run limit and a 1 MiB console limit. **Stop** cancels the operation.

- **Run CPU** obtains elapsed, user and system time plus available hardware counters and peak memory footprint from macOS `time -lp`. The separate `sample` recording samples thread stacks at a requested 2 ms interval. Waiting threads contribute samples. Programs that finish before sampling starts still show process metrics. Cycles cover the entire run. The ARM64 Cycles tab remains a static estimate.
- **Run Heap** uses full malloc stack logging, `leaks --atExit` and `malloc_history -allEvents`. It counts malloc allocation and free events, cumulative bytes, peak live bytes and bytes remaining at exit, including runtime allocations. It excludes VM events and cannot see every custom allocator. Retained memory at exit alone does not establish a leak. Logging adds overhead and can consume significant temporary disk space. The temporary memory graph is captured without block contents and removed after processing.
- **Flame graph** reads from bottom to top. Width is inclusive thread sample count or cumulative allocated bytes, relative to the current view. Hover for details. Click to zoom, **Parent** to move up one frame, or **Reset** to restore the complete view. Narrow frames under 0.1% become visible when zooming into their parent. Self weight excludes children. Source locations appear when symbols provide them.

To verify capture on a generated Rust workload, run `cargo test live_capture -- --ignored --nocapture`.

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
| `⌘I` | Toggle the inspector |

The app starts in system appearance and offers a light/dark toggle. At narrow widths, Diagram and Inspector become tabs.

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

`rustpiler` (in `crates/compiler-app`) owns the GPUI editor, deterministic diagram layouts, source decorations, playback, document state, native subprocesses, and application packaging. Compiler and process work runs off the UI thread; generation checks reject stale results. Local variables and temporaries use stack slots, with explicit caller-saved scratch registers. A small bundled C helper handles printing and runtime errors using fixed-signature calls.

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
