---
name: "Reonix"
description: "A native macOS compiler workbench with readable representations and connected source provenance."
colors:
  dark-background: "#151a21"
  dark-panel: "#1b222c"
  dark-canvas: "#10151c"
  dark-line: "#343f4e"
  dark-text: "#e3e9f2"
  dark-muted: "#a0aebe"
  dark-blue: "#86b2ff"
  dark-green: "#83d7ba"
  dark-amber: "#edc583"
  dark-red: "#ff939b"
  dark-purple: "#c8adf1"
  light-background: "#f2f4f7"
  light-panel: "#ffffff"
  light-canvas: "#f8fafc"
  light-line: "#d8dee8"
  light-text: "#202d3f"
  light-muted: "#5c6b7f"
  light-blue: "#275fb4"
  light-green: "#146a50"
  light-amber: "#8e5a12"
  light-red: "#b62c43"
  light-purple: "#7144a3"
  dark-syntax-keyword: "#c8a4f3"
  light-syntax-keyword: "#7141ac"
  dark-syntax-literal: "#80d6ba"
  light-syntax-literal: "#12664d"
  dark-syntax-comment: "#929dab"
  light-syntax-comment: "#637080"
  dark-source-highlight: "#77aaff"
  light-source-highlight: "#2864c8"
  diagnostic-underline: "#e05865"
  control-ink: "#171717"
  control-paper: "#fafafa"
  control-ink-hover: "#262626"
  control-ink-active: "#0a0a0a"
  control-paper-hover: "#f5f5f5"
  control-paper-active: "#e5e5e5"
  control-dark-border: "#2f2f2f"
  control-dark-hover: "#292929"
  control-dark-active: "#212121"
  control-light-active: "#d4d4d4"
  control-ring-light: "#a3a3a3"
  control-ring-dark: "#737373"
typography:
  title:
    fontFamily: ".SystemUIFont"
    fontSize: "14px"
    fontWeight: 600
  body:
    fontFamily: ".SystemUIFont"
    fontSize: "13px"
    fontWeight: 400
  description:
    fontFamily: ".SystemUIFont"
    fontSize: "12px"
    fontWeight: 400
    lineHeight: "19px"
  label:
    fontFamily: ".SystemUIFont"
    fontSize: "11px"
    fontWeight: 400
  micro:
    fontFamily: ".SystemUIFont"
    fontSize: "10px"
    fontWeight: 400
  code:
    fontFamily: "Menlo"
    fontSize: "13px"
    fontWeight: 400
  graph-label:
    fontFamily: "Menlo"
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.2
  graph-detail:
    fontFamily: ".SystemUIFont"
    fontSize: "12px"
    fontWeight: 400
    lineHeight: 1.2
  technical-label:
    fontFamily: "Menlo"
    fontSize: "11px"
    fontWeight: 400
  command-small:
    fontFamily: ".SystemUIFont"
    fontSize: "14px"
    fontWeight: 400
  command-xsmall:
    fontFamily: ".SystemUIFont"
    fontSize: "12px"
    fontWeight: 400
rounded:
  md: "6px"
spacing:
  "1": "4px"
  "2": "8px"
  "3": "12px"
  "4": "16px"
