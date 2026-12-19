//! Recursive-descent statements and Pratt expressions, emitting a growing AST.
use crate::{
    lexer::{Token, TokenKind},
    trace::*,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Negate,
    Not,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    And,
    Or,
}
impl BinaryOp {
    pub const fn text(self) -> &'static str {
        match self {
            Self::Add => "+",
            Self::Subtract => "-",
            Self::Multiply => "*",
            Self::Divide => "/",
            Self::Remainder => "%",
            Self::Equal => "==",
            Self::NotEqual => "!=",
            Self::Less => "<",
            Self::LessEqual => "<=",
            Self::Greater => ">",
            Self::GreaterEqual => ">=",
            Self::And => "&&",
            Self::Or => "||",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Program(Vec<NodeId>),
    Block(Vec<NodeId>),
    Let {
        name: String,
        name_span: Span,
        value: NodeId,
    },
    Assign {
        name: String,
        name_span: Span,
        value: NodeId,
    },
    If {
        condition: NodeId,
        then_branch: NodeId,
        else_branch: Option<NodeId>,
    },
    While {
        condition: NodeId,
        body: NodeId,
    },
    Print(NodeId),
    Int(i64),
    Bool(bool),
    Variable(String),
    Unary {
        op: UnaryOp,
        operand: NodeId,
    },
    Binary {
        op: BinaryOp,
        left: NodeId,
        right: NodeId,
    },
}
impl NodeKind {
    pub fn label(&self) -> String {
        match self {
            Self::Program(_) => "Program".into(),
            Self::Block(_) => "Block".into(),
            Self::Let { name, .. } => format!("let {name}"),
            Self::Assign { name, .. } => format!("{name} ="),
            Self::If { .. } => "if / else".into(),
            Self::While { .. } => "while".into(),
            Self::Print(_) => "print".into(),
            Self::Int(v) => v.to_string(),
            Self::Bool(v) => v.to_string(),
            Self::Variable(v) => v.clone(),
            Self::Unary { op, .. } => match op {
                UnaryOp::Negate => "negate",
                UnaryOp::Not => "!",
            }
            .into(),
            Self::Binary { op, .. } => op.text().into(),
        }
    }
    pub fn children(&self) -> Vec<NodeId> {
        match self {
            Self::Program(v) | Self::Block(v) => v.clone(),
            Self::Let { value, .. } | Self::Assign { value, .. } | Self::Print(value) => {
                vec![*value]
            }
            Self::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let mut v = vec![*condition, *then_branch];
                v.extend(else_branch);
                v
            }
            Self::While { condition, body } => vec![*condition, *body],
            Self::Unary { operand, .. } => vec![*operand],
            Self::Binary { left, right, .. } => vec![*left, *right],
            _ => vec![],
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub id: NodeId,
    pub kind: NodeKind,
    pub span: Span,
}
#[derive(Clone, Debug, Default)]
pub struct Ast {
    pub nodes: Vec<Node>,
    pub root: Option<NodeId>,
}
impl Ast {
    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.0]
    }
}

