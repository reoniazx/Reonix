//! Static inventory. No Cargo commands, build scripts or project code run here.
pub mod graph;
mod growth;
use growth::Growth;
mod selection;
mod trees;
use crate::{project, rust::Language};
use compiler_core::trace::{Cancellation, Span};
pub use selection::{
    MachineRow, SelectionReport, can_generate_machine, generate_machine_rows, inspect_selection,
    instruction_cycles,
};
use std::{
    ops::Range,
    path::{Path, PathBuf},
};
use syn::{
    Expr,
    spanned::Spanned,
    visit::{self, Visit},
};

#[derive(Default)]
pub struct Totals {
    pub files: usize,
    pub lines: usize,
    pub functions: usize,
    pub bindings: usize,
    pub loops: usize,
    pub alerts: usize,
}
#[derive(Default)]
pub struct Report {
    pub graph: graph::FileGraph,
    pub languages: std::collections::BTreeMap<&'static str, Totals>,
    pub files: usize,
    pub lines: usize,
    pub scopes: Vec<Scope>,
    pub issues: Vec<String>,
}

#[derive(Default)]
pub struct Scope {
    rust_paths: Vec<Vec<String>>,
    pub language: &'static str,
    pub module: bool,
    pub callees: Vec<String>,
    pub dependencies: Vec<String>,
    pub file: PathBuf,
    pub name: String,
    pub start: usize,
    pub end: usize,
    span: Span,
    pub bindings: usize,
    pub mutable: usize,
    pub branches: usize,
    pub loops: usize,
    pub depth: usize,
    pub calls: usize,
    pub operations: usize,
    pub findings: Vec<Finding>,
    pub time_line: Option<usize>,
    space: Option<(Option<Growth>, usize, String)>,
    growth: Growth,
    unknown: bool,
}

// Metrics for a region use the source location of each declaration, callee,
// or control-flow keyword. Traversal still uses the full enclosing syntax.
fn included(selection: Option<Span>, range: Range<usize>) -> bool {
    selection.is_none_or(|s| range.start < s.end && s.start < range.end)
}

fn contains(outer: Span, inner: Span) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

pub struct Finding {
    pub line: usize,
    pub label: String,
    pub code: String,
    pub attention: bool,
}

pub fn big_o_unsupported(language: &str) -> bool {
    matches!(
        language,
        "Swift" | "Kotlin" | "Ruby" | "Lua" | "Zig" | "Mini"
    )
}

impl Scope {
    pub fn time_rank(&self) -> Option<(usize, usize)> {
        (!self.unknown && !big_o_unsupported(self.language))
            .then_some((self.growth.0, self.growth.1))
    }

    // Model retained items, not allocation traffic. A copy of unknown size
    // stays unranked. Keep the dominant known site for source navigation.
    fn record_space(&mut self, name: &str, work: Option<Growth>, line: usize) {
        if big_o_unsupported(self.language) {
            return;
        }
        let estimate = match name {
            "push"
            | "append"
            | "push_back"
            | "insert"
            | "list_comprehension"
            | "set_comprehension"
            | "dictionary_comprehension" => work,
            "add" | "Add" if self.language != "Rust" => work,
            "collect" | "to_vec" | "toList" | "sorted" | "toSorted" => {
                work.map(|g| g.nested(Growth::LINEAR))
            }
            "clone" | "copy" | "with_capacity" | "reserve" | "malloc" | "calloc" | "realloc"
            | "alloc" | "make" | "slice" | "concat" | "extend" | "to_owned" | "to_string" => None,
            _ => return,
        };
        if self.space.as_ref().is_none_or(|site| estimate > site.0) {
            self.space = Some((estimate, line, name.to_owned()));
        }
    }

    pub fn space_rank(&self) -> Option<(usize, usize)> {
        let g = self.space.as_ref()?.0?;
        Some((g.0, g.1))
    }

    pub fn space_site(&self) -> Option<(String, usize, &str)> {
        let (growth, line, name) = self.space.as_ref()?;
        let order = growth.map_or_else(|| "Unknown".into(), |g| g.order().replacen('O', "S", 1));
        Some((order, *line, name))
    }

