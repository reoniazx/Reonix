//! Static inventory. No Cargo commands, build scripts or project code run here.
mod bounds;
mod collections;
mod direct;
pub mod graph;
mod growth;
mod iteration;
mod lifetime;
mod macros;
#[cfg(test)]
mod phase_one;
use growth::Growth;
pub(crate) use lifetime::summaries as ownership_summaries;
use rayon::prelude::*;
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
    sync::Arc,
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

#[derive(Clone, Default)]
pub struct Scope {
    direct: direct::Calls,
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
    local_space: bool,
    reused_space: bool,
    retained: Option<Growth>,
    traffic: Option<Growth>,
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

#[derive(Clone)]
pub struct Finding {
    pub line: usize,
    pub label: String,
    pub code: String,
    pub attention: bool,
}

impl Scope {
    pub fn time_rank(&self) -> Option<(usize, usize)> {
        (!self.unknown).then_some((self.growth.0, self.growth.1))
    }

    // Track peak items separately from cumulative item traffic. A copy of unknown size
    // stays unranked. Keep the dominant known site for source navigation.
    fn record_space(&mut self, name: &str, work: Option<Growth>, line: usize) {
        self.record_storage(name, work, line, false);
    }
    fn record_storage(&mut self, name: &str, work: Option<Growth>, line: usize, local: bool) {
        let traffic = match name {
            "push"
            | "append"
            | "push_front"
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
        let estimate = if local { Some(Growth::LINEAR) } else { traffic };
        if local {
            self.note(
                line,
                format!(
                    "{name} · likely loop-local · assume S(n) per collection · cumulative {}",
                    traffic.map_or("Unknown".into(), Growth::order)
                ),
                true,
            );
        }
        self.keep_storage(name, line, estimate, traffic, local, false);
    }
    fn keep_storage(
        &mut self,
        name: &str,
        line: usize,
        estimate: Option<Growth>,
        traffic: Option<Growth>,
        local: bool,
        reuse: bool,
    ) {
        if !local {
            self.retained = self.retained.max(estimate);
        }
        if self
            .space
            .as_ref()
            .is_none_or(|site| estimate > site.0 || (estimate == site.0 && traffic > self.traffic))
        {
            self.local_space = local;
            self.reused_space = reuse;
            self.traffic = traffic;
            self.space = Some((estimate, line, name.to_owned()));
        }
    }

    pub fn retained_items(&self) -> Option<String> {
        let rank = if self.retained.is_none() && self.local_space {
            Some(Growth::FIXED)
        } else {
            self.retained
        };
        rank.map(|g| g.order().replacen('O', "S", 1))
    }
    pub fn space_traffic(&self) -> Option<String> {
        self.traffic.map(Growth::order)
    }
    pub fn space_basis(&self) -> &'static str {
        if self.reused_space {
            "possible_buffer_reuse"
        } else if self.local_space {
            "likely_loop_local"
        } else if self.space_rank().is_none() {
            "unknown"
        } else {
            "assumed_retained"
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
        if self.unknown {
            return "Unknown".into();
        }
        self.growth.order()
    }
    pub fn needs_review(&self) -> bool {
        self.unknown || self.growth > Growth::LINEAR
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

// Only cache file-local results. Report assembly adds paths, duplicate
// diagnostics and links which can change when *other* files are edited.
struct ParsedFile {
    text: String,
    scopes: Arc<Vec<Scope>>,
}

#[derive(Default)]
pub struct ScanCache {
    files: std::collections::HashMap<PathBuf, ParsedFile>,
    source_bytes: usize,
    items: usize,
}

impl ScanCache {
    // Limit both retained text and the number of parsed records.
    fn reserve(&mut self, bytes: usize, scopes: &[Scope]) -> bool {
        if self.source_bytes + bytes > 32 * 1024 * 1024 {
            return false;
        }
        let items = 1
            + scopes.len()
            + scopes
                .iter()
                .map(|s| s.findings.len() + s.callees.len() + s.rust_paths.len())
                .sum::<usize>();
        if self.items + items > 100_000 {
            return false;
        }
        self.source_bytes += bytes;
        self.items += items;
        true
    }
}

pub fn scan(root: &Path, cancel: &Cancellation) -> Report {
    scan_with_progress(root, cancel, None, |_| {})
}

pub fn scan_with_progress(
    root: &Path,
    cancel: &Cancellation,
    cache: Option<&mut ScanCache>,
    mut progress: impl FnMut(u8),
) -> Report {
    let mut next = ScanCache::default();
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
    // Keep parser stacks as large as the UI scan thread. Limit both simultaneous
    // syntax trees and buffered source text, even for very large workspaces.
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(6)
        .min(total);
    let pool = if workers > 1 && !cancel.is_cancelled() {
        rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .stack_size(32 * 1024 * 1024)
            .build()
            .ok()
    } else {
        None
    };
    let mut last = 0;
    let mut completed = 0;
    let batch_size = pool.as_ref().map_or(1, |_| workers * 4);
    for batch in files.chunks(batch_size) {
        if cancel.is_cancelled() {
            return result;
        }
        let parse = |(path, language): &(PathBuf, Language)| {
            (!cancel.is_cancelled()).then(|| {
                let previous = cache.as_ref().and_then(|c| c.files.get(path));
                parse_file(path, *language, cancel, &words, previous)
            })
        };
        // Indexed collection preserves discovery order for duplicate diagnostics
        // and graph links, regardless of which parser finishes first.
        let parsed: Option<Vec<_>> = match &pool {
            Some(pool) => pool.install(|| batch.par_iter().map(parse).collect()),
            None => batch.iter().map(parse).collect(),
        };
        let Some(parsed) = parsed else { return result };
        for ((path, language), parsed) in batch.iter().zip(parsed) {
            if cancel.is_cancelled() {
                return result;
            }
            let relative = path.strip_prefix(root).unwrap_or(path);
            match parsed {
                Ok(ParsedFile { text, scopes }) => {
                    let retain = cache.is_some() && next.reserve(text.len(), &scopes);
                    let saved = retain.then(|| Arc::clone(&scopes));
                    let mut scopes = Arc::unwrap_or_clone(scopes);
                    let lines: Vec<_> = text.lines().collect();
                    let stats = result.languages.entry(language.name()).or_default();
                    stats.files += 1;
                    stats.lines += lines.len();
                    for s in &mut scopes {
                        s.language = language.name();
                        if !s.module
                            && s.end >= s.start + 5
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
                    if let Some(scopes) = saved {
                        next.files.insert(path.clone(), ParsedFile { text, scopes });
                    }
                }
                Err(e) => result.issues.push(format!("{} · {e}", relative.display())),
            }
            completed += 1;
            // Reserve completion for the connected, sorted report.
            let percent = (completed * 100 / total).min(99) as u8;
            if percent != last {
                progress(percent);
                last = percent;
            }
        }
    }
    if !cancel.is_cancelled() {
        direct::compose(&mut result.scopes, &result.graph);
        if let Some(t) = result.languages.get_mut("Rust") {
            t.alerts = result
                .scopes
                .iter()
                .filter(|s| s.language == "Rust")
                .flat_map(|s| &s.findings)
                .filter(|f| f.attention)
                .count();
        }
        result.graph.connect(&result.scopes);
    }
    result
        .scopes
        .sort_by(|a, b| (&a.file, a.start).cmp(&(&b.file, b.start)));
    if let Some(cache) = cache
        && !cancel.is_cancelled()
    {
        *cache = next;
    }
    result
}

pub(crate) fn profile_scopes(
    path: &Path,
    cancel: &Cancellation,
) -> Result<(String, Vec<Scope>), String> {
    let text = project::read_file(path).map_err(|e| e.to_string())?;
    let scopes = match Language::from_path(path) {
        Language::Rust => rust_scopes(&text)?,
        Language::Mini => vec![mini_scope(&text, cancel)?],
        Language::Other(d) => trees::scopes(d, &text, cancel)?,
        Language::Text => return Err("Unsupported file".into()),
    };
    let hash = text.bytes().fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
    });
    Ok((format!("{hash:016x}"), scopes))
}

fn parse_file(
    path: &Path,
    language: Language,
    cancel: &Cancellation,
    words: &regex::Regex,
    previous: Option<&ParsedFile>,
) -> Result<ParsedFile, String> {
    let text = project::read_file(path).map_err(|e| e.to_string())?;
    if let Some(old) = previous
        && old.text == text
    {
        return Ok(ParsedFile {
            text,
            scopes: Arc::clone(&old.scopes),
        });
    }
    let mut scopes = match language {
        Language::Rust => rust_raw(&text)?,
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
    for s in scopes.iter_mut().filter(|s| !s.module) {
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
    }
    Ok(ParsedFile {
        text,
        scopes: Arc::new(scopes),
    })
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

fn mini_loop_cost(
    ast: &compiler_core::parser::Ast,
    text: &str,
    condition: compiler_core::trace::NodeId,
    body: compiler_core::trace::NodeId,
    previous: Option<compiler_core::trace::NodeId>,
) -> growth::Estimate {
    use compiler_core::parser::NodeKind::*;
    let Binary { left, right, .. } = ast.node(condition).kind else {
        return growth::UNKNOWN;
    };
    let Variable(counter) = &ast.node(left).kind else {
        return growth::UNKNOWN;
    };
    let Block(statements) = &ast.node(body).kind else {
        return growth::UNKNOWN;
    };
    let source = |id| {
        let span = ast.node(id).span;
        &text[span.start..span.end]
    };
    // Require one unconditional counter update. Conditional writes or
    // changes to the bound invalidate the simple counter model.
    let mut update = None;
    let mut pending = statements.clone();
    while let Some(id) = pending.pop() {
        match &ast.node(id).kind {
            Assign { name, .. } if name == counter => {
                if update.is_some() || !statements.contains(&id) {
                    return growth::UNKNOWN;
                }
                update = Some(source(id));
            }
            Assign { name, .. } | Let { name, .. } if name == counter || name == source(right) => {
                return growth::UNKNOWN;
            }
            Block(children) => pending.extend(children),
            If {
                then_branch,
                else_branch,
                ..
            } => {
                pending.push(*then_branch);
                pending.extend(else_branch);
            }
            While { body, .. } => pending.push(*body),
            _ => {}
        }
    }
    let Some(step) = update else {
        return growth::UNKNOWN;
    };
    let init = previous
        .filter(
            |&id| matches!(&ast.node(id).kind, Let {name,..} | Assign {name,..} if name == counter),
        )
        .map(source);
    growth::counter(source(condition), step, init)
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
    let mut todo = vec![(root, 0, Some(Growth::FIXED), None)];
    while let Some((id, mut depth, mut work, previous)) = todo.pop() {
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
                NodeKind::While { condition, body } => {
                    depth += 1;
                    s.depth = s.depth.max(depth);
                    s.loops += 1;
                    let estimate = if work.is_some() {
                        mini_loop_cost(ast, text, *condition, *body, previous)
                    } else {
                        (None, "unknown enclosing bound")
                    };
                    let total = s.account(
                        work.unwrap_or_default(),
                        estimate,
                        line,
                        format!("while · depth {depth}"),
                    );
                    work = estimate.0.map(|_| total);
                }
                NodeKind::Print(_) if selection.is_some() => {
                    s.calls += 1;
                    s.callees.push("print".into());
                    s.note(line, "call print", false);
                }
                _ => {}
            }
        }
        let children = node.kind.children();
        for (index, &child) in children.iter().enumerate() {
            let previous = index.checked_sub(1).map(|i| children[i]);
            todo.push((child, depth, work, previous));
        }
    }
    Ok(s)
}

#[derive(Default)]
struct Inventory {
    types: std::collections::HashMap<String, String>,
    destinations: std::collections::HashMap<usize, &'static str>,
    coefficient: Option<usize>,
    owner: Option<String>,
    trait_name: Option<String>,
    nested_module: bool,
    iteration: iteration::Iteration,
    summaries: std::rc::Rc<lifetime::Summaries>,
    local_sites: std::collections::HashSet<usize>,
    chunk_passes: std::collections::HashSet<usize>,
    scopes: Vec<Scope>,
    current: Scope,
    depth: usize,
    growth: Growth,
    parameter: bool,
    unknown_bound: bool,
    selection: Option<Span>,
}

fn rust_scopes(text: &str) -> Result<Vec<Scope>, String> {
    let mut rows = rust_raw(text)?;
    direct::compose(&mut rows, &graph::FileGraph::default());
    Ok(rows)
}
fn rust_raw(text: &str) -> Result<Vec<Scope>, String> {
    let file =
        syn::parse_file(text).map_err(|e| format!("line {} · {e}", e.span().start().line))?;
    Ok(rust_inventory(text, &file, None))
}

fn rust_inventory(text: &str, file: &syn::File, selection: Option<Span>) -> Vec<Scope> {
    let mut inv = Inventory {
        summaries: lifetime::summaries(file).into(),
        selection,
        ..Default::default()
    };
    inv.iteration.items(file.items.iter());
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
        child.nested_module = self.nested_module || !self.current.module;
        child.summaries = self.summaries.clone();
        child.iteration = self.iteration.clone();
        if let Some(owner) = &self.owner {
            child.types.insert("self".into(), owner.clone());
        }
        child.destinations = lifetime::destinations(block);
        for arg in &sig.inputs {
            if let syn::FnArg::Typed(t) = arg
                && let syn::Pat::Ident(id) = &*t.pat
                && let Some(ty) = collections::type_name(&t.ty)
            {
                child.types.insert(id.ident.to_string(), ty);
            }
        }
        child.local_sites = lifetime::local_sites(block, &self.summaries);
        child.current.language = "Rust";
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
        child.current.direct.owner = self.owner.clone();
        child.current.direct.trait_name = self.trait_name.clone();
        child.current.direct.nested = child.nested_module;
        self.scopes.push(child.current);
        self.scopes.extend(child.scopes);
    }
    fn call(&mut self, line: usize, name: &str, method: bool, local: bool) {
        let s = &mut self.current;
        s.calls += 1;
        s.callees.push(name.to_owned());
        if name != s.name {
            s.record_storage(
                name,
                (!self.unknown_bound).then_some(self.growth),
                line,
                local,
            );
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
            "min_by"
                | "max_by"
                | "min_by_key"
                | "max_by_key"
                | "filter_map"
                | "map"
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
    fn visit_block(&mut self, block: &'a syn::Block) {
        let outer = self.iteration.clone();
        let types = self.types.clone();
        self.iteration.enter(block);
        visit::visit_block(self, block);
        self.iteration = outer;
        self.types = types;
    }
    fn visit_stmt(&mut self, stmt: &'a syn::Stmt) {
        if let syn::Stmt::Expr(e, _) = stmt
            && self.selection.is_none()
            && self.lazy_result(e)
        {
            return;
        }
        visit::visit_stmt(self, stmt);
    }
    fn visit_local(&mut self, l: &'a syn::Local) {
        let (pat, ty) = match &l.pat {
            syn::Pat::Type(t) => (&*t.pat, collections::type_name(&t.ty)),
            p => (p, None),
        };
        if matches!(pat, syn::Pat::Wild(_))
            && self.selection.is_none()
            && let Some(init) = &l.init
            && self.lazy_result(&init.expr)
        {
            return;
        }
        if let syn::Pat::Ident(p) = pat
            && let Some(init) = &l.init
        {
            let id = p.ident.to_string();
            let ty = ty.or_else(|| self.receiver_type(&init.expr));
            if p.mutability.is_none() && self.defer(&id, &init.expr) {
                self.types.remove(&id);
                self.visit_pat(&l.pat);
                return;
            }
            visit::visit_local(self, l);
            self.iteration.forget(&id);
            self.types.remove(&id);
            if let Some(ty) = ty {
                self.types.insert(id, ty);
            }
        } else {
            visit::visit_local(self, l);
        }
    }
    fn visit_expr_closure(&mut self, c: &'a syn::ExprClosure) {
        let outer = self.growth;
        if let Some(factor) = self.callback_factor(c) {
            self.growth = outer.nested(factor);
        }
        visit::visit_expr_closure(self, c);
        self.growth = outer;
    }
    fn visit_item_mod(&mut self, item: &'a syn::ItemMod) {
        if item.content.is_none() && self.selection.is_none() {
            self.current
                .rust_paths
                .push(vec!["self".into(), item.ident.to_string()]);
        }
        let outer = std::mem::take(&mut self.summaries);
        let nested = std::mem::replace(&mut self.nested_module, true);
        visit::visit_item_mod(self, item);
        self.nested_module = nested;
        self.summaries = outer;
    }
    fn visit_item_use(&mut self, item: &'a syn::ItemUse) {
        if !included(self.selection, item.span().byte_range()) {
            return;
        }
        let line = item.span().start().line;
        self.current.note(line, "use", false);
        if !self.nested_module {
            direct::imports(&item.tree, vec![], &mut self.current.direct.imports);
        }
        graph::use_paths(&item.tree, vec![], &mut self.current.rust_paths);
    }
    fn visit_item_fn(&mut self, f: &'a syn::ItemFn) {
        self.function(&f.sig, &f.block);
    }
    fn visit_item_impl(&mut self, item: &'a syn::ItemImpl) {
        let owner = self.owner.take();
        let tr = self.trait_name.take();
        self.owner = collections::type_name(&item.self_ty);
        self.trait_name = item
            .trait_
            .as_ref()
            .and_then(|(_, p, _)| p.segments.last())
            .map(|s| s.ident.to_string());
        visit::visit_item_impl(self, item);
        self.owner = owner;
        self.trait_name = tr;
    }
    fn visit_item_trait(&mut self, item: &'a syn::ItemTrait) {
        let owner = self.owner.replace(item.ident.to_string());
        visit::visit_item_trait(self, item);
        self.owner = owner;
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
            self.current.direct.bindings.insert(p.ident.to_string());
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
        if self.vector(m) {
            return;
        }
        if iteration::simple_matches(m) {
            self.current.note(
                m.span().start().line,
                "assume standard matches! with literal patterns",
                false,
            );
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
        let old_coefficient = self.coefficient;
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
                let pass = match e {
                    Expr::ForLoop(f) => self.iterable(&f.expr),
                    _ => None,
                };
                self.depth += 1;
                let s = &mut self.current;
                s.loops += 1;
                s.depth = s.depth.max(self.depth);
                let estimate = match e {
                    Expr::ForLoop(f)
                        if self
                            .chunk_passes
                            .contains(&f.for_token.span.byte_range().start) =>
                    {
                        (Some(Growth::FIXED), "disjoint chunks · one aggregate pass")
                    }
                    Expr::ForLoop(_) if let Some((factor, _)) = pass => (
                        Some(factor),
                        if factor == Growth::FIXED {
                            "fixed bound"
                        } else {
                            "assume iterator source scales with input"
                        },
                    ),
                    Expr::ForLoop(f) => match &*f.expr {
                        Expr::Range(r) if r.end.is_none() => (None, "open range"),
                        Expr::MethodCall(m) if m.method == "cycle" => (None, "unbounded cycle"),
                        _ => growth::LINEAR,
                    },
                    _ => bounds::estimate(e, &self.iteration),
                };
                let estimate = if self.unknown_bound {
                    (None, "unknown enclosing bound")
                } else {
                    estimate
                };
                self.unknown_bound = estimate.0.is_none();
                let mut context = format!("depth {}", self.depth);
                if let Some((_, Some(n))) = pass {
                    context.push_str(&format!(" · source size {n}"));
                    self.coefficient = self.coefficient.unwrap_or(1).checked_mul(n);
                }
                if let Some(k) = self.coefficient
                    && let Some(g) = estimate.0
                {
                    let order = self.growth.nested(g).order();
                    context.push_str(&format!(" · {k} × {}", &order[2..order.len() - 1]));
                }
                self.growth = s.account(self.growth, estimate, line, context);
                // The iterable is constructed once, before entering the loop.
                if let Expr::ForLoop(f) = e {
                    let coefficient = self.coefficient;
                    let inner = (self.depth, self.growth, self.unknown_bound);
                    self.coefficient = old_coefficient;
                    (self.depth, self.growth, self.unknown_bound) = enclosing;
                    self.visit_expr(&f.expr);
                    (self.depth, self.growth, self.unknown_bound) = inner;
                    self.coefficient = coefficient;
                    self.chunk_passes.extend(lifetime::chunk_passes(f));
                    self.visit_pat(&f.pat);
                    self.visit_block(&f.body);
                    self.coefficient = old_coefficient;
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
                    if !self.nested_module && self.selection.is_none() {
                        let mut path: Vec<_> = p
                            .path
                            .segments
                            .iter()
                            .map(|s| s.ident.to_string())
                            .collect();
                        if let Some(q) = &p.qself
                            && let Some(ty) = collections::type_name(&q.ty)
                        {
                            path.insert(0, ty);
                        }
                        if path[0] == "Self"
                            && let Some(ty) = self.types.get("self")
                        {
                            path[0] = ty.clone();
                        }
                        self.current.direct.sites.push((path, self.growth, line));
                    }
                    self.call(line, &id.ident.to_string(), false, false);
                } else {
                    self.current.calls += 1;
                }
            }
            Expr::MethodCall(c) if included(self.selection, c.method.span().byte_range()) => {
                let name = c.method.to_string();
                if name == "collect" || name == "to_vec" {
                    let pos = c.method.span().byte_range().start;
                    self.storage_evidence(
                        pos,
                        c.method.span().start().line,
                        self.local_sites.contains(&pos),
                    );
                }
                if !self.collection(c, &name) && !self.iterator_call(c, &name) {
                    // Zero-argument chain() and take() occur on non-iterator types.
                    if c.args.len() == 1
                        && matches!(name.as_str(), "flat_map" | "zip" | "chain" | "take")
                    {
                        self.current.unknown = true;
                        self.current.note(
                            c.method.span().start().line,
                            format!("Unknown · unresolved {name} iterator source"),
                            true,
                        );
                    }
                    if self.selection.is_none()
                        && !self.nested_module
                        && let Some(ty) = self.receiver_type(&c.receiver)
                    {
                        self.current.direct.sites.push((
                            vec![ty, name.clone()],
                            self.growth,
                            c.method.span().start().line,
                        ));
                    }
                    self.call(
                        c.method.span().start().line,
                        &name,
                        true,
                        self.depth > 0
                            && self
                                .local_sites
                                .contains(&c.method.span().byte_range().start),
                    );
                }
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
        self.coefficient = old_coefficient;
        (self.depth, self.growth, self.unknown_bound) = enclosing;
    }
}

#[derive(Default)]
pub struct Browser {
    pub cache: ScanCache,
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
            report.scopes.sort_by(|a, b| {
                let order = if self.by_bindings {
                    a.bindings.cmp(&b.bindings)
                } else {
                    // Keep estimates that cannot be ranked after known complexities.
                    let group = a.unknown.cmp(&b.unknown);
                    if group != std::cmp::Ordering::Equal {
                        return group;
                    }
                    if !a.unknown {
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
    fn mini_counter_bounds_and_ambiguous_updates() {
        for (source, expected) in [
            ("let i = 0; while (i < 10) { i = i + 1; }", "O(1)"),
            (
                "let n = 10; let i = 0; while (i < n) { print(i); i = i + 1; }",
                "O(n)",
            ),
            (
                "let n = 16; let i = n; while (i > 1) { i = i / 2; }",
                "O(log n)",
            ),
            (
                "let n = 10; let i = 0; while (i < n) { n = n + 1; i = i + 1; }",
                "Unknown",
            ),
            (
                "let i = 0; while (i < 10) { if (i < 3) { i = i + 1; } }",
                "Unknown",
            ),
        ] {
            let scope = mini_scope(source, &Cancellation::default()).unwrap();
            assert_eq!(scope.complexity(), expected, "{source}");
        }
    }

    #[test]
    fn scopes_sort_in_both_directions_with_unranked_complexities_last() {
        let scopes = [
            ("quadratic", "Rust", Growth(2, 0), false, 30),
            ("unknown", "Rust", Growth::FIXED, true, 50),
            ("constant", "Rust", Growth::FIXED, false, 10),
            ("zig", "Zig", Growth::SORT, false, 40),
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
            ["quadratic", "zig", "linear", "constant", "unknown"]
        );
        browser.sort_ascending = true;
        browser.sort();
        assert_eq!(
            order(&browser),
            ["constant", "linear", "zig", "quadratic", "unknown"]
        );
        browser.by_bindings = true;
        browser.sort();
        assert_eq!(
            order(&browser),
            ["constant", "linear", "quadratic", "zig", "unknown"]
        );
        browser.sort_ascending = false;
        browser.sort();
        assert_eq!(
            order(&browser),
            ["unknown", "zig", "quadratic", "linear", "constant"]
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
            fn hidden(){v.iter().map(|x|x).collect();} fn opaque_iter(){stream.map(|x|x).collect();}
        "#,
        )
        .unwrap();
        assert_eq!(
            scopes.iter().map(Scope::complexity).collect::<Vec<_>>(),
            [
                "O(n²)", "O(1)", "O(n)", "Unknown", "Unknown", "O(n)", "Unknown"
            ]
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
    fn incremental_scan_reuses_only_unchanged_files_and_rebuilds_links() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let mut cache = ScanCache::default();
        let rescan = |cache: &mut ScanCache| {
            scan_with_progress(root, &Cancellation::default(), Some(cache), |_| {})
        };
        let a = root.join("a.rs");
        let b = root.join("b.rs");
        let c = root.join("c.rs");
        let body = "fn work() {\n let a = 1;\n let b = 2;\n let c = 3;\n let d = 4;\n}";
        std::fs::write(&a, body).unwrap();
        std::fs::write(&b, "fn run() { work(); }").unwrap();
        assert_eq!(rescan(&mut cache).graph.count, 1);
        let first = cache.files[&a].scopes.clone();
        let caller = cache.files[&b].scopes.clone();
        std::fs::write(&c, body).unwrap();
        let report = rescan(&mut cache);
        assert!(Arc::ptr_eq(&first, &cache.files[&a].scopes));
        assert_eq!(report.graph.count, 0);
        let duplicate = |r: &Report| {
            r.scopes
                .iter()
                .flat_map(|s| &s.findings)
                .any(|f| f.label.starts_with("Repeated interior lines"))
        };
        assert!(duplicate(&report));
        let copy = cache.files[&c].scopes.clone();
        std::fs::write(&a, body.replace("work", "task").replace("1;", "9;")).unwrap();
        let report = rescan(&mut cache);
        assert!(!Arc::ptr_eq(&first, &cache.files[&a].scopes));
        assert!(Arc::ptr_eq(&copy, &cache.files[&c].scopes));
        assert!(Arc::ptr_eq(&caller, &cache.files[&b].scopes));
        assert!(!duplicate(&report));
        assert_eq!(report.graph.count, 1);
        std::fs::remove_file(&a).unwrap();
        std::fs::rename(&c, root.join("new.rs")).unwrap();
        let report = rescan(&mut cache);
        assert_eq!(cache.files.len(), 2);
        assert!(!cache.files.contains_key(&a) && !cache.files.contains_key(&c));
        assert!(
            report.graph.files[Path::new("b.rs")]
                .outgoing
                .contains_key(Path::new("new.rs"))
        );
        std::fs::write(&b, "fn (").unwrap();
        let report = rescan(&mut cache);
        assert_eq!(report.issues.len(), 1);
        assert!(!cache.files.contains_key(&b));
        std::fs::write(&b, "fn run() { work(); }").unwrap();
        assert_eq!(rescan(&mut cache).graph.count, 1);
    }

    #[test]
    fn cancelled_rescan_keeps_the_last_complete_cache() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("demo.rs");
        std::fs::write(&path, "fn before() {}").unwrap();
        let mut cache = ScanCache::default();
        let cancel = Cancellation::default();
        scan_with_progress(tmp.path(), &cancel, Some(&mut cache), |_| {});
        std::fs::write(&path, "fn after() {}").unwrap();
        scan_with_progress(tmp.path(), &cancel, Some(&mut cache), |_| cancel.cancel());
        assert_eq!(cache.files[&path].scopes[0].name, "before");
    }

    #[test]
    fn duplicate_bodies_always_reference_the_first_file_across_batches() {
        let tmp = tempfile::tempdir().unwrap();
        for i in (0..30).rev() {
            std::fs::write(
                tmp.path().join(format!("{i:02}.rs")),
                "fn example() {\n let a = 1;\n let b = 2;\n let c = 3;\n let d = 4;\n}",
            )
            .unwrap();
        }
        let report = scan(tmp.path(), &Cancellation::default());
        assert_eq!(report.files, 30);
        let duplicates: Vec<_> = report
            .scopes
            .iter()
            .flat_map(|s| &s.findings)
            .filter(|f| f.label.starts_with("Repeated interior lines"))
            .collect();
        assert_eq!(duplicates.len(), 29);
        assert!(duplicates.iter().all(|f| f.label.ends_with("00.rs:1")));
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
        let report = scan_with_progress(root, &Cancellation::default(), None, |p| progress.push(p));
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
