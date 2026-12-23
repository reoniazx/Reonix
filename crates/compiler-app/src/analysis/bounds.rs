//! Recognize one unconditional step or a worklist drained without other access.
use super::*;
use syn::{BinOp, Block, Stmt};

#[derive(Default)]
struct Effects {
    writes: Vec<String>,
    uses: Vec<String>,
    interrupted: bool,
    refill: bool,
}
fn text(e: &Expr) -> String {
    e.span().source_text().unwrap_or_default()
}
impl<'a> Visit<'a> for Effects {
    fn visit_expr(&mut self, e: &'a Expr) {
        match e {
            Expr::Binary(b)
                if matches!(
                    b.op,
                    BinOp::AddAssign(_)
                        | BinOp::SubAssign(_)
                        | BinOp::MulAssign(_)
                        | BinOp::DivAssign(_)
                        | BinOp::RemAssign(_)
                        | BinOp::ShlAssign(_)
                        | BinOp::ShrAssign(_)
                        | BinOp::BitAndAssign(_)
                        | BinOp::BitOrAssign(_)
                        | BinOp::BitXorAssign(_)
                ) =>
            {
                self.writes.push(text(&b.left))
            }
            Expr::Assign(a) => self.writes.push(text(&a.left)),
            Expr::Reference(r) if r.mutability.is_some() => self.writes.push(text(&r.expr)),
            Expr::MethodCall(c) => {
                self.refill |= matches!(
                    c.method.to_string().as_str(),
                    "push" | "push_back" | "push_front" | "insert" | "extend" | "append"
                );
                self.writes.push(text(&c.receiver));
            }
            Expr::Continue(_) => self.interrupted = true,
            Expr::Path(_) | Expr::Field(_) => self.uses.push(text(e)),
            _ => {}
        }
        visit::visit_expr(self, e);
    }
    fn visit_pat_ident(&mut self, p: &syn::PatIdent) {
        self.writes.push(p.ident.to_string());
    }
    fn visit_macro(&mut self, _: &syn::Macro) {
        self.interrupted = true;
    }
}
fn exits(e: &Expr) -> bool {
    match e {
        Expr::Break(b) => b.label.is_none(),
        Expr::Return(_) => true,
        Expr::Block(b) => matches!(&b.block.stmts[..],[Stmt::Expr(e,_)] if exits(e)),
        _ => false,
    }
}
fn some(p: &syn::Pat) -> bool {
    matches!(p,syn::Pat::TupleStruct(t) if t.path.is_ident("Some"))
}
fn drain(expr: &Expr, effects: &Effects) -> growth::Estimate {
    if let Expr::MethodCall(m) = expr
        && matches!(
            m.method.to_string().as_str(),
            "pop" | "pop_front" | "pop_back" | "next"
        )
        && m.args.is_empty()
        && matches!(&*m.receiver, Expr::Path(_) | Expr::Field(_))
    {
        let q = text(&m.receiver);
        if effects.uses.contains(&q) || effects.writes.contains(&q) || effects.interrupted {
            return (None, "possible worklist refill or mutation");
        }
        return (
            Some(Growth::LINEAR),
            "assume finite destructive drain without refill",
        );
    }
    (None, "cannot prove iterator progress")
}
pub(super) fn estimate(e: &Expr, iteration: &iteration::Iteration) -> growth::Estimate {
    let (test, body, invert): (&Expr, &Block, bool) = match e {
        Expr::While(w) => (&w.cond, &w.body, false),
        Expr::Loop(l) => match l.body.stmts.first() {
            Some(Stmt::Expr(Expr::If(i), _))
                if i.else_branch.is_none()
                    && matches!(&i.then_branch.stmts[..],[Stmt::Expr(e,_)] if exits(e)) =>
            {
                (&i.cond, &l.body, true)
            }
            Some(Stmt::Local(local))
                if some(&local.pat)
                    && let Some(init) = &local.init
                    && init.diverge.as_ref().is_some_and(|(_, e)| exits(e)) =>
            {
                let mut effects = Effects::default();
                for s in l.body.stmts.iter().skip(1) {
                    effects.visit_stmt(s);
                }
                return drain(&init.expr, &effects);
            }
            _ => {
                let mut effects = Effects::default();
                effects.visit_block(&l.body);
                return (
                    None,
                    if effects.refill {
                        "conditional exit · possible queue refill"
                    } else {
                        "no unconditional progress to exit"
                    },
                );
            }
        },
        _ => return growth::UNKNOWN,
    };
    let mut effects = Effects::default();
    effects.visit_block(body);
    if !invert
        && let Expr::Let(l) = test
        && some(&l.pat)
    {
        return drain(&l.expr, &effects);
    }
    let unclear = (None, "cannot prove monotone progress toward a stable bound");
    let Expr::Binary(b) = test else {
        return unclear;
    };
    let lhs = text(&b.left);
    let mut bound = Effects::default();
    bound.visit_expr(&b.right);
    if effects.interrupted
        || effects.writes.iter().filter(|x| **x == lhs).count() != 1
        || bound.uses.iter().any(|v| effects.writes.contains(v))
    {
        return unclear;
    }
    let op = match (&b.op, invert) {
        (BinOp::Lt(_), false) | (BinOp::Ge(_), true) => "<",
        (BinOp::Le(_), false) | (BinOp::Gt(_), true) => "<=",
        (BinOp::Gt(_), false) | (BinOp::Le(_), true) => ">",
        (BinOp::Ge(_), false) | (BinOp::Lt(_), true) => ">=",
        _ => return unclear,
    };
    let init = iteration
        .start(e.span().byte_range().start)
        .filter(|(id, _)| id == &lhs)
        .map(|(_, n)| format!("{lhs}={n}"));
    let rhs = match &*b.right {
        e if let Some(n) = iteration.integer(e) => n.to_string(),
        Expr::Call(_) => return unclear,
        Expr::MethodCall(m) if m.method == "len" && matches!(&*m.receiver, Expr::Path(_)) => {
            "input_len".into()
        }
        Expr::MethodCall(_) => return unclear,
        _ => text(&b.right),
    };
    for stmt in &body.stmts {
        if let Stmt::Expr(update @ (Expr::Assign(_) | Expr::Binary(_)), _) = stmt {
            let result =
                growth::counter(&format!("{lhs}{op}{rhs}"), &text(update), init.as_deref());
            if result.0.is_some() {
                return result;
            }
        }
    }
    unclear
}
