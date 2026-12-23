//! Syntax-only Rust iterator model. Charge the pass at the consumer and
//! multiply callback bodies by that pass, without multiplying lazy adapters.
use super::*;
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};
use syn::{ExprMethodCall, Stmt, Type};

#[derive(Default, Clone)]
pub(super) struct Iteration {
    constants: HashMap<String, i128>,
    stored: HashMap<String, Deferred>,
    replay: Vec<Rc<Expr>>,
    starts: HashMap<usize, (String, i128)>,
    arrays: Vec<(syn::Ident, usize)>,
    adapters: HashSet<usize>,
    callbacks: HashMap<usize, Growth>,
    reuse: HashSet<usize>,
}

#[derive(Clone)]
struct Deferred {
    pass: Pass,
    expressions: Vec<Rc<Expr>>,
}

impl Iteration {
    pub(super) fn forget(&mut self, id: &str) {
        self.stored.remove(id);
    }
    pub(super) fn start(&self, pos: usize) -> Option<&(String, i128)> {
        self.starts.get(&pos)
    }
    pub(super) fn integer(&self, e: &Expr) -> Option<i128> {
        match e {
            Expr::Path(p) => self
                .constants
                .get(&p.path.get_ident()?.to_string())
                .copied(),
            Expr::Binary(b) => {
                let x = self.integer(&b.left)?;
                let y = self.integer(&b.right)?;
                match b.op {
                    syn::BinOp::Add(_) => x.checked_add(y),
                    syn::BinOp::Sub(_) => x.checked_sub(y),
                    syn::BinOp::Mul(_) => x.checked_mul(y),
                    syn::BinOp::Div(_) => x.checked_div(y),
                    syn::BinOp::Rem(_) => x.checked_rem(y),
                    _ => None,
                }
            }
            Expr::Lit(l) => {
                if let syn::Lit::Int(i) = &l.lit {
                    i.base10_parse().ok()
                } else {
                    None
                }
            }
            Expr::Unary(u) if matches!(u.op, syn::UnOp::Neg(_)) => {
                self.integer(&u.expr)?.checked_neg()
            }
            Expr::Paren(p) => self.integer(&p.expr),
            _ => None,
        }
    }
    pub(super) fn items<'a>(&mut self, items: impl Iterator<Item = &'a syn::Item> + Clone) {
        for item in items.clone() {
            if let syn::Item::Const(c) = item
                && let Some(n) = self.integer(&c.expr)
            {
                self.constants.insert(c.ident.to_string(), n);
            }
        }
        for item in items {
            let (id, t) = match item {
                syn::Item::Static(s) => (&s.ident, &s.ty),
                syn::Item::Const(c) => (&c.ident, &c.ty),
                _ => continue,
            };
            if let Some(n) = self.array_len(t) {
                self.arrays.push((id.clone(), n));
            }
        }
    }
    fn array_len(&self, ty: &Type) -> Option<usize> {
        let array = match ty {
            Type::Path(p) => {
                let seg = p.path.segments.last()?;
                if seg.ident != "LazyLock" {
                    return None;
                }
                let syn::PathArguments::AngleBracketed(args) = &seg.arguments else {
                    return None;
                };
                let syn::GenericArgument::Type(t) = args.args.first()? else {
                    return None;
                };
                t
            }
            t => t,
        };
        let Type::Array(a) = array else { return None };
        self.integer(&a.len)?.try_into().ok()
    }
}
fn statement_call(stmt: &Stmt) -> Option<&ExprMethodCall> {
    match stmt {
        Stmt::Expr(Expr::MethodCall(c), _) => Some(c),
        _ => None,
    }
}

fn buffer(e: &Expr) -> Option<&syn::Ident> {
    match e {
        Expr::Path(p) => p.path.get_ident(),
        Expr::Field(f) if matches!(&*f.base, Expr::Path(p) if p.path.is_ident("self")) => {
            match &f.member {
                syn::Member::Named(id) => Some(id),
                _ => None,
            }
        }
        _ => None,
    }
}