components:
  button-primary:
    backgroundColor: "{colors.control-ink}"
    textColor: "{colors.control-paper}"
    typography: "{typography.command-small}"
    rounded: "{rounded.md}"
    padding: "0 8px"
    height: "24px"
  button-primary-hover:
    backgroundColor: "{colors.control-ink-hover}"
  button-primary-active:
    backgroundColor: "{colors.control-ink-active}"
  button-primary-dark:
    backgroundColor: "{colors.control-paper}"
    textColor: "{colors.control-ink}"
    typography: "{typography.command-small}"
    rounded: "{rounded.md}"
    padding: "0 8px"
    height: "24px"
  button-primary-dark-hover:
    backgroundColor: "{colors.control-paper-hover}"
  button-primary-dark-active:
    backgroundColor: "{colors.control-paper-active}"
  button-ghost:
    backgroundColor: "transparent"
    textColor: "{colors.control-ink}"
    typography: "{typography.command-small}"
    rounded: "{rounded.md}"
    padding: "0 8px"
    height: "24px"
  button-ghost-hover:
    backgroundColor: "{colors.control-paper-active}"
  button-ghost-active:
    backgroundColor: "{colors.control-light-active}"
  button-ghost-dark:
    backgroundColor: "transparent"
    textColor: "{colors.control-paper}"
    typography: "{typography.command-small}"
    rounded: "{rounded.md}"
    padding: "0 8px"
    height: "24px"
  button-ghost-dark-hover:
    backgroundColor: "{colors.control-dark-hover}"
  button-ghost-dark-active:
    backgroundColor: "{colors.control-dark-active}"
  find-input:
    backgroundColor: "{colors.light-panel}"
    textColor: "{colors.control-ink-active}"
    typography: "{typography.command-small}"
    rounded: "{rounded.md}"
    padding: "2px 8px"
    height: "28px"
    width: "240px"
  phase-tab:
    backgroundColor: "{colors.light-panel}"
    textColor: "{colors.light-text}"
    typography: "{typography.command-xsmall}"
    rounded: "{rounded.md}"
    padding: "0 8px"
    height: "34px"
  phase-tab-dark:
    backgroundColor: "{colors.dark-panel}"
    textColor: "{colors.dark-text}"
    typography: "{typography.command-xsmall}"
    rounded: "{rounded.md}"
    padding: "0 8px"
    height: "34px"
  graph-node:
    backgroundColor: "{colors.light-panel}"
    textColor: "{colors.light-text}"
    typography: "{typography.graph-label}"
    rounded: "{rounded.md}"
    padding: "0 10px"
  graph-node-dark:
    backgroundColor: "{colors.dark-panel}"
    textColor: "{colors.dark-text}"
    typography: "{typography.graph-label}"
    rounded: "{rounded.md}"
    padding: "0 10px"
  trace-row:
    backgroundColor: "{colors.light-canvas}"
    textColor: "{colors.light-text}"
    typography: "{typography.label}"
    padding: "0 12px"
    height: "27px"
  trace-row-dark:
    backgroundColor: "{colors.dark-canvas}"
    textColor: "{colors.dark-text}"
    typography: "{typography.label}"
    padding: "0 12px"
    height: "27px"
  source-provenance:
    backgroundColor: "{colors.light-canvas}"
    textColor: "{colors.light-text}"
    typography: "{typography.technical-label}"
    rounded: "{rounded.md}"
    padding: "{spacing.2}"
  source-provenance-dark:
    backgroundColor: "{colors.dark-canvas}"
    textColor: "{colors.dark-text}"
    typography: "{typography.technical-label}"
    rounded: "{rounded.md}"
    padding: "{spacing.2}"
---

# Design System: Reonix

## Overview

**Creative North Star: "The Native Compiler Workbench"**

Reonix is a precise, compact macOS developer tool. Its visual center is the compiler representation: cool neutral chrome frames code, connected artifacts, and factual explanations. System sans-serif controls and Menlo technical text keep the workspace familiar and readable.

The implemented world follows the confirmed native debugger workspace direction in two modes. Rust opens by default with the same seven-phase rail, connected source, diagram, inspector, and trace as Mini. Rust graphs project actual nightly compiler artifacts, with original dumps accessible through Raw output; Mini retains its handwritten compiler's operation trace. Selection connects available source provenance across the workspace. Semantic color marks a compiler phase or a meaningful state. The app follows system light or dark appearance and also offers an explicit appearance switch. Motion comes from deliberate replay, with no custom entrance animation or raster decoration.

**Key Characteristics:**

- Dense, resizable native panes with persistent compilation controls and mode-specific inspection.
- Cool neutral surfaces, thin functional dividers, and restrained semantic color.
- System sans-serif UI paired with Menlo source, artifact labels, and identifiers.
- Readable phase views and emitted text, deliberate overview zoom, and a direct route back to a selected artifact.
- Linked source provenance expressed through text, selection, and color together.

This is the implemented native macOS system, captured after the final visual correction. The YAML frontmatter is the normative token layer. `dark-*` and `light-*` keys are appearance pairs; shared `control-*` keys are resolved GPUI Kit 0.9.0 defaults. Pixel measurements mean GPUI logical pixels, independent of screenshot backing resolution. PRODUCT.md retains product truth; the workspace direction contract remains in its surface brief.

