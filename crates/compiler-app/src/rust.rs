//! Single-file Rust editing, nightly compiler inspection, and stable rustfmt integration.
use crate::native::{self, NativeArtifact};
use anyhow::{Context, Result, bail};
use compiler_core::trace::{Cancellation, Span};
use gpui_kit::{App, Task, Window, component::input::CompletionProvider};
use lsp_types::{CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse};
use ropey::Rope;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

pub const EXAMPLES: &[(&str, &str)] = &[
    (
        "Rust · Hello world",
        "fn main() {\n    let name = \"Rust\";\n    println!(\"Hello, {name}!\");\n}\n",
    ),
    (
        "Rust · Factorial",
        "fn factorial(n: u64) -> u64 {\n    (1..=n).product()\n}\n\nfn main() {\n    for n in 1..=5 {\n        println!(\"{n}! = {}\", factorial(n));\n    }\n}\n",
    ),
    (
        "Rust · Ownership",
        "fn main() {\n    let languages = vec![\"Rust\", \"Mini\", \"C\"];\n\n    // Borrow the collection without moving it.\n    for language in &languages {\n        println!(\"Hello, {language}!\");\n    }\n\n    println!(\"{} languages\", languages.len());\n}\n",
    ),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    Mini,
    Rust,
    Other(crate::dialect::Dialect),
    Text,
}
impl Language {
    pub fn from_path(path: &Path) -> Self {
        match path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("rs") => Self::Rust,
            Some("mini") => Self::Mini,
            Some(ext) => crate::dialect::Dialect::detect(ext).map_or(Self::Text, Self::Other),
            None => Self::Text,
        }
    }
    pub fn compilable(self) -> bool {
        matches!(self, Self::Rust | Self::Mini)
    }
    pub fn highlighter(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::Mini => "mini",
            Self::Other(d) => d.syntax(),
            Self::Text => "text",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Mini => "Mini",
            Self::Rust => "Rust",
            Self::Other(d) => d.name(),
            Self::Text => "Text",
        }
    }
    pub fn untitled(self) -> &'static str {
        match self {
            Self::Mini => "Untitled.mini",
            Self::Rust => "Untitled.rs",
            Self::Other(_) | Self::Text => "Untitled.txt",
        }
    }
    pub fn filename(self) -> &'static str {
        match self {
            Self::Mini => "program.mini",
            Self::Rust => "program.rs",
            Self::Other(_) | Self::Text => "document.txt",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub span: Option<Span>,
    pub warning: bool,
    pub message: String,
    pub rendered: String,
}
#[derive(Debug, Default)]
pub struct Compilation {
    pub diagnostics: Vec<Diagnostic>,
    pub mir: String,
    pub llvm: String,
    pub log: String,
    pub native: Option<NativeArtifact>,
    pub cargo_success: Option<bool>,
    pub trace: compiler_core::trace::Trace,
    pub mir_snapshots: std::collections::BTreeMap<String, String>,
    pub raw: std::collections::BTreeMap<compiler_core::trace::Phase, String>,
}

impl Compilation {
    pub fn succeeded(&self) -> bool {
        self.cargo_success.unwrap_or_else(|| self.native.is_some())
    }
}

// Finder launches often omit ~/.cargo/bin from PATH.
pub(crate) fn tool(name: &str) -> PathBuf {
    let cargo = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cargo")));
    cargo
        .map(|home| home.join("bin").join(name))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from(name))
}

pub(crate) fn parse_diagnostics(stderr: &str, source: &str) -> Vec<Diagnostic> {
    stderr
        .lines()
        .filter_map(|line| {
            let value: serde_json::Value = serde_json::from_str(line).ok()?;
            parse_diagnostic(&value, source, |file| file == "program.rs")
        })
        .collect()
}

pub(crate) fn parse_diagnostic(
    value: &serde_json::Value,
    source: &str,
    matches_file: impl Fn(&str) -> bool,
) -> Option<Diagnostic> {
    let level = value["level"].as_str()?;
    if !matches!(level, "error" | "warning") {
        return None;
    }
    let spans = value["spans"].as_array()?;
    let span = spans
        .iter()
        .find(|span| {
            span["is_primary"].as_bool() == Some(true)
                && span["file_name"].as_str().is_some_and(&matches_file)
        })
        .and_then(|span| {
            let start = usize::try_from(span["byte_start"].as_u64()?).ok()?;
            let end = usize::try_from(span["byte_end"].as_u64()?).ok()?;
            (start <= end
                && end <= source.len()
                && source.is_char_boundary(start)
                && source.is_char_boundary(end))
            .then_some(Span { start, end })
        });
    // rustc's final summary has no source span and duplicates earlier errors.
    let message = value["message"].as_str()?;
    if spans.is_empty() && (message.starts_with("aborting due to") || message.ends_with(" emitted"))
    {
        return None;
    }
    let code = value["code"]["code"].as_str();
    Some(Diagnostic {
        span,
        warning: level == "warning",
        message: code.map_or_else(|| message.into(), |code| format!("{code}: {message}")),
        rendered: value["rendered"].as_str().unwrap_or(message).into(),
    })
}

pub fn build(source: &str, optimizing: bool, cancellation: &Cancellation) -> Result<Compilation> {
    crate::rust_pipeline::build(source, optimizing, cancellation)
}