impl Iteration {
    pub(super) fn enter(&mut self, block: &syn::Block) {
        self.items(
            block
                .stmts
                .iter()
                .filter_map(|s| if let Stmt::Item(i) = s { Some(i) } else { None }),
        );
        for (idx, stmt) in block.stmts.iter().enumerate() {
            if let Stmt::Local(l) = stmt
                && let syn::Pat::Ident(p) = &l.pat
                && let Some(init) = &l.init
                && let Some(start) = self.integer(&init.expr)
                && let Some(Stmt::Expr(e @ (Expr::While(_) | Expr::Loop(_)), _)) =
                    block.stmts.get(idx + 1)
            {
                self.starts
                    .insert(e.span().byte_range().start, (p.ident.to_string(), start));
            }
            let Some(clear) = statement_call(stmt) else {
                continue;
            };
            if clear.method != "clear"
                || !clear.args.is_empty()
                || buffer(&clear.receiver).is_none()
            {
                continue;
            }
            let receiver = clear.receiver.span().source_text();
            for next in &block.stmts[idx + 1..] {
                if let Some(extend) = statement_call(next)
                    && extend.method == "extend"
                    && receiver == extend.receiver.span().source_text()
                {
                    self.reuse.insert(extend.method.span().byte_range().start);
                }
                // Permit independent scalar bindings or a lazy iterator between operations.
                let independent = match next {
                    Stmt::Local(l)
                        if let syn::Pat::Ident(p) = &l.pat
                            && Some(&p.ident) != buffer(&clear.receiver)
                            && let Some(i) = &l.init =>
                    {
                        match &*i.expr {
                            Expr::Lit(_) => true,
                            Expr::MethodCall(c)
                                if c.method == "iter"
                                    && c.args.is_empty()
                                    && matches!(&*c.receiver, Expr::Path(_) | Expr::Field(_)) =>
                            {
                                c.receiver.span().source_text() != receiver
                            }
                            _ => false,
                        }
                    }
                    _ => false,
                };
                if !independent {
                    break;
                }
            }
        }
    }
    fn length(&self, e: &Expr) -> Option<usize> {
        match e {
            Expr::Range(r) => {
                let start = self.integer(r.start.as_deref()?)?;
                let end = self.integer(r.end.as_deref()?)?;
                let inclusive = matches!(r.limits, syn::RangeLimits::Closed(_));
                end.checked_sub(start)?
                    .checked_add(i128::from(inclusive))?
                    .max(0)
                    .try_into()
                    .ok()
            }
            Expr::Array(a) => Some(a.elems.len()),
            Expr::Path(p) => {
                let id = p.path.get_ident()?;
                self.arrays
                    .iter()
                    .rev()
                    .find(|(name, _)| name == id)
                    .map(|(_, n)| *n)
            }
            Expr::Reference(r) => self.length(&r.expr),
            Expr::Paren(p) => self.length(&p.expr),
            _ => None,
        }
    }

    fn callback(&mut self, call: &ExprMethodCall, factor: Growth) {
        for arg in &call.args {
            if let Expr::Closure(c) = arg {
                self.callbacks.insert(c.span().byte_range().start, factor);
            }
        }
    }