    pub fn complexity(&self) -> String {
        if big_o_unsupported(self.language) {
            return "Unsupported".into();
        }
        if self.unknown {
            return "Unknown".into();
        }
        self.growth.order()
    }
    pub fn needs_review(&self) -> bool {
        big_o_unsupported(self.language) || self.unknown || self.growth > Growth::LINEAR
    }
    fn account(
        &mut self,
        outer: Growth,
        estimate: growth::Estimate,
        line: usize,
        context: String,
    ) -> Growth {
        let (factor, reason) = estimate;
        let work = outer.nested(factor.unwrap_or_default());
        self.unknown |= factor.is_none();
        if self.time_line.is_none() || work > self.growth {
            self.time_line = Some(line);
        }
        self.growth = self.growth.max(work);
        let order = if factor.is_some() {
            work.order()
        } else {
            "Unknown".into()
        };
        self.note(line, format!("{order} · {context} · {reason}"), true);
        work
    }
    fn note(&mut self, line: usize, label: impl Into<String>, attention: bool) {
        self.findings.push(Finding {
            line,
            label: label.into(),
            code: String::new(),
            attention,
        });
    }
    fn finish(&mut self, lines: &[&str]) {
        self.findings.sort_by_key(|f| f.line);
        for f in &mut self.findings {
            f.code = lines
                .get(f.line.saturating_sub(1))
                .unwrap_or(&"")
                .trim()
                .chars()
                .take(200)
                .collect();
            if f.label == "use" {
                self.dependencies.push(f.code.clone());
            }
        }
    }
}

pub fn scan(root: &Path, cancel: &Cancellation) -> Report {
    scan_with_progress(root, cancel, |_| {})
}

pub fn scan_with_progress(
    root: &Path,
    cancel: &Cancellation,
    mut progress: impl FnMut(u8),
) -> Report {
    let mut files = Vec::new();
    let mut result = Report::default();
    let mut bodies = std::collections::HashMap::new();
    let words = regex::Regex::new(r"[\w$]+").expect("identifier pattern");
    let mut stack = vec![root.to_owned()];
    while let Some(dir) = stack.pop() {
        if cancel.is_cancelled() {
            break;
        }
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) => {
                result.issues.push(format!("{} · {e}", dir.display()));
                continue;
            }
        };
        let mut entries: Vec<_> = entries.collect();
        entries.sort_by_key(|entry| entry.as_ref().ok().map(|e| e.file_name()));
        for entry in entries {
            if cancel.is_cancelled() {
                break;
            }
            let (path, kind) = match entry.and_then(|e| Ok((e.path(), e.file_type()?))) {
                Ok(v) => v,
                Err(e) => {
                    result.issues.push(format!("{} · {e}", dir.display()));
                    continue;
                }
            };
            if kind.is_dir() {
                if !matches!(
                    path.file_name().and_then(|n| n.to_str()),
                    Some(
                        ".git"
                            | "target"
                            | "node_modules"
                            | ".hg"
                            | ".svn"
                            | ".venv"
                            | "__pycache__"
                            | ".build"
                            | ".gradle"
                            | ".dart_tool"
                            | ".zig-cache"
                    )
                ) {
                    stack.push(path);
                }
                continue;
            }
            let language = Language::from_path(&path);
            if !kind.is_file() || language == Language::Text {
                continue;
            }
            files.push((path, language));
        }
    }
    let total = files.len();
    let mut last = 0;
    for (index, (path, language)) in files.into_iter().enumerate() {
        if cancel.is_cancelled() {
            return result;
        }
        let relative = path.strip_prefix(root).unwrap_or(&path);
        let parsed = project::read_file(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| {
                let lines: Vec<_> = text.lines().collect();
                let mut scopes = match language {
                    Language::Rust => rust_scopes(&text)?,
                    Language::Mini => vec![mini_scope(&text, cancel)?],
                    Language::Other(d) => trees::scopes(d, &text, cancel)?,
                    Language::Text => unreachable!(),
                };
                // A spelling seen once is a review candidate only. Repeated text in
                // comments or strings suppresses the hint rather than creating uses.
                let mut counts = std::collections::HashMap::<&str, usize>::new();
                for token in words.find_iter(&text) {
                    *counts.entry(token.as_str()).or_default() += 1;
                }
                let stats = result.languages.entry(language.name()).or_default();
                stats.files += 1;
                stats.lines += lines.len();
                for s in &mut scopes {
                    s.language = language.name();
                    if !s.module {
                        for finding in &mut s.findings {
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
                        if s.end >= s.start + 5
                            && let Some(body) = lines.get(s.start..s.end - 1)
                        {
                            let key = (s.language, body.join("\n"));
                            if let Some((file, line)) = bodies.get(&key) {
                                s.note(
                                    s.start,
                                    format!("Repeated interior lines · compare {file}:{line}"),
                                    true,
                                );
                            } else {
                                bodies.insert(key, (relative.display().to_string(), s.start));
                            }
                        }
                    }
                    if s.depth > 1 {
                        s.note(
                            s.start,
                            "Nested loops · check repeated scans or indexing",
                            true,
                        );
                    }
                    if s.branches + s.loops >= 10 {
                        s.note(s.start, "Many decisions · review independent paths", true);
                    }
                    stats.functions += usize::from(!s.module);
                    stats.bindings += s.bindings;
                    stats.loops += s.loops;
                    stats.alerts += s.findings.iter().filter(|f| f.attention).count();
                    s.file = relative.into();
                    s.finish(&lines);
                }
                result.graph.add(relative);
                result.files += 1;
                result.lines += lines.len();
                result.scopes.extend(scopes);
                Ok(())
            });
        if let Err(e) = parsed {
            result.issues.push(format!("{} · {e}", relative.display()));
        }
        // Reserve completion for the connected, sorted report.
        let percent = ((index + 1) * 100 / total).min(99) as u8;
        if percent != last {
            progress(percent);
            last = percent;
        }
    }
    if !cancel.is_cancelled() {
        result.graph.connect(&result.scopes);
    }
    result
        .scopes
        .sort_by(|a, b| (&a.file, a.start).cmp(&(&b.file, b.start)));
    result
}

