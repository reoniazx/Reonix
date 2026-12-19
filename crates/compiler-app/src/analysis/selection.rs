//! Inspect a live UTF-8 selection in the context of its complete source file.
use super::{Scope, contains, included, mini_inventory, rust_inventory, trees};
use crate::{dialect::Dialect, rust::Language};
use compiler_core::{
    CompileOptions, Optimization, compile,
    trace::{ArtifactId, Cancellation, Span, VisualState, line_column},
};
use std::{collections::BTreeMap, process::Command, time::Duration};

#[derive(Debug)]
pub struct MachineRow {
    pub line: usize,
    pub code: String,
    pub instructions: Vec<(String, u32)>,
    pub cycles: u32,
}

pub struct SelectionReport {
    pub span: Span,
    pub first_line: usize,
    pub last_line: usize,
    pub characters: usize,
    pub excerpt: String,
    pub summary: Result<Scope, String>,
    pub scopes: Vec<Scope>,
    pub function: Option<Scope>,
    pub machine: Result<Vec<MachineRow>, String>,
    pub notice: Option<String>,
}

pub fn inspect_selection(
    language: Language,
    source: &str,
    span: Span,
    optimizing: bool,
    compiled: Option<&VisualState>,
    cancel: &Cancellation,
) -> SelectionReport {
    let selected = source.get(span.range()).unwrap_or_default();
    let first_line = line_column(source, span.start).0;
    let last_line = line_column(
        source,
        source.floor_char_boundary(span.end.saturating_sub(1)),
    )
    .0;
    let mut report = SelectionReport {
        span,
        first_line,
        last_line,
        characters: selected.chars().count(),
        excerpt: selected.chars().take(360).collect(),
        summary: Err("Selection is empty".into()),
        scopes: vec![],
        function: None,
        machine: Err("Source-mapped ARM64 instructions are unavailable for this language.".into()),
        notice: None,
    };
    if selected.trim().is_empty() || cancel.is_cancelled() {
        return report;
    }
    // Ignore selection padding when locating the containing function. The
    // metrics themselves are still restricted to the actual selection.
    let trimmed = Span::new(
        span.start + selected.len() - selected.trim_start().len(),
        span.start + selected.trim_end().len(),
    );
    let whole_file = Span::new(0, source.len());
    let parsed = match language {
        Language::Rust => syn::parse_file(source)
            .map_err(|e| format!("Rust syntax · line {} · {e}", e.span().start().line))
            .map(|file| {
                let full = rust_inventory(source, &file, Some(whole_file));
                let region = rust_inventory(source, &file, Some(span));
                (full, region)
            }),
        Language::Other(dialect) => dialect.parse(source).and_then(|tree| {
            let root = tree.root_node();
            let region = trees::inventory(dialect, source, root, cancel, Some(span))?;
            // Tree-sitter can still inspect a complete selection while another
            // part of the document has an unfinished edit.
            let full = if root.has_error() {
                report.notice = Some(format!("Incomplete {} syntax elsewhere in the file · recovered available context", dialect.name()));
                trees::recover_function_context(dialect, source, root, trimmed, cancel)
            } else {
                trees::inventory(dialect, source, root, cancel, Some(whole_file))?
            };
            Ok((full, region))
        }),
        Language::Mini => {
            let compiled = compile(source, &CompileOptions {
                optimization: if optimizing { Optimization::Basic } else { Optimization::None },
                cancellation: cancel.clone(),
                ..Default::default()
            });
            if compiled.succeeded() {
                report.machine = mapped_machine_rows(source, span, &compiled.trace.state_at(compiled.trace.events.len()));
            } else if let Some(d) = compiled.diagnostics.first() {
                report.machine = Err(d.message.clone());
                report.notice = Some(format!("Mini compiler · {}", d.message));
            }
            mini_inventory(source, &compiled, Some(span)).map(|region| (vec![], vec![region]))
        }
        Language::Text => Err("Code analysis requires a supported source language. Save this file with its language extension.".into()),
    };
    if super::big_o_unsupported(language.name()) {
        let mut warning = format!(
            "Big O analysis is not yet supported for {}.",
            language.name()
        );
        if let Some(notice) = report.notice.take() {
            warning.push(' ');
            warning.push_str(&notice);
        }
        report.notice = Some(warning);
    }
    if can_generate_machine(language) {
        report.machine = compiled.map_or_else(
            || {
                Err(
                    "Generate ARM64 assembly to inspect mapped instructions for the selection."
                        .into(),
                )
            },
            |state| mapped_machine_rows(source, span, state),
        );
    }
    let (mut full, mut region) = match parsed {
        Ok(parsed) => parsed,
        Err(error) => {
            report.summary = Err(error);
            return report;
        }
    };
    let lines: Vec<_> = source.lines().collect();
    let words = regex::Regex::new(r"[\w$]+").expect("identifier pattern");
    let mut counts = std::collections::HashMap::<&str, usize>::new();
    for token in words.find_iter(source) {
        *counts.entry(token.as_str()).or_default() += 1;
    }
    let finish = |scope: &mut Scope| {
        scope.language = language.name();
        for finding in &mut scope.findings {
            if let Some(id) = finding.label.strip_prefix("binding ")
                && !id.starts_with('_')
                && counts.get(id) == Some(&1)
            {
                finding
                    .label
                    .push_str(" · possibly unused (one occurrence in file)");
                finding.attention = true;
            }
        }
        scope.finish(&lines);
    };
    let closest = full
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.module && contains(s.span, trimmed))
        .min_by_key(|(_, s)| s.span.end - s.span.start)
        .map(|(i, _)| i);
    // A function may be selected along with its visibility / export prefix or
    // surrounding declaration. Offer its context when it is the only one.
    let closest = closest.or_else(|| {
        let mut matches = full
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.module && contains(trimmed, s.span));
        let (index, widest) = matches
            .clone()
            .max_by_key(|(_, s)| s.span.end - s.span.start)?;
        matches
            .all(|(_, s)| contains(widest.span, s.span))
            .then_some(index)
    });
    if let Some(index) = closest {
        let mut function = full.swap_remove(index);
        finish(&mut function);
        report.function = Some(function);
    }
    let mut summary = Scope {
        name: "Selection".into(),
        language: language.name(),
        span,
        start: first_line,
        end: last_line,
        ..Default::default()
    };
    for scope in &mut region {
        finish(scope);
        summary.bindings += scope.bindings;
        summary.mutable += scope.mutable;
        summary.calls += scope.calls;
        summary.operations += scope.operations;
        summary.branches += scope.branches;
        summary.loops += scope.loops;
        summary.depth = summary.depth.max(scope.depth);
        summary.growth = summary.growth.max(scope.growth);
        summary.unknown |= scope.unknown;
        summary.callees.append(&mut scope.callees);
        summary.dependencies.append(&mut scope.dependencies);
        summary.findings.append(&mut scope.findings);
    }
    if summary.depth > 1 {
        summary.note(
            first_line,
            "Nested loops · check repeated scans or indexing",
            true,
        );
    }
    if summary.branches + summary.loops >= 10 {
        summary.note(
            first_line,
            "Many decisions · review independent paths",
            true,
        );
    }
    summary.findings.sort_by_key(|finding| finding.line);
    // Per-function rows retain their counts, while the combined selection owns
    // all of the individual findings and callees for the detail list.
    report.scopes = region.into_iter().filter(|s| !s.module).collect();
    report.summary = Ok(summary);
    report
}

