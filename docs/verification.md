# Verification record

Verified on an Apple Silicon Mac on 2026-11-09. The release executable is a native Mach-O ARM64 binary.

## Automated checks

The following commands completed successfully:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
cargo doc --workspace --no-deps
sh scripts/bundle-macos.sh
codesign --verify --strict "target/release/RustPiler.app"
```

The initial release verification covered 30 passing tests:

- 15 compiler tests cover parsing and precedence, types and scopes, branches and loops, short-circuiting, signed integer boundaries, optimization and traps, Unicode source spans, partial diagnostics, cancellation, limits, and deterministic checkpoint replay.
- 8 headless GPUI tests cover synchronized playback/source selection, keyboard focus, stale compilation and save results, compact Inspector tabs, streamed console chunks, readable initial graph framing at 1280×800, 1440×900, and 1600×1000; plus Rust/Mini language switching, Rust artifact tabs at 1000px, diagnostic navigation, the Format shortcut while editing, and stale Rust build/format results.
- 3 native integration tests compile and execute generated ARM64 programs, compare optimized and unoptimized output, exercise division errors and process limits, compare randomized arithmetic with Rust wrapping semantics, and access large stack frames.
- 3 Rust toolchain tests build and execute factorial with real rustc, inspect emitted MIR/LLVM IR/assembly, preserve Unicode source spans, distinguish nonfatal warnings from errors, format valid source, reject invalid source/cancellation, and offer lexical completions.
- 1 diagram test checks that graph representations cover the replayed artifacts.

## Native application checks

The bundled release application compiled and ran the constant-folding example, printed `14`, and reported exit status 0. A native development run of the factorial example printed `120` and reported exit status 0.

The release interface was captured at 1280×800 and 1600×1000 in light and dark appearances, and at the default 1440×900 in dark appearance. The 1000×680 minimum workspace was captured with both the Diagram and Inspector tabs active. Captures include the native title bar and are stored at Retina resolution in the ignored `.impeccable/review/` directory.

A fresh interface reviewer checked all eight release captures and sampled the related UI code. The review found one material issue: the initial tree's fitted labels were too small. A single correction batch tightened tree geometry, preserved readable phase-view text, and fitted against the actual canvas size. The reviewer re-opened all eight replacement captures, scored that fix resolved, observed no visible regressions in those captures, and returned `ship` for that verdict's scope. Uncaptured compiler-phase renders, live keyboard interaction, and VoiceOver were outside the visual review; keyboard and playback behavior have separate headless tests above.

The local bundle uses an ad-hoc signature. Distribution signing, notarization, and testing on other operating systems are outside this verification.

## Rust workspace update

Rust is now the default document mode. The release bundle was rebuilt and its ad-hoc signature verified. Headless and toolchain tests passed together with formatting, warning-free Clippy, and rustdoc. The live app ran `Hello, Rust!`, reported status 0, formatted source with rustfmt, and displayed E0308 for an intentional type mismatch; selecting the diagnostic selected `"wrong"` in the source. A shortcut collision with the editor’s Find/Replace command was found and corrected with an editor-context binding, covered by a regression check.

Rust screenshots are kept in `.impeccable/review/rust-release-default.png`, `rust-release-error-dark.png`, and `rust-release-error-light.png`. Live visual evidence covers the default macOS window in both appearances; the 1000px Rust layout has headless interaction coverage. Cargo projects, semantic rust-analyzer completion, interactive stdin, and debugger stepping are outside this version.

A fresh finish reviewer returned `ship` for the three Rust release captures and sampled product behavior, with no material visual fixes. The final documentation pass recorded the Rust default layout in DESIGN.md and both surface briefs while preserving existing tokens and Mini behavior. The review did not visually cover completion popups, focus rings, warnings, active work, cancellation, timeouts, or the minimum-width Rust render; automated coverage is described above. The existing design sidecar remains the preserved Mini-focused snapshot.

## Seven-stage Rust pipeline

The Rust adapter now obtains real tokens from the installed nightly `rustc_lexer`, AST/HIR/THIR from rustc's `-Zunpretty` files, local MIR snapshots from `-Zdump-mir=all`, ARM64 assembly from rustc, and native bytes from llvm-objdump. It was verified with nightly 1.101.0 (d080e7dff 2026-09-27), with rustc-dev installed. The stable host application remains on Rust 1.98.

The workspace now has 32 passing tests (15 core, 17 app). The additional pipeline tests require actual nightly compiler files, verify nonempty real graphs in all seven stages, check Unicode source provenance and actual MIR block edges, compare built/optimized MIR with raw files, and exercise syntax/type errors without substituting data for missing stages. Existing Rust and Mini tests remain passing. The latest complete test log is `.impeccable/review/rust-pipeline-tests.txt`. Formatting, Clippy with all targets/features and denied warnings, rustdoc, release packaging and strict signature verification passed.

Compiler snapshots are genuine outputs; the viewer's record IDs, graph geometry and artifact-inspection order are presentation. Replay is not an internal rustc execution debugger. Failed compilation may still emit recovery MIR; it remains failed and non-runnable, and that MIR is preserved as emitted. Each frontend graph is capped at 4,000 nodes; all raw emitted text remains accessible, with a 32 MiB frontend dump limit. Up to 2,000 local MIR snapshots are graphed; additional files remain in the build directory.

The final seven named Rust pipeline screenshots were verified at the user's actual 1800×1094 logical macOS window including titlebar (3600×2188 at 2×). Each filename was paired with its live AX diagram title. Live execution from that compilation printed `Hello, Rust!` and exited 0; a live intentional E0308 retained the real AST and marked the build failed. The full visual review requested one truth fix: remove sequential arrows between independent ARM64 symbol groups. Rust now has no such edges, while Mini retains its original behavior; a regression assertion protects this. The reviewer reopened the replaced ARM64 capture, observed `7 nodes · 0 edges`, scored the material fix resolved, and returned `ship` for that scored fix. The full review and verdict are `.impeccable/review/rust-pipeline-finish-review.md`. Minimum-size rendering, hover/focus and uncaptured runtime/error states are outside that visual verdict.

## Unified window toolbar

The native title bar and command toolbar now occupy a single 52px row, using GPUI Kit's `TitleBar` and its matching window options. macOS retains its native traffic-light controls, centered in that row, while the source header retains the document name and unsaved indicator. The toolkit supplies window dragging and the system double-click action.

The updated native development bundle was visually inspected at 1440×900 and the minimum 1000×680. Both captures show one header row with every existing command visible and clear of the native window controls. Scoped self-review verdict: ship for the merged-header layout at these two sizes. Native dragging, double-click behavior, full-screen transitions, and VoiceOver were not exercised in this visual pass.

Formatting, Clippy across all workspace targets/features with denied warnings, all 32 workspace tests, and rustdoc passed after the change. The release bundle was rebuilt, passed strict code-signature verification, and opened successfully. The final layout detector reported no findings.

## RustPiler name

The application was renamed to RustPiler on 2026-11-09. Window titles, the toolbar, the application menu, keyboard contexts, temporary directory prefixes, package metadata, and documentation use the new name. Cargo builds the `rustpiler` executable, and the macOS packaging script creates `target/release/RustPiler.app` with bundle identifier `dev.rustpiler.app`.

Formatting, Clippy across all workspace targets/features with denied warnings, all 32 workspace tests, rustdoc, the release packaging script, and strict code-signature verification passed after the rename. The source plist and bundle script also passed their syntax checks.

## Project explorer

The current workspace has 40 passing tests (15 core, 25 app). After the final file-switch race fix, formatting, Clippy across all workspace targets/features with denied warnings, all workspace tests, rustdoc, release packaging, and strict code-signature verification passed. Added coverage checks folders-first lazy listings, expansion-preserving refresh, symbolic-link recursion prevention, UTF-8/editor-size limits, opening and saving project text files, keyboard navigation, unsaved-edit cancellation and failed reads, stale file/directory results, folder-picker document preservation, and command visibility at 1000×680, 1280×800, and 1440×900.

Live checks exercised the native folder picker, directory expansion, keyboard navigation, and opening the actual `Cargo.toml` as editable text. The scoped dark-appearance captures are `.impeccable/review/project-1440-dark.png`, `project-text-1440-dark.png`, and `project-compact-dark.png`, covering 1440×900 and 1000×680 logical windows. A fresh finish reviewer returned `ship` with no material fixes for these three captures and sampled source behavior; the review is `.impeccable/review/project-finish-review.md`. Light appearance, transient states, VoiceOver, and uncaptured resize extremes are outside that visual verdict.

The documentation records the project tree and current-file editing/build boundary. Existing DESIGN.md tokens and the Mini-focused `.impeccable/design.json` snapshot are preserved; this feature adds no visual system replacement. Project folders can be browsed, while Cargo workspace/dependency/module builds remain unsupported. The 2 MiB text editor limit is separate from the 64 KiB compiler source limit.