fn mini_scope(text: &str, cancel: &Cancellation) -> Result<Scope, String> {
    use compiler_core::{CompileOptions, compile};
    let report = compile(
        text,
        &CompileOptions {
            cancellation: cancel.clone(),
            ..Default::default()
        },
    );
    mini_inventory(text, &report, None)
}

fn mini_inventory(
    text: &str,
    report: &compiler_core::CompilationReport,
    selection: Option<Span>,
) -> Result<Scope, String> {
    use compiler_core::parser::NodeKind;
    let ast = &report.ast;
    let root = ast.root.ok_or_else(|| {
        report.diagnostics.first().map_or_else(
            || "Incomplete Mini syntax tree".into(),
            |d| d.message.clone(),
        )
    })?;
    let mut s = Scope {
        module: true,
        language: Language::Mini.name(),
        name: "Mini program".into(),
        start: 1,
        end: text.lines().count().max(1),
        span: Span::new(0, text.len()),
        ..Default::default()
    };
    let starts: Vec<_> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let mut todo = vec![(root, 0)];
    while let Some((id, mut depth)) = todo.pop() {
        let node = ast.node(id);
        let line = starts.partition_point(|&i| i <= node.span.start);
        if selection.is_some() {
            let operation = match &node.kind {
                NodeKind::Binary { op, left, right } => Some((
                    ast.node(*left).span.end..ast.node(*right).span.start,
                    format!("operator {}", op.text()),
                )),
                NodeKind::Unary { operand, .. } => Some((
                    node.span.start..ast.node(*operand).span.start,
                    node.kind.label(),
                )),
                NodeKind::Assign {
                    name_span, value, ..
                } => Some((
                    name_span.end..ast.node(*value).span.start,
                    "assignment".into(),
                )),
                _ => None,
            };
            if let Some((range, label)) = operation
                && included(selection, range.clone())
            {
                s.operations += 1;
                s.note(starts.partition_point(|&i| i <= range.start), label, false);
            }
        }
        // Mini statements carry full spans. The initial keyword is the
        // declaration / control-flow anchor, even for a multi-line body.
        let anchor_end = match &node.kind {
            NodeKind::Let { name_span, .. } => name_span.end,
            NodeKind::If { .. } => node.span.start + 2,
            NodeKind::While { .. } | NodeKind::Print(_) => node.span.start + 5,
            _ => node.span.start,
        }
        .min(node.span.end);
        if included(selection, node.span.start..anchor_end) {
            match &node.kind {
                NodeKind::Let { name, .. } => {
                    s.bindings += 1;
                    s.note(line, format!("let {name}"), false);
                }
                NodeKind::If { .. } => {
                    s.branches += 1;
                    s.note(line, "if", false);
                }
                NodeKind::While { .. } => {
                    depth += 1;
                    s.depth = s.depth.max(depth);
                    s.loops += 1;
                    s.note(line, format!("while · depth {depth}"), false);
                }
                NodeKind::Print(_) if selection.is_some() => {
                    s.calls += 1;
                    s.callees.push("print".into());
                    s.note(line, "call print", false);
                }
                _ => {}
            }
        }
        todo.extend(node.kind.children().into_iter().map(|child| (child, depth)));
    }
    Ok(s)
}