pub fn format(source: &str, cancellation: &Cancellation) -> Result<String> {
    let directory = tempfile::Builder::new()
        .prefix("reonix-format-")
        .tempdir()?;
    let path = directory.path().join("program.rs");
    std::fs::write(&path, source)?;
    let result = native::execute(
        Command::new(tool("rustfmt"))
            .args(["--edition", "2024"])
            .arg(&path),
        cancellation,
        Duration::from_secs(10),
        |_, _| {},
    )
    .context("rustfmt unavailable; install it with rustup component add rustfmt")?;
    if !result.success() {
        bail!("rustfmt could not format the source:\n{}", result.stderr);
    }
    std::fs::read_to_string(path).context("reading formatted Rust source")
}

const KEYWORDS: &[&str] = &[
    "as",
    "async",
    "await",
    "break",
    "const",
    "continue",
    "crate",
    "dyn",
    "else",
    "enum",
    "extern",
    "false",
    "fn",
    "for",
    "if",
    "impl",
    "in",
    "let",
    "loop",
    "match",
    "mod",
    "move",
    "mut",
    "pub",
    "ref",
    "return",
    "self",
    "Self",
    "static",
    "struct",
    "super",
    "trait",
    "true",
    "type",
    "unsafe",
    "use",
    "where",
    "while",
    "bool",
    "char",
    "str",
    "String",
    "Vec",
    "Option",
    "Some",
    "None",
    "Result",
    "Ok",
    "Err",
    "i32",
    "i64",
    "u32",
    "u64",
    "usize",
    "f64",
    "println!",
    "print!",
    "eprintln!",
    "format!",
    "vec!",
];

fn completion_items(source: &str, offset: usize) -> Vec<CompletionItem> {
    let offset = source.floor_char_boundary(offset.min(source.len()));
    let prefix = source[..offset]
        .rsplit(|c: char| !c.is_alphanumeric() && c != '_')
        .next()
        .unwrap_or("");
    let mut words: BTreeSet<&str> = KEYWORDS.iter().copied().collect();
    words.extend(
        source
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|word| {
                word.chars()
                    .next()
                    .is_some_and(|c| c.is_alphabetic() || c == '_')
            }),
    );
    words
        .into_iter()
        .filter(|word| word.starts_with(prefix) && *word != prefix)
        .take(80)
        .map(|word| CompletionItem {
            label: word.into(),
            kind: Some(if KEYWORDS.contains(&word) {
                CompletionItemKind::KEYWORD
            } else {
                CompletionItemKind::VARIABLE
            }),
            detail: Some(
                if KEYWORDS.contains(&word) {
                    "Rust keyword / standard name"
                } else {
                    "Identifier in this file"
                }
                .into(),
            ),
            ..Default::default()
        })
        .collect()
}

/// Lightweight keyword and document-word completion; this is not a semantic language server.
pub struct Completions;
impl CompletionProvider for Completions {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _: CompletionContext,
        _: &mut Window,
        _: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        Task::ready(Ok(CompletionResponse::Array(completion_items(
            &text.to_string(),
            offset,
        ))))
    }
    fn is_completion_trigger(&self, _: usize, new_text: &str, _: &mut App) -> bool {
        new_text
            .chars()
            .last()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rust_build_executes_real_language_features_and_emits_artifacts() {
        let token = Cancellation::default();
        let report = build(EXAMPLES[1].1, false, &token).expect("Rust toolchain");
        assert!(report.mir.contains("fn factorial"));
        assert!(report.llvm.contains("define"));
        assert!(!report.raw[&compiler_core::trace::Phase::Codegen].is_empty());
        let artifact = report.native.expect("successful Rust build");
        let result = native::execute(
            &mut Command::new(artifact.executable),
            &token,
            Duration::from_secs(10),
            |_, _| {},
        )
        .expect("run Rust");
        assert!(result.success());
        assert_eq!(result.stdout, "1! = 1\n2! = 2\n3! = 6\n4! = 24\n5! = 120\n");
    }
    #[test]
    fn rust_diagnostics_keep_unicode_byte_spans_and_warnings() {
        let source = "fn main() { let ชื่อ: i32 = \"wrong\"; }";
        let report = build(source, false, &Cancellation::default()).expect("compiler diagnostic");
        assert!(report.native.is_none());
        let error = report
            .diagnostics
            .iter()
            .find(|d| d.message.contains("E0308"))
            .expect("type error");
        assert!(!error.warning);
        assert_eq!(
            &source[error.span.expect("primary span").range()],
            "\"wrong\""
        );
        let report = build(
            "fn main() { let unused = 1; }",
            true,
            &Cancellation::default(),
        )
        .expect("warning build");
        assert!(report.native.is_some());
        assert!(report.diagnostics.iter().any(|d| d.warning));
    }
    #[test]
    fn formatting_and_completion_work_on_rust_source() {
        let formatted =
            format("fn main(){println!(\"hello\");}", &Cancellation::default()).expect("rustfmt");
        assert_eq!(formatted, "fn main() {\n    println!(\"hello\");\n}\n");
        assert!(
            completion_items("let result = 42; res", 20)
                .iter()
                .any(|item| item.label == "result")
        );
        assert!(
            completion_items("prin", 4)
                .iter()
                .any(|item| item.label == "println!")
        );
        assert!(format("fn main( {", &Cancellation::default()).is_err());
        let token = Cancellation::default();
        token.cancel();
        assert!(build(EXAMPLES[0].1, true, &token).is_err());
    }
}
