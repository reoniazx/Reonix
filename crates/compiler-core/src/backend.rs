//! Apple ARM64 instruction selection with explicit stack slots.
use crate::{
    ir::{Op, Program, Terminator, Value},
    parser::{BinaryOp, UnaryOp},
    semantic::Type,
    trace::*,
};

#[derive(Clone, Debug)]
pub struct AssemblyLine {
    pub index: usize,
    pub text: String,
    pub span: Option<Span>,
    pub origin: Option<InstructionId>,
}
#[derive(Clone, Debug, Default)]
pub struct Assembly {
    pub text: String,
    pub lines: Vec<AssemblyLine>,
    pub frame_size: usize,
}

pub(crate) fn generate(
    program: &Program,
    source: &str,
    recorder: &mut Recorder,
) -> Result<Assembly, Diagnostic> {
    let frame_size = ((program.slots.len() + program.value_count) * 8).next_multiple_of(16);
    let mut generator = Generator {
        program,
        source,
        recorder,
        assembly: Assembly {
            frame_size,
            ..Assembly::default()
        },
        origin: None,
        span: None,
    };
    generator.run()?;
    Ok(generator.assembly)
}
struct Generator<'a> {
    program: &'a Program,
    source: &'a str,
    recorder: &'a mut Recorder,
    assembly: Assembly,
    origin: Option<InstructionId>,
    span: Option<Span>,
}
impl Generator<'_> {
    fn raw(&mut self, line: &str) {
        self.assembly.text.push_str(line);
        self.assembly.text.push('\n');
    }
    fn emit(&mut self, line: impl Into<String>) -> Result<(), Diagnostic> {
        let text = line.into();
        let index = self.assembly.lines.len();
        self.raw(&format!("    {text}"));
        let links = self
            .origin
            .map(|v| vec![ArtifactId::OptimizedInstruction(v)])
            .unwrap_or_default();
        let item = VisualItem {
            id: ArtifactId::Assembly(index),
            phase: Phase::Codegen,
            kind: ItemKind::Assembly,
            label: text.clone(),
            detail: self.origin.map_or_else(
                || "Generated function frame / control flow".into(),
                |v| format!("Selected from IR instruction {}", v.0),
            ),
            span: self.span,
            parent: None,
            links,
            changed: false,
        };
        self.assembly.lines.push(AssemblyLine {
            index,
            text,
            span: self.span,
            origin: self.origin,
        });
        self.recorder.emit(
            Phase::Codegen,
            "Emit ARM64 instruction",
            item.label.clone(),
            self.span,
            Some(item.id),
            vec![Change::Put(item)],
        )
    }
    fn immediate(&mut self, register: &str, value: u64) -> Result<(), Diagnostic> {
        self.emit(format!("movz {register}, #{}", value & 0xffff))?;
        for shift in [16, 32, 48] {
            let chunk = (value >> shift) & 0xffff;
            if chunk != 0 {
                self.emit(format!("movk {register}, #{chunk}, lsl #{shift}"))?;
            }
        }
        Ok(())
    }
    fn memory(&mut self, operation: &str, register: &str, offset: usize) -> Result<(), Diagnostic> {
        if offset <= 32760 {
            self.emit(format!("{operation} {register}, [sp, #{offset}]"))
        } else {
            self.immediate("x14", offset as u64)?;
            self.emit("add x14, sp, x14")?;
            self.emit(format!("{operation} {register}, [x14]"))
        }
    }
    fn load_value(&mut self, register: &str, value: ValueId) -> Result<(), Diagnostic> {
        self.memory("ldr", register, (self.program.slots.len() + value.0) * 8)
    }
    fn store_value(&mut self, register: &str, value: ValueId) -> Result<(), Diagnostic> {
        self.memory("str", register, (self.program.slots.len() + value.0) * 8)
    }
    fn frame_adjust(&mut self, operation: &str) -> Result<(), Diagnostic> {
        if self.assembly.frame_size > 0 {
            self.immediate("x15", self.assembly.frame_size as u64)?;
            self.emit(format!("{operation} sp, sp, x15"))?;
        }
        Ok(())
    }
    fn run(&mut self) -> Result<(), Diagnostic> {
        self.raw(".section __TEXT,__text,regular,pure_instructions");
        self.raw(".globl _main");
        self.raw(".p2align 2");
        self.raw(".file 1 \"program.mini\"");
        self.raw("_main:");
        for slot in &self.program.slots {
            let item = VisualItem {
                id: ArtifactId::Slot(slot.id),
                phase: Phase::Codegen,
                kind: ItemKind::StackSlot,
                label: format!("sp + {:04}  {}", slot.id.0 * 8, slot.name),
                detail: format!(
                    "{} · 8-byte stack slot · frame {} bytes",
                    slot.ty, self.assembly.frame_size
                ),
                span: Some(slot.span),
                parent: None,
                links: vec![],
                changed: false,
            };
            self.recorder.emit(
                Phase::Codegen,
                "Assign stack slot",
                item.label.clone(),
                item.span,
                Some(item.id),
                vec![Change::Put(item)],
            )?;
        }
        let mut value_types = vec![Type::Unit; self.program.value_count];
        for block in self.program.blocks.iter().filter(|b| b.reachable) {
            for inst in &block.instructions {
                if let Some(v) = inst.result {
                    value_types[v.0] = inst.ty;
                    let slot = SlotId(self.program.slots.len() + v.0);
                    let item = VisualItem {
                        id: ArtifactId::Slot(slot),
                        phase: Phase::Codegen,
                        kind: ItemKind::StackSlot,
                        label: format!("sp + {:04}  %{}", slot.0 * 8, v.0),
                        detail: format!(
                            "{} · temporary value · frame {} bytes",
                            inst.ty, self.assembly.frame_size
                        ),
                        span: Some(inst.span),
                        parent: None,
                        links: vec![ArtifactId::OptimizedInstruction(inst.id)],
                        changed: false,
                    };
                    self.recorder.emit(
                        Phase::Codegen,
                        "Spill temporary to frame",
                        item.label.clone(),
                        item.span,
                        Some(item.id),
                        vec![Change::Put(item)],
                    )?;
                }
            }
        }
        self.emit("stp x29, x30, [sp, #-16]!")?;
        self.emit("mov x29, sp")?;
        self.frame_adjust("sub")?;
        for block in self.program.blocks.iter().filter(|b| b.reachable) {
            self.raw(&format!("Lbb{}:", block.id.0));
            for inst in &block.instructions {
                self.origin = Some(inst.id);
                self.span = Some(inst.span);
                let (line, column) = line_column(self.source, inst.span.start);
                self.raw(&format!(".loc 1 {line} {column}"));
                self.recorder.emit(
                    Phase::Codegen,
                    "Select instruction",
                    format!(
                        "Lower {} using scratch registers and stack slots",
                        inst.text()
                    ),
                    self.span,
                    Some(ArtifactId::OptimizedInstruction(inst.id)),
                    vec![],
                )?;
                match inst.op {
                    Op::Const(value) => {
                        self.immediate(
                            "x9",
                            match value {
                                Value::Int(v) => v as u64,
                                Value::Bool(v) => u64::from(v),
                            },
                        )?;
                    }
                    Op::Load(slot) => self.memory("ldr", "x9", slot.0 * 8)?,
                    Op::Store { slot, value } => {
                        self.load_value("x9", value)?;
                        self.memory("str", "x9", slot.0 * 8)?;
                    }
                    Op::Unary { op, operand } => {
                        self.load_value("x9", operand)?;
                        match op {
                            UnaryOp::Negate => self.emit("neg x9, x9")?,
                            UnaryOp::Not => {
                                self.emit("cmp x9, #0")?;
                                self.emit("cset x9, eq")?;
                            }
                        }
                    }
                    Op::Binary { op, left, right } => {
                        self.load_value("x9", left)?;
                        self.load_value("x10", right)?;
                        match op {
                            BinaryOp::Add => self.emit("add x9, x9, x10")?,
                            BinaryOp::Subtract => self.emit("sub x9, x9, x10")?,
                            BinaryOp::Multiply => self.emit("mul x9, x9, x10")?,
                            BinaryOp::Divide | BinaryOp::Remainder => {
                                self.emit(format!("cbnz x10, Ldiv_ok{}", inst.id.0))?;
                                self.immediate("x0", line as u64)?;
                                self.immediate("x1", column as u64)?;
                                self.emit("bl _clab_div_zero")?;
                                self.raw(&format!("Ldiv_ok{}:", inst.id.0));
                                if op == BinaryOp::Divide {
                                    self.emit("sdiv x9, x9, x10")?;
                                } else {
                                    self.emit("sdiv x11, x9, x10")?;
                                    self.emit("msub x9, x11, x10, x9")?;
                                }
                            }
                            BinaryOp::Equal
                            | BinaryOp::NotEqual
                            | BinaryOp::Less
                            | BinaryOp::LessEqual
                            | BinaryOp::Greater
                            | BinaryOp::GreaterEqual => {
                                self.emit("cmp x9, x10")?;
                                let condition = match op {
                                    BinaryOp::Equal => "eq",
                                    BinaryOp::NotEqual => "ne",
                                    BinaryOp::Less => "lt",
                                    BinaryOp::LessEqual => "le",
                                    BinaryOp::Greater => "gt",
                                    BinaryOp::GreaterEqual => "ge",
                                    _ => unreachable!("comparison operator was matched"),
                                };
                                self.emit(format!("cset x9, {condition}"))?;
                            }
                            BinaryOp::And | BinaryOp::Or => {
                                return Err(Diagnostic::new(
                                    Phase::Codegen,
                                    inst.span,
                                    "logical operators must be lowered to short-circuit control flow",
                                ));
                            }
                        }
                    }
                    Op::Print(value) => {
                        self.load_value("x0", value)?;
                        self.emit(if value_types[value.0] == Type::Bool {
                            "bl _clab_print_bool"
                        } else {
                            "bl _clab_print_int"
                        })?;
                    }
                }
                if let Some(result) = inst.result {
                    self.store_value("x9", result)?;
                }
            }
            self.origin = None;
            self.span = Some(block.span);
            match &block.terminator {
                Some(Terminator::Jump(target)) => self.emit(format!("b Lbb{}", target.0))?,
                Some(Terminator::Branch { condition, yes, no }) => {
                    self.load_value("x9", *condition)?;
                    self.emit(format!("cbnz x9, Lbb{}", yes.0))?;
                    self.emit(format!("b Lbb{}", no.0))?;
                }
                Some(Terminator::Return) => self.emit("b Lclab_exit")?,
                None => {
                    return Err(Diagnostic::new(
                        Phase::Codegen,
                        block.span,
                        "basic block is missing a terminator",
                    ));
                }
            }
        }
        self.span = None;
        self.origin = None;
        self.raw("Lclab_exit:");
        self.emit("mov w0, #0")?;
        self.frame_adjust("add")?;
        self.emit("ldp x29, x30, [sp], #16")?;
        self.emit("ret")?;
        self.raw(".subsections_via_symbols");
        Ok(())
    }
}

/// Fixed-signature helpers keep Darwin's variadic calling convention in C.
pub const RUNTIME_C: &str = r#"#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
void clab_print_int(int64_t value) { printf("%lld\n", (long long)value); fflush(stdout); }
void clab_print_bool(uint64_t value) { puts(value ? "true" : "false"); fflush(stdout); }
_Noreturn void clab_div_zero(uint64_t line, uint64_t column) {
    fflush(stdout);
    fprintf(stderr, "runtime error at %llu:%llu: division by zero\n", (unsigned long long)line, (unsigned long long)column);
    exit(1);
}
"#;