## Colors

Cool slate neutrals carry the workspace; small blue, violet, green, amber, and red cues make compiler meaning visible. Source syntax decorations deliberately have their own paired colors instead of borrowing a near-matching phase swatch. The sidecar's eight-step OKLCH ramp strips are synthesized documentation previews; production uses the literal hex tokens in the frontmatter, without a generated tonal scale.

### Primary

- **Provenance Blue** (`dark-blue`, `light-blue`): active text tabs, general navigation, lexing, IR, native-build artifacts, and the CPU mark. Selected trace and artifact-table rows use blue at 10% alpha; trace hover uses 6%.
- **Source Highlight Blue** (`dark-source-highlight`, `light-source-highlight`): source-range fill at 20% alpha, connecting an artifact or trace event to the editor.

### Secondary

- **Syntax Violet** (`dark-purple`, `light-purple`): parsing and syntax-tree state. The active Parser phase uses this accent rather than a generic selection blue.
- **Verified Green** (`dark-green`, `light-green`): semantic analysis, ARM64 code-generation artifacts, and a successfully built native status dot.
- **Source Keyword Violet** and **Source Literal Green** (`*-syntax-keyword`, `*-syntax-literal`): actual Mini token decorations in the Menlo editor.

### Tertiary

- **Transformation Amber** (`dark-amber`, `light-amber`): optimization, changed artifacts, Rust warning cues, and the busy compilation or native-run status dot.
- **Diagnostic Red** (`dark-red`, `light-red`): error icons and locations, clicked Mini diagnostic ranges, stderr, and stderr-prefixed build lines.
- **Diagnostic Underline** (`diagnostic-underline`): the shared compiler-error wavy underline; it remains a separate editor decoration token.

### Neutral

| Role | Appearance-paired tokens | Use |
| --- | --- | --- |
| Chrome | `dark-background`, `light-background` | Toolbar, bottom-tab strip, window content background, and status region. |
| Panel | `dark-panel`, `light-panel` | Phase rail, source surround, inspector, panel headers, controls over the graph, and unselected nodes. |
| Diagram canvas | `dark-canvas`, `light-canvas` | Graph field, event/output field, and inset source snippets. |
| Divider | `dark-line`, `light-line` | Functional borders and pane boundaries. |
| Technical ink | `dark-text`, `light-text` | App-owned primary text. |
| Supporting ink | `dark-muted`, `light-muted` | Explanations, metadata, graph details, hints, and graph connectors. |
| Source comment | `dark-syntax-comment`, `light-syntax-comment` | Mini comments in the editor. |

**Native control neutrals.** `control-ink` and `control-paper` exchange fill and foreground roles between light and dark primary buttons. Their hover and active tokens, the dark ghost surfaces, input border, and focus-ring colors come from the pinned GPUI Kit theme. They are intentionally distinct from the app-owned slate panel palette. The code editor and text input also retain GPUI Kit's editor/input surface, caret, selection, and muted-text behavior; do not replace those defaults by inference from a surrounding panel.

**The Semantic Color Rule.** Use blue for navigation and provenance, violet for parsing, green for semantic and code-generation state, amber for transformations, work in progress, or warnings, and red for errors. Keep the main command fills neutral.

## Typography

**Body and Control Font:** GPUI's native `.SystemUIFont`, resolved by the toolkit to the installed macOS system UI family.

**Technical Font:** Menlo, explicitly selected for source and generated representations. The application does not declare an additional fallback stack.

**Character:** Small, clear native UI text surrounds aligned monospace technical detail. There is no separate display or marketing type role, and no custom tracking or text-transform system.

### Hierarchy

