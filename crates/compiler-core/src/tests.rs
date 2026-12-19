use super::*;
use crate::{
    ir::{Op, Terminator, Value},
    trace::*,
};
use std::collections::BTreeMap;

fn evaluate(program: &ir::Program) -> Result<String, String> {
    let mut values = BTreeMap::new();
    let mut slots = BTreeMap::new();
    let mut current = BlockId(0);
    let mut output = String::new();
    for _ in 0..100_000 {
        let block = &program.blocks[current.0];
        for inst in &block.instructions {
            let value = match inst.op {
                Op::Const(v) => Some(v),
                Op::Load(slot) => Some(slots[&slot]),
                Op::Store { slot, value } => {
                    slots.insert(slot, values[&value]);
                    None
                }
                Op::Unary { op, operand } => {
                    Some(ir::unary(op, values[&operand]).expect("typed unary operation"))
                }
                Op::Binary { op, left, right } => Some(
                    ir::binary(op, values[&left], values[&right])
                        .ok_or_else(|| "division by zero".to_string())?,
                ),
                Op::Print(value) => {
                    output.push_str(&format!("{}\n", values[&value]));
                    None
                }
            };
            if let Some(id) = inst.result {
                values.insert(id, value.expect("value-producing instruction"));
            }
        }
        current = match block.terminator.as_ref().expect("terminated block") {
            Terminator::Return => return Ok(output),
            Terminator::Jump(v) => *v,
            Terminator::Branch { condition, yes, no } => match values[condition] {
                Value::Bool(true) => *yes,
                Value::Bool(false) => *no,
                _ => panic!("branch condition must be boolean"),
            },
        };
    }
    Err("execution limit".into())
}
fn checked(source: &str) -> CompilationReport {
    let report = compile(source, &CompileOptions::default());
    assert!(report.succeeded(), "{:?}", report.diagnostics);
    report
}
fn outputs(source: &str, expected: &str) {
    let report = checked(source);
    assert_eq!(
        evaluate(report.ir.as_ref().expect("IR")).expect("reference execution"),
        expected
    );
    assert_eq!(
        evaluate(report.optimized.as_ref().expect("optimized IR")).expect("optimized execution"),
        expected
    );
}