// Same educational ARM64 weighting as the compiler's cycle visualization.
pub fn instruction_cycles(instruction: &str) -> u32 {
    match instruction.split_whitespace().next().unwrap_or_default() {
        "sdiv" | "udiv" | "fdiv" | "fsqrt" => 12,
        "mul" | "madd" | "msub" | "smull" | "umulh" | "smulh" | "fmul" | "fadd" | "fsub"
        | "fmadd" => 3,
        op if op.starts_with("ld") => 4,
        op if op.starts_with("st") => 2,
        _ => 1,
    }
}

fn mapped_machine_rows(
    source: &str,
    span: Span,
    state: &VisualState,
) -> Result<Vec<MachineRow>, String> {
    let lines: Vec<_> = source.lines().collect();
    let starts: Vec<_> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let mut rows = BTreeMap::<usize, MachineRow>::new();
    for item in state.items.values() {
        if !matches!(item.id, ArtifactId::Assembly(_)) {
            continue;
        }
        let Some(mapped) = item.span.filter(|s| {
            s.start < source.len() && s.end <= source.len() && included(Some(span), s.range())
        }) else {
            continue;
        };
        let line = starts.partition_point(|&i| i <= mapped.start);
        let end_line = starts.partition_point(|&i| i < mapped.end);
        // Broad source spans can describe control flow for an entire enclosing
        // block or program. Attribute those only when the complete span is
        // selected; line-table entries and single-line expressions can overlap.
        if end_line > line && !contains(span, mapped) {
            continue;
        }
        let cycles = instruction_cycles(&item.label);
        let row = rows.entry(line).or_insert_with(|| MachineRow {
            line,
            code: lines.get(line - 1).unwrap_or(&"").trim().into(),
            instructions: vec![],
            cycles: 0,
        });
        row.cycles += cycles;
        row.instructions.push((item.label.clone(), cycles));
    }
    if rows.is_empty() {
        return Err("No emitted instructions map to this selection. It may be optimized away or lack source location data.".into());
    }
    Ok(rows.into_values().collect())
}

