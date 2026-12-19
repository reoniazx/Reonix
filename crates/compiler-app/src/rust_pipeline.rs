//! Read real nightly rustc artifacts and project their structure into the shared graph.
//! Trace entries describe artifact inspection, not undocumented internal execution order.
use crate::{
    native::{self, Captured, NativeArtifact},
    rust::{self, Compilation},
};
use anyhow::{Context, Result, bail};
use compiler_core::{
    CompilationReport, CompilationStatus, parser::Ast, semantic::TypeInfo, trace::*,
};
use regex::Regex;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    process::Command,
    sync::LazyLock,
    time::Duration,
};

const MAX_GRAPH_NODES: usize = 4_000;
const MAX_MIR_SNAPSHOTS: usize = 2_000;

fn nightly(dir: &Path) -> Command {
    let mut command = Command::new(rust::tool("rustc"));
    command.arg("+nightly").current_dir(dir);
    command
}

fn invoke(command: &mut Command, token: &Cancellation, log: &mut String) -> Result<Captured> {
    log.push_str(&format!(
        "$ {} {}\n",
        command.get_program().to_string_lossy(),
        command
            .get_args()
            .map(|v| v.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ")
    ));
    let result = native::execute(command, token, Duration::from_secs(60), |_, _| {})
        .with_context(|| format!("executing {command:?}"))?;
    log.push_str(&format!(
        "exit {:?}; stopped {:?}\n",
        result.code, result.stopped
    ));
    if let Some(reason) = result.stopped {
        bail!("Rust tool stopped: {reason:?}: {command:?}");
    }
    Ok(result)
}

fn dump(
    dir: &Path,
    kind: &str,
    edition: &str,
    token: &Cancellation,
    log: &mut String,
) -> Result<Option<String>> {
    let filename = format!("{kind}.txt");
    let result = invoke(
        nightly(dir).args([
            &format!("--edition={edition}"),
            "--crate-name=program",
            "--error-format=json",
            &format!("-Zunpretty={kind}"),
            "-o",
            &filename,
            "program.rs",
        ]),
        token,
        log,
    )?;
    if result.success() {
        let path = dir.join(filename);
        if std::fs::metadata(&path)?.len() > 32 * 1024 * 1024 {
            bail!("{kind} dump exceeds the 32 MiB inspection limit");
        }
        Ok(Some(std::fs::read_to_string(path)?))
    } else {
        log.push_str(&result.stderr);
        Ok(None)
    }
}

mod cargo;
pub use cargo::build as build_cargo;

fn lex(dir: &Path, source: &str, token: &Cancellation, report: &mut Compilation) -> Result<()> {
    let version = invoke(nightly(dir).arg("-vV"), token, &mut report.log)
        .context("Rust pipeline needs nightly: rustup toolchain install nightly; rustup component add rustc-dev --toolchain nightly")?;
    if !version.success() {
        bail!("nightly rustc unavailable:\n{}", version.stderr);
    }
    report.log.push_str(&version.stdout);
    let sysroot = invoke(
        nightly(dir).args(["--print", "sysroot"]),
        token,
        &mut report.log,
    )?;
    if !sysroot.success() {
        bail!("cannot locate nightly sysroot: {}", sysroot.stderr);
    }
    let lib = PathBuf::from(sysroot.stdout.trim()).join("lib");
    std::fs::write(
        dir.join("rustc-lexer.rs"),
        include_str!("../support/rustc-lexer.rs"),
    )?;
    let helper = invoke(
        nightly(dir)
            .args(["--edition=2024", "-Cprefer-dynamic", "-L"])
            .arg(format!("native={}", lib.display()))
            .args(["rustc-lexer.rs", "-o", "rustc-lexer"]),
        token,
        &mut report.log,
    )?;
    if !helper.success() {
        bail!(
            "cannot build the real rustc lexer adapter; run rustup component add rustc-dev --toolchain nightly\n{}",
            helper.stderr
        );
    }
    let lexed = invoke(
        Command::new(dir.join("rustc-lexer"))
            .current_dir(dir)
            .env("DYLD_LIBRARY_PATH", &lib)
            .arg("program.rs"),
        token,
        &mut report.log,
    )?;
    if !lexed.success() {
        bail!("rustc lexer adapter failed: {}", lexed.stderr);
    }
    let mut tokens_text = String::from(
        "rustc_lexer (same nightly sysroot as all following stages)\nUTF-8 bytes · kind · source text\n",
    );
    for (index, line) in lexed.stdout.lines().enumerate() {
        let mut fields = line.splitn(3, '\t');
        let start: usize = fields.next().context("lexer start")?.parse()?;
        let end: usize = fields.next().context("lexer end")?.parse()?;
        let kind = fields.next().context("lexer token kind")?;
        let text = source
            .get(start..end)
            .context("rustc lexer returned invalid byte range")?;
        tokens_text.push_str(&format!("{start}..{end}\t{kind}\t{text:?}\n"));
        if index < MAX_GRAPH_NODES {
            let id = ArtifactId::Token(TokenId(index));
            put(
                &mut report.trace,
                VisualItem {
                    id,
                    phase: Phase::Lexing,
                    kind: ItemKind::Token,
                    label: format!("{text:?}"),
                    detail: format!("rustc_lexer::{kind}\nUTF-8 bytes {start}..{end}"),
                    span: Some(Span::new(start, end)),
                    parent: None,
                    links: vec![],
                    changed: false,
                },
                "Read rustc token",
                "Token returned by the installed rustc_lexer",
            );
        }
    }
    std::fs::write(dir.join("tokens.txt"), &tokens_text)?;
    report.raw.insert(Phase::Lexing, tokens_text);
    Ok(())
}

pub fn build(source: &str, optimizing: bool, token: &Cancellation) -> Result<Compilation> {
    if source.len() > 65_536 {
        bail!("source exceeds 64 KiB");
    }
    if token.is_cancelled() {
        bail!("compilation cancelled");
    }
    let directory = tempfile::Builder::new().prefix("reonix-rust-").tempdir()?;
    let dir = directory.path();
    std::fs::write(dir.join("program.rs"), source)?;
    let mut report = Compilation::default();
    lex(dir, source, token, &mut report)?;
    if let Some(ast) = dump(dir, "ast-tree", "2024", token, &mut report.log)? {
        read_tree(&ast, source, Phase::Parsing, "rustc AST", &mut report.trace);
        report.raw.insert(Phase::Parsing, ast);
        if let Some(hir) = dump(dir, "hir-tree", "2024", token, &mut report.log)? {
            report.raw.insert(
                Phase::Semantic,
                format!("=== HIR (lowered names, bindings and scopes) ===\n{hir}"),
            );
        }
        if let Some(thir) = dump(dir, "thir-tree", "2024", token, &mut report.log)? {
            read_tree(
                &thir,
                source,
                Phase::Semantic,
                "rustc typed THIR",
                &mut report.trace,
            );
            report
                .raw
                .entry(Phase::Semantic)
                .or_default()
                .push_str(&format!("\n=== Typed THIR ===\n{thir}"));
        } else if let Some(hir) = report.raw.get(&Phase::Semantic) {
            read_tree(
                hir,
                source,
                Phase::Semantic,
                "rustc HIR (type checking did not complete)",
                &mut report.trace,
            );
        }
    }
    let optimization = if optimizing {
        "opt-level=2"
    } else {
        "opt-level=0"
    };
    let result = invoke(
        nightly(dir).args([
            "--edition=2024",
            "--crate-name=program",
            "--crate-type=bin",
            "--error-format=json",
            "--color=never",
            "-C",
            optimization,
            "-Cdebuginfo=1",
            "--emit=link,mir,llvm-ir,asm",
            "-Zdump-mir=all",
            "-Zdump-mir-dir=mir_dump",
            "-Zmir-include-spans=yes",
            "program.rs",
        ]),
        token,
        &mut report.log,
    )?;
    report.diagnostics = rust::parse_diagnostics(&result.stderr, source);
    for d in &report.diagnostics {
        report.log.push_str(&d.rendered);
        report.log.push('\n');
    }
    read_mir_dumps(dir, source, &mut report)?;
    if result.success() {
        report.mir = std::fs::read_to_string(dir.join("program.mir"))?;
        report.llvm = std::fs::read_to_string(dir.join("program.ll"))?;
        let assembly = std::fs::read_to_string(dir.join("program.s"))?;
        read_assembly(&assembly, source, "program.rs", &mut report.trace);
        let bytes = std::fs::metadata(dir.join("program"))?.len();
        build_item(
            &mut report.trace,
            0,
            "rustc link",
            &format!(
                "Native executable emitted successfully · {bytes} bytes\n{}",
                dir.join("program").display()
            ),
        );
        let symbols = assembly
            .lines()
            .filter_map(|line| {
                line.trim()
                    .strip_prefix(".globl")
                    .and_then(|line| line.split_whitespace().next())
            })
            .collect::<Vec<_>>()
            .join(",");
        report.raw.insert(Phase::Codegen, assembly);
        report.log.push_str("Disassembly is restricted to symbols emitted for this crate, excluding linked standard-library internals.\n");
        let disassembled = invoke(
            Command::new("xcrun")
                .current_dir(dir)
                .args(["llvm-objdump", "--disassemble", "--line-numbers"])
                .arg(format!("--disassemble-symbols={symbols}"))
                .arg("program"),
            token,
            &mut report.log,
        )?;
        let disassembly = if disassembled.success() {
            build_item(
                &mut report.trace,
                1,
                "llvm-objdump",
                "Read instruction bytes from the compiled Mach-O executable",
            );
            std::fs::write(dir.join("disassembly.txt"), &disassembled.stdout)?;
            disassembled.stdout
        } else {
            report.log.push_str(&disassembled.stderr);
            build_item(
                &mut report.trace,
                1,
                "Disassembly failed",
                &disassembled.stderr,
            );
            String::new()
        };
        report
            .log
            .push_str("\nBuild complete · actual nightly rustc artifacts\n");
        report.native = Some(NativeArtifact {
            executable: dir.join("program"),
            directory,
            disassembly,
            log: report.log.clone(),
        });
    } else {
        if report.diagnostics.is_empty() {
            report.log.push_str(&result.stderr);
        }
        build_item(
            &mut report.trace,
            0,
            "rustc failed",
            &format!("exit {:?}\n{}", result.code, result.stderr),
        );
        report.log.push_str("\nCompilation failed. Later artifacts are unavailable; completed frontend artifacts are retained.\n");
    }
    report.raw.insert(Phase::Native, report.log.clone());
    for phase in Phase::ALL {
        report.raw.entry(phase).or_insert_with(|| "No artifact was emitted for this stage. The compiler stopped before producing it; inspect Diagnostics and Build log. No substitute data is generated.".into());
    }
    Ok(report)
}

fn put(trace: &mut Trace, item: VisualItem, operation: &str, explanation: &str) {
    trace.append(TraceEvent {
        phase: item.phase,
        operation: operation.into(),
        explanation: explanation.into(),
        span: item.span,
        focus: Some(item.id),
        changes: vec![Change::put(item)],
    });
}
fn build_item(trace: &mut Trace, index: usize, label: &str, detail: &str) {
    put(
        trace,
        VisualItem {
            id: ArtifactId::Native(index),
            phase: Phase::Native,
            kind: ItemKind::Build,
            label: label.into(),
            detail: detail.into(),
            span: None,
            parent: None,
            links: vec![],
            changed: false,
        },
        "Read tool result",
        detail,
    );
}

fn offset(source: &str, line: usize, column: usize) -> Option<usize> {
    if line == 0 || column == 0 {
        return None;
    }
    let base = source
        .split_inclusive('\n')
        .take(line - 1)
        .map(str::len)
        .sum::<usize>();
    let text = source.get(base..)?.split('\n').next()?;
    let col = column - 1;
    let byte = if col == text.chars().count() {
        text.len()
    } else {
        text.char_indices().nth(col)?.0
    };
    Some(base + byte)
}
fn source_span(text: &str, source: &str) -> Option<Span> {
    static SPAN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"program\.rs:(\d+):(\d+):\s*(\d+):(\d+)").expect("valid rustc span pattern")
    });
    let caps = SPAN.captures(text)?;
    let start = offset(source, caps[1].parse().ok()?, caps[2].parse().ok()?)?;
    let end = offset(source, caps[3].parse().ok()?, caps[4].parse().ok()?)?;
    (start <= end).then_some(Span::new(start, end))
}

