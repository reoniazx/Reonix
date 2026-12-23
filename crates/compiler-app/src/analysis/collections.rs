//! Costs assume unit comparisons, hashing, moves and drops.
use super::*;
pub(super) fn type_name(ty: &syn::Type) -> Option<String> {
    match ty {
        syn::Type::Reference(r) => type_name(&r.elem),
        syn::Type::TraitObject(t) => t.bounds.iter().find_map(|b| match b {
            syn::TypeParamBound::Trait(t) => Some(t.path.segments.last()?.ident.to_string()),
            _ => None,
        }),
        syn::Type::Path(p) => Some(p.path.segments.last()?.ident.to_string()),
        _ => None,
    }
}
pub(super) fn constructor(e: &Expr) -> Option<String> {
    if let Expr::Call(c) = e
        && let Expr::Path(p) = &*c.func
    {
        let mut parts = p.path.segments.iter().rev();
        if matches!(
            parts.next()?.ident.to_string().as_str(),
            "new" | "from" | "default" | "with_capacity"
        ) {
            return Some(parts.next()?.ident.to_string());
        }
    }
    if matches!(e,Expr::Macro(m) if m.mac.path.is_ident("vec")) {
        return Some("Vec".into());
    }
    None
}
impl Inventory {
    pub(super) fn collection(&mut self, c: &syn::ExprMethodCall, name: &str) -> bool {
        let Some(kind) = self.receiver_type(&c.receiver) else {
            return false;
        };
        let (factor, case) = match (kind.as_str(), name) {
            ("Vec" | "VecDeque", "push" | "push_back" | "push_front") => {
                (Growth::FIXED, "average/amortized O(1), worst O(n) resize")
            }
            ("Vec" | "VecDeque", "pop" | "pop_front" | "pop_back" | "get" | "swap_remove") => {
                (Growth::FIXED, "average/amortized/worst O(1)")
            }
            ("Vec" | "VecDeque", "contains" | "insert" | "remove")
            | ("Vec" | "VecDeque" | "HashSet" | "HashMap" | "BinaryHeap", "clear" | "retain") => (
                Growth::LINEAR,
                "average/amortized/worst O(n) · assume capacity scales with n",
            ),
            ("BinaryHeap", "push") => (
                Growth::LOG,
                "average O(1) random order, amortized O(log n) arbitrary order, worst O(n) resize",
            ),
            ("BinaryHeap", "pop") => (Growth::LOG, "average/amortized/worst O(log n)"),
            ("BinaryHeap", "peek") => (Growth::FIXED, "average/amortized/worst O(1)"),
            (
                "HashMap" | "HashSet",
                "get" | "get_mut" | "contains_key" | "contains" | "insert" | "remove" | "entry",
            ) => (
                Growth::FIXED,
                "average/amortized O(1) uniform hash, worst O(n) collisions or resize",
            ),
            _ => return false,
        };
        let line = c.method.span().start().line;
        let s = &mut self.current;
        s.calls += 1;
        s.callees.push(name.into());
        s.record_space(name, (!self.unknown_bound).then_some(self.growth), line);
        s.account(
            self.growth,
            ((!self.unknown_bound).then_some(factor), case),
            line,
            format!("assume {kind}::{name}"),
        );
        true
    }
    pub(super) fn receiver_type(&self, e: &Expr) -> Option<String> {
        if let Expr::Path(p) = e {
            self.types.get(&p.path.get_ident()?.to_string()).cloned()
        } else {
            constructor(e)
        }
    }
}