    fn chain(&mut self, e: &Expr) -> Option<Pass> {
        match e {
            Expr::Paren(p) => self.chain(&p.expr),
            Expr::Reference(r) => self.chain(&r.expr),
            Expr::Path(p) => {
                let key = p.path.get_ident()?.to_string();
                if let Some(saved) = self.stored.get(&key) {
                    self.replay.extend(saved.expressions.iter().cloned());
                    Some(saved.pass)
                } else {
                    self.length(e).map(|n| Pass::new(Some(n)))
                }
            }
            Expr::Array(_) => Some(Pass::new(self.length(e))),
            Expr::Range(r) if r.end.is_some() => {
                let mut pass = Pass::new(self.length(e));
                if pass.length.is_none() {
                    let g = growth::product(&r.end.as_ref()?.span().source_text()?)
                        .0?
                        .max(Growth::LINEAR);
                    pass.work = g;
                    pass.output = g;
                }
                Some(pass)
            }
            Expr::MethodCall(c) => {
                let method = c.method.to_string();
                if matches!(
                    method.as_str(),
                    "iter" | "iter_mut" | "into_iter" | "bytes" | "chars" | "lines"
                ) && c.args.is_empty()
                {
                    return Some(Pass::new(self.length(&c.receiver)));
                }
                if matches!(method.as_str(), "take" | "zip" | "chain" | "flat_map")
                    && c.args.len() != 1
                {
                    return None;
                }
                if method == "take"
                    && matches!(&*c.receiver,Expr::Paren(p) if matches!(&*p.expr,Expr::Range(r) if r.end.is_none()))
                {
                    self.adapters.insert(c.method.span().byte_range().start);
                    return Some(Pass::new(
                        self.integer(c.args.first()?)
                            .and_then(|v| v.try_into().ok()),
                    ));
                }
                let mut pass = self.chain(&c.receiver)?;
                let before = pass.output;
                match method.as_str() {
                    "filter" | "filter_map" => {
                        pass.sparse = true;
                        pass.length = None;
                    }
                    "map" | "enumerate" | "rev" | "copied" | "cloned" => {}
                    "take" | "zip" | "chain" => {
                        let arg = c.args.first()?;
                        let other = if method == "take" {
                            Pass::new(self.integer(arg).and_then(|v| v.try_into().ok()))
                        } else {
                            self.chain(arg).or_else(|| {
                                matches!(arg, Expr::Path(_) | Expr::Reference(_))
                                    .then(|| Pass::new(None))
                            })?
                        };
                        if method == "chain" {
                            pass.output = pass.output.max(other.output);
                            pass.work = pass.work.max(other.work);
                            pass.length = pass
                                .length
                                .zip(other.length)
                                .and_then(|(x, y)| x.checked_add(y));
                        } else {
                            pass.output = pass.output.min(other.output);
                            if !pass.sparse {
                                pass.work = pass.output;
                                // A finite consumer caps upstream maps until a filter or
                                // flattening adapter makes the number of pulls uncertain.
                                let mut upstream = &*c.receiver;
                                while let Expr::MethodCall(adapter) = upstream {
                                    if adapter.method == "map" {
                                        self.callback(adapter, pass.output);
                                    }
                                    upstream = &adapter.receiver;
                                }
                            }
                            if other.sparse {
                                pass.work = pass.work.max(other.work);
                            }
                            pass.length = pass.length.zip(other.length).map(|(x, y)| x.min(y));
                        }
                        pass.sparse |= other.sparse;
                    }
                    "flat_map" => {
                        let Expr::Closure(cb) = c.args.first()? else {
                            return None;
                        };
                        let inner = self.chain(&cb.body)?;
                        pass.work = pass.work.max(before.nested(inner.work));
                        pass.output = before.nested(inner.output);
                        pass.sparse = true;
                        pass.length = pass
                            .length
                            .zip(inner.length)
                            .and_then(|(x, y)| x.checked_mul(y));
                    }
                    _ => return None,
                }
                self.adapters.insert(c.method.span().byte_range().start);
                self.callback(c, before);
                Some(pass)
            }
            _ => None,
        }
    }
}
#[derive(Clone, Copy)]
struct Pass {
    work: Growth,
    output: Growth,
    length: Option<usize>,
    sparse: bool,
}
impl Pass {
    fn new(length: Option<usize>) -> Self {
        let g = if length.is_some() {
            Growth::FIXED
        } else {
            Growth::LINEAR
        };
        Self {
            work: g,
            output: g,
            length,
            sparse: false,
        }
    }
}
impl Inventory {
    pub(super) fn lazy_result(&mut self, e: &Expr) -> bool {
        if let Expr::MethodCall(c) = e
            && matches!(
                c.method.to_string().as_str(),
                "map" | "filter" | "filter_map" | "flat_map" | "zip" | "chain" | "take"
            )
            && !self
                .iteration
                .adapters
                .contains(&c.method.span().byte_range().start)
        {
            let known = self.iteration.chain(e).is_some();
            self.iteration.replay.clear();
            if known {
                self.current.note(
                    c.method.span().start().line,
                    "lazy iterator · no consumer in scope",
                    false,
                );
                return true;
            }
        }
        false
    }
    pub(super) fn defer(&mut self, id: &str, e: &Expr) -> bool {
        if matches!(e, Expr::MethodCall(_) | Expr::Range(_) | Expr::Path(_))
            && let Some(pass) = self.iteration.chain(e)
        {
            let mut expressions = std::mem::take(&mut self.iteration.replay);
            expressions.push(Rc::new(e.clone()));
            let mut seen = HashSet::new();
            expressions.retain(|e| seen.insert(e.span().byte_range().start));
            self.iteration
                .stored
                .insert(id.to_owned(), Deferred { pass, expressions });
            self.current.note(
                e.span().start().line,
                "lazy iterator · charge traversal at consumption",
                false,
            );
            return true;
        }
        self.iteration.replay.clear();
        false
    }
    fn consume(&mut self, e: &Expr) -> Option<Pass> {
        let pass = self.iteration.chain(e);
        for expr in std::mem::take(&mut self.iteration.replay) {
            self.visit_expr(&expr);
        }
        pass
    }
    pub(super) fn iterable(&mut self, e: &Expr) -> Option<(Growth, Option<usize>)> {
        let pass = self.consume(e)?;
        if pass.work > pass.output {
            self.current.account(
                self.growth,
                (
                    (!self.unknown_bound).then_some(pass.work),
                    "source may scan more items than the loop receives",
                ),
                e.span().start().line,
                format!("iterator output ≤ {}", pass.output.order()),
            );
        }
        Some((pass.output, pass.length))
    }
    pub(super) fn iterator_call(&mut self, c: &ExprMethodCall, name: &str) -> bool {
        let pos = c.method.span().byte_range().start;
        if self.iteration.adapters.contains(&pos) {
            self.current.calls += 1;
            self.current.callees.push(name.into());
            return true;
        }
        if name == self.current.name {
            return false;
        }
        let source = match name {
            "extend" if c.args.len() == 1 => &c.args[0],
            "collect" | "sum" | "count" | "product" | "fold" | "for_each" | "find" | "any"
            | "all" | "position" | "reduce" | "min" | "max" | "min_by" | "max_by"
            | "min_by_key" | "max_by_key" => &*c.receiver,
            _ => return false,
        };
        let Some(pass) = self.consume(source) else {
            return false;
        };
        let factor = pass.work;
        self.iteration.callback(c, pass.output);
        let line = c.method.span().start().line;
        let s = &mut self.current;
        s.calls += 1;
        s.callees.push(name.into());
        s.account(
            self.growth,
            (
                (!self.unknown_bound).then_some(factor),
                "assume standard iterator · closures charged separately",
            ),
            line,
            format!(
                "iterator {name} · source work {} · output ≤ {}",
                factor.order(),
                pass.output.order()
            ),
        );
        if matches!(name, "collect" | "extend") {
            let reuse = self.iteration.reuse.contains(&pos);
            let local = self.local_sites.contains(&pos);
            let traffic = (!self.unknown_bound).then_some(self.growth.nested(pass.output));
            let estimate = if reuse || local || self.destinations.contains_key(&pos) {
                Some(pass.output)
            } else {
                traffic
            };
            if reuse {
                s.note(
                    line,
                    "clear + extend · possible buffer reuse · allocation depends on capacity",
                    true,
                );
            } else if local {
                let count = traffic.map_or("Unknown".into(), Growth::order);
                s.note(
                    line,
                    format!("collect · likely temporary allocation · cumulative {count}"),
                    true,
                );
            }
            s.keep_storage(name, line, estimate, traffic, local, reuse);
        }
        true
    }