fn read_tree(text: &str, source: &str, phase: Phase, origin: &str, trace: &mut Trace) {
    // Only graph actual named records in the rustc dump. Scalar fields stay in their inspector.
    const RECORDS: &[&str] = &[
        "Crate",
        "Item",
        "Fn",
        "Param",
        "Expr",
        "Stmt",
        "Local",
        "LetStmt",
        "Block",
        "Pat",
        "Ty",
        "Path",
        "PathSegment",
        "MacCall",
        "Lit",
        "Scope",
        "Binding",
        "Call",
        "Binary",
        "Literal",
        "If",
        "Loop",
        "Match",
        "Adt",
        "VarRef",
        "Borrow",
        "Deref",
        "Arm",
        "FieldExpr",
        "Assign",
        "Return",
        "Break",
    ];
    let mut items: Vec<VisualItem> = vec![];
    let mut stack: Vec<(usize, usize)> = vec![];
    for (line_index, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        while stack.last().is_some_and(|(depth, _)| *depth >= indent) {
            stack.pop();
        }
        let name = trimmed
            .strip_suffix('{')
            .or_else(|| trimmed.strip_suffix('('))
            .map(str::trim)
            .map(|s| s.rsplit(": ").next().unwrap_or(s));
        if let Some(name) = name.filter(|name| RECORDS.contains(name)) {
            if items.len() >= MAX_GRAPH_NODES {
                break;
            }
            let index = items.len();
            let id = if phase == Phase::Parsing {
                ArtifactId::Node(NodeId(index))
            } else {
                ArtifactId::TypedNode(NodeId(index))
            };
            let parent = stack.last().map(|(_, index)| *index);
            items.push(VisualItem {
                id,
                phase,
                kind: ItemKind::Ast,
                label: name.into(),
                detail: format!("{origin} · dump line {}\n{trimmed}", line_index + 1),
                span: None,
                parent: parent.map(|index| items[index].id),
                links: vec![],
                changed: false,
            });
            if let Some(parent) = parent {
                items[parent].links.push(id);
            }
            stack.push((indent, index));
        } else if let Some((depth, index)) = stack.last().copied()
            && indent == depth + 4
        {
            if let Some(span) = source_span(trimmed, source) {
                items[index].span = Some(span);
            }
            if !trimmed.starts_with(['}', ')', ']']) {
                items[index].detail.push('\n');
                items[index].detail.push_str(trimmed);
                if let Some(ty) = trimmed
                    .strip_prefix("ty: ")
                    .filter(|ty| ty.trim_end_matches(',') != "None")
                {
                    items[index]
                        .label
                        .push_str(&format!(" · {}", ty.trim_end_matches(',')));
                }
                if let Some(ident) = trimmed.strip_prefix("ident: ") {
                    items[index]
                        .label
                        .push_str(&format!(" {}", ident.trim_end_matches(',')));
                }
            }
        }
    }
    let count = items.len();
    for item in items {
        let mut explanation = format!(
            "{} · {}",
            item.detail.lines().next().unwrap_or(origin),
            item.label
        );
        if count >= MAX_GRAPH_NODES {
            explanation.push_str(" · graph limit reached; inspect full Raw output");
        }
        put(trace, item, "Read rustc tree node", &explanation);
    }
}

