//! Named tree-sitter nodes, never regex matches on comments or quoted text.
use super::Scope;
use crate::dialect::Dialect::{self, *};
use compiler_core::trace::Cancellation;
use std::collections::HashSet;
use tree_sitter::Node;

fn field<'t>(node: Node<'t>, names: &[&str]) -> Option<Node<'t>> {
    names.iter().find_map(|s| node.child_by_field_name(s))
}
fn text<'a>(node: Node<'_>, source: &'a str) -> &'a str {
    &source[node.byte_range()]
}
fn declarator(mut n: Node<'_>) -> Node<'_> {
    while let Some(inner) = field(n, &["declarator", "name", "pattern", "bound_identifier"]) {
        n = inner;
    }
    n
}
fn function(n: Node<'_>) -> Option<Node<'_>> {
    match n.kind() {
        "function_definition"
        | "function_declaration"
        | "method_definition"
        | "method_declaration"
        | "method"
        | "singleton_method"
        | "constructor_declaration"
        | "local_function_statement"
        | "generator_function_declaration" => {
            let owner = n.child_by_field_name("signature").unwrap_or(n);
            field(owner, &["name", "declarator"]).map(declarator)
        }
        "arrow_function"
        | "function_expression"
        | "lambda"
        | "anonymous_function"
        | "function_literal" => field(n.parent()?, &["name", "left", "declarator"]),
        _ => None,
    }
}

fn binding<'a>(d: Dialect, n: Node<'a>) -> Option<Node<'a>> {
    let parent = n.parent().map_or("", |p| p.kind());
    let name = || {
        field(n, &["name", "pattern", "declarator"])
            .or_else(|| n.named_child(0))
            .map(declarator)
    };
    match n.kind() {
        "variable_declarator"
        | "initialized_variable_declaration"
        | "init_declarator"
        | "var_spec"
        | "const_spec"
        | "for_numeric_clause"
        | "simple_parameter"
        | "required_parameter"
        | "optional_parameter"
        | "formal_parameter"
        | "parameter"
        | "parameter_declaration"
        | "typed_parameter"
        | "default_parameter"
        | "typed_default_parameter"
        | "variadic_parameter_declaration" => name(),
        "property_declaration" if d == Swift => name(),
        "variable_declaration"
            if d == Kotlin
                || (d == Zig
                    && n.child(0)
                        .is_some_and(|c| matches!(c.kind(), "var" | "const"))) =>
        {
            name()
        }
        "assignment" if matches!(d, Python | Ruby) => field(n, &["left"]),
        "assignment_expression" if d == Php => field(n, &["left"]),
        "short_var_declaration" | "range_clause" | "for_in_statement" => field(n, &["left"]),
        "for_statement" if matches!(d, Python | Swift) => {
            field(n, &["left", "item"]).map(declarator)
        }
        "enhanced_for_statement" | "foreach_statement" => field(n, &["name", "left"]),
        "for" if d == Ruby => field(n, &["pattern"]),
        "identifier"
            if matches!(
                parent,
                "parameters"
                    | "formal_parameters"
                    | "method_parameters"
                    | "payload"
                    | "block_parameters"
            ) =>
        {
            Some(n)
        }
        "identifier" if parent == "variable_list" && d == Lua => Some(n),
        "identifier" if matches!(d, C | Cpp) && parent == "declaration" => Some(n),
        "identifier"
            if parent == "arrow_function"
                && n.parent()?.child_by_field_name("parameter") == Some(n) =>
        {
            Some(n)
        }
        _ => None,
    }
}

