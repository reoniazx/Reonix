# RustPiler

<!-- impeccable:product-schema 1 -->

## Platform

macOS desktop, Apple Silicon, native GPUI.

## Stack

Rust 2024 and GPUI Kit 0.9.0. Rust implements the compiler and ARM64 backend. Apple tools assemble, link, and disassemble generated programs. The user selected direct GPUI implementation without an image mockup.

## Users

Rust developers writing single-file programs and compiler developers inspecting a small language’s complete compilation pipeline on their Mac.

## Product Purpose

Write, format, build, and run Rust programs; inspect real Rust compiler output, or explore every meaningful Mini compiler operation graphically.

## Capabilities and Constraints

Rust 2024 single-file binaries use actual nightly rustc and rustc-dev for all seven stages: rustc_lexer, raw AST, HIR/typed THIR, built/lowered MIR and LLVM IR, MIR optimization snapshots, emitted ARM64, and linked/disassembled native output. Graphs project these records; raw dumps and exact tool logs stay accessible. Replay inspects recorded artifacts rather than pretending to step inside compiler queries. Failures retain actual partial output, including error-recovery MIR when rustc emits it; absent stages stay absent. Stable rustfmt formats code; syntax highlighting and lexical completion support editing. Rust opens by default; Cargo workspace/dependency/module builds and rust-analyzer are not implemented. The original mode is a single-file C-like mini language with inferred integer and boolean variables, assignment, blocks, if/else, while, and print. Real lexing, parsing, semantic analysis, IR generation, optimization, and ARM64 instruction selection emit inspectable events. The native program has Run/Stop and output, without debugger stepping. Compiler limits: 64 KiB input, 256 syntax nesting, 100,000 events, 10-second execution, and 1 MiB output.

Open Project selects a local folder and shows a resizable directory tree with folders first, lazy background loading, keyboard navigation, and Refresh that preserves expanded folders. Selecting a file opens it in the existing editor; UTF-8 text such as manifests and documentation is editable alongside Rust and Mini, with a separate 2 MiB editor limit and errors for binary or non-UTF-8 files. Opening a folder retains the current document, switching files protects unsaved edits, and new documents save into the project root by default. Project browsing does not change the current-file compilation model.

## Brand Commitments

The user selected a native debugger workspace: source on the left, diagram in the center, inspector on the right, and trace below. Native typography, system appearance, restrained semantic colors, and readable technical detail.

## Product Principles

- Visuals derive from actual compiler operations.
- Source provenance connects representations.
- Replaying a trace does not repeat external side effects.
- Errors retain useful intermediate state.
- Compilation and child processes do not block the interface.

## Accessibility & Inclusion

Keyboard controls respect editing focus. Provide labels, visible focus, textual graph representations, and state cues alongside color. Avoid decorative motion.

