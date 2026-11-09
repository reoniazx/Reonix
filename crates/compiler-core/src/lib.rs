//! A real compiler whose operations can be replayed as a graphical trace.

pub mod backend;
pub mod ir;
pub mod lexer;
pub mod parser;
pub mod semantic;
pub mod trace;

use backend::Assembly;
use ir::Program;
use lexer::Token;
use parser::Ast;
use semantic::TypeInfo;
use trace::{Cancellation, Diagnostic, Phase, Recorder, Span, Trace};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Optimization {
    None,
    #[default]
    Basic,
}

#[derive(Clone, Debug)]
pub struct CompileOptions {
    pub optimization: Optimization,
    pub trace_limit: usize,
    pub cancellation: Cancellation,
}
impl Default for CompileOptions {
    fn default() -> Self {
        Self {
            optimization: Optimization::Basic,
            trace_limit: 100_000,
            cancellation: Cancellation::default(),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompilationStatus {
    Complete,
    Failed,
    Cancelled,
}

/// Includes all successfully constructed artifacts and the trace preceding any error.
#[derive(Clone, Debug)]
pub struct CompilationReport {
    pub source: String,
    pub status: CompilationStatus,
    pub tokens: Vec<Token>,
    pub ast: Ast,
    pub types: TypeInfo,
    pub ir: Option<Program>,
    pub optimized: Option<Program>,
    pub assembly: Option<Assembly>,
    pub trace: Trace,
    pub diagnostics: Vec<Diagnostic>,
}
impl CompilationReport {
    pub fn succeeded(&self) -> bool {
        self.status == CompilationStatus::Complete
    }
}

/// Compile Mini source to Apple ARM64 assembly and record actual compiler operations.
/// User input errors are returned in the report, together with partial artifacts.
pub fn compile(source: &str, options: &CompileOptions) -> CompilationReport {
    let mut report = CompilationReport {
        source: source.into(),
        status: CompilationStatus::Complete,
        tokens: vec![],
        ast: Ast::default(),
        types: TypeInfo::default(),
        ir: None,
        optimized: None,
        assembly: None,
        trace: Trace::default(),
        diagnostics: vec![],
    };
    let mut recorder = Recorder::new(options.trace_limit, options.cancellation.clone());
    let result = (|| {
        if source.len() > 65_536 {
            return Err(Diagnostic::new(
                Phase::Lexing,
                Span::new(0, 0),
                "source exceeds 64 KiB; open a smaller program",
            ));
        }
        lexer::scan(source, &mut report.tokens, &mut recorder)?;
        parser::parse(&report.tokens, &mut report.ast, &mut recorder)?;
        semantic::analyze(&report.ast, &mut report.types, &mut recorder)?;
        report.ir = Some(ir::lower(&report.ast, &report.types, &mut recorder)?);
        report.optimized = Some(ir::optimize(
            report.ir.as_ref().expect("IR lowering completed"),
            options.optimization == Optimization::Basic,
            &mut recorder,
        )?);
        report.assembly = Some(backend::generate(
            report.optimized.as_ref().expect("optimization completed"),
            source,
            &mut recorder,
        )?);
        Ok::<(), Diagnostic>(())
    })();
    if let Err(diagnostic) = result {
        report.status = if options.cancellation.is_cancelled() {
            CompilationStatus::Cancelled
        } else {
            CompilationStatus::Failed
        };
        report.diagnostics.push(diagnostic);
    }
    report.trace = recorder.trace;
    report
}

pub const FACTORIAL: &str = "// Factorial · native ARM64\nlet n = 5;\nlet result = 1;\n\nwhile (n > 1) {\n    result = result * n;\n    n = n - 1;\n}\n\nprint(result);\n";

pub const EXAMPLES: &[(&str, &str)] = &[
    ("Factorial", FACTORIAL),
    (
        "Constant folding",
        "// Follow 3 × 4 becoming a constant\nlet answer = 2 + 3 * 4;\nprint(answer);\n",
    ),
    (
        "Branching",
        "let score = 82;\nif (score >= 60) {\n    print(true);\n} else {\n    print(false);\n}\n",
    ),
    (
        "Lexical scopes",
        "let value = 10;\n{\n    let value = 20;\n    print(value);\n}\nprint(value);\n",
    ),
    (
        "Short circuit",
        "// The right-hand division must never execute\nlet safe = false && (1 / 0 > 0);\nprint(safe);\n",
    ),
    (
        "Type diagnostic",
        "let count = 3;\ncount = true;\nprint(count);\n",
    ),
    (
        "Runtime diagnostic",
        "let denominator = 0;\nprint(12 / denominator);\n",
    ),
];

#[cfg(test)]
mod tests;