    pub(super) fn callback_factor(&self, c: &syn::ExprClosure) -> Option<Growth> {
        self.iteration
            .callbacks
            .get(&c.span().byte_range().start)
            .copied()
    }
}

// Recognize only a path/field tested against literal alternatives.
// Guards, arbitrary expressions and other macros stay opaque.
pub(super) fn simple_matches(m: &syn::Macro) -> bool {
    fn literals(e: &Expr) -> bool {
        match e {
            Expr::Lit(_) => true,
            Expr::Binary(b) if matches!(b.op, syn::BinOp::BitOr(_)) => {
                literals(&b.left) && literals(&b.right)
            }
            _ => false,
        }
    }
    m.path.is_ident("matches")
        && m.parse_body_with(|input: syn::parse::ParseStream<'_>| {
            let value: Expr = input.parse()?;
            input.parse::<syn::Token![,]>()?;
            let pattern: Expr = input.parse()?;
            Ok(buffer(&value).is_some() && literals(&pattern))
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charge_the_pass_once_and_multiply_nested_callbacks() {
        let rows=rust_scopes("
            fn peers(){ let buf: Vec<_> = xs.iter().filter(|x| valid(x)).map(|x|x.pos).collect(); buf.len(); }
            fn best(){ (0..boxes.len()).filter(|i|open(i)).min_by(|i,j|cmp(i,j)); }
            fn nested(){ xs.iter().map(|x|ys.iter().any(|y|x==y)).count(); }
            fn repeated(){ for x in xs.iter().filter(|x|ys.iter().any(|y|x==y)) {} }
            fn uncertain(){ xs.iter().flat_map(|x|x.iter()).collect(); }
            fn unbounded(){ (0..).min_by(|i,j|cmp(i,j)); }
        ").unwrap();
        assert_eq!(
            rows.iter().map(Scope::complexity).collect::<Vec<_>>(),
            ["O(n)", "O(n)", "O(n²)", "O(n²)", "O(n²)", "Unknown"]
        );
        assert_eq!(rows[0].space_rank(), Some((1, 0)));
        assert!(
            rows[0]
                .findings
                .iter()
                .any(|f| f.label.contains("temporary"))
        );
    }

    #[test]
    fn fixed_turns_and_dynamic_peers() {
        let rows=rust_scopes("
            fn before(){for a in agents {for k in -10..=10 {for p in peers {}}}}
            fn avoid(){static TURNS: std::sync::LazyLock<[Quat;21]> = init(); for t in TURNS.iter(){for p in peers {}}}
            fn dynamic(){for k in -10..=limit {for p in peers {}}}
            fn table(){(-10..=10).map(|i|turn(i)).collect::<Vec<_>>();} fn start(){for i in offset..10 {}}
        ").unwrap();
        assert_eq!(
            rows.iter().map(Scope::complexity).collect::<Vec<_>>(),
            ["O(n²)", "O(n)", "O(n²)", "O(1)", "O(n)"]
        );
        assert_eq!(rows[0].depth, 3);
        for row in &rows[..2] {
            assert!(
                row.findings
                    .iter()
                    .any(|f| f.label.contains("source size 21"))
            );
        }
        assert_eq!(rows[3].space_rank(), Some((0, 0)));
    }

    #[test]
    fn reuse_requires_adjacent_operations_on_the_same_buffer() {
        let rows=rust_scopes("
            fn step(){for tick in ticks {self.peers.clear();self.peers.extend(xs.iter().filter(|a|!a.done()).map(|a|a.pos));}}
            fn replace(){for tick in ticks {buf.clear();buf=Vec::new();buf.extend(xs.iter());}}
            fn different(){self.buf.clear();buf.extend(xs.iter());}
        ").unwrap();
        assert_eq!(rows[0].space_basis(), "possible_buffer_reuse");
        assert_eq!(rows[0].space_rank(), Some((1, 0)));
        assert_eq!(rows[0].space_traffic().as_deref(), Some("O(n²)"));
        assert_eq!(rows[1].space_rank(), Some((2, 0)));
        for row in &rows[1..] {
            assert_eq!(row.space_basis(), "assumed_retained");
        }
    }

    #[test]
    fn direct_calls_follow_loop_and_closure_costs() {
        let rows = rust_scopes(
            "
            fn step(){let group=matches!(self.mode,6|7);for a in agents {avoid(a);}}
            fn avoid(a:A){scan(a);}
            fn scan(a:A){for p in peers {}}
            fn mapped(){agents.iter().map(|a|scan(a)).count();}
            fn shadow(scan:F){scan();}
            fn first(){second();}
            fn second(){first();}
            fn guarded(){matches!(v,x if expensive(x));}
        ",
        )
        .unwrap();
        assert_eq!(
            rows.iter().map(Scope::complexity).collect::<Vec<_>>(),
            [
                "O(n²)", "O(n)", "O(n)", "O(n²)", "O(1)", "Unknown", "Unknown", "Unknown"
            ]
        );
    }
}