pub fn can_generate_machine(language: Language) -> bool {
    cfg!(target_arch = "aarch64")
        && matches!(
            language,
            Language::Rust | Language::Other(Dialect::C | Dialect::Cpp | Dialect::Swift)
        )
}

/// Compile the current buffer only when requested. A Rust library target
/// permits standalone functions to be inspected without a main function.
pub fn generate_machine_rows(
    language: Language,
    source: &str,
    span: Span,
    optimizing: bool,
    cancel: &Cancellation,
) -> Result<Vec<MachineRow>, String> {
    fn emit(
        language: Language,
        source: &str,
        optimizing: bool,
        cancel: &Cancellation,
    ) -> anyhow::Result<(String, &'static str)> {
        use anyhow::{bail, ensure};
        let filename = match language {
            Language::Rust => "program.rs",
            Language::Other(Dialect::C) => "program.c",
            Language::Other(Dialect::Cpp) => "program.cpp",
            Language::Other(Dialect::Swift) => "program.swift",
            _ => bail!("Source-mapped ARM64 generation is unavailable for this language"),
        };
        ensure!(can_generate_machine(language), "ARM64 toolchain required");
        ensure!(!cancel.is_cancelled(), "Cancelled");
        let directory = tempfile::tempdir()?;
        let path = directory.path().join(filename);
        std::fs::write(&path, source)?;
        let assembly = if language == Language::Rust {
            let output = directory.path().join("program.s");
            let result = crate::native::execute(
                Command::new(crate::rust::tool("rustc"))
                    .current_dir(directory.path())
                    .args([
                        "--edition=2024",
                        "--crate-type=lib",
                        "-Clink-dead-code",
                        "-Cdebuginfo=1",
                        if optimizing {
                            "-Copt-level=2"
                        } else {
                            "-Copt-level=0"
                        },
                        "--emit=asm",
                        "--color=never",
                        "-o",
                    ])
                    .arg(&output)
                    .arg(&path),
                cancel,
                Duration::from_secs(60),
                |_, _| {},
            )?;
            ensure!(result.success(), "{}", result.stderr);
            ensure!(
                output.metadata()?.len() <= 4 * 1024 * 1024,
                "Assembly exceeds the 4 MiB display limit"
            );
            std::fs::read_to_string(output)?
        } else if let Language::Other(dialect) = language {
            dialect.inspect(&path, optimizing, cancel)?
        } else {
            unreachable!()
        };
        Ok((assembly, filename))
    }
    let (assembly, filename) =
        emit(language, source, optimizing, cancel).map_err(|e| format!("{e:#}"))?;
    if cancel.is_cancelled() {
        return Err("Cancelled".into());
    }
    let state = crate::rust_pipeline::assembly_state(&assembly, source, filename);
    mapped_machine_rows(source, span, &state)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inspect(language: Language, source: &str, range: Span) -> SelectionReport {
        inspect_selection(
            language,
            source,
            range,
            true,
            None,
            &Cancellation::default(),
        )
    }

    #[test]
    fn search_selection_excludes_outer_loop_cost() {
        let source = "fn f(n: usize) { for i in 0..n { xs.binary_search(&i); } }";
        let start = source.find("xs.").unwrap();
        let selected = inspect(
            Language::Rust,
            source,
            Span::new(start, source.find(';').unwrap()),
        );
        assert_eq!(selected.summary.unwrap().complexity(), "O(log n)");
        assert_eq!(selected.function.unwrap().complexity(), "O(n log n)");
    }

    #[test]
    fn rust_region_is_byte_precise_and_keeps_function_context() {
        let source = "fn a() { let café = 1; let other = 2; } fn b(n: usize) { for i in 0..n { for j in 0..n { let x = i+j; } } }";
        let start = source.find("let other").unwrap();
        let end = start + "let other = 2;".len();
        let selected = inspect(Language::Rust, source, Span::new(start, end));
        let summary = selected.summary.unwrap();
        assert_eq!(summary.bindings, 1);
        assert!(summary.findings[0].label.contains("other"));
        assert_eq!(selected.function.unwrap().name, "a");
        let start = source.find("for j").unwrap();
        let end = start + "for j in 0..n { let x = i+j; }".len();
        let selected = inspect(Language::Rust, source, Span::new(start, end));
        let summary = selected.summary.unwrap();
        assert_eq!((summary.bindings, summary.loops, summary.depth), (2, 1, 1));
        assert_eq!(summary.complexity(), "O(n)");
        let function = selected.function.unwrap();
        assert_eq!(function.name, "b");
        assert_eq!(function.complexity(), "O(n²)");
    }

    #[test]
    fn supported_dialects_cover_bounds_and_library_work() {
        use Dialect::*;
        for (d, template, sort, search, search_cost) in [
            (
                Ts,
                "function f(n:number){ BODY }",
                "xs.sort()",
                "xs.includes(1)",
                "O(n)",
            ),
            (
                Tsx,
                "const f=(n:number)=>{ BODY return <b/>; };",
                "xs.toSorted()",
                "xs.indexOf(1)",
                "O(n)",
            ),
            (
                Java,
                "class A {void f(int n){ BODY }}",
                "Arrays.sort(xs)",
                "Arrays.binarySearch(xs,1)",
                "O(log n)",
            ),
            (
                Cs,
                "class A {void f(int n){ BODY }}",
                "Array.Sort(xs)",
                "Array.BinarySearch(xs,1)",
                "O(log n)",
            ),
            (
                Dart,
                "void f(int n){ BODY }",
                "xs.sort()",
                "binarySearch(xs,1)",
                "O(log n)",
            ),
            (
                Php,
                "<?php function f($n){ BODY }",
                "sort($xs)",
                "in_array(1,$xs)",
                "O(n)",
            ),
        ] {
            let (init, i, n) = match d {
                Ts | Tsx => ("let i: number", "i", "n"),
                Php => ("$i", "$i", "$n"),
                _ => ("int i", "i", "n"),
            };
            for (body, expected) in [
                (format!("for({init}=1; {i}<{n}; {i}*=2) {{}}"), "O(log n)"),
                (format!("for({init}=0; {i}<10; {i}++) {{}}"), "O(1)"),
                (format!("for({init}={n}; {i}>0; {i}--) {{}}"), "O(n)"),
                (format!("for({init}=0; {i}<{n}; {i}*=2) {{}}"), "Unknown"),
                (
                    format!("for({init}=0; {i}<{n}; {i}++) {{ {sort}; }}"),
                    "O(n² log n)",
                ),
                (format!("{search};"), search_cost),
            ] {
                let source = template.replace("BODY", &body);
                let report = inspect(Language::Other(d), &source, Span::new(0, source.len()));
                assert_eq!(
                    report.summary.unwrap().complexity(),
                    expected,
                    "{d:?} {source}"
                );
                assert_eq!(
                    report.function.unwrap().complexity(),
                    expected,
                    "{d:?} {source}"
                );
                assert!(report.notice.is_none());
            }
        }
        for (dialect, source, expected) in [
            (Dart, "void f(int n){while(n>1){n ~/= 2;}}", "O(log n)"),
            (Dart, "void f(){for(final x in xs) print(x);}", "O(n)"),
            (
                Php,
                "<?php function f($xs){for($i=1;$i<count($xs);$i*=2){}}",
                "O(log n)",
            ),
            (
                Php,
                "<?php function f($xs){foreach($xs as $x){sort($x);}}",
                "O(n² log n)",
            ),
        ] {
            assert_eq!(
                inspect(Language::Other(dialect), source, Span::new(0, source.len()))
                    .summary
                    .unwrap()
                    .complexity(),
                expected
            );
        }
    }

    #[test]
    fn unsupported_big_o_keeps_structural_metrics() {
        use Dialect::*;
        for &(d, source) in crate::dialect::EXAMPLES {
            if !matches!(d, Swift | Kotlin | Ruby | Lua | Zig) {
                continue;
            }
            let report = inspect(Language::Other(d), source, Span::new(0, source.len()));
            assert!(report.notice.unwrap().contains(d.name()));
            let scope = report.summary.unwrap();
            assert_eq!(scope.loops, 1);
            assert_eq!(scope.complexity(), "Unsupported");
            assert_eq!(report.function.unwrap().complexity(), "Unsupported");
            assert!(!scope.findings.iter().any(|f| f.label.contains("O(")));
        }
        let source = "let x = 1; print(x);";
        let report = inspect(Language::Mini, source, Span::new(0, source.len()));
        assert!(report.notice.unwrap().contains("Mini"));
        assert_eq!(report.summary.unwrap().complexity(), "Unsupported");
    }

    #[test]
    fn selection_supports_all_external_grammars_and_partial_python_body() {
        for &(dialect, source) in crate::dialect::EXAMPLES {
            let report = inspect(Language::Other(dialect), source, Span::new(0, source.len()));
            let scope = report
                .summary
                .unwrap_or_else(|e| panic!("{dialect:?}: {e}"));
            assert!(scope.bindings >= 3 && scope.loops == 1, "{dialect:?}");
            let function = report.function.unwrap();
            assert_eq!(function.name, "sum", "{dialect:?}");
            assert_eq!((function.bindings, function.loops), (3, 1), "{dialect:?}");
        }
        let source =
            "def pairs(xs):\n    for a in xs:\n        for b in xs:\n            use(a, b)\n";
        let start = source.find("use(").unwrap();
        let report = inspect(
            Language::Other(Dialect::Python),
            source,
            Span::new(start, source.len()),
        );
        let scope = report.summary.unwrap();
        assert_eq!((scope.bindings, scope.calls, scope.loops), (0, 1, 0));
        assert_eq!(report.function.unwrap().complexity(), "O(n²)");
        assert_eq!((report.first_line, report.last_line), (4, 4));
    }

    #[test]
    fn javascript_selection_works_with_an_unfinished_edit_elsewhere() {
        let source = "function ok() { const x = 1; return x; }\nconst broken = ;";
        let end = source.find('\n').unwrap();
        let report = inspect(Language::Other(Dialect::Js), source, Span::new(0, end));
        assert_eq!(report.summary.unwrap().bindings, 1);
        assert!(report.notice.is_some());
        assert_eq!(report.function.unwrap().name, "ok");
    }

    #[test]
    fn expression_selections_report_operators_without_counting_outer_statements() {
        for (language, source) in [
            (Language::Rust, "fn f(x: i32) -> i32 { return x * 2; }"),
            (
                Language::Other(Dialect::Js),
                "function f(x) { return x * 2; }",
            ),
            (Language::Mini, "let x = 3; let y = x * 2; print(y);"),
        ] {
            let start = source.find("x * 2").unwrap();
            let report = inspect(language, source, Span::new(start, start + "x * 2".len()));
            let scope = report.summary.unwrap();
            assert_eq!(
                (scope.operations, scope.bindings, scope.calls),
                (1, 0, 0),
                "{language:?}"
            );
            assert!(
                scope.findings.iter().any(|f| f.label.contains('*')),
                "{language:?}"
            );
        }
    }

    #[test]
    fn mini_selection_maps_emitted_machine_instructions_only_in_range() {
        let source = "let x = 2;\nlet y = x * 3;\nprint(y);\n";
        let start = source.find("let y").unwrap();
        let end = source.find("print").unwrap();
        let report = inspect(Language::Mini, source, Span::new(start, end));
        assert_eq!(report.summary.unwrap().bindings, 1);
        let rows = report.machine.unwrap();
        assert!(rows.iter().all(|r| r.line == 2 && r.cycles > 0), "{rows:?}");
        assert!(
            rows.iter()
                .flat_map(|r| &r.instructions)
                .any(|(_, cycles)| *cycles > 0)
        );
    }

    #[test]
    fn assembly_mapping_filters_foreign_source_and_preserves_loc_across_blocks() {
        let source = "int f() {\n  return 2;\n}\n";
        let assembly = "\t.section __TEXT,__text,regular,pure_instructions\n\t.globl _f\n_f:\n\t.file 0 \"/tmp\" \"/tmp/program.c\"\n\t.loc 0 2 3\n\tmov w0, #2\nLBB0_1:\n\tret\n\t.file 1 \"/tmp\" \"other.c\"\n\t.loc 1 2 1\n\tldr w0, [sp]\n";
        let state = crate::rust_pipeline::assembly_state(assembly, source, "program.c");
        let rows = mapped_machine_rows(source, Span::new(0, source.len()), &state).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (rows[0].line, rows[0].instructions.len(), rows[0].cycles),
            (2, 2, 2)
        );
    }

    #[test]
    #[ignore = "requires local Apple ARM64 rustc and clang toolchains"]
    fn explicit_generation_compiles_standalone_functions() {
        for (language, source) in [
            (Language::Rust, "fn double(x: i32) -> i32 {\n    x * 2\n}\n"),
            (
                Language::Other(Dialect::C),
                "int double_value(int x) {\n    return x * 2;\n}\n",
            ),
            (
                Language::Other(Dialect::Cpp),
                "int double_value(int x) {\n    return x * 2;\n}\n",
            ),
            (
                Language::Other(Dialect::Swift),
                "public func doubleValue(_ x: Int) -> Int {\n    x * 2\n}\n",
            ),
        ] {
            if !can_generate_machine(language) {
                continue;
            }
            let rows = generate_machine_rows(
                language,
                source,
                Span::new(0, source.len()),
                true,
                &Cancellation::default(),
            )
            .unwrap_or_else(|e| panic!("{language:?}: {e}"));
            assert!(rows.iter().any(|row| row.cycles > 0), "{language:?}");
        }
    }
}
