use super::*;
use syn::{Token, parse::ParseStream};
impl Inventory {
    pub(super) fn vector(&mut self, m: &syn::Macro) -> bool {
        if !m.path.segments.last().is_some_and(|s| s.ident == "vec") {
            return false;
        }
        let Ok((items, count)) = m.parse_body_with(|input: ParseStream<'_>| {
            let mut items = vec![];
            while !input.is_empty() {
                items.push(input.parse::<Expr>()?);
                if items.len() == 1 && input.peek(Token![;]) {
                    input.parse::<Token![;]>()?;
                    return Ok((items, Some(input.parse::<Expr>()?)));
                }
                if !input.is_empty() {
                    input.parse::<Token![,]>()?;
                }
            }
            Ok((items, None))
        }) else {
            return false;
        };
        let line = m.span().start().line;
        let pos = m.span().byte_range().start;
        let size = match &count {
            Some(e) if self.iteration.integer(e).is_some() => Some(Growth::FIXED),
            Some(e @ (Expr::Path(_) | Expr::Field(_) | Expr::Binary(_))) => {
                growth::product(&e.span().source_text().unwrap_or_default()).0
            }
            Some(Expr::MethodCall(c)) if c.method == "len" => Some(Growth::LINEAR),
            Some(_) => None,
            None => Some(Growth::FIXED),
        };
        let size = size.filter(|_| !self.unknown_bound);
        let work = self.current.account(
            self.growth,
            (
                size,
                if size.is_some() {
                    "assume standard vec! · unit clone cost"
                } else {
                    "vec! · unknown repeat count or loop bound"
                },
            ),
            line,
            "vector initialization".into(),
        );
        let local = self.local_sites.contains(&pos);
        let traffic = size.map(|_| work);
        self.current.keep_storage(
            "vec!",
            line,
            if local || self.destinations.contains_key(&pos) {
                size
            } else {
                traffic
            },
            traffic,
            local,
            false,
        );
        self.storage_evidence(pos, line, local);
        for e in items.iter().chain(&count) {
            self.visit_expr(e);
        }
        true
    }
    pub(super) fn storage_evidence(&mut self, pos: usize, line: usize, local: bool) {
        let reason = self.destinations.get(&pos).copied().unwrap_or(if local {
            "temporary"
        } else {
            "possibly retained"
        });
        self.current.note(
            line,
            format!("{reason} · actual allocation count unknown"),
            true,
        );
    }
}
