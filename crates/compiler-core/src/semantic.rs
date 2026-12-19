//! Lexical scope resolution and type checking.
use crate::{
    parser::{Ast, BinaryOp, NodeKind, UnaryOp},
    trace::*,
};
use std::{collections::BTreeMap, fmt};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    Int,
    Bool,
    Unit,
}
impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Int => "int",
            Self::Bool => "bool",
            Self::Unit => "unit",
        })
    }
}
#[derive(Clone, Debug)]
pub struct Symbol {
    pub id: SymbolId,
    pub name: String,
    pub ty: Type,
    pub scope: ScopeId,
    pub declaration: Span,
}
#[derive(Clone, Debug, Default)]
pub struct TypeInfo {
    pub types: BTreeMap<NodeId, Type>,
    pub bindings: BTreeMap<NodeId, SymbolId>,
    pub symbols: Vec<Symbol>,
}

pub(crate) fn analyze(
    ast: &Ast,
    info: &mut TypeInfo,
    recorder: &mut Recorder,
) -> Result<(), Diagnostic> {
    let mut checker = Checker {
        ast,
        info,
        recorder,
        scopes: vec![],
        next_scope: 0,
        depth: 0,
    };
    if let Some(root) = ast.root {
        checker.visit(root)?;
    }
    Ok(())
}
struct Scope {
    id: ScopeId,
    names: BTreeMap<String, SymbolId>,
}
struct Checker<'a> {
    ast: &'a Ast,
    info: &'a mut TypeInfo,
    recorder: &'a mut Recorder,
    scopes: Vec<Scope>,
    next_scope: usize,
    depth: usize,
}
impl Checker<'_> {
    fn error(&self, span: Span, message: impl Into<String>) -> Diagnostic {
        Diagnostic::new(Phase::Semantic, span, message)
    }
    fn enter_scope(&mut self, span: Span) -> Result<(), Diagnostic> {
        let id = ScopeId(self.next_scope);
        self.next_scope += 1;
        let parent = self.scopes.last().map(|s| ArtifactId::Scope(s.id));
        let item = VisualItem {
            id: ArtifactId::Scope(id),
            phase: Phase::Semantic,
            kind: ItemKind::Scope,
            label: format!("scope {}", id.0),
            detail: "Lexical scope; declarations are resolved from the innermost scope outward"
                .into(),
            span: Some(span),
            parent,
            links: vec![],
            changed: false,
        };
        self.scopes.push(Scope {
            id,
            names: BTreeMap::new(),
        });
        self.recorder.emit(
            Phase::Semantic,
            "Enter scope",
            format!("Push lexical scope {}", id.0),
            Some(span),
            Some(item.id),
            vec![Change::put(item)],
        )
    }
    fn resolve(&mut self, name: &str, span: Span) -> Result<SymbolId, Diagnostic> {
        for scope in self.scopes.iter().rev() {
            self.recorder.emit(
                Phase::Semantic,
                "Look up symbol",
                format!("Look for {name} in scope {}", scope.id.0),
                Some(span),
                Some(ArtifactId::Scope(scope.id)),
                vec![],
            )?;
            if let Some(id) = scope.names.get(name) {
                return Ok(*id);
            }
        }
        Err(self.error(span, format!("undefined variable {name}")))
    }
    fn require(&mut self, actual: Type, expected: Type, span: Span) -> Result<(), Diagnostic> {
        self.recorder.emit(
            Phase::Semantic,
            "Check type",
            format!("Require {expected}; expression has type {actual}"),
            Some(span),
            None,
            vec![],
        )?;
        if actual != expected {
            return Err(self.error(span, format!("expected {expected}, found {actual}")));
        }
        Ok(())
    }
    fn visit(&mut self, id: NodeId) -> Result<Type, Diagnostic> {
        self.depth += 1;
        if self.depth > 256 {
            return Err(self.error(
                self.ast.node(id).span,
                "expression tree exceeds 256 levels; split it into smaller expressions",
            ));
        }
        let result = self.visit_inner(id);
        self.depth -= 1;
        result
    }
    fn visit_inner(&mut self, id: NodeId) -> Result<Type, Diagnostic> {
        let node = self.ast.node(id);
        let kind = node.kind.clone();
        let span = node.span;
        let ty = match &kind {
            NodeKind::Program(body) | NodeKind::Block(body) => {
                self.enter_scope(span)?;
                for child in body {
                    self.visit(*child)?;
                }
                let scope = self
                    .scopes
                    .pop()
                    .expect("scope is pushed before checking a block");
                self.recorder.emit(
                    Phase::Semantic,
                    "Leave scope",
                    format!(
                        "Pop scope {}; its symbols are no longer visible",
                        scope.id.0
                    ),
                    Some(span),
                    Some(ArtifactId::Scope(scope.id)),
                    vec![],
                )?;
                Type::Unit
            }
            NodeKind::Let {
                name,
                name_span,
                value,
            } => {
                let ty = self.visit(*value)?;
                let scope = self
                    .scopes
                    .last()
                    .expect("program establishes a lexical scope");
                if scope.names.contains_key(name) {
                    return Err(self.error(
                        *name_span,
                        format!("variable {name} is already declared in this scope"),
                    ));
                }
                let scope_id = scope.id;
                let symbol = Symbol {
                    id: SymbolId(self.info.symbols.len()),
                    name: name.clone(),
                    ty,
                    scope: scope_id,
                    declaration: *name_span,
                };
                let sid = symbol.id;
                self.info.symbols.push(symbol);
                self.info.bindings.insert(id, sid);
                self.scopes
                    .last_mut()
                    .expect("declaration has an active scope")
                    .names
                    .insert(name.clone(), sid);
                let item = VisualItem {
                    id: ArtifactId::Symbol(sid),
                    phase: Phase::Semantic,
                    kind: ItemKind::Symbol,
                    label: format!("{name}: {ty}"),
                    detail: format!(
                        "symbol {} · scope {} · initialized at declaration",
                        sid.0, scope_id.0
                    ),
                    span: Some(*name_span),
                    parent: Some(ArtifactId::Scope(scope_id)),
                    links: vec![ArtifactId::Node(id)],
                    changed: false,
                };
                self.recorder.emit(
                    Phase::Semantic,
                    "Declare symbol",
                    format!("Bind {name} to symbol {} with type {ty}", sid.0),
                    Some(*name_span),
                    Some(item.id),
                    vec![Change::put(item)],
                )?;
                Type::Unit
            }
            NodeKind::Assign {
                name,
                name_span,
                value,
            } => {
                let sid = self.resolve(name, *name_span)?;
                let actual = self.visit(*value)?;
                self.require(
                    actual,
                    self.info.symbols[sid.0].ty,
                    self.ast.node(*value).span,
                )?;
                self.info.bindings.insert(id, sid);
                Type::Unit
            }
            NodeKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let ty = self.visit(*condition)?;
                self.require(ty, Type::Bool, self.ast.node(*condition).span)?;
                self.visit(*then_branch)?;
                if let Some(other) = else_branch {
                    self.visit(*other)?;
                }
                Type::Unit
            }
            NodeKind::While { condition, body } => {
                let ty = self.visit(*condition)?;
                self.require(ty, Type::Bool, self.ast.node(*condition).span)?;
                self.visit(*body)?;
                Type::Unit
            }
            NodeKind::Print(value) => {
                self.visit(*value)?;
                Type::Unit
            }
            NodeKind::Int(_) => Type::Int,
            NodeKind::Bool(_) => Type::Bool,
            NodeKind::Variable(name) => {
                let sid = self.resolve(name, span)?;
                self.info.bindings.insert(id, sid);
                self.info.symbols[sid.0].ty
            }
            NodeKind::Unary { op, operand } => {
                let ty = self.visit(*operand)?;
                let expected = match op {
                    UnaryOp::Negate => Type::Int,
                    UnaryOp::Not => Type::Bool,
                };
                self.require(ty, expected, self.ast.node(*operand).span)?;
                expected
            }
            NodeKind::Binary { op, left, right } => {
                let a = self.visit(*left)?;
                let b = self.visit(*right)?;
                match op {
                    BinaryOp::And | BinaryOp::Or => {
                        self.require(a, Type::Bool, self.ast.node(*left).span)?;
                        self.require(b, Type::Bool, self.ast.node(*right).span)?;
                        Type::Bool
                    }
                    BinaryOp::Equal | BinaryOp::NotEqual => {
                        self.require(b, a, self.ast.node(*right).span)?;
                        Type::Bool
                    }
                    _ => {
                        self.require(a, Type::Int, self.ast.node(*left).span)?;
                        self.require(b, Type::Int, self.ast.node(*right).span)?;
                        match op {
                            BinaryOp::Less
                            | BinaryOp::LessEqual
                            | BinaryOp::Greater
                            | BinaryOp::GreaterEqual => Type::Bool,
                            _ => Type::Int,
                        }
                    }
                }
            }
        };
        self.info.types.insert(id, ty);
        let mut links = kind
            .children()
            .into_iter()
            .map(ArtifactId::TypedNode)
            .collect::<Vec<_>>();
        if let Some(symbol) = self.info.bindings.get(&id) {
            links.push(ArtifactId::Symbol(*symbol));
        }
        let item = VisualItem {
            id: ArtifactId::TypedNode(id),
            phase: Phase::Semantic,
            kind: ItemKind::Ast,
            label: format!("{} : {ty}", kind.label()),
            detail: format!("Type checked · {ty}"),
            span: Some(span),
            parent: None,
            links,
            changed: false,
        };
        self.recorder.emit(
            Phase::Semantic,
            "Annotate type",
            format!("{} has type {ty}", kind.label()),
            Some(span),
            Some(item.id),
            vec![Change::put(item)],
        )?;
        Ok(ty)
    }
}