#[derive(Default)]
struct Inventory {
    scopes: Vec<Scope>,
    current: Scope,
    depth: usize,
    growth: Growth,
    parameter: bool,
    unknown_bound: bool,
    selection: Option<Span>,
}

fn rust_scopes(text: &str) -> Result<Vec<Scope>, String> {
    let file =
        syn::parse_file(text).map_err(|e| format!("line {} · {e}", e.span().start().line))?;
    Ok(rust_inventory(text, &file, None))
}

fn rust_inventory(text: &str, file: &syn::File, selection: Option<Span>) -> Vec<Scope> {
    let mut inv = Inventory {
        selection,
        ..Default::default()
    };
    inv.current.module = true;
    inv.current.name = "Module items".into();
    inv.current.start = 1;
    inv.current.end = text.lines().count().max(1);
    inv.current.span = Span::new(0, text.len());
    inv.visit_file(file);
    if !inv.current.findings.is_empty() || !inv.current.rust_paths.is_empty() {
        inv.scopes.push(inv.current);
    }
    inv.scopes
}

impl Inventory {
    fn operation(&mut self, span: proc_macro2::Span, name: &str) {
        if self.selection.is_some() && included(self.selection, span.byte_range()) {
            self.current.operations += 1;
            let text = span.source_text().unwrap_or_default();
            self.current
                .note(span.start().line, format!("{name} {text}"), false);
        }
    }
    fn function(&mut self, sig: &syn::Signature, block: &syn::Block) {
        let span = Span::new(sig.span().byte_range().start, block.span().byte_range().end);
        if !included(self.selection, span.range()) {
            return;
        }
        let mut child = Self {
            selection: self.selection,
            ..Default::default()
        };
        child.current.span = span;
        child.current.name = sig.ident.to_string();
        child.current.start = sig.ident.span().start().line;
        child.current.end = block.brace_token.span.close().end().line;
        child.parameter = true;
        for arg in &sig.inputs {
            child.visit_fn_arg(arg);
        }
        child.parameter = false;
        child.visit_block(block);
        self.scopes.push(child.current);
        self.scopes.extend(child.scopes);
    }
    fn call(&mut self, line: usize, name: &str, method: bool) {
        let s = &mut self.current;
        s.calls += 1;
        s.callees.push(name.to_owned());
        if name != s.name {
            s.record_space(name, (!self.unknown_bound).then_some(self.growth), line);
        }
        if method && name != s.name {
            let cost = match name {
                "sort"
                | "sort_by"
                | "sort_unstable"
                | "sort_by_key"
                | "sort_unstable_by"
                | "sort_unstable_by_key" => Some((Growth::SORT, "assume comparison sort")),
                "binary_search"
                | "binary_search_by"
                | "binary_search_by_key"
                | "partition_point" => Some((Growth::LOG, "assume slice search")),
                _ => None,
            };
            if let Some((factor, reason)) = cost {
                s.account(
                    self.growth,
                    ((!self.unknown_bound).then_some(factor), reason),
                    line,
                    format!("call {name}"),
                );
                return;
            }
        }
        let reason = if name == s.name {
            s.unknown = true;
            "possible recursion"
        } else if matches!(
            name,
            "map"
                | "filter"
                | "fold"
                | "for_each"
                | "sum"
                | "count"
                | "find"
                | "any"
                | "all"
                | "collect"
                | "reduce"
                | "position"
                | "sort"
                | "sort_by"
                | "sort_unstable"
                | "sort_by_key"
                | "binary_search"
                | "contains"
                | "extend"
                | "retain"
        ) {
            s.unknown = true;
            "check hidden iteration"
        } else if matches!(
            name,
            "clone"
                | "to_vec"
                | "to_owned"
                | "to_string"
                | "with_capacity"
                | "push"
                | "insert"
                | "reserve"
        ) {
            "check copy / allocation"
        } else {
            if self.selection.is_some() {
                s.note(line, format!("call {name}"), false);
            }
            return;
        };
        let context = if self.depth == 0 {
            String::new()
        } else {
            format!(" · loop depth {}", self.depth)
        };
        s.note(line, format!("{name} · {reason}{context}"), true);
    }
}