- **Title** (`title`): app title and inspector operation headings use semibold text. Panel titles also use compact semibold sizes appropriate to their region.
- **Body** (`body`): root app-owned UI text and compact panel content.
- **Description** (`description`): inspector explanation text with the explicitly expanded line height. Other short details use the same size without forcing that paragraph treatment.
- **Label** (`label`): hints, trace operations and explanations, code/output lines, source snippets, and metadata. Menlo is applied when the content is technical.
- **Micro** (`micro`): event indices, phase indices, status coordinates, edge labels, and secondary identifiers.
- **Technical label** (`technical-label`): compact Menlo identifiers, source snippets, generated code, and output.
- **Code** (`code`): editable Rust and Mini source. Four-space soft tabs and line numbers support reading and editing. The read-only Rust artifact editor uses Menlo at its local 12px size.
- **Graph label / detail** (`graph-label`, `graph-detail`): base node label and secondary text at 100% scale, with explicit line-height ratios.
- **Small / extra-small command** (`command-small`, `command-xsmall`): the native toolkit's toolbar/replay and secondary-command sizes. Keep toolkit command sizing separate from the root body size.

Graph labels scale with the camera. At zoom 70% or above, the base label size has a 12px floor and the base detail size has a 10px floor. Below 70%, explicit overview scales both proportionally. Instruction rows inside grouped graph nodes retain their implementation-specific scaled type; the two label floors apply to leaf labels and the group title, not every row.

**The Technical Type Rule.** Use Menlo for source, artifact labels, identifiers, generated instructions, and output. Use system sans-serif for commands and explanations.

**The Readable Phase Rule.** A phase change fits no smaller than 75%. Only explicit Fit overview may descend to 15%; Focus selection returns to 100%.

## Layout

The system uses adjoining, resizable functional panes. Rust is the default and shares Mini's source-left, representation-center, inspector-right composition, with the seven-phase rail above and replay transport plus Trace, Diagnostics, Build log, and Output below. Rust's center switches between diagrams of actual compiler records and read-only Raw output. The user-supplied Mini-workbench screenshot pins this shared composition. The surface brief owns the reason and first-viewport strategy. Borders express containment without a grid of floating cards.

The reusable chrome rhythm is the frontmatter spacing scale: compact insets and gaps step through `1` to `4`. This scale comes from the repeated GPUI spacing helpers at the toolkit's 16px rem baseline. One-pixel rules divide panes and rows.

The current workspace geometry is component-specific:

The native macOS title bar and command toolbar share one 52px row. Native traffic-light controls sit at the left, followed by the app identity and existing commands. The toolbar owns window dragging and the system title-bar double-click action through GPUI Kit's `TitleBar`; the document name and unsaved indicator remain in the source-pane header and native window metadata.

| Region | Implemented geometry |
| --- | --- |
| Window | Default 1440×900; minimum 1000×680, with native controls integrated into the toolbar. |
| Unified title bar and toolbar / phase rail | Heights 52px / 48px; no separate title-bar row. |
| Pane headers | Height 42px. |
| Project explorer | Optional far-left sidebar; default width 220px, resizable range 180–360px. Opening a project shows it; the toolbar toggle or `⌘⇧E` hides or shows it. |
| Source pane | Default width 400px in Rust and 330px in Mini; resizable range 260–1400px. |
| Representation pane | Flexible width; range starts at 330px. |
| Inspector | Default width 260px; resizable range 220–500px. |
| Replay transport | Height 50px, above the event panel. |
| Lower panel | Default height 218px; resizable range 100–520px. Both modes offer Trace, Diagnostics, Build log, and Output. |
| Bottom tabs / status | Heights 38px / 28px. |
| Narrow-view selector | Height 42px, matching adjacent pane headers. |

When the viewport width is strictly below 1200px, Diagram and Inspector become tabs sharing the middle pane; a separate right inspector is absent. With the project explorer visible, this threshold is 1420px. At or above the applicable threshold, the inspector is a separate pane when enabled. This applies to both modes and is a desktop window adaptation; no mobile platform layout is defined.

The project explorer inherits the existing panel surface, dividers, system typography, native folder/file controls, and blue selection cues. Indented rows express directory depth, disclosure arrows expose folder state, and a compact header holds Open Project and Refresh. The existing editor remains adjacent to the tree; project browsing adds no new palette, type scale, or control language.

The graph camera refits to actual viewport changes while it remains in a fitted mode. Manual pan, scroll pan, manual zoom, or Focus selection leaves fitted mode. Phase changes and representation-mode changes restore readable phase fit. Automatic fits stop at 120%; manual zoom spans 12–200%. These are camera behaviors, not typography tokens.