fn read_mir_dumps(dir: &Path, source: &str, report: &mut Compilation) -> Result<()> {
    let path = dir.join("mir_dump");
    if !path.is_dir() {
        return Ok(());
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(path)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<_>>()?;
    files.retain(|path| {
        path.file_name().is_some_and(|name| {
            let name = name.to_string_lossy();
            name.starts_with("program.") && name.ends_with(".after.mir")
        })
    });
    files.sort();
    let mut blocks = BTreeMap::<(Phase, String, String), ArtifactId>::new();
    let mut next_id = 0;
    for (snapshot_index, path) in files.iter().enumerate() {
        if snapshot_index >= MAX_MIR_SNAPSHOTS {
            report.log.push_str(
                "MIR snapshot graph limit reached; additional raw snapshots remain in mir_dump.\n",
            );
            break;
        }
        let name = path.file_name().context("MIR file name")?.to_string_lossy();
        let text = std::fs::read_to_string(path)?;
        let phase = if (name.contains(".3-2-")
            && !name.ends_with(".runtime-post-cleanup.after.mir"))
            || name.ends_with(".runtime-optimized.after.mir")
        {
            Phase::Optimization
        } else {
            Phase::Ir
        };
        if name.ends_with(".built.after.mir") {
            report
                .raw
                .entry(phase)
                .or_default()
                .push_str(&format!("\n=== {name} ===\n{text}"));
        }
        if name.ends_with(".runtime-optimized.after.mir") {
            report
                .raw
                .entry(Phase::Optimization)
                .or_default()
                .push_str(&format!("\n=== {name} ===\n{text}"));
        }
        read_mir(
            &text,
            source,
            phase,
            &name,
            &mut blocks,
            &mut next_id,
            &mut report.trace,
        );
        // Only the optimization view displays individual snapshots. The IR
        // view uses the combined built MIR, and all dumps stay on disk.
        if phase == Phase::Optimization {
            report.mir_snapshots.insert(name.into_owned(), text);
        }
    }
    Ok(())
}

fn read_mir(
    text: &str,
    source: &str,
    phase: Phase,
    filename: &str,
    ids: &mut BTreeMap<(Phase, String, String), ArtifactId>,
    next: &mut usize,
    trace: &mut Trace,
) {
    static HEADER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\s{4}(bb\d+)(?: \(cleanup\))?: \{").expect("valid MIR block pattern")
    });
    static TARGET: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\bbb\d+\b").expect("valid MIR target pattern"));
    let function = text
        .lines()
        .find_map(|line| {
            line.strip_prefix("// MIR for `")
                .and_then(|line| line.split_once('`').map(|(name, _)| name))
        })
        .unwrap_or(filename);
    let mut records: Vec<(String, Vec<&str>)> = vec![];
    let mut in_block = false;
    for line in text.lines() {
        if let Some(caps) = HEADER.captures(line) {
            records.push((caps[1].into(), vec![]));
            in_block = true;
        } else if line == "    }" {
            in_block = false;
        } else if in_block
            && line.starts_with("        ")
            && let Some((_, lines)) = records.last_mut()
        {
            lines.push(line);
        }
    }
    let mut current = BTreeSet::new();
    for (block, _) in &records {
        let key = (phase, function.to_string(), block.clone());
        let id = *ids.entry(key).or_insert_with(|| {
            let id = *next;
            *next += 1;
            if phase == Phase::Ir {
                ArtifactId::Block(BlockId(id))
            } else {
                ArtifactId::OptimizedBlock(BlockId(id))
            }
        });
        current.insert(id);
    }
    let previous = trace.state_at(trace.events.len());
    let mut changes: Vec<_> = previous
        .items
        .values()
        .filter(|item| {
            item.phase == phase
                && item.kind == ItemKind::Block
                && item.detail.starts_with(&format!("function {function}\n"))
                && !current.contains(&item.id)
        })
        .map(|item| Change::Remove(item.id))
        .collect();
    // Instructions are owned by the current snapshot's blocks; remove stale rows before replacing them.
    changes.extend(
        previous
            .items
            .values()
            .filter(|item| {
                item.phase == phase
                    && item.parent.is_some_and(|id| {
                        current.contains(&id)
                            || previous.items.get(&id).is_some_and(|block| {
                                block.detail.starts_with(&format!("function {function}\n"))
                            })
                    })
            })
            .map(|item| Change::Remove(item.id)),
    );
    let mut focus = None;
    for (block, lines) in records {
        let id = ids[&(phase, function.into(), block.clone())];
        focus.get_or_insert(id);
        let body = lines
            .iter()
            .map(|line| line.trim().split("//").next().unwrap_or("").trim_end())
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>();
        let targets = body
            .iter()
            .filter(|line| line.contains("->"))
            .flat_map(|line| TARGET.find_iter(line))
            .filter_map(|m| {
                ids.get(&(phase, function.into(), m.as_str().into()))
                    .copied()
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let detail = format!("function {function}\n{filename}\n{}", body.join("\n"));
        let changed = previous.items.get(&id).is_some_and(|old| {
            old.detail.lines().skip(2).collect::<Vec<_>>()
                != detail.lines().skip(2).collect::<Vec<_>>()
        });
        let span = lines.iter().find_map(|line| source_span(line, source));
        changes.push(Change::put(VisualItem {
            id,
            phase,
            kind: ItemKind::Block,
            label: format!("{function}::{block}"),
            detail,
            span,
            parent: None,
            links: targets,
            changed,
        }));
        for (row, line) in lines.iter().enumerate() {
            if line.split("//").next().unwrap_or("").trim().is_empty() {
                continue;
            }
            let index = *next;
            *next += 1;
            let row_id = if phase == Phase::Ir {
                ArtifactId::Instruction(InstructionId(index))
            } else {
                ArtifactId::OptimizedInstruction(InstructionId(index))
            };
            changes.push(Change::put(VisualItem {
                id: row_id,
                phase,
                kind: ItemKind::Instruction,
                label: line
                    .trim()
                    .split("//")
                    .next()
                    .unwrap_or("")
                    .trim_end()
                    .into(),
                detail: format!("{filename}\n{line}\nblock row {row}"),
                span: source_span(line, source),
                parent: Some(id),
                links: vec![],
                changed: false,
            }));
        }
    }
    if !changes.is_empty() {
        trace.append(TraceEvent {
            phase,
            operation: "Read MIR snapshot".into(),
            explanation: format!("{filename} · rustc snapshot"),
            span: None,
            focus,
            changes,
        });
    }
}

pub(crate) fn assembly_state(text: &str, source: &str, filename: &str) -> VisualState {
    let mut trace = Trace::default();
    read_assembly(text, source, filename, &mut trace);
    trace.state_at(trace.events.len())
}

fn read_assembly(text: &str, source: &str, filename: &str, trace: &mut Trace) {
    let mut source_files = BTreeSet::new();
    let mut location = None;
    let mut in_text = false;
    let starts: Vec<_> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let globals: BTreeSet<_> = text
        .lines()
        .filter_map(|line| {
            line.trim()
                .strip_prefix(".globl")
                .and_then(|line| line.split_whitespace().next())
        })
        .collect();
    let mut group = None;
    let mut group_index = 1_000_000;
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if line.starts_with(".section") {
            in_text = line.contains("__TEXT,__text") || line.contains(".text");
            location = None;
        }
        if line == ".text" {
            in_text = true;
        }
        if line.starts_with(".file")
            && line
                .split('"')
                .skip(1)
                .step_by(2)
                .any(|path| path.rsplit('/').next() == Some(filename))
            && let Some(index) = line
                .split_whitespace()
                .nth(1)
                .and_then(|v| v.parse::<usize>().ok())
        {
            source_files.insert(index);
        }
        if line.starts_with(".loc") {
            let fields: Vec<_> = line.split_whitespace().collect();
            location = fields
                .get(1)
                .and_then(|v| v.parse::<usize>().ok())
                .filter(|id| source_files.contains(id))
                .and_then(|_| fields.get(2)?.parse::<usize>().ok())
                .and_then(|line| {
                    let start = *starts.get(line.checked_sub(1)?)?;
                    let end = start + source.get(start..)?.split('\n').next()?.len();
                    Some(Span::new(start, end))
                });
        }
        if !in_text {
            continue;
        }
        if line.ends_with(':')
            || line
                .split(';')
                .next()
                .is_some_and(|s| s.trim().ends_with(':'))
        {
            let label = line
                .split(';')
                .next()
                .unwrap_or(line)
                .trim()
                .trim_end_matches(':');
            if group.is_some()
                && !globals.contains(label)
                && !label.starts_with('_')
                && !label.starts_with("LBB")
            {
                continue;
            }
            if !label.starts_with("LBB") {
                location = None;
            }
            let id = ArtifactId::Block(BlockId(group_index));
            group_index += 1;
            group = Some(id);
            put(
                trace,
                VisualItem {
                    id,
                    phase: Phase::Codegen,
                    kind: ItemKind::Block,
                    label: label.into(),
                    detail: "Symbol / label emitted in ARM64 assembly".into(),
                    span: None,
                    parent: None,
                    links: vec![],
                    changed: false,
                },
                "Read assembly label",
                line,
            );
        } else if !line.starts_with('.') && group.is_some() {
            put(
                trace,
                VisualItem {
                    id: ArtifactId::Assembly(index),
                    phase: Phase::Codegen,
                    kind: ItemKind::Assembly,
                    label: line.into(),
                    detail: format!(
                        "program.s:{}\n{line}\nSource selection uses the emitted .loc line table when available",
                        index + 1
                    ),
                    span: location,
                    parent: group,
                    links: group.into_iter().collect(),
                    changed: false,
                },
                "Read ARM64 instruction",
                "Instruction emitted by the compiler backend",
            );
        }
    }
}

/// Transfer the replay history to the workbench, leaving the raw artifacts in place.
pub fn take_visual_report(
    source: &str,
    report: &mut Compilation,
    succeeded: bool,
) -> CompilationReport {
    CompilationReport {
        source: source.into(),
        status: if succeeded {
            CompilationStatus::Complete
        } else {
            CompilationStatus::Failed
        },
        tokens: vec![],
        ast: Ast::default(),
        types: TypeInfo::default(),
        ir: None,
        optimized: None,
        assembly: None,
        trace: std::mem::take(&mut report.trace),
        diagnostics: report
            .diagnostics
            .iter()
            .filter(|d| !d.warning)
            .map(|d| Diagnostic::new(Phase::Semantic, d.span.unwrap_or_default(), &d.message))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagram::Diagram;
    #[test]
    fn all_seven_views_are_backed_by_rustc_files_and_real_control_flow() {
        let source = "fn compute(x: i32) -> i32 { if x > 0 { x * 2 } else { -x } }\nfn main() { let ชื่อ = compute(3); println!(\"{ชื่อ}\"); }\n";
        let report = build(source, true, &Cancellation::default()).expect("nightly + rustc-dev");
        assert!(report.native.is_some(), "{}", report.log);
        for phase in Phase::ALL {
            let end = report
                .trace
                .last_in(phase)
                .unwrap_or_else(|| panic!("no actual {phase:?} artifacts"));
            let state = report.trace.state_at(end);
            let graph = Diagram::build_rust(&state, phase);
            assert!(!graph.nodes.is_empty(), "empty {phase:?} graph");
            if phase == Phase::Codegen {
                assert!(
                    graph.edges.is_empty(),
                    "emitted function order must not invent control-flow edges"
                );
            }
            for edge in graph.edges {
                assert!(edge.from < graph.nodes.len() && edge.to < graph.nodes.len());
            }
            for item in state.items.values().filter(|item| item.phase == phase) {
                if let Some(span) = item.span {
                    assert!(
                        source.get(span.range()).is_some(),
                        "invalid UTF-8 provenance: {span:?}"
                    );
                }
            }
        }
        assert!(
            report
                .trace
                .events
                .iter()
                .filter(|event| event.phase == Phase::Lexing)
                .filter_map(|event| event.span)
                .any(|span| &source[span.range()] == "ชื่อ"),
            "lexer keeps exact Unicode byte spans"
        );
        assert!(report.raw[&Phase::Parsing].contains("ident: compute"));
        let state = report
            .trace
            .state_at(report.trace.last_in(Phase::Codegen).expect("codegen"));
        for line in report.raw[&Phase::Codegen].lines() {
            let label = line.split(';').next().unwrap_or("").trim();
            if label.starts_with('_') && label.ends_with(':') {
                assert!(
                    state.items.values().any(|item| item.phase == Phase::Codegen
                        && item.kind == ItemKind::Block
                        && item.label == label.trim_end_matches(':')),
                    "private function label must own its own instruction group: {label}"
                );
            }
        }
        assert!(report.raw[&Phase::Semantic].contains("ty: i32"));
        assert!(report.raw[&Phase::Ir].contains("switchInt"));
        assert!(report.raw[&Phase::Ir].contains(".built.after.mir"));
        assert!(
            !report
                .mir_snapshots
                .keys()
                .any(|name| name.ends_with(".built.after.mir"))
        );
        let optimized = report
            .mir_snapshots
            .iter()
            .find(|(name, _)| {
                name.starts_with("program.compute.")
                    && name.ends_with(".runtime-optimized.after.mir")
            })
            .expect("optimized MIR");
        assert!(!optimized.1.is_empty());
        let artifact = report.native.as_ref().expect("linked executable");
        let built = std::fs::read_dir(artifact.directory.path().join("mir_dump"))
            .expect("MIR dumps")
            .flatten()
            .find(|entry| {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                name.starts_with("program.compute.") && name.ends_with(".built.after.mir")
            })
            .expect("built MIR");
        let built = std::fs::read_to_string(built.path()).expect("raw built MIR");
        assert!(report.raw[&Phase::Ir].contains(&built));
        assert_ne!(&built, optimized.1);
        assert_eq!(
            std::fs::read_to_string(artifact.directory.path().join("ast-tree.txt"))
                .expect("raw AST"),
            report.raw[&Phase::Parsing]
        );
        assert!(
            artifact.disassembly.contains("program:"),
            "native file header"
        );
        assert!(
            artifact.disassembly.contains("ret"),
            "real instruction bytes"
        );
    }
    #[test]
    fn frontend_failures_keep_real_earlier_stages_and_never_invent_later_ones() {
        let report = build(
            "fn main() { let count: i32 = true; }",
            false,
            &Cancellation::default(),
        )
        .expect("diagnostic report");
        assert!(report.native.is_none());
        assert!(report.trace.last_in(Phase::Lexing).is_some());
        assert!(report.trace.last_in(Phase::Parsing).is_some());
        assert!(report.raw[&Phase::Semantic].contains("HIR"));
        assert!(report.trace.last_in(Phase::Codegen).is_none());
        assert!(report.trace.last_in(Phase::Optimization).is_none());
        assert!(report.raw[&Phase::Codegen].starts_with("No artifact"));
        assert!(
            report
                .diagnostics
                .iter()
                .any(|d| d.message.contains("E0308"))
        );
        let syntax =
            build("fn main( {", false, &Cancellation::default()).expect("syntax diagnostic");
        assert!(syntax.trace.last_in(Phase::Lexing).is_some());
        assert!(syntax.trace.last_in(Phase::Parsing).is_none());
        assert!(syntax.trace.last_in(Phase::Semantic).is_none());
    }
}