impl<'a> Visit<'a> for Inventory {
    fn visit_item_mod(&mut self, item: &'a syn::ItemMod) {
        if item.content.is_none() && self.selection.is_none() {
            self.current
                .rust_paths
                .push(vec!["self".into(), item.ident.to_string()]);
        }
        visit::visit_item_mod(self, item);
    }
    fn visit_item_use(&mut self, item: &'a syn::ItemUse) {
        if !included(self.selection, item.span().byte_range()) {
            return;
        }
        let line = item.span().start().line;
        self.current.note(line, "use", false);
        graph::use_paths(&item.tree, vec![], &mut self.current.rust_paths);
    }
    fn visit_item_fn(&mut self, f: &'a syn::ItemFn) {
        self.function(&f.sig, &f.block);
    }
    fn visit_impl_item_fn(&mut self, f: &'a syn::ImplItemFn) {
        self.function(&f.sig, &f.block);
    }
    fn visit_trait_item_fn(&mut self, f: &'a syn::TraitItemFn) {
        if let Some(b) = &f.default {
            self.function(&f.sig, b);
        }
    }
    fn visit_receiver(&mut self, r: &'a syn::Receiver) {
        if !included(self.selection, r.self_token.span.byte_range()) {
            return;
        }
        self.current.bindings += 1;
        self.current.mutable += usize::from(r.mutability.is_some() && r.reference.is_none());
        self.current
            .note(r.span().start().line, "parameter self", false);
    }
    fn visit_pat_ident(&mut self, p: &'a syn::PatIdent) {
        if included(self.selection, p.ident.span().byte_range()) {
            self.current.bindings += 1;
            self.current.mutable += usize::from(p.mutability.is_some() && p.by_ref.is_none());
            let role = if self.parameter {
                "parameter"
            } else {
                "binding"
            };
            self.current.note(
                p.ident.span().start().line,
                format!("{role} {}", p.ident),
                false,
            );
        }
        visit::visit_pat_ident(self, p);
    }
    fn visit_item_const(&mut self, c: &'a syn::ItemConst) {
        if included(self.selection, c.ident.span().byte_range()) {
            self.current.note(
                c.ident.span().start().line,
                format!("const {}", c.ident),
                false,
            );
        }
        visit::visit_item_const(self, c);
    }
    fn visit_item_static(&mut self, c: &'a syn::ItemStatic) {
        if included(self.selection, c.ident.span().byte_range()) {
            self.current.note(
                c.ident.span().start().line,
                format!("static {}", c.ident),
                false,
            );
        }
        visit::visit_item_static(self, c);
    }
    fn visit_macro(&mut self, m: &'a syn::Macro) {
        if !included(self.selection, m.path.span().byte_range()) {
            return;
        }
        self.current.unknown = true;
        self.current
            .note(m.span().start().line, "macro · unexpanded", true);
    }
    fn visit_expr(&mut self, e: &'a Expr) {
        if !included(self.selection, e.span().byte_range()) {
            return;
        }
        let line = e.span().start().line;
        let enclosing = (self.depth, self.growth, self.unknown_bound);
        let start = e.span().byte_range().start;
        let keyword = match e {
            Expr::ForLoop(f) => f.for_token.span.byte_range(),
            Expr::While(w) => w.while_token.span.byte_range(),
            Expr::Loop(l) => l.loop_token.span.byte_range(),
            Expr::If(i) => i.if_token.span.byte_range(),
            Expr::Match(m) => m.match_token.span.byte_range(),
            _ => start..start,
        };
        let keyword_selected = included(self.selection, keyword);
        match e {
            Expr::ForLoop(_) | Expr::While(_) | Expr::Loop(_) if keyword_selected => {
                self.depth += 1;
                let s = &mut self.current;
                s.loops += 1;
                s.depth = s.depth.max(self.depth);
                let estimate = match e {
                    Expr::ForLoop(f) => match &*f.expr {
                        Expr::Range(r) if r.end.is_none() => (None, "open range"),
                        Expr::Range(r)
                            if [&r.start, &r.end].iter().all(|b| {
                                b.as_deref().is_none_or(|v| matches!(v, Expr::Lit(_)))
                            }) =>
                        {
                            growth::FIXED
                        }
                        Expr::Range(r)
                            if r.start
                                .as_deref()
                                .is_some_and(|v| matches!(v, Expr::Lit(_))) =>
                        {
                            r.end
                                .as_deref()
                                .and_then(|v| v.span().source_text())
                                .map_or(growth::LINEAR, |end| growth::product(&end))
                        }
                        Expr::Array(_) => growth::FIXED,
                        Expr::MethodCall(m) if m.method == "cycle" => (None, "unbounded cycle"),
                        _ => growth::LINEAR,
                    },
                    Expr::While(w) if w.body.stmts.len() == 1 => {
                        let cond = w.cond.span().source_text().unwrap_or_default();
                        let update = w.body.stmts[0].span().source_text().unwrap_or_default();
                        growth::counter(&cond, &update, None)
                    }
                    _ => growth::UNKNOWN,
                };
                let estimate = if self.unknown_bound {
                    (None, "unknown enclosing bound")
                } else {
                    estimate
                };
                self.unknown_bound = estimate.0.is_none();
                self.growth =
                    s.account(self.growth, estimate, line, format!("depth {}", self.depth));
                // The iterable is constructed once, before entering the loop.
                if let Expr::ForLoop(f) = e {
                    let inner = (self.depth, self.growth, self.unknown_bound);
                    (self.depth, self.growth, self.unknown_bound) = enclosing;
                    self.visit_expr(&f.expr);
                    (self.depth, self.growth, self.unknown_bound) = inner;
                    self.visit_pat(&f.pat);
                    self.visit_block(&f.body);
                    (self.depth, self.growth, self.unknown_bound) = enclosing;
                    return;
                }
            }
            Expr::If(_) | Expr::Match(_) if keyword_selected => {
                self.current.branches += 1;
                self.current.note(
                    line,
                    if matches!(e, Expr::If(_)) {
                        "if"
                    } else {
                        "match"
                    },
                    false,
                );
            }
            Expr::Call(c) if included(self.selection, c.func.span().byte_range()) => {
                if let Expr::Path(p) = &*c.func
                    && let Some(id) = p.path.segments.last()
                {
                    self.call(line, &id.ident.to_string(), false);
                } else {
                    self.current.calls += 1;
                }
            }
            Expr::MethodCall(c) if included(self.selection, c.method.span().byte_range()) => {
                self.call(c.method.span().start().line, &c.method.to_string(), true)
            }
            Expr::Binary(b) => self.operation(b.op.span(), "binary operator"),
            Expr::Unary(u) => self.operation(u.op.span(), "unary operator"),
            Expr::Assign(a) => self.operation(a.eq_token.span, "assignment"),
            Expr::Index(i) => self.operation(i.bracket_token.span.open(), "index access"),
            Expr::Field(f) => self.operation(f.dot_token.span, "field access"),
            Expr::Reference(r) => self.operation(r.and_token.span, "reference"),
            Expr::Cast(c) => self.operation(c.as_token.span, "cast"),
            Expr::Return(r) => self.operation(r.return_token.span, "return"),
            Expr::Await(a) => self.operation(a.await_token.span, "await"),
            Expr::Try(t) => self.operation(t.question_token.span, "propagate result"),
            _ => {}
        }
        visit::visit_expr(self, e);
        (self.depth, self.growth, self.unknown_bound) = enclosing;
    }
}