## Elevation & Depth

Persistent workspace surfaces and graph nodes have no custom shadows. The darker/lighter canvas, panel tone, one-pixel border, and restrained selected fills create depth. Graph connectors use supporting ink at 80% alpha with a 1.25px stroke. Native windows, toolkit menus, tooltips, and other transient controls retain their own toolkit/platform rendering; this document does not redefine their elevation.

**The Tonal Separation Rule.** Separate persistent workspace regions with surface tone and one-pixel dividers. Keep custom pane and graph shadows absent.

Replay advances at a default rate of four, with one, two, four, and eight available. Mini counts compiler operations; Rust counts recorded artifacts in dump/snapshot order. Rust replay inspects emitted records rather than stepping inside rustc's execution, and seeking does not rerun tools. Selection and phase changes reflect recorded state directly. There is no app-defined decorative easing or entrance sequence to reuse.

## Shapes

The form language is compact rectangles with gently rounded control and graph corners. Reusable controls, selected phase tabs, inset snippets, and graph overlays share the frontmatter medium radius. Graph node corners use that base radius multiplied by zoom. Full-width pane regions stay rectangular; tiny circular status and dirty-state dots communicate a distinct status role.

Tree nodes have a 136×54px base rectangle, 156px leaf pitch, and 82px depth step. These measurements belong to the tree layout. Token-grid, control-flow, instruction-group, stack-slot, and native-build layouts use their own content-driven dimensions in `diagram.rs`; do not promote any of them into a universal card size. Long node labels truncate, with full detail available through the inspector and text representation.

## Components

### Buttons

Native and restrained. Compile and Replay use the filled primary variant. Run, Stop, file actions, appearance, pane toggles, secondary views, and transport steps use ghost buttons.

- **Shape and density:** medium corners; small label buttons are 24px high with 8px horizontal padding, while extra-small label buttons are 20px high with 4px horizontal padding. Icon-only controls are square at the corresponding height.
- **Primary:** neutral ink/paper pairs invert with appearance. Hover and pressed states use the documented native control neutrals. The app does not override the toolkit's border, icon, or focus mechanism.
- **Ghost:** transparent at rest, neutral tonal hover and pressed backgrounds. Active text tabs use app blue instead of adding a filled primary treatment.
- **Focus and unavailable state:** native toolkit controls provide a focus ring and disabled styling. The current toolkit default uses a 3px outside ring at 50% ring-color alpha. Unavailable Run, Stop, replay, and step actions retain their button identity while losing activation.

### Phase Navigation

Seven equal-width steps form a compact pipeline rail in both modes. Each step shows its ordinal and phase name; the active phase adds semibold text, 10% phase-color fill, and a 45% phase-color border. Hover uses an 8% fill. Available inactive phases use primary text; unavailable phases use supporting ink. The state is readable in the number, name, and active treatment together. Rust stages reflect actual emitted artifacts; stages without output say so and never display substitute data.

### Source Editor and Find Field

The source editor fills its pane, uses Menlo with line numbers, and has no outer field border. Rust uses Tree-sitter highlighting, lexical keyword and document-identifier completion, native indentation and bracket/quote pairing, and a Format action in the source header. New Rust, Open, Save, and Save As use the native document workflow. Mini keeps its lexical decorations separate from provenance highlights and error underlines. The footer identifies Rust 2024 single-file editing or the Mini example/source and shows the relevant keyboard hints.

Find is a native single-line input in the trace header, sized to 240×28px, with small native text, an 8px horizontal inset, and medium corners. The placeholder names both operations and artifacts. It filters the trace and Mini's searchable text representation; that text view retains selection links to the inspector. Rust source and raw-output editors retain native find, selection, scrolling, and copy.

### Rust Compiler Representations

Diagram and Raw output ghost tabs share the center pane header; blue text identifies the active view. The seven stages project actual nightly `rustc_lexer` tokens, AST, HIR/typed THIR, built/lowered MIR, optimization snapshots, ARM64 assembly, and linked/disassembled native output. Graph selections expose compiler records and available source spans in the inspector. Raw output uses a read-only editor with line numbers and Copy; phase-specific alternate actions expose LLVM IR, MIR before, or Disassembly. Failed compilations retain actual partial artifacts, including error-recovery MIR when emitted, and explain missing stages. Run builds when necessary, then presents program output and exit status below.

