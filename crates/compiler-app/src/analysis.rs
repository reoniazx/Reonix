//! Static inventory. No Cargo commands, build scripts or project code run here.
mod trees;
use crate::{project, rust::Language};
use compiler_core::trace::Cancellation;
use std::path::{Path, PathBuf};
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
    pub languages: std::collections::BTreeMap<&'static str, Totals>,
    pub files: usize,
    pub lines: usize,
    pub scopes: Vec<Scope>,
    pub issues: Vec<String>,
}

#[derive(Default)]
pub struct Scope {
    pub language: &'static str,
    pub module: bool,
    pub callees: Vec<String>,
    pub dependencies: Vec<String>,
    pub file: PathBuf,
    pub name: String,
    pub start: usize,
    pub end: usize,
    pub bindings: usize,
    pub mutable: usize,
    pub branches: usize,
    pub loops: usize,
    pub depth: usize,
    pub calls: usize,
    pub findings: Vec<Finding>,
    degree: usize,
    unknown: bool,
}

pub struct Finding {
    pub line: usize,
    pub label: String,
    pub code: String,
    pub attention: bool,
}

impl Scope {
    pub fn complexity(&self) -> String {
        if self.unknown {
            return "Unknown".into();
        }
        Self::order(self.degree)
    }
    fn order(degree: usize) -> String {
        match degree {
            0 => "O(1)".into(),
            1 => "O(n)".into(),
            2 => "O(n²)".into(),
            d => format!("O(n^{d})"),
        }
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
    let mut result = Report::default();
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
                    let stats = result.languages.entry(language.name()).or_default();
                    stats.files += 1;
                    stats.lines += lines.len();
                    for s in &mut scopes {
                        s.language = language.name();
                        stats.functions += usize::from(!s.module);
                        stats.bindings += s.bindings;
                        stats.loops += s.loops;
                        stats.alerts += s.findings.iter().filter(|f| f.attention).count();
                        s.file = relative.into();
                        s.finish(&lines);
                    }
                    result.files += 1;
                    result.lines += lines.len();
                    result.scopes.extend(scopes);
                    Ok(())
                });
            if let Err(e) = parsed {
                result.issues.push(format!("{} · {e}", relative.display()));
            }
        }
    }
    result
        .scopes
        .sort_by(|a, b| (&a.file, a.start).cmp(&(&b.file, b.start)));
    result
}

fn mini_scope(text: &str, cancel: &Cancellation) -> Result<Scope, String> {
    use compiler_core::{CompileOptions, compile, parser::NodeKind};
    let report = compile(
        text,
        &CompileOptions {
            cancellation: cancel.clone(),
            ..Default::default()
        },
    );
    let ast = &report.ast;
    let root = ast.root.ok_or_else(|| {
        report.diagnostics.first().map_or_else(
            || "Incomplete Mini syntax tree".into(),
            |d| d.message.clone(),
        )
    })?;
    let mut s = Scope {
        module: true,
        name: "Mini program".into(),
        start: 1,
        end: text.lines().count().max(1),
        ..Default::default()
    };
    let starts: Vec<_> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let mut todo = vec![(root, 0)];
    while let Some((id, mut depth)) = todo.pop() {
        let node = ast.node(id);
        let line = starts.partition_point(|&i| i <= node.span.start);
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
                s.unknown = true;
                s.note(line, format!("while · depth {depth} · unknown bound"), true);
            }
            _ => {}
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
    degree: usize,
    parameter: bool,
    unknown_bound: bool,
}

fn rust_scopes(text: &str) -> Result<Vec<Scope>, String> {
    let file =
        syn::parse_file(text).map_err(|e| format!("line {} · {e}", e.span().start().line))?;
    let mut inv = Inventory::default();
    inv.current.module = true;
    inv.current.name = "Module items".into();
    inv.current.start = 1;
    inv.current.end = text.lines().count().max(1);
    inv.visit_file(&file);
    if !inv.current.findings.is_empty() {
        inv.scopes.push(inv.current);
    }
    Ok(inv.scopes)
}