fn add_names(
    s: &mut Scope,
    node: Node<'_>,
    source: &str,
    seen: &mut HashSet<String>,
    dynamic: bool,
) {
    let mut names = vec![node];
    while let Some(n) = names.pop() {
        match n.kind() {
            "identifier"
            | "name"
            | "simple_identifier"
            | "variable_name"
            | "field_identifier"
            | "shorthand_property_identifier_pattern" => {
                let name = text(n, source);
                if name == "_" || (dynamic && !seen.insert(name.to_owned())) {
                    continue;
                }
                s.bindings += 1;
                s.note(n.start_position().row + 1, format!("binding {name}"), false);
            }
            "expression_list"
            | "pattern_list"
            | "tuple_pattern"
            | "list_pattern"
            | "array_pattern"
            | "object_pattern"
            | "rest_pattern"
            | "multiple_left_hand_side" => {
                let mut cursor = n.walk();
                names.extend(n.named_children(&mut cursor));
            }
            "pair_pattern" => names.extend(field(n, &["value"])),
            "assignment_pattern" => names.extend(field(n, &["left"])),
            _ => {}
        }
    }
}

pub(super) fn scopes(
    d: Dialect,
    source: &str,
    cancel: &Cancellation,
) -> Result<Vec<Scope>, String> {
    let tree = d.parse(source)?;
    let root = tree.root_node();
    let mut rows = vec![Scope {
        module: true,
        name: "Module".into(),
        start: 1,
        end: source.lines().count().max(1),
        ..Default::default()
    }];
    let mut seen = vec![HashSet::new()];
    let mut todo = vec![(root, 0usize, 0usize, 0usize)];
    while let Some((n, mut owner, mut depth, mut degree)) = todo.pop() {
        if cancel.is_cancelled() {
            return Err("Cancelled".into());
        }
        let line = n.start_position().row + 1;
        if n.is_error() || n.is_missing() {
            return Err(format!("line {line} · invalid {} syntax", d.name()));
        }
        if let Some(id) = function(n) {
            owner = rows.len();
            rows.push(Scope {
                name: text(id, source).to_string(),
                start: line,
                end: n.end_position().row + 1,
                ..Default::default()
            });
            seen.push(HashSet::new());
            depth = 0;
            degree = 0;
        }
        let s = &mut rows[owner];
        if let Some(id) = binding(d, n) {
            add_names(
                s,
                id,
                source,
                &mut seen[owner],
                matches!(d, Python | Php | Ruby | Lua),
            );
        }
        match n.kind() {
            "for_statement"
            | "for_in_statement"
            | "for_expression"
            | "enhanced_for_statement"
            | "foreach_statement"
            | "for"
            | "for_in_clause"
            | "while_statement"
            | "while_expression"
            | "while"
            | "until"
            | "repeat_statement"
            | "do_statement"
            | "do_while_statement" => {
                depth += 1;
                s.loops += 1;
                s.depth = s.depth.max(depth);
                let condition = field(n, &["condition"])
                    .or_else(|| n.named_child(0).and_then(|c| field(c, &["condition"])));
                let step = field(n, &["update", "increment"])
                    .or_else(|| n.named_child(0).and_then(|c| field(c, &["update"])));
                let bound = field(n, &["right", "collection", "value"])
                    .or_else(|| condition.and_then(|c| c.child_by_field_name("right")));
                let fixed = bound.is_some_and(|b| {
                    matches!(
                        b.kind(),
                        "number"
                            | "integer"
                            | "int_literal"
                            | "number_literal"
                            | "integer_literal"
                            | "decimal_integer_literal"
                    ) || (d == Python
                        && text(b, source)
                            .strip_prefix("range(")
                            .and_then(|r| r.strip_suffix(')'))
                            .is_some_and(|v| v.parse::<usize>().is_ok()))
                });
                let unclear = !n.kind().contains("for")
                    || step.is_some_and(|v| {
                        text(v, source).contains("*=")
                            || text(v, source).contains("/=")
                            || text(v, source).contains(">>")
                    })
                    || (n.kind() == "for_statement"
                        && condition.is_none()
                        && matches!(d, C | Cpp | Java | Cs | Js | Ts | Tsx | Php | Dart));
                let reason = if unclear {
                    s.unknown = true;
                    "unknown bound"
                } else if fixed {
                    "fixed bound"
                } else {
                    degree += 1;
                    "assume n iterations"
                };
                s.degree = s.degree.max(degree);
                s.note(line, format!("loop · depth {depth} · {reason}"), true);
            }
            "if_statement"
            | "if_expression"
            | "if"
            | "elsif"
            | "switch_statement"
            | "match_statement"
            | "conditional_expression"
            | "when_expression" => {
                s.branches += 1;
                s.note(line, n.kind().replace('_', " "), false);
            }
            "class_definition"
            | "class_declaration"
            | "class"
            | "struct_declaration"
            | "struct_specifier"
            | "interface_declaration" => {
                if let Some(id) = field(n, &["name"]) {
                    s.note(line, format!("type {}", text(id, source)), false);
                }
            }
            "import_statement"
            | "import_from_statement"
            | "import_declaration"
            | "import_header"
            | "import"
            | "preproc_include"
            | "using_directive"
            | "namespace_use_declaration"
            | "library_import" => {
                s.dependencies.push(
                    text(n, source)
                        .lines()
                        .next()
                        .unwrap_or("")
                        .chars()
                        .take(160)
                        .collect(),
                );
                s.note(line, "dependency", false);
            }
            "call_expression"
            | "function_call_expression"
            | "function_call"
            | "method_invocation"
            | "invocation_expression"
            | "call"
            | "member_call_expression"
            | "scoped_call_expression"
            | "object_creation_expression"
            | "new_expression"
            | "builtin_function" => {
                if let Some(func) = field(n, &["function", "name", "method", "constructor"])
                    .or_else(|| n.named_child(0))
                {
                    let name = text(func, source)
                        .rsplit(['.', ':', '>'])
                        .next()
                        .unwrap_or("")
                        .trim();
                    let name: String = name.chars().take(120).collect();
                    s.calls += 1;
                    s.callees.push(name.clone());
                    if matches!(name.as_str(), "require" | "include" | "@import" | "import") {
                        s.dependencies
                            .push(text(n, source).chars().take(160).collect());
                    }
                    let reason = if name == s.name {
                        s.unknown = true;
                        "possible recursion"
                    } else if matches!(
                        name.as_str(),
                        "sort"
                            | "sorted"
                            | "map"
                            | "filter"
                            | "reduce"
                            | "forEach"
                            | "each"
                            | "contains"
                            | "includes"
                            | "collect"
                            | "sum"
                            | "find"
                            | "indexOf"
                            | "flatMap"
                    ) {
                        s.unknown = true;
                        "check hidden iteration"
                    } else if matches!(
                        name.as_str(),
                        "malloc"
                            | "calloc"
                            | "realloc"
                            | "append"
                            | "push"
                            | "clone"
                            | "copy"
                            | "toList"
                            | "make"
                            | "push_back"
                            | "slice"
                            | "concat"
                            | "alloc"
                    ) || matches!(
                        n.kind(),
                        "new_expression" | "object_creation_expression"
                    ) {
                        "check allocation / copy"
                    } else {
                        ""
                    };
                    if !reason.is_empty() {
                        s.note(line, format!("{name} · {reason} · depth {depth}"), true);
                    }
                }
            }
            _ => {}
        }
        let mut cursor = n.walk();
        let start = todo.len();
        todo.extend(
            n.children(&mut cursor)
                .filter(|c| c.is_named() || c.is_missing())
                .map(|child| (child, owner, depth, degree)),
        );
        todo[start..].reverse();
    }
    if root.has_error() {
        return Err(format!("Incomplete {} syntax", d.name()));
    }
    if rows.len() > 1 && rows[0].findings.is_empty() && rows[0].calls == 0 {
        rows.remove(0);
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_grammar_maps_parameters_loop_and_local() {
        for &(d, source) in crate::dialect::EXAMPLES {
            let rows = scopes(d, source, &Cancellation::default()).unwrap();
            let f = rows
                .iter()
                .find(|s| s.name == "sum")
                .unwrap_or_else(|| panic!("{d:?} missing sum"));
            assert_eq!(
                (f.bindings, f.loops, f.depth),
                (3, 1, 1),
                "{d:?} {:?}",
                f.findings.iter().map(|f| &f.label).collect::<Vec<_>>()
            );
        }
    }
}
