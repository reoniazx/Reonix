//! Typed compiler events and persistent, checkpointed visual state.

use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

macro_rules! id_type {
    ($($name:ident),+ $(,)?) => {$ (
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub usize);
    )+};
}
id_type!(
    TokenId,
    NodeId,
    ScopeId,
    SymbolId,
    BlockId,
    InstructionId,
    ValueId,
    SlotId
);

/// A half-open UTF-8 byte range in the input document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }
    pub fn through(self, other: Self) -> Self {
        Self::new(self.start.min(other.start), self.end.max(other.end))
    }
    pub fn range(self) -> std::ops::Range<usize> {
        self.start..self.end
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Phase {
    Lexing,
    Parsing,
    Semantic,
    Ir,
    Optimization,
    Codegen,
    Native,
}

impl Phase {
    pub const ALL: [Self; 7] = [
        Self::Lexing,
        Self::Parsing,
        Self::Semantic,
        Self::Ir,
        Self::Optimization,
        Self::Codegen,
        Self::Native,
    ];
    pub const fn title(self) -> &'static str {
        match self {
            Self::Lexing => "Tokens",
            Self::Parsing => "Syntax tree",
            Self::Semantic => "Types & scopes",
            Self::Ir => "Intermediate code",
            Self::Optimization => "Optimization",
            Self::Codegen => "ARM64",
            Self::Native => "Native build",
        }
    }
    pub const fn short(self) -> &'static str {
        match self {
            Self::Lexing => "Lexer",
            Self::Parsing => "Parser",
            Self::Semantic => "Semantic",
            Self::Ir => "IR",
            Self::Optimization => "Optimize",
            Self::Codegen => "ARM64",
            Self::Native => "Build",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ArtifactId {
    Token(TokenId),
    Node(NodeId),
    TypedNode(NodeId),
    Scope(ScopeId),
    Symbol(SymbolId),
    Block(BlockId),
    Instruction(InstructionId),
    OptimizedBlock(BlockId),
    OptimizedInstruction(InstructionId),
    Slot(SlotId),
    Assembly(usize),
    Native(usize),
}

impl fmt::Display for ArtifactId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Token(v) => write!(f, "token.{}", v.0),
            Self::Node(v) => write!(f, "ast.{}", v.0),
            Self::TypedNode(v) => write!(f, "typed.{}", v.0),
            Self::Scope(v) => write!(f, "scope.{}", v.0),
            Self::Symbol(v) => write!(f, "symbol.{}", v.0),
            Self::Block(v) => write!(f, "bb{}", v.0),
            Self::Instruction(v) => write!(f, "ir.{}", v.0),
            Self::OptimizedBlock(v) => write!(f, "opt.bb{}", v.0),
            Self::OptimizedInstruction(v) => write!(f, "opt.ir.{}", v.0),
            Self::Slot(v) => write!(f, "slot.{}", v.0),
            Self::Assembly(v) => write!(f, "asm.{v}"),
            Self::Native(v) => write!(f, "build.{v}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Token,
    Ast,
    Scope,
    Symbol,
    Block,
    Instruction,
    StackSlot,
    Assembly,
    Build,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisualItem {
    pub id: ArtifactId,
    pub phase: Phase,
    pub kind: ItemKind,
    pub label: String,
    pub detail: String,
    pub span: Option<Span>,
    pub parent: Option<ArtifactId>,
    pub links: Vec<ArtifactId>,
    pub changed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Put(Arc<VisualItem>),
    Remove(ArtifactId),
}

impl Change {
    /// Share the immutable payload with checkpoints and replayed states.
    pub fn put(item: VisualItem) -> Self {
        Self::Put(Arc::new(item))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceEvent {
    pub phase: Phase,
    pub operation: String,
    pub explanation: String,
    pub span: Option<Span>,
    pub focus: Option<ArtifactId>,
    pub changes: Vec<Change>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VisualState {
    pub items: im::OrdMap<ArtifactId, Arc<VisualItem>>,
}

impl VisualState {
    pub fn apply(&mut self, event: &TraceEvent) {
        for change in &event.changes {
            match change {
                Change::Put(item) => {
                    self.items.insert(item.id, Arc::clone(item));
                }
                Change::Remove(id) => {
                    self.items.remove(id);
                }
            }
        }
    }
}

/// The cursor is the number of applied events; zero is the initial empty state.
#[derive(Clone, Debug, Default)]
pub struct Trace {
    pub events: Vec<TraceEvent>,
    checkpoints: Vec<(usize, VisualState)>,
}

impl Trace {
    pub fn state_at(&self, cursor: usize) -> VisualState {
        let cursor = cursor.min(self.events.len());
        let checkpoint = self.checkpoints.partition_point(|(at, _)| *at <= cursor);
        let (start, mut state) = checkpoint
            .checked_sub(1)
            .map(|i| self.checkpoints[i].clone())
            .unwrap_or_default();
        for event in &self.events[start..cursor] {
            state.apply(event);
        }
        state
    }
    pub fn first_in(&self, phase: Phase) -> Option<usize> {
        self.events
            .iter()
            .position(|e| e.phase == phase)
            .map(|i| i + 1)
    }
    pub fn last_in(&self, phase: Phase) -> Option<usize> {
        self.events
            .iter()
            .rposition(|e| e.phase == phase)
            .map(|i| i + 1)
    }
    /// Append an external build result without replaying that process on seek.
    pub fn append(&mut self, event: TraceEvent) {
        self.events.push(event);
        if self.events.len().is_multiple_of(128) {
            let state = self.state_at(self.events.len());
            self.checkpoints.push((self.events.len(), state));
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Cancellation(Arc<AtomicBool>);
impl Cancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct Diagnostic {
    pub phase: Phase,
    pub span: Span,
    pub message: String,
}

impl Diagnostic {
    pub fn new(phase: Phase, span: Span, message: impl Into<String>) -> Self {
        Self {
            phase,
            span,
            message: message.into(),
        }
    }
    pub fn location(&self, source: &str) -> (usize, usize) {
        line_column(source, self.span.start)
    }
}

pub fn line_column(source: &str, offset: usize) -> (usize, usize) {
    let offset = offset.min(source.len());
    let prefix = &source[..source.floor_char_boundary(offset)];
    (
        prefix.bytes().filter(|b| *b == b'\n').count() + 1,
        prefix
            .rsplit('\n')
            .next()
            .unwrap_or_default()
            .chars()
            .count()
            + 1,
    )
}

pub(crate) struct Recorder {
    pub trace: Trace,
    state: VisualState,
    limit: usize,
    cancellation: Cancellation,
}
impl Recorder {
    pub fn new(limit: usize, cancellation: Cancellation) -> Self {
        Self {
            trace: Trace::default(),
            state: VisualState::default(),
            limit,
            cancellation,
        }
    }
    pub fn emit(
        &mut self,
        phase: Phase,
        operation: impl Into<String>,
        explanation: impl Into<String>,
        span: Option<Span>,
        focus: Option<ArtifactId>,
        changes: Vec<Change>,
    ) -> Result<(), Diagnostic> {
        if self.cancellation.is_cancelled() {
            return Err(Diagnostic::new(
                phase,
                span.unwrap_or_default(),
                "compilation cancelled",
            ));
        }
        if self.trace.events.len() >= self.limit {
            return Err(Diagnostic::new(
                phase,
                span.unwrap_or_default(),
                format!(
                    "trace limit of {} events exceeded; shorten the program",
                    self.limit
                ),
            ));
        }
        let event = TraceEvent {
            phase,
            operation: operation.into(),
            explanation: explanation.into(),
            span,
            focus,
            changes,
        };
        self.state.apply(&event);
        self.trace.events.push(event);
        if self.trace.events.len().is_multiple_of(128) {
            self.trace
                .checkpoints
                .push((self.trace.events.len(), self.state.clone()));
        }
        Ok(())
    }
}