impl Inventory {
    fn function(&mut self, sig: &syn::Signature, block: &syn::Block) {
        let mut child = Self::default();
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
    fn call(&mut self, line: usize, name: &str) {
        let s = &mut self.current;
        s.calls += 1;
        s.callees.push(name.to_owned());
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
    fn visit_item_use(&mut self, item: &'a syn::ItemUse) {
        let line = item.span().start().line;
        self.current.note(line, "use", false);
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
        self.current.bindings += 1;
        self.current.mutable += usize::from(r.mutability.is_some() && r.reference.is_none());
        self.current
            .note(r.span().start().line, "parameter self", false);
    }
    fn visit_pat_ident(&mut self, p: &'a syn::PatIdent) {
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
        visit::visit_pat_ident(self, p);
    }
    fn visit_item_const(&mut self, c: &'a syn::ItemConst) {
        self.current.note(
            c.ident.span().start().line,
            format!("const {}", c.ident),
            false,
        );
        visit::visit_item_const(self, c);
    }
    fn visit_item_static(&mut self, c: &'a syn::ItemStatic) {
        self.current.note(
            c.ident.span().start().line,
            format!("static {}", c.ident),
            false,
        );
        visit::visit_item_static(self, c);
    }
    fn visit_macro(&mut self, m: &'a syn::Macro) {
        self.current.unknown = true;
        self.current
            .note(m.span().start().line, "macro · unexpanded", true);
    }
    fn visit_expr(&mut self, e: &'a Expr) {
        let line = e.span().start().line;
        let enclosing = (self.depth, self.degree, self.unknown_bound);
        match e {
            Expr::ForLoop(_) | Expr::While(_) | Expr::Loop(_) => {
                self.depth += 1;
                let s = &mut self.current;
                s.loops += 1;
                s.depth = s.depth.max(self.depth);
                let reason = match e {
                    Expr::ForLoop(f) => match &*f.expr {
                        Expr::Range(r) if r.end.is_none() => {
                            s.unknown = true;
                            self.unknown_bound = true;
                            "open range"
                        }
                        Expr::Range(r)
                            if [&r.start, &r.end].iter().all(|b| {
                                b.as_deref().is_none_or(|v| matches!(v, Expr::Lit(_)))
                            }) =>
                        {
                            "fixed range"
                        }
                        Expr::Array(_) => "fixed array",
                        _ => {
                            self.degree += 1;
                            "assume n iterations"
                        }
                    },
                    _ => {
                        s.unknown = true;
                        self.unknown_bound = true;
                        "unknown bound"
                    }
                };
                let work = if self.unknown_bound {
                    "Unknown".to_string()
                } else {
                    Scope::order(self.degree)
                };
                s.degree = s.degree.max(self.degree);
                s.note(
                    line,
                    format!("{work} · depth {} · {reason}", self.depth),
                    true,
                );
            }
            Expr::If(_) | Expr::Match(_) => {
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
            Expr::Call(c) => {
                if let Expr::Path(p) = &*c.func
                    && let Some(id) = p.path.segments.last()
                {
                    self.call(line, &id.ident.to_string());
                } else {
                    self.current.calls += 1;
                }
            }
            Expr::MethodCall(c) => self.call(line, &c.method.to_string()),
            _ => {}
        }
        visit::visit_expr(self, e);
        (self.depth, self.degree, self.unknown_bound) = enclosing;
    }
}

#[derive(Default)]
pub struct Browser {
    pub visible: bool,
    pub running: bool,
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
            report.scopes.sort_by_cached_key(|s| {
                std::cmp::Reverse(if self.by_bindings {
                    (s.bindings, s.depth, s.loops)
                } else {
                    (s.degree, s.depth, s.loops)
                })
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
        let report = scan(root, &Cancellation::default());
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
    scopes.sort_by_key(|s| std::cmp::Reverse(s.degree));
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