#[derive(Default)]
pub struct Browser {
    pub graph_visible: bool,
    pub graph_focus: Option<PathBuf>,
    pub visible: bool,
    pub running: bool,
    pub percent: u8,
    pub cancel: Cancellation,
    pub report: Option<Report>,
    pub selected: usize,
    pub filtered: Vec<usize>,
    pub query: String,
    pub language: Option<&'static str>,
    pub links: bool,
    pub overview: bool,
    pub previous: Option<std::collections::BTreeMap<&'static str, Totals>>,
    pub by_bindings: bool,
    pub sort_ascending: bool,
    pub issues: bool,
}

impl Browser {
    pub fn select_language(&mut self, language: Option<&'static str>) {
        self.language = language;
        self.overview = false;
        self.links = false;
        self.filter();
    }
    pub fn sort(&mut self) {
        if let Some(report) = &mut self.report {
            let complexity_group = |scope: &Scope| {
                if big_o_unsupported(scope.language) {
                    2
                } else {
                    u8::from(scope.unknown)
                }
            };
            report.scopes.sort_by(|a, b| {
                let order = if self.by_bindings {
                    a.bindings.cmp(&b.bindings)
                } else {
                    // Keep estimates that cannot be ranked after known complexities.
                    let group = complexity_group(a).cmp(&complexity_group(b));
                    if group != std::cmp::Ordering::Equal {
                        return group;
                    }
                    if complexity_group(a) == 0 {
                        a.growth.cmp(&b.growth)
                    } else {
                        std::cmp::Ordering::Equal
                    }
                };
                let order = if self.sort_ascending {
                    order
                } else {
                    order.reverse()
                };
                order.then_with(|| (&a.file, a.start, &a.name).cmp(&(&b.file, b.start, &b.name)))
            });
        }
        self.filter();
    }

