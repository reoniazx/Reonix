//! Conservative syntax check for a directly bound temporary collection.
//! An unrecognized use anywhere in the function (including shadowing) vetoes
//! the refinement. This does not attempt to prove ownership or resolve types.
use super::*;
use std::collections::HashSet;

struct Uses<'s> {
    safe: &'s Summaries,
    capture: bool,
    names: HashSet<String>,
    possible_moves: HashSet<String>,
    bindings: Vec<(usize, String)>,
}

impl<'a> Visit<'a> for Uses<'_> {
    fn visit_expr_closure(&mut self, expr: &'a syn::ExprClosure) {
        let old = std::mem::replace(&mut self.capture, true);
        visit::visit_expr_closure(self, expr);
        self.capture = old;
    }
    fn visit_expr_async(&mut self, expr: &'a syn::ExprAsync) {
        let old = std::mem::replace(&mut self.capture, true);
        visit::visit_expr_async(self, expr);
        self.capture = old;
    }
    fn visit_expr_call(&mut self, call: &'a syn::ExprCall) {
        self.visit_expr(&call.func);
        for (i, arg) in call.args.iter().enumerate() {
            if !self.capture
                && let Expr::Path(p) = &*call.func
                && let Some(name) = p.path.get_ident()
                && self.safe.contains(&(name.to_string(), i))
                && matches!(arg, Expr::Path(_))
            {
                continue;
            }
            self.visit_expr(arg);
        }
    }
    fn visit_pat_ident(&mut self, pat: &'a syn::PatIdent) {
        if !self.names.insert(pat.ident.to_string()) {
            self.possible_moves.insert(pat.ident.to_string());
        }
        visit::visit_pat_ident(self, pat);
    }

    fn visit_local(&mut self, local: &'a syn::Local) {
        let pat = match &local.pat {
            syn::Pat::Type(t) => &*t.pat,
            pat => pat,
        };
        if let syn::Pat::Ident(binding) = pat
            && binding.by_ref.is_none()
            && binding.subpat.is_none()
            && let Some(init) = &local.init
            && let Expr::MethodCall(call) = &*init.expr
            && (call.method == "collect" || call.method == "to_vec")
        {
            self.bindings.push((
                call.method.span().byte_range().start,
                binding.ident.to_string(),
            ));
        }
        visit::visit_local(self, local);
    }

    fn visit_expr_method_call(&mut self, call: &'a syn::ExprMethodCall) {
        if !self.capture
            && matches!(
                call.method.to_string().as_str(),
                "len" | "get" | "is_empty" | "iter" | "first" | "last" | "as_slice" | "capacity"
            )
            && matches!(&*call.receiver, Expr::Path(_))
        {
            for arg in &call.args {
                self.visit_expr(arg);
            }
            return;
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_reference(&mut self, reference: &'a syn::ExprReference) {
        if !self.capture
            && reference.mutability.is_none()
            && matches!(&*reference.expr, Expr::Path(_))
        {
            return;
        }
        visit::visit_expr_reference(self, reference);
    }

    fn visit_expr_path(&mut self, p: &'a syn::ExprPath) {
        if let Some(name) = p.path.get_ident() {
            self.possible_moves.insert(name.to_string());
        }
        visit::visit_expr_path(self, p);
    }

    fn visit_macro(&mut self, m: &'a syn::Macro) {
        // String literals and comments are not expressions that move a binding.
        let mut stack = vec![m.tokens.clone()];
        while let Some(tokens) = stack.pop() {
            for token in tokens {
                match token {
                    proc_macro2::TokenTree::Group(g) => stack.push(g.stream()),
                    proc_macro2::TokenTree::Ident(id) => {
                        self.possible_moves.insert(id.to_string());
                    }
                    _ => {}
                }
            }
        }
    }
}

pub(crate) type Summaries = HashSet<(String, usize)>;

fn inspect<'s>(block: &syn::Block, safe: &'s Summaries) -> Uses<'s> {
    let mut uses = Uses {
        safe,
        capture: false,
        names: HashSet::new(),
        possible_moves: HashSet::new(),
        bindings: vec![],
    };
    uses.visit_block(block);
    uses
}

// Resolve only unique top-level names. Unknown calls, cycles and values
// forwarded to storage stay pessimistic. Bound the work on generated code.
pub(crate) fn summaries(file: &syn::File) -> Summaries {
    #[derive(Default)]
    struct Shadows(HashSet<String>, HashSet<String>);
    impl<'a> Visit<'a> for Shadows {
        fn visit_pat_ident(&mut self, p: &'a syn::PatIdent) {
            self.0.insert(p.ident.to_string());
            visit::visit_pat_ident(self, p);
        }
        fn visit_item_fn(&mut self, f: &'a syn::ItemFn) {
            if !self.1.insert(f.sig.ident.to_string()) {
                self.0.insert(f.sig.ident.to_string());
            }
            visit::visit_item_fn(self, f);
        }
    }
    let mut shadow = Shadows::default();
    shadow.visit_file(file);
    let mut safe = HashSet::new();
    for _ in 0..16 {
        let before = safe.len();
        for item in &file.items {
            let syn::Item::Fn(f) = item else { continue };
            let name = f.sig.ident.to_string();
            if shadow.0.contains(&name) || f.sig.asyncness.is_some() || f.sig.inputs.is_empty() {
                continue;
            }
            let uses = inspect(&f.block, &safe);
            let mut found = vec![];
            for (i, arg) in f.sig.inputs.iter().enumerate() {
                if let syn::FnArg::Typed(arg) = arg
                    && let syn::Pat::Ident(p) = &*arg.pat
                    && p.subpat.is_none()
                    && p.by_ref.is_none()
                    && !uses.names.contains(&p.ident.to_string())
                    && !uses.possible_moves.contains(&p.ident.to_string())
                {
                    found.push((name.clone(), i));
                }
            }
            safe.extend(found);
        }
        if before == safe.len() {
            break;
        }
    }
    safe
}

