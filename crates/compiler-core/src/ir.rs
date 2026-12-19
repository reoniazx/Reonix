//! Three-address IR, control-flow lowering, and conservative optimizations.
use crate::{
    parser::{Ast, BinaryOp, NodeKind, UnaryOp},
    semantic::{Type, TypeInfo},
    trace::*,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    Int(i64),
    Bool(bool),
}
impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Int(v) => write!(f, "{v}"),
            Self::Bool(v) => write!(f, "{v}"),
        }
    }
}
impl Value {
    pub fn ty(self) -> Type {
        match self {
            Self::Int(_) => Type::Int,
            Self::Bool(_) => Type::Bool,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    Const(Value),
    Load(SlotId),
    Store {
        slot: SlotId,
        value: ValueId,
    },
    Unary {
        op: UnaryOp,
        operand: ValueId,
    },
    Binary {
        op: BinaryOp,
        left: ValueId,
        right: ValueId,
    },
    Print(ValueId),
}
impl Op {
    pub fn operands(&self) -> Vec<ValueId> {
        match self {
            Self::Const(_) | Self::Load(_) => vec![],
            Self::Store { value, .. } | Self::Print(value) => vec![*value],
            Self::Unary { operand, .. } => vec![*operand],
            Self::Binary { left, right, .. } => vec![*left, *right],
        }
    }
    pub fn removable(&self) -> bool {
        !matches!(
            self,
            Self::Store { .. }
                | Self::Print(_)
                | Self::Binary {
                    op: BinaryOp::Divide | BinaryOp::Remainder,
                    ..
                }
        )
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instruction {
    pub id: InstructionId,
    pub result: Option<ValueId>,
    pub ty: Type,
    pub op: Op,
    pub span: Span,
}
impl Instruction {
    pub fn text(&self) -> String {
        let body = match self.op {
            Op::Const(v) => format!("const {v}"),
            Op::Load(slot) => format!("load slot{}", slot.0),
            Op::Store { slot, value } => format!("store %{}, slot{}", value.0, slot.0),
            Op::Unary { op, operand } => format!(
                "{} %{}",
                match op {
                    UnaryOp::Not => "not",
                    UnaryOp::Negate => "neg",
                },
                operand.0
            ),
            Op::Binary { op, left, right } => format!("%{} {} %{}", left.0, op.text(), right.0),
            Op::Print(v) => format!("print %{}", v.0),
        };
        self.result
            .map_or(body.clone(), |v| format!("%{} = {body}", v.0))
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Terminator {
    Jump(BlockId),
    Branch {
        condition: ValueId,
        yes: BlockId,
        no: BlockId,
    },
    Return,
}
impl Terminator {
    pub fn targets(&self) -> Vec<BlockId> {
        match self {
            Self::Jump(v) => vec![*v],
            Self::Branch { yes, no, .. } => vec![*yes, *no],
            Self::Return => vec![],
        }
    }
    pub fn text(&self) -> String {
        match self {
            Self::Jump(v) => format!("jump bb{}", v.0),
            Self::Branch { condition, yes, no } => {
                format!("branch %{} → bb{} / bb{}", condition.0, yes.0, no.0)
            }
            Self::Return => "return 0".into(),
        }
    }
}
#[derive(Clone, Debug)]
pub struct Block {
    pub id: BlockId,
    pub name: String,
    pub instructions: Vec<Instruction>,
    pub terminator: Option<Terminator>,
    pub span: Span,
    pub reachable: bool,
}
#[derive(Clone, Debug)]
pub struct Slot {
    pub id: SlotId,
    pub name: String,
    pub ty: Type,
    pub span: Span,
}
#[derive(Clone, Debug, Default)]
pub struct Program {
    pub blocks: Vec<Block>,
    pub slots: Vec<Slot>,
    pub value_count: usize,
}
impl Program {
    pub fn text(&self) -> String {
        let mut out = String::new();
        for block in self.blocks.iter().filter(|b| b.reachable) {
            out.push_str(&format!("bb{}: // {}\n", block.id.0, block.name));
            for inst in &block.instructions {
                out.push_str(&format!("    {}\n", inst.text()));
            }
            if let Some(term) = &block.terminator {
                out.push_str(&format!("    {}\n", term.text()));
            }
            out.push('\n');
        }
        out
    }
}

pub(crate) fn block_id(id: BlockId, phase: Phase) -> ArtifactId {
    if phase == Phase::Optimization {
        ArtifactId::OptimizedBlock(id)
    } else {
        ArtifactId::Block(id)
    }
}
pub(crate) fn instruction_id(id: InstructionId, phase: Phase) -> ArtifactId {
    if phase == Phase::Optimization {
        ArtifactId::OptimizedInstruction(id)
    } else {
        ArtifactId::Instruction(id)
    }
}
pub(crate) fn block_item(block: &Block, phase: Phase) -> VisualItem {
    VisualItem {
        id: block_id(block.id, phase),
        phase,
        kind: ItemKind::Block,
        label: format!("bb{} · {}", block.id.0, block.name),
        detail: block
            .terminator
            .as_ref()
            .map_or_else(|| "Building basic block".into(), Terminator::text),
        span: Some(block.span),
        parent: None,
        links: block.terminator.as_ref().map_or_else(Vec::new, |t| {
            t.targets()
                .into_iter()
                .map(|b| block_id(b, phase))
                .collect()
        }),
        changed: false,
    }
}
pub(crate) fn inst_item(
    inst: &Instruction,
    block: BlockId,
    phase: Phase,
    changed: bool,
) -> VisualItem {
    VisualItem {
        id: instruction_id(inst.id, phase),
        phase,
        kind: ItemKind::Instruction,
        label: inst.text(),
        detail: format!("instruction {} · {}", inst.id.0, inst.ty),
        span: Some(inst.span),
        parent: Some(block_id(block, phase)),
        links: if phase == Phase::Optimization {
            vec![ArtifactId::Instruction(inst.id)]
        } else {
            vec![]
        },
        changed,
    }
}
pub(crate) fn lower(
    ast: &Ast,
    types: &TypeInfo,
    recorder: &mut Recorder,
) -> Result<Program, Diagnostic> {
    let mut lowerer = Lowerer {
        ast,
        types,
        recorder,
        program: Program {
            slots: types
                .symbols
                .iter()
                .map(|s| Slot {
                    id: SlotId(s.id.0),
                    name: s.name.clone(),
                    ty: s.ty,
                    span: s.declaration,
                })
                .collect(),
            ..Program::default()
        },
        current: BlockId(0),
        next_instruction: 0,
    };
    let span = ast.root.map(|id| ast.node(id).span).unwrap_or_default();
    lowerer.new_block("entry", span)?;
    if let Some(root) = ast.root {
        lowerer.statement(root)?;
    }
    lowerer.terminate(Terminator::Return)?;
    Ok(lowerer.program)
}
struct Lowerer<'a> {
    ast: &'a Ast,
    types: &'a TypeInfo,
    recorder: &'a mut Recorder,
    program: Program,
    current: BlockId,
    next_instruction: usize,
}
impl Lowerer<'_> {
    fn new_block(&mut self, name: &str, span: Span) -> Result<BlockId, Diagnostic> {
        let id = BlockId(self.program.blocks.len());
        let block = Block {
            id,
            name: name.into(),
            instructions: vec![],
            terminator: None,
            span,
            reachable: true,
        };
        let item = block_item(&block, Phase::Ir);
        self.program.blocks.push(block);
        self.recorder.emit(
            Phase::Ir,
            "Create block",
            format!("Create bb{} for {name}", id.0),
            Some(span),
            Some(item.id),
            vec![Change::put(item)],
        )?;
        Ok(id)
    }
    fn terminate(&mut self, terminator: Terminator) -> Result<(), Diagnostic> {
        let block = &mut self.program.blocks[self.current.0];
        let description = terminator.text();
        block.terminator = Some(terminator);
        let item = block_item(block, Phase::Ir);
        self.recorder.emit(
            Phase::Ir,
            "Connect control flow",
            description,
            Some(block.span),
            Some(item.id),
            vec![Change::put(item)],
        )
    }
    fn emit(&mut self, op: Op, ty: Type, span: Span) -> Result<Option<ValueId>, Diagnostic> {
        let result = if ty == Type::Unit {
            None
        } else {
            let v = ValueId(self.program.value_count);
            self.program.value_count += 1;
            Some(v)
        };
        let inst = Instruction {
            id: InstructionId(self.next_instruction),
            result,
            ty,
            op,
            span,
        };
        self.next_instruction += 1;
        let item = inst_item(&inst, self.current, Phase::Ir, false);
        self.program.blocks[self.current.0].instructions.push(inst);
        self.recorder.emit(
            Phase::Ir,
            "Emit instruction",
            item.label.clone(),
            Some(span),
            Some(item.id),
            vec![Change::put(item)],
        )?;
        Ok(result)
    }
    fn value(&mut self, op: Op, ty: Type, span: Span) -> Result<ValueId, Diagnostic> {
        Ok(self
            .emit(op, ty, span)?
            .expect("value-producing IR instruction has a result"))
    }
    fn statement(&mut self, id: NodeId) -> Result<(), Diagnostic> {
        let node = self.ast.node(id);
        let kind = node.kind.clone();
        let span = node.span;
        match kind {
            NodeKind::Program(body) | NodeKind::Block(body) => {
                for child in body {
                    self.statement(child)?;
                }
            }
            NodeKind::Let { value, .. } | NodeKind::Assign { value, .. } => {
                let value = self.expression(value)?;
                let slot = SlotId(self.types.bindings[&id].0);
                self.emit(Op::Store { slot, value }, Type::Unit, span)?;
            }
            NodeKind::Print(value) => {
                let value = self.expression(value)?;
                self.emit(Op::Print(value), Type::Unit, span)?;
            }
            NodeKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let cond = self.expression(condition)?;
                let yes = self.new_block("if.then", self.ast.node(then_branch).span)?;
                let no = self.new_block(
                    "if.else",
                    else_branch.map_or(span, |v| self.ast.node(v).span),
                )?;
                let merge = self.new_block("if.end", span)?;
                self.terminate(Terminator::Branch {
                    condition: cond,
                    yes,
                    no,
                })?;
                self.current = yes;
                self.statement(then_branch)?;
                self.terminate(Terminator::Jump(merge))?;
                self.current = no;
                if let Some(other) = else_branch {
                    self.statement(other)?;
                }
                self.terminate(Terminator::Jump(merge))?;
                self.current = merge;
            }
            NodeKind::While { condition, body } => {
                let check = self.new_block("while.check", self.ast.node(condition).span)?;
                let work = self.new_block("while.body", self.ast.node(body).span)?;
                let exit = self.new_block("while.end", span)?;
                self.terminate(Terminator::Jump(check))?;
                self.current = check;
                let cond = self.expression(condition)?;
                self.terminate(Terminator::Branch {
                    condition: cond,
                    yes: work,
                    no: exit,
                })?;
                self.current = work;
                self.statement(body)?;
                self.terminate(Terminator::Jump(check))?;
                self.current = exit;
            }
            _ => {
                return Err(Diagnostic::new(
                    Phase::Ir,
                    span,
                    "expected a statement during IR lowering",
                ));
            }
        }
        Ok(())
    }
    fn expression(&mut self, id: NodeId) -> Result<ValueId, Diagnostic> {
        let node = self.ast.node(id);
        let span = node.span;
        let kind = node.kind.clone();
        let ty = self.types.types[&id];
        match kind {
            NodeKind::Int(v) => self.value(Op::Const(Value::Int(v)), ty, span),
            NodeKind::Bool(v) => self.value(Op::Const(Value::Bool(v)), ty, span),
            NodeKind::Variable(_) => {
                self.value(Op::Load(SlotId(self.types.bindings[&id].0)), ty, span)
            }
            NodeKind::Unary { op, operand } => {
                let operand = self.expression(operand)?;
                self.value(Op::Unary { op, operand }, ty, span)
            }
            NodeKind::Binary {
                op: op @ (BinaryOp::And | BinaryOp::Or),
                left,
                right,
            } => {
                let left = self.expression(left)?;
                let slot = SlotId(self.program.slots.len());
                self.program.slots.push(Slot {
                    id: slot,
                    name: format!("$short_circuit{}", slot.0),
                    ty: Type::Bool,
                    span,
                });
                self.emit(Op::Store { slot, value: left }, Type::Unit, span)?;
                let rhs = self.new_block("boolean.rhs", self.ast.node(right).span)?;
                let merge = self.new_block("boolean.end", span)?;
                let (yes, no) = if op == BinaryOp::And {
                    (rhs, merge)
                } else {
                    (merge, rhs)
                };
                self.terminate(Terminator::Branch {
                    condition: left,
                    yes,
                    no,
                })?;
                self.current = rhs;
                let right = self.expression(right)?;
                self.emit(Op::Store { slot, value: right }, Type::Unit, span)?;
                self.terminate(Terminator::Jump(merge))?;
                self.current = merge;
                self.value(Op::Load(slot), ty, span)
            }
            NodeKind::Binary { op, left, right } => {
                let left = self.expression(left)?;
                let right = self.expression(right)?;
                self.value(Op::Binary { op, left, right }, ty, span)
            }
            _ => Err(Diagnostic::new(
                Phase::Ir,
                span,
                "expected an expression during IR lowering",
            )),
        }
    }
}

pub(crate) fn unary(op: UnaryOp, value: Value) -> Option<Value> {
    match (op, value) {
        (UnaryOp::Negate, Value::Int(v)) => Some(Value::Int(v.wrapping_neg())),
        (UnaryOp::Not, Value::Bool(v)) => Some(Value::Bool(!v)),
        _ => None,
    }
}
pub(crate) fn binary(op: BinaryOp, left: Value, right: Value) -> Option<Value> {
    use BinaryOp::*;
    match (left, right) {
        (Value::Int(a), Value::Int(b)) => Some(match op {
            Add => Value::Int(a.wrapping_add(b)),
            Subtract => Value::Int(a.wrapping_sub(b)),
            Multiply => Value::Int(a.wrapping_mul(b)),
            Divide if b != 0 => Value::Int(a.wrapping_div(b)),
            Remainder if b != 0 => Value::Int(a.wrapping_rem(b)),
            Equal => Value::Bool(a == b),
            NotEqual => Value::Bool(a != b),
            Less => Value::Bool(a < b),
            LessEqual => Value::Bool(a <= b),
            Greater => Value::Bool(a > b),
            GreaterEqual => Value::Bool(a >= b),
            _ => return None,
        }),
        (Value::Bool(a), Value::Bool(b)) => Some(Value::Bool(match op {
            Equal => a == b,
            NotEqual => a != b,
            And => a && b,
            Or => a || b,
            _ => return None,
        })),
        _ => None,
    }
}

pub(crate) fn optimize(
    input: &Program,
    enabled: bool,
    recorder: &mut Recorder,
) -> Result<Program, Diagnostic> {
    let mut program = input.clone();
    for block in &program.blocks {
        let mut changes = vec![Change::put(block_item(block, Phase::Optimization))];
        changes.extend(
            block
                .instructions
                .iter()
                .map(|i| Change::put(inst_item(i, block.id, Phase::Optimization, false))),
        );
        recorder.emit(
            Phase::Optimization,
            "Copy basic block",
            format!("Copy bb{} into the optimization workspace", block.id.0),
            Some(block.span),
            Some(block_id(block.id, Phase::Optimization)),
            changes,
        )?;
    }
    if !enabled {
        recorder.emit(
            Phase::Optimization,
            "Optimization disabled",
            "Preserve the original IR without applying transformations",
            None,
            None,
            vec![],
        )?;
        return Ok(program);
    }
    let mut constants = BTreeMap::new();
    // Definitions have unique IDs; known constants are immutable and dominate all uses.
    for block in &mut program.blocks {
        for inst in &mut block.instructions {
            recorder.emit(
                Phase::Optimization,
                "Inspect instruction",
                format!("Check {} for constant operands", inst.text()),
                Some(inst.span),
                Some(instruction_id(inst.id, Phase::Optimization)),
                vec![],
            )?;
            let folded = match inst.op {
                Op::Const(v) => Some(v),
                Op::Unary { op, operand } => constants.get(&operand).and_then(|v| unary(op, *v)),
                Op::Binary { op, left, right } => constants
                    .get(&left)
                    .zip(constants.get(&right))
                    .and_then(|(a, b)| binary(op, *a, *b)),
                _ => None,
            };
            if let Some(value) = folded {
                if let Some(result) = inst.result {
                    constants.insert(result, value);
                }
                if inst.op != Op::Const(value) {
                    let before = inst.text();
                    inst.op = Op::Const(value);
                    let item = inst_item(inst, block.id, Phase::Optimization, true);
                    recorder.emit(
                        Phase::Optimization,
                        "Fold constant",
                        format!("{before} becomes {}", inst.text()),
                        Some(inst.span),
                        Some(item.id),
                        vec![Change::put(item)],
                    )?;
                }
            }
        }
        if let Some(Terminator::Branch { condition, yes, no }) = block.terminator.clone()
            && let Some(Value::Bool(value)) = constants.get(&condition)
        {
            block.terminator = Some(Terminator::Jump(if *value { yes } else { no }));
            let mut item = block_item(block, Phase::Optimization);
            item.changed = true;
            recorder.emit(
                Phase::Optimization,
                "Simplify branch",
                format!(
                    "A constant {value} selects {}",
                    block
                        .terminator
                        .as_ref()
                        .expect("branch replacement has a terminator")
                        .text()
                ),
                Some(block.span),
                Some(item.id),
                vec![Change::put(item)],
            )?;
        }
    }
    let mut reachable = BTreeSet::new();
    let mut pending = vec![BlockId(0)];
    while let Some(id) = pending.pop() {
        if reachable.insert(id)
            && let Some(term) = &program.blocks[id.0].terminator
        {
            pending.extend(term.targets());
        }
    }
    for block in &mut program.blocks {
        if !reachable.contains(&block.id) {
            block.reachable = false;
            let mut changes = vec![Change::Remove(block_id(block.id, Phase::Optimization))];
            changes.extend(
                block
                    .instructions
                    .iter()
                    .map(|i| Change::Remove(instruction_id(i.id, Phase::Optimization))),
            );
            recorder.emit(
                Phase::Optimization,
                "Remove unreachable block",
                format!("bb{} has no path from entry", block.id.0),
                Some(block.span),
                Some(block_id(block.id, Phase::Ir)),
                changes,
            )?;
        }
    }
    loop {
        let mut used = BTreeSet::new();
        for block in program.blocks.iter().filter(|b| b.reachable) {
            for inst in &block.instructions {
                used.extend(inst.op.operands());
            }
            if let Some(Terminator::Branch { condition, .. }) = block.terminator {
                used.insert(condition);
            }
        }
        let mut removed = false;
        for block in program.blocks.iter_mut().filter(|b| b.reachable) {
            let mut kept = vec![];
            for inst in std::mem::take(&mut block.instructions) {
                if inst.result.is_some_and(|v| !used.contains(&v)) && inst.op.removable() {
                    removed = true;
                    recorder.emit(
                        Phase::Optimization,
                        "Remove unused value",
                        format!("{} has no users and cannot trap", inst.text()),
                        Some(inst.span),
                        Some(ArtifactId::Instruction(inst.id)),
                        vec![Change::Remove(instruction_id(inst.id, Phase::Optimization))],
                    )?;
                } else {
                    kept.push(inst);
                }
            }
            block.instructions = kept;
        }
        if !removed {
            break;
        }
    }
    Ok(program)
}