    pub fn filter(&mut self) {
        self.filtered.clear();
        let Some(report) = &self.report else { return };
        let term = self.query.trim().to_lowercase();
        self.filtered
            .extend(report.scopes.iter().enumerate().filter_map(|(i, s)| {
                (self.language.is_none_or(|lang| lang == s.language)
                    && (term.is_empty()
                        || s.name.to_lowercase().contains(&term)
                        || s.file.to_string_lossy().to_lowercase().contains(&term)
                        || s.findings
                            .iter()
                            .any(|f| f.label.to_lowercase().contains(&term))))
                .then_some(i)
            }));
        self.selected = self.filtered.first().copied().unwrap_or(usize::MAX);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes_sort_in_both_directions_with_unranked_complexities_last() {
        let scopes = [
            ("quadratic", "Rust", Growth(2, 0), false, 30),
            ("unknown", "Rust", Growth::FIXED, true, 50),
            ("constant", "Rust", Growth::FIXED, false, 10),
            ("unsupported", "Swift", Growth::FIXED, false, 40),
            ("linear", "Rust", Growth::LINEAR, false, 20),
        ]
        .into_iter()
        .map(|(name, language, growth, unknown, bindings)| Scope {
            name: name.into(),
            language,
            growth,
            unknown,
            bindings,
            ..Default::default()
        })
        .collect();
        let mut browser = Browser {
            report: Some(Report {
                scopes,
                ..Default::default()
            }),
            ..Default::default()
        };
        fn order(browser: &Browser) -> Vec<&str> {
            let report = browser.report.as_ref().unwrap();
            browser
                .filtered
                .iter()
                .map(|&i| report.scopes[i].name.as_str())
                .collect()
        }

        browser.sort();
        assert_eq!(
            order(&browser),
            ["quadratic", "linear", "constant", "unknown", "unsupported"]
        );
        browser.sort_ascending = true;
        browser.sort();
        assert_eq!(
            order(&browser),
            ["constant", "linear", "quadratic", "unknown", "unsupported"]
        );
        browser.by_bindings = true;
        browser.sort();
        assert_eq!(
            order(&browser),
            ["constant", "linear", "quadratic", "unsupported", "unknown"]
        );
        browser.sort_ascending = false;
        browser.sort();
        assert_eq!(
            order(&browser),
            ["unknown", "unsupported", "quadratic", "linear", "constant"]
        );
        browser.select_language(Some("Rust"));
        assert_eq!(
            order(&browser),
            ["unknown", "quadratic", "linear", "constant"]
        );
    }

    #[test]
    fn loop_model_separates_sequential_nested_fixed_and_unknown_work() {
        let scopes = rust_scopes(
            r#"
            fn pairs(n:usize) {
                let (mut sum, value)=(0,2);
                for i in 0..n { for j in 0..n {sum+=i*j;} }
                for _ in 0..n {}
            }
            fn fixed(){for i in 0..8 { for j in [1,2] {} }}
            fn linear(n:usize){ for i in 0..n {} for j in 0..n {} }
            fn opaque(){while check() {}}
            fn recur(){recur();}
            fn hidden(){v.iter().map(|x|x).collect();}
        "#,
        )
        .unwrap();
        assert_eq!(
            scopes.iter().map(Scope::complexity).collect::<Vec<_>>(),
            ["O(n²)", "O(1)", "O(n)", "Unknown", "Unknown", "Unknown"]
        );
        assert_eq!(
            (
                scopes[0].bindings,
                scopes[0].mutable,
                scopes[0].loops,
                scopes[0].depth
            ),
            (5, 1, 3, 2)
        );
    }

    #[test]
    fn scan_reports_errors_skips_generated_code_and_finds_bindings() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir(root.join("src")).unwrap();
        std::fs::create_dir(root.join("target")).unwrap();
        std::fs::write(root.join("target/build.rs"), "fn ignore(){}").unwrap();
        std::fs::write(
            root.join("src/lib.rs"),
            "impl X { fn f(&self){\n let ชื่อ = self.clone();\n} }",
        )
        .unwrap();
        std::fs::write(root.join("src/demo.mini"), "let x = 1; print(x);").unwrap();
        std::fs::write(root.join("broken.rs"), "fn (").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(root, root.join("src/link")).unwrap();
        let mut progress = Vec::new();
        let report = scan_with_progress(root, &Cancellation::default(), |p| progress.push(p));
        assert_eq!(progress, [33, 66, 99]);
        assert_eq!(
            (report.files, report.scopes.len(), report.issues.len()),
            (2, 2, 1)
        );
        let mut browser = Browser {
            report: Some(report),
            query: "ชื่อ".into(),
            ..Default::default()
        };
        browser.sort();
        assert_eq!(browser.filtered.len(), 1);
        let scope = &browser.report.as_ref().unwrap().scopes[browser.selected];
        assert_eq!(scope.bindings, 2);
        assert!(
            scope
                .findings
                .iter()
                .any(|f| f.line == 2 && f.label.contains("clone"))
        );
    }
}

#[cfg(test)]
#[test]
#[ignore = "manual inventory of the local workspace"]
fn workspace_inventory() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let report = std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || scan(root, &Cancellation::default()))
        .unwrap()
        .join()
        .unwrap();
    println!(
        "{} files, {} lines, {} scopes, {} bindings, {} loops, {} issues",
        report.files,
        report.lines,
        report.scopes.len(),
        report.scopes.iter().map(|s| s.bindings).sum::<usize>(),
        report.scopes.iter().map(|s| s.loops).sum::<usize>(),
        report.issues.len()
    );
    for issue in &report.issues {
        println!("{issue}");
    }
    let mut scopes = report.scopes;
    scopes.sort_by_key(|s| std::cmp::Reverse(s.bindings));
    for s in scopes.iter().take(4) {
        println!(
            "{}:{} {} {} bindings {} loops {}",
            s.file.display(),
            s.start,
            s.name,
            s.bindings,
            s.loops,
            s.complexity()
        );
    }
    scopes.sort_by_key(|s| std::cmp::Reverse(s.growth));
    for s in scopes.iter().filter(|s| !s.unknown).take(3) {
        println!(
            "{}:{} {} {}",
            s.file.display(),
            s.start,
            s.name,
            s.complexity()
        );
    }
}