#[test]
fn closures_cycles_and_shadowed_callees_stay_unknown() {
    let file = syn::parse_file(
        "fn capture(x:Vec<u8>)->impl Fn()->usize{move ||x.len()}
    fn cycle(x:Vec<u8>){cycle(x)}
    fn read(x:Vec<u8>)->usize{x.len()}
    fn other(read:fn(Vec<u8>),b:Vec<u8>){read(b)}",
    )
    .unwrap();
    assert!(summaries(&file).is_empty());
}

#[test]
fn calls_follow_consumed_arguments_but_not_returned_values() {
    let rows = rust_scopes(
        "fn work(xs:&[Vec<u8>]){for x in xs {let b=x.to_vec(); pass(1,b);}}
    fn retained(xs:&[Vec<u8>]){for x in xs {let b=x.to_vec(); out.push(save(b));}}
    fn pass(n:usize, v:Vec<u8>)->usize{count(v)+n}
    fn count(z:Vec<u8>)->usize{z.len()}
    fn save(z:Vec<u8>)->Vec<u8>{z}",
    )
    .unwrap();
    assert_eq!(rows[0].space_rank(), Some((1, 0)));
    assert_eq!(rows[1].space_rank(), Some((2, 0)));
}

pub(super) fn local_sites(block: &syn::Block, safe: &Summaries) -> HashSet<usize> {
    let uses = inspect(block, safe);
    uses.bindings
        .into_iter()
        .filter_map(|(start, name)| (!uses.possible_moves.contains(&name)).then_some(start))
        .collect()
}

#[test]
fn temporary_and_escaping_materializations_differ() {
    let scopes = rust_scopes(
        "fn temp(xs: &[Vec<u8>]){for x in xs {let buf = x.to_vec(); let n=buf.len();}}
        fn retained(xs: &[Vec<u8>]){for x in xs {let buf = x.to_vec(); out.push(buf);}}
        fn opaque(xs: &[Vec<u8>]){for x in xs {let buf = x.to_vec(); save!(buf);}}",
    )
    .unwrap();
    assert_eq!(scopes[0].space_rank(), Some((1, 0)));
    assert_eq!(scopes[0].space_traffic().as_deref(), Some("O(n²)"));
    for s in &scopes[1..3] {
        assert_eq!(s.space_rank(), Some((2, 0)));
    }
}

// A pass over disjoint chunks visits at most the original slice length in total.
// Restrict this to direct for statements and stop at possible shadowing.
pub(super) fn chunk_passes(outer: &syn::ExprForLoop) -> Vec<usize> {
    let (syn::Pat::Ident(name), Expr::MethodCall(chunks)) = (&*outer.pat, &*outer.expr) else {
        return vec![];
    };
    if !matches!(
        chunks.method.to_string().as_str(),
        "chunks" | "chunks_mut" | "chunks_exact" | "chunks_exact_mut"
    ) {
        return vec![];
    }
    #[derive(Default)]
    struct Names(HashSet<String>);
    impl<'a> Visit<'a> for Names {
        fn visit_pat_ident(&mut self, p: &'a syn::PatIdent) {
            self.0.insert(p.ident.to_string());
            visit::visit_pat_ident(self, p);
        }
    }
    let mut sites = vec![];
    for stmt in &outer.body.stmts {
        match stmt {
            syn::Stmt::Local(l) => {
                let mut names = Names::default();
                names.visit_pat(&l.pat);
                if names.0.contains(&name.ident.to_string()) {
                    break;
                }
            }
            syn::Stmt::Expr(Expr::ForLoop(inner), _) => {
                let mut iter = &*inner.expr;
                if let Expr::MethodCall(zip) = iter
                    && zip.method == "zip"
                {
                    iter = &zip.receiver;
                }
                if let Expr::MethodCall(call) = iter
                    && matches!(
                        call.method.to_string().as_str(),
                        "iter" | "iter_mut" | "into_iter"
                    )
                {
                    iter = &call.receiver;
                }
                if let Expr::Path(path) = iter
                    && path.path.is_ident(&name.ident)
                {
                    sites.push(inner.for_token.span.byte_range().start);
                }
            }
            syn::Stmt::Macro(_) => break,
            _ => {}
        }
    }
    sites
}

#[test]
fn chunk_totals_do_not_multiply_but_cartesian_loops_do() {
    let rows = rust_scopes(
        "fn pass(xs:&[u8]){for part in xs.chunks(k){let other: Vec<_> = get(); let Some(ys)=get() else{return}; for x in part.iter().zip(ys){out.push(x);}}}
        fn cross(xs:&[u8]){for part in xs.chunks(k){for x in xs {out.push(x);}}}
        fn shadow(xs:&[u8]){for part in xs.chunks(k){let part=xs;for x in part {out.push(x);}}}",
    )
    .unwrap();
    assert_eq!(rows[0].space_rank(), Some((1, 0)));
    assert_eq!(rows[0].complexity(), "O(n)");
    assert_eq!(rows[1].space_rank(), Some((2, 0)));
    assert_eq!(rows[2].space_rank(), Some((2, 0)));
}