### Graph Nodes

Precise artifact containers, rather than generic cards. A node uses the panel surface and divider border at rest. Hover changes its border to the phase accent. Selection uses that accent border and a 12% accent blend over the panel; the label also takes the accent. A changed artifact takes amber precedence over its phase color.

Grouped nodes add a 7% accent header, a divider, and 24px base instruction rows. An active row uses a 16% accent fill, and row hover uses 8%. Changed row text is amber. Node selection connects to the inspector and source highlight; the graph surface owns native keyboard focus and pan/zoom interaction. Explicit Focus centers the selected node at 100%.

### Inspector and Provenance Snippet

A plain panel presents the current compiler operation, explanation, selected artifact identifier, technical label, detail, source location, and related-artifact actions. Its body uses the largest reusable spacing step for inset and section gaps. The source snippet is an inset canvas rectangle with medium corners, a divider border, compact padding, and Menlo text. Keep this treatment for evidence and source context; it is not a general-purpose floating content card.

### Trace, Diagnostics, Build Log, and Output

The lower panel uses ghost text tabs and a shared canvas. Both modes show Trace, Diagnostics, Build log, and Output; Rust Diagnostics includes a count. Trace rows are 27px high with aligned event index, phase, operation, and explanation columns. Selection uses a 10% blue fill; hover uses 6%; separators use the divider color at 35% alpha. The list keeps the current record visible during replay. Mini artifact text rows are 32px high, build/output lines 23px, and comparison rows 28px; those heights remain local density choices.

Diagnostics combine an alert icon, source location, and message; red marks errors and amber marks Rust warnings. Rust diagnostics include the compiler's source excerpts and help; clicking a diagnostic selects its source span, and source underlines distinguish errors from warnings. Empty diagnostics, build, output, filtered trace, and uncompiled diagram states use concrete explanatory text. A compile failure retains inspectable state. The status strip uses a dot plus a written status, and the runtime output includes stdout, stderr, and exit status rather than native debugger controls.

The `.impeccable/design.json` component snippets are portable HTML/CSS previews of the incumbent Mini system for documentation tools. They resolve Rust-held tokens to literal CSS and include light/dark appearance and interactive-state examples. Browser focus styling demonstrates the existing control/selection cues; it does not assert extra per-item native Tab stops or replace GPUI semantics.

## Do's and Don'ts

### Do:

- Do preserve the semantic mapping across light and dark appearances, including the distinct source syntax and provenance colors.
- Do use the compact spacing rhythm for chrome and keep pane dimensions and graph layout measurements scoped to their components.
- Do connect artifact selection to readable identifiers, available source location, and an explanation in the inspector; keep Rust diagnostics linked to their source spans.
- Do retain the 75% phase-fit floor, readable label floors, explicit overview control, and 100% Focus selection behavior.
- Do use Diagram/Inspector tabs below the established width threshold and preserve the editor, replay controls, and event panel in both modes.
- Do describe unavailable, compiling, running, edited, empty, and error states with visible text alongside color.

### Don't:

- Don't turn the semantic phase colors into decorative page fills or recolor Compile and Replay as phase accents.
- Don't apply the tree node dimensions or pane sizes as a universal card or spacing scale.
- Don't shrink a normal phase view to make the entire diagram fit when doing so breaks the readable camera floor.
- Don't introduce decorative motion, raster illustrations, or a web dashboard shell into this native developer-tool world.
- Don't treat Rust artifact replay as stepping inside rustc, runtime Run/Stop as native debugger stepping, or documentation preview markup as production UI code.

## Performance Lab

The Lab is a dedicated workspace activity using the existing neutral panel surfaces, native controls, Menlo data typography and semantic status colors. A resizable workload editor and persistent history sit beside the result pane. The result pane presents measured statistics, per-launch bars, baseline deltas, hotspots and flame graphs, heap event history, or generated artifact files. Red and green differential frames encode increases and decreases in normalized stack share; tooltips retain exact values. Long-running measurements expose a Stop command and operation log. The experiment directory and recipe remain accessible from the result header.