pub(crate) fn parse(
    tokens: &[Token],
    ast: &mut Ast,
    recorder: &mut Recorder,
) -> Result<(), Diagnostic> {
    Parser {
        tokens,
        at: 0,
        ast,
        recorder,
        depth: 0,
    }
    .program()
}
struct Parser<'a> {
    tokens: &'a [Token],
    at: usize,
    ast: &'a mut Ast,
    recorder: &'a mut Recorder,
    depth: usize,
}
impl Parser<'_> {
    fn current(&self) -> &Token {
        &self.tokens[self.at]
    }
    fn is(&self, kind: &TokenKind) -> bool {
        std::mem::discriminant(&self.current().kind) == std::mem::discriminant(kind)
    }
    fn take(&mut self) -> Result<Token, Diagnostic> {
        let token = self.current().clone();
        if token.kind != TokenKind::Eof {
            self.at += 1;
        }
        self.recorder.emit(
            Phase::Parsing,
            "Consume token",
            format!("Consume {}", token.kind.name()),
            Some(token.span),
            Some(ArtifactId::Token(token.id)),
            vec![],
        )?;
        Ok(token)
    }
    fn expect(&mut self, kind: TokenKind) -> Result<Token, Diagnostic> {
        if !self.is(&kind) {
            return Err(self.error(format!(
                "expected {}, found {}",
                kind.name(),
                self.current().kind.name()
            )));
        }
        self.take()
    }
    fn error(&self, message: impl Into<String>) -> Diagnostic {
        Diagnostic::new(Phase::Parsing, self.current().span, message)
    }
    fn add(&mut self, kind: NodeKind, span: Span) -> Result<NodeId, Diagnostic> {
        let id = NodeId(self.ast.nodes.len());
        let label = kind.label();
        let links = kind.children().into_iter().map(ArtifactId::Node).collect();
        self.ast.nodes.push(Node { id, kind, span });
        let item = VisualItem {
            id: ArtifactId::Node(id),
            phase: Phase::Parsing,
            kind: ItemKind::Ast,
            label: label.clone(),
            detail: format!("{label} · AST node {}", id.0),
            span: Some(span),
            parent: None,
            links,
            changed: false,
        };
        self.recorder.emit(
            Phase::Parsing,
            "Construct node",
            format!("Attach {label} to the syntax tree"),
            Some(span),
            Some(item.id),
            vec![Change::put(item)],
        )?;
        Ok(id)
    }
    fn enter(&mut self) -> Result<(), Diagnostic> {
        self.depth += 1;
        if self.depth > 256 {
            return Err(self.error("syntax nesting exceeds 256 levels"));
        }
        Ok(())
    }
    fn program(&mut self) -> Result<(), Diagnostic> {
        let mut body = vec![];
        while !self.is(&TokenKind::Eof) {
            body.push(self.statement()?);
        }
        let end = self.current().span.end;
        let root = self.add(NodeKind::Program(body), Span::new(0, end))?;
        self.ast.root = Some(root);
        Ok(())
    }
    fn statement(&mut self) -> Result<NodeId, Diagnostic> {
        self.enter()?;
        let result = self.statement_inner();
        self.depth -= 1;
        result
    }
    fn statement_inner(&mut self) -> Result<NodeId, Diagnostic> {
        let start = self.current().span;
        if self.is(&TokenKind::LBrace) {
            return self.block();
        }
        if self.is(&TokenKind::Let) {
            self.take()?;
            let (name, name_span) = self.identifier()?;
            self.expect(TokenKind::Equal)?;
            let value = self.expression(0)?;
            let end = self.expect(TokenKind::Semicolon)?.span;
            return self.add(
                NodeKind::Let {
                    name,
                    name_span,
                    value,
                },
                start.through(end),
            );
        }
        if self.is(&TokenKind::Print) {
            self.take()?;
            self.expect(TokenKind::LParen)?;
            let v = self.expression(0)?;
            self.expect(TokenKind::RParen)?;
            let end = self.expect(TokenKind::Semicolon)?.span;
            return self.add(NodeKind::Print(v), start.through(end));
        }
        if self.is(&TokenKind::If) {
            self.take()?;
            self.expect(TokenKind::LParen)?;
            let condition = self.expression(0)?;
            self.expect(TokenKind::RParen)?;
            let then_branch = self.block()?;
            let else_branch = if self.is(&TokenKind::Else) {
                self.take()?;
                Some(self.block()?)
            } else {
                None
            };
            let end = self.ast.node(else_branch.unwrap_or(then_branch)).span;
            return self.add(
                NodeKind::If {
                    condition,
                    then_branch,
                    else_branch,
                },
                start.through(end),
            );
        }
        if self.is(&TokenKind::While) {
            self.take()?;
            self.expect(TokenKind::LParen)?;
            let condition = self.expression(0)?;
            self.expect(TokenKind::RParen)?;
            let body = self.block()?;
            return self.add(
                NodeKind::While { condition, body },
                start.through(self.ast.node(body).span),
            );
        }
        if matches!(self.current().kind, TokenKind::Ident(_)) {
            let (name, name_span) = self.identifier()?;
            self.expect(TokenKind::Equal)?;
            let value = self.expression(0)?;
            let end = self.expect(TokenKind::Semicolon)?.span;
            return self.add(
                NodeKind::Assign {
                    name,
                    name_span,
                    value,
                },
                start.through(end),
            );
        }
        Err(self.error("expected let, assignment, print, if, while, or a block"))
    }
    fn block(&mut self) -> Result<NodeId, Diagnostic> {
        let start = self.expect(TokenKind::LBrace)?.span;
        let mut body = vec![];
        while !self.is(&TokenKind::RBrace) {
            if self.is(&TokenKind::Eof) {
                return Err(self.error("expected } before end of file"));
            }
            body.push(self.statement()?);
        }
        let end = self.expect(TokenKind::RBrace)?.span;
        self.add(NodeKind::Block(body), start.through(end))
    }
    fn identifier(&mut self) -> Result<(String, Span), Diagnostic> {
        let token = self.take()?;
        match token.kind {
            TokenKind::Ident(name) => Ok((name, token.span)),
            _ => Err(Diagnostic::new(
                Phase::Parsing,
                token.span,
                "expected a variable name",
            )),
        }
    }
    fn expression(&mut self, min_bp: u8) -> Result<NodeId, Diagnostic> {
        self.enter()?;
        let result = self.expression_inner(min_bp);
        self.depth -= 1;
        result
    }
    fn expression_inner(&mut self, min_bp: u8) -> Result<NodeId, Diagnostic> {
        let token = self.take()?;
        let mut left = match token.kind {
            TokenKind::Integer(v) => self.add(
                NodeKind::Int(i64::try_from(v).map_err(|_| {
                    Diagnostic::new(
                        Phase::Parsing,
                        token.span,
                        "positive integer literal exceeds i64::MAX",
                    )
                })?),
                token.span,
            )?,
            TokenKind::True => self.add(NodeKind::Bool(true), token.span)?,
            TokenKind::False => self.add(NodeKind::Bool(false), token.span)?,
            TokenKind::Ident(name) => self.add(NodeKind::Variable(name), token.span)?,
            TokenKind::Minus | TokenKind::Bang => {
                if token.kind == TokenKind::Minus
                    && matches!(
                        self.current().kind,
                        TokenKind::Integer(9_223_372_036_854_775_808)
                    )
                {
                    let end = self.take()?.span;
                    self.add(NodeKind::Int(i64::MIN), token.span.through(end))?
                } else {
                    let operand = self.expression(13)?;
                    let span = token.span.through(self.ast.node(operand).span);
                    self.add(
                        NodeKind::Unary {
                            op: if token.kind == TokenKind::Minus {
                                UnaryOp::Negate
                            } else {
                                UnaryOp::Not
                            },
                            operand,
                        },
                        span,
                    )?
                }
            }
            TokenKind::LParen => {
                let node = self.expression(0)?;
                self.expect(TokenKind::RParen)?;
                node
            }
            _ => {
                return Err(Diagnostic::new(
                    Phase::Parsing,
                    token.span,
                    format!("expected an expression, found {}", token.kind.name()),
                ));
            }
        };
        loop {
            let pair = match self.current().kind {
                TokenKind::OrOr => Some((BinaryOp::Or, 1)),
                TokenKind::AndAnd => Some((BinaryOp::And, 3)),
                TokenKind::EqualEqual => Some((BinaryOp::Equal, 5)),
                TokenKind::BangEqual => Some((BinaryOp::NotEqual, 5)),
                TokenKind::Less => Some((BinaryOp::Less, 7)),
                TokenKind::LessEqual => Some((BinaryOp::LessEqual, 7)),
                TokenKind::Greater => Some((BinaryOp::Greater, 7)),
                TokenKind::GreaterEqual => Some((BinaryOp::GreaterEqual, 7)),
                TokenKind::Plus => Some((BinaryOp::Add, 9)),
                TokenKind::Minus => Some((BinaryOp::Subtract, 9)),
                TokenKind::Star => Some((BinaryOp::Multiply, 11)),
                TokenKind::Slash => Some((BinaryOp::Divide, 11)),
                TokenKind::Percent => Some((BinaryOp::Remainder, 11)),
                _ => None,
            };
            let Some((op, bp)) = pair else {
                break;
            };
            if bp < min_bp {
                break;
            }
            self.take()?;
            let right = self.expression(bp + 1)?;
            let span = self.ast.node(left).span.through(self.ast.node(right).span);
            left = self.add(NodeKind::Binary { op, left, right }, span)?;
        }
        Ok(left)
    }
}