#[test]
fn factorial() {
    outputs(FACTORIAL, "120\n");
}
#[test]
fn precedence_and_boolean_logic() {
    outputs(
        "print(2 + 3 * 4); print((2 + 3) * 4); print(!false && 4 >= 3 || false); print(-7 / 3); print(-7 % 3);",
        "14\n20\ntrue\n-2\n-1\n",
    );
}
#[test]
fn wrap_and_boundaries() {
    outputs(
        "print(9223372036854775807 + 1); print(-9223372036854775808 / -1); print(-9223372036854775808 % -1); print(-(-9223372036854775808));",
        "-9223372036854775808\n-9223372036854775808\n0\n-9223372036854775808\n",
    );
}
#[test]
fn scopes_and_branches() {
    outputs(
        "let a = 7; { let a = a + 1; print(a); } if (a == 7) { print(a); } else { print(0); }",
        "8\n7\n",
    );
}
#[test]
fn nested_loops_and_mutation() {
    outputs(
        "let i = 0; let sum = 0; while (i < 3) { let j = 0; while (j < 4) { sum = sum + i + j; j = j + 1; } i = i + 1; } print(sum);",
        "30\n",
    );
}
#[test]
fn short_circuit_does_not_trap() {
    outputs(
        "print(false && (1 / 0 > 0)); print(true || (1 / 0 > 0)); if (false) { print(4 / 0); } print(9);",
        "false\ntrue\n9\n",
    );
}
#[test]
fn optimization_preserves_traps() {
    let report = checked("let value = 1 / 0; print(4);");
    assert_eq!(
        evaluate(report.ir.as_ref().expect("IR")),
        Err("division by zero".into())
    );
    assert_eq!(
        evaluate(report.optimized.as_ref().expect("IR")),
        Err("division by zero".into())
    );
}
#[test]
fn optimization_rewrites_real_ir() {
    let report = checked("print(2 + 3 * 4); if (false) { print(99); }");
    assert!(
        report
            .trace
            .events
            .iter()
            .any(|e| e.operation == "Fold constant")
    );
    assert!(
        report
            .trace
            .events
            .iter()
            .any(|e| e.operation == "Remove unreachable block")
    );
    assert!(
        report
            .optimized
            .as_ref()
            .expect("IR")
            .text()
            .contains("const 14")
    );
}
#[test]
fn diagnostics_retain_partial_trace() {
    for (source, message) in [
        ("let a = 1; a = true;", "expected int"),
        ("print(missing);", "undefined variable"),
        ("let x = 1; let x = 2;", "already declared"),
        ("while (1) {}", "expected bool"),
        ("let x = ;", "expected an expression"),
        ("let x = 1", "expected ;"),
        ("/* test", "unterminated"),
        ("print(9223372036854775808);", "exceeds i64"),
    ] {
        let r = compile(source, &CompileOptions::default());
        assert!(!r.succeeded(), "{source}");
        assert!(
            r.diagnostics[0].message.contains(message),
            "{:?}",
            r.diagnostics
        );
        assert!(!r.trace.events.is_empty());
        assert!(r.assembly.is_none());
    }
}
#[test]
fn utf8_comments_and_offsets() {
    let r = checked("// 中文 🦀\nlet a = 3; print(a);");
    let token = r
        .tokens
        .iter()
        .find(|t| matches!(t.kind, lexer::TokenKind::Let))
        .expect("let");
    assert_eq!(&r.source[token.span.range()], "let");
    assert_eq!(line_column(&r.source, token.span.start), (2, 1));
    let bad = compile("let café = 2;", &CompileOptions::default());
    assert!(bad.diagnostics[0].message.contains("unexpected character"));
}
#[test]
fn replay_checkpoints_and_determinism() {
    let a = checked(FACTORIAL);
    let b = checked(FACTORIAL);
    assert_eq!(a.trace.events, b.trace.events);
    let mut state = trace::VisualState::default();
    for (i, event) in a.trace.events.iter().enumerate() {
        state.apply(event);
        if let Some(Change::Put(item)) = event.changes.last() {
            assert!(std::sync::Arc::ptr_eq(item, &state.items[&item.id]));
        }
        if i % 31 == 0 || i + 1 == a.trace.events.len() {
            assert_eq!(state, a.trace.state_at(i + 1));
        }
    }
    assert!(a.trace.state_at(0).items.is_empty());
}
#[test]
fn budgets_and_cancellation() {
    let r = compile(
        FACTORIAL,
        &CompileOptions {
            trace_limit: 20,
            ..CompileOptions::default()
        },
    );
    assert_eq!(r.trace.events.len(), 20);
    assert!(r.diagnostics[0].message.contains("trace limit"));
    let cancel = Cancellation::default();
    cancel.cancel();
    let r = compile(
        FACTORIAL,
        &CompileOptions {
            cancellation: cancel,
            ..CompileOptions::default()
        },
    );
    assert_eq!(r.status, CompilationStatus::Cancelled);
    let r = compile(&" ".repeat(65_537), &CompileOptions::default());
    assert!(r.diagnostics[0].message.contains("64 KiB"));
}
#[test]
fn nesting_fails_with_diagnostic() {
    let source = format!("print({}1{});", "(".repeat(260), ")".repeat(260));
    let r = compile(&source, &CompileOptions::default());
    assert!(r.diagnostics[0].message.contains("nesting"));
}
#[test]
fn disabled_optimization_is_identical() {
    let r = compile(
        FACTORIAL,
        &CompileOptions {
            optimization: Optimization::None,
            ..CompileOptions::default()
        },
    );
    assert!(r.succeeded());
    assert_eq!(
        r.ir.as_ref().expect("IR").text(),
        r.optimized.as_ref().expect("IR").text()
    );
}
#[test]
fn empty_program_generates_native_main() {
    let r = checked("");
    let asm = r.assembly.expect("assembly");
    assert!(asm.text.contains("_main:"));
    assert!(asm.text.contains("ret"));
    assert_eq!(asm.frame_size % 16, 0);
}
