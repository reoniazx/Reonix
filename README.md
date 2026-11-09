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

The graphs are projections of compiler records and emitted files. Inspector details retain those records and their provenance. **Raw output** shows the unmodified dump for the selected phase; the build folder contains the original files and MIR pass snapshots. Display IDs belong to the viewer; original rustc IDs remain in the raw dump and direct fields.

**Replay is recorded-artifact inspection**, not an instrumented debugger of rustc's internal instruction execution. AST records are visited in dump order; MIR snapshots follow their file/pass ordering, not a claim about interleaved compiler query execution. Seeking does not recompile or rerun external tools. Graphs show up to 4,000 nodes per tree/token view and at most 2,000 local MIR snapshots; full raw files remain available in the build folder. Individual frontend dumps have a 32 MiB inspection limit.

If compilation fails, successful earlier artifacts remain inspectable. Rust may emit error-recovery MIR despite a type error; the viewer preserves it exactly and keeps the build failed. Stages that emitted nothing show that fact. A failed build never becomes runnable.

- **New Rust** (`⌘N`) creates an unsaved `.rs` document; **Open** detects `.rs` files; Save suggests `program.rs`.
- Editing includes Tree-sitter Rust highlighting, line numbers, automatic indentation/pairing, undo/redo, and find (`⌘F`). Lifetime apostrophes remain unpaired.
- Type a word or press `⌃Space` for lexical keywords, standard names, macro names, and document identifiers. Semantic method completion and rust-analyzer integration are not implemented.
- **Format** (`⌘⇧F`) uses rustfmt with edition 2024 and preserves undo history.
- **Compile** (`⌘B`) collects all available stages and builds the executable. **Run** (`⌘R`) builds when necessary and streams stdout/stderr. **Stop** (`⌘.`) cancels compilation or execution.
- **Diagnostics** has red errors and amber warnings. Click a diagnostic to select its source span.
- Select a phase, then a graph node to inspect its actual fields and source. Use **Raw output**, Find, Copy, Fit overview, pan/zoom, and the inspector as needed. Optimization toggles rustc `opt-level` 0/2.

Rust mode supports a single-file binary and the standard library. Cargo workspaces, external dependencies, multi-file projects, interactive stdin, semantic IDE services, and native program debugger breakpoints are outside this version. Compiler/MIR debugging facilities are documented in the [Rust compiler guide](https://rustc-dev-guide.rust-lang.org/mir/debugging.html) and [unpretty reference](https://doc.rust-lang.org/unstable-book/compiler-flags/unpretty.html).

## Explore the Mini pipeline

1. Edit the source or choose an example, then **Compile** (`⌘B`).
2. Select a phase to inspect the state at the end of that phase.
3. Use **Replay**, previous/next operation, phase jumps, or the position slider to explore the trace. Native tool invocations are recorded at tool boundaries.
4. Select a graph node or instruction to highlight its source and inspect its provenance. Phase views start at a readable scale. Use **Focus selected node** to read a large graph at 100%, **Fit overview** to show its full extent, drag to pan, and `⌘` + scroll to zoom. Fitted views follow window resizing; manual pan and zoom preserve your camera.
5. Use **Text** and the Find field for a searchable artifact list. The semantic view switches between scopes and a typed AST; optimization offers before/after IR; ARM64 offers instructions and stack slots.
6. **Run** (`⌘R`) executes the current source revision's native binary. Output and exit status appear below. **Stop** (`⌘.`) cancels execution or compilation.

Editing invalidates the previous compilation and executable. Backward stepping restores recorded compiler state and does not rerun the program or repeat tool invocations. The interface shows build readiness separately from the trace position.

**Open** and **Save** operate on UTF-8 `.mini` and `.rs` files. Unsaved edits are protected when replacing the document or closing the window. In **Build log**, use **Export executable** to keep a standalone native program, or the folder button to inspect the generated assembly, object, runtime helper, and executable. Temporary build files are removed when their build is released.

| Shortcut | Action |
| --- | --- |
| `⌘B` / `⌘R` / `⌘.` | Compile / Run / Stop |
| `F5` | Play or pause the trace |
| `F10` / `⇧F10` | Next / previous operation |
| `⌥→` / `⌥←` in graph | Next / previous phase |
| `Space` in graph | Play or pause; Space still types normally in the editor |
| `↑` / `↓` in graph | Inspect previous / next artifact |
| `Return` in graph | Focus the selected artifact |
| `⌘O` / `⌘S` / `⌘⇧S` | Open / Save / Save As |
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

Limits: 64 KiB source, 256 syntax/expression nesting levels, 100,000 compiler events, 10-second execution, and 1 MiB combined stdout/stderr. Reaching a compiler limit returns a diagnostic and retains the partial trace.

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
