# RustPiler workspace

Visitor mode: Operate. Primary user: compiler developer on an Apple Silicon Mac. User-approved direction: native debugger workspace, pinned by the supplied Mini-workbench screenshot. Code-first implementation; no shipping raster assets.

## Direction contract

**THESIS:** Make source traceable through real compiler results. Rust and Mini share connected source, seven phases, active representation, inspector, and trace; Rust visualizes actual nightly compiler artifacts.

**OWN-WORLD:** Native developer-tool chrome, restrained cool neutral surfaces, semantic blue/purple/green/amber accents, system sans-serif controls, and monospace code. Borders divide functional regions; compiler diagrams and original emitted text carry the visual interest. Errors are red and warnings amber.

**STORY:** Start in Rust, edit with Tree-sitter highlighting, lexical keyword/document-identifier completion, native brackets/indentation, Format, and file actions. Compile collects real nightly rustc_lexer tokens, AST, HIR/typed THIR, built/lowered MIR and LLVM IR, optimization snapshots, ARM64 assembly, and linked/disassembled native output. Inspect diagrams, Raw output, and source-linked diagnostics; Run builds when necessary. Mini examples retain their original compiler pipeline. Failures preserve actual partial artifacts; absent stages remain absent.

Open Project (`⌘⇧O`) adds a directory tree to browse a local project and select files; the toolbar Open menu offers both project and file actions. Folder opening retains the current document. File switching protects unsaved edits, while manifests and documentation open as plain UTF-8 text without compiler actions. Folders load lazily off the UI thread, sort before files, and retain expansion on Refresh. Save defaults new documents to the project root and refreshes the tree for project files. Rust and Mini compile the current file; Cargo workspace, dependency, and multi-file module builds remain outside scope.

**FIRST VIEWPORT:** At 1440×900, Rust opens a hello-world example beneath the compact toolbar and seven-phase rail. A 400px source editor sits left of the flexible Diagram/Raw output center and 260px inspector. Replay controls and a resizable Trace/Diagnostics/Build log/Output panel sit below. Mini uses the same composition with its 330px source pane. Compile and Run stay visible in both modes.

Opening a project adds a 220px sidebar at the far left, resizable from 180–360px and toggleable with `⌘⇧E`. The tree uses existing native controls, system typography, neutral panels, and blue selection cues. Its footer exposes arrow-key navigation and Return to open; Space also activates the selection. Diagram/Inspector tabs appear below 1420px while the sidebar is visible, preserving the compact compiler workspace.

**FORM:** User-pinned debugger workspace overrides the concept roll, seed `f9767e86`. Selecting an artifact reveals its actual compiler record and available source provenance; diagnostics select source spans. Rust replay inspects recorded artifacts in dump/snapshot order, without claiming to step inside rustc or rerunning tools. Mini retains compiler-operation replay. Motion is user-controlled; no entrance animation. Both modes use Diagram/Inspector tabs below 1200px.

**FINISH:** unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance
