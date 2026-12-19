//! Named tree-sitter nodes, never regex matches on comments or quoted text.
use super::{
    Scope,
    growth::{self, Growth},
    included,
};
use crate::dialect::Dialect::{self, *};
use compiler_core::trace::{Cancellation, Span};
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
        "short_var_declaration" | "range_clause" | "for_in_statement" | "for_in_clause" => {
            field(n, &["left"])
        }
        "for_range_loop" => field(n, &["declarator"]).map(declarator),
        "pointer_declarator" | "array_declarator" if parent == "declaration" => Some(declarator(n)),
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

fn operation(n: Node<'_>) -> Option<(Node<'_>, &'static str)> {
    let label = match n.kind() {
        "binary_expression"
        | "binary_operator"
        | "comparison_operator"
        | "comparison_expression"
        | "additive_expression"
        | "multiplicative_expression"
        | "equality_expression"
        | "relational_expression"
        | "logical_expression"
        | "boolean_operator"
        | "infix_expression" => "binary operator",
        "unary_expression" | "unary_operator" | "prefix_expression" | "update_expression" => {
            "unary operator"
        }
        "assignment"
        | "assignment_expression"
        | "augmented_assignment"
        | "assignment_statement" => "assignment",
        "subscript" | "subscript_expression" | "index_expression" | "element_access_expression" => {
            "index access"
        }
        "field_expression"
        | "field_access"
        | "member_expression"
        | "member_access_expression"
        | "attribute" => "member access",
        "return_statement" | "return_expression" => "return",
        "await_expression" => "await",
        "cast_expression" => "cast",
        _ => return None,
    };
    let mut cursor = n.walk();
    let anchor = field(n, &["operator"])
        .or_else(|| {
            n.children(&mut cursor).find(|c| {
                !c.is_named()
                    && matches!(
                        c.kind(),
                        "+" | "-"
                            | "*"
                            | "/"
                            | "%"
                            | "**"
                            | "//"
                            | "="
                            | "+="
                            | "-="
                            | "*="
                            | "/="
                            | "=="
                            | "!="
                            | "==="
                            | "!=="
                            | "<"
                            | ">"
                            | "<="
                            | ">="
                            | "&&"
                            | "||"
                            | "!"
                            | "&"
                            | "|"
                            | "^"
                            | "~"
                            | "<<"
                            | ">>"
                            | "++"
                            | "--"
                            | "and"
                            | "or"
                            | "not"
                            | "["
                            | "."
                            | "->"
                            | "?."
                            | "return"
                            | "await"
                            | "as"
                            | ":="
                    )
            })
        })
        .unwrap_or(n);
    Some((anchor, label))
}

fn add_names(
    s: &mut Scope,
    node: Node<'_>,
    source: &str,
    seen: &mut HashSet<String>,
    dynamic: bool,
    selection: Option<Span>,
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
                if !included(selection, n.byte_range())
                    || name == "_"
                    || (dynamic && !seen.insert(name.to_owned()))
                {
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

// The iterable is evaluated once, even when it contains a sort or another traversal.
fn iterable(d: Dialect, n: Node<'_>) -> Option<Node<'_>> {
    match d {
        Kotlin => {
            let mut cursor = n.walk();
            n.children(&mut cursor)
                .find(|c| c.kind() == "in")?
                .next_named_sibling()
        }
        Lua => field(n, &["clause"]),
        Zig if n.kind().starts_with("for_") => n.named_child(0),
        _ => field(
            n,
            &[
                "right",
                "collection",
                "initializer",
                "init",
                "initialize",
                "value",
            ],
        ),
    }
}

fn range_cost(d: Dialect, n: Node<'_>, source: &str) -> growth::Estimate {
    let Some(mut range) = iterable(d, n) else {
        return growth::LINEAR;
    };
    if d == Ruby
        && let Some(inner) = range.named_child(0)
    {
        range = inner;
    }
    let (start, end) = match range.kind() {
        "for_numeric_clause" => {
            if let Some(step) = field(range, &["step"])
                && !matches!(text(step, source).parse::<i64>(), Ok(k) if k != 0)
            {
                return growth::UNKNOWN;
            }
            (field(range, &["start"]), field(range, &["end"]))
        }
        "range" | "range_expression" => (range.named_child(0), range.named_child(1)),
        "infix_expression"
            if range
                .named_child(1)
                .is_some_and(|op| matches!(text(op, source), "until" | "downTo")) =>
        {
            (range.named_child(0), range.named_child(2))
        }
        _ => return growth::LINEAR,
    };
    let (Some(a), Some(b)) = (start, end) else {
        return growth::UNKNOWN;
    };
    let a = text(a, source);
    let b = text(b, source);
    if a.parse::<i64>().is_ok() {
        growth::product(b)
    } else if b.parse::<i64>().is_ok() {
        growth::product(a)
    } else {
        growth::LINEAR
    }
}

fn loop_cost(d: Dialect, n: Node<'_>, source: &str) -> growth::Estimate {
    if d == Zig
        && let Some(cond) = field(n, &["condition"])
    {
        // Zig permits an update after the condition, before the loop body.
        let Some(mut step) = cond.next_named_sibling() else {
            return growth::UNKNOWN;
        };
        if step.kind() == "block_expression"
            && let Some(block) = step.named_child(0)
        {
            step = block;
        }
        if step.kind() == "block" && step.named_child_count() == 1 {
            step = step.named_child(0).unwrap();
        }
        return growth::counter(text(cond, source), text(step, source), None);
    }
    if !n.kind().contains("for") {
        if matches!(n.kind(), "while_statement" | "while" | "while_modifier")
            && let Some(cond) = field(n, &["condition"])
            && let Some(body) = field(n, &["body"]).or_else(|| {
                matches!(d, Swift | Kotlin)
                    .then(|| cond.next_named_sibling())
                    .flatten()
            })
        {
            let update = match body.kind() {
                "block" | "compound_statement" | "statement_block" | "statements" | "do"
                    if body.named_child_count() == 1 =>
                {
                    body.named_child(0).unwrap()
                }
                _ => body,
            };
            return growth::counter(text(cond, source), text(update, source), None);
        }
        return growth::UNKNOWN;
    }
    if matches!(d, Swift | Kotlin | Lua | Ruby | Zig) {
        return range_cost(d, n, source);
    }
    if n.kind() == "for_statement"
        && matches!(d, C | Cpp | Java | Cs | Js | Ts | Tsx | Go | Php | Dart)
    {
        let header = if d == Go {
            match n.named_child(0) {
                Some(c) if c.kind() == "range_clause" => return growth::LINEAR,
                Some(c) if c.kind() == "for_clause" => c,
                _ => return growth::UNKNOWN,
            }
        } else {
            n
        };
        if d == Dart && field(header, &["name"]).is_some() && field(header, &["value"]).is_some() {
            return growth::LINEAR;
        }
        let Some(test) = field(header, &["condition"]) else {
            return growth::UNKNOWN;
        };
        let Some(step) = field(header, &["update", "increment"]) else {
            return growth::UNKNOWN;
        };
        let initializer = field(header, &["initializer", "init", "initialize"]);
        // A TypeScript type annotation belongs to the declaration, not the counter name.
        let typed = initializer
            .filter(|_| matches!(d, Ts | Tsx))
            .and_then(|v| v.named_child(0))
            .filter(|v| v.kind() == "variable_declarator")
            .and_then(|v| {
                Some(format!(
                    "{}={}",
                    text(field(v, &["name"])?, source),
                    text(field(v, &["value"])?, source)
                ))
            });
        let init = typed
            .as_deref()
            .or_else(|| initializer.map(|v| text(v, source)));
        return growth::counter(text(test, source), text(step, source), init);
    }
    if d == Python
        && let Some(iter) = field(n, &["right"])
    {
        if matches!(iter.kind(), "list" | "tuple" | "set") {
            let mut cursor = iter.walk();
            if !iter
                .named_children(&mut cursor)
                .any(|c| c.kind() == "list_splat")
            {
                return growth::FIXED;
            }
        }
        if iter.kind() == "call"
            && field(iter, &["function"]).is_some_and(|v| text(v, source) == "range")
            && let Some(args) = field(iter, &["arguments"])
        {
            if args.named_child_count() == 1
                && let Some(end) = args.named_child(0)
            {
                return growth::product(text(end, source));
            }
            if args.named_child_count() == 3
                && args.named_child(2).is_some_and(|v| text(v, source) == "0")
            {
                return growth::UNKNOWN;
            }
            let mut cursor = args.walk();
            if (1..=3).contains(&args.named_child_count())
                && args
                    .named_children(&mut cursor)
                    .all(|v| text(v, source).trim().parse::<i64>().is_ok())
            {
                return growth::FIXED;
            }
        }
    }
    growth::LINEAR
}

pub(super) fn scopes(
    d: Dialect,
    source: &str,
    cancel: &Cancellation,
) -> Result<Vec<Scope>, String> {
    let tree = d.parse(source)?;
    inventory(d, source, tree.root_node(), cancel, None)
}

pub(super) fn inventory(
    d: Dialect,
    source: &str,
    root: Node<'_>,
    cancel: &Cancellation,
    selection: Option<Span>,
) -> Result<Vec<Scope>, String> {
    let mut rows = vec![Scope {
        module: true,
        language: d.name(),
        name: "Module".into(),
        start: 1,
        end: source.lines().count().max(1),
        span: Span::new(0, source.len()),
        ..Default::default()
    }];
    let mut seen = vec![HashSet::new()];
    let mut todo = vec![(root, 0usize, 0usize, Some(Growth::FIXED))];
    while let Some((n, mut owner, mut depth, mut work)) = todo.pop() {
        if cancel.is_cancelled() {
            return Err("Cancelled".into());
        }
        if !included(selection, n.byte_range()) {
            continue;
        }
        let line = n.start_position().row + 1;
        if n.is_error() || n.is_missing() {
            return Err(format!("line {line} · invalid {} syntax", d.name()));
        }
        if let Some(id) = function(n) {
            owner = rows.len();
            rows.push(Scope {
                language: d.name(),
                name: text(id, source).to_string(),
                start: line,
                end: n.end_position().row + 1,
                span: Span::new(n.start_byte(), n.end_byte()),
                ..Default::default()
            });
            seen.push(HashSet::new());
            depth = 0;
            work = Some(Growth::FIXED);
        }
        let s = &mut rows[owner];
        if selection.is_some()
            && let Some((anchor, label)) = operation(n)
            && included(selection, anchor.byte_range())
        {
            s.operations += 1;
            let value: String = text(anchor, source).chars().take(45).collect();
            s.note(
                anchor.start_position().row + 1,
                format!("{label} · {value}"),
                false,
            );
        }
        if let Some(id) = binding(d, n) {
            add_names(
                s,
                id,
                source,
                &mut seen[owner],
                matches!(d, Python | Php | Ruby | Lua),
                selection,
            );
        }
        let enclosing = (depth, work);
        let mut callback = None;
        let first_token = n.child(0).map_or(n.byte_range(), |c| c.byte_range());
        let keyword_selected = included(selection, first_token);
        match n.kind() {
            "for_statement"
            | "for_range_loop"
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
            | "while_modifier"
            | "until_modifier"
            | "repeat_while_statement"
            | "repeat_statement"
            | "do_statement"
            | "do_while_statement"
                if keyword_selected =>
            {
                depth += 1;
                s.loops += 1;
                s.depth = s.depth.max(depth);
                let estimate = if work.is_some() {
                    loop_cost(d, n, source)
                } else {
                    (None, "unknown enclosing bound")
                };
                let total = s.account(
                    work.unwrap_or_default(),
                    estimate,
                    line,
                    format!("loop depth {depth}"),
                );
                work = estimate.0.map(|_| total);
            }
            "if_statement"
            | "if_expression"
            | "if"
            | "elsif"
            | "switch_statement"
            | "match_statement"
            | "conditional_expression"
            | "when_expression"
                if keyword_selected =>
            {
                s.branches += 1;
                s.note(line, n.kind().replace('_', " "), false);
            }
            "class_definition"
            | "class_declaration"
            | "class"
            | "struct_declaration"
            | "struct_specifier"
            | "interface_declaration"
                if keyword_selected =>
            {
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
            | "library_import"
                if keyword_selected =>
            {
                s.dependencies.push(
                    text(n, source)
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .chars()
                        .take(512)
                        .collect(),
                );
                s.note(line, "dependency", false);
            }
            // Kotlin parses repeat(n) { ... } as a call on repeat(n).
            // The inner node records the call and evaluates the count once.
            "call_expression"
                if d == Kotlin
                    && let Some(call) = n.named_child(0)
                    && call.kind() == "call_expression"
                    && let Some(func) = call.named_child(0)
                    && text(func, source) == "repeat"
                    && included(selection, func.byte_range())
                    && let Some(count) =
                        call.named_child(1).and_then(|args| args.named_child(0))
                    && let Some(block) = n.named_child(1)
                    && block.kind() == "annotated_lambda" =>
            {
                let estimate = growth::product(text(count, source));
                let total = s.account(
                    work.unwrap_or_default(),
                    (work.and(estimate.0), estimate.1),
                    line,
                    "call repeat".into(),
                );
                callback = Some((block, work.map(|_| total)));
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
                    .filter(|func| included(selection, func.byte_range()))
                {
                    let name = text(func, source)
                        .rsplit(['.', ':', '>'])
                        .next()
                        .unwrap_or("")
                        .trim();
                    let name: String = name.chars().take(120).collect();
                    s.calls += 1;
                    s.callees.push(name.clone());
                    if name != s.name {
                        s.record_space(&name, work, line);
                    }
                    if matches!(name.as_str(), "require" | "include" | "@import" | "import") {
                        s.dependencies
                            .push(text(n, source).chars().take(160).collect());
                    }
                    let reason = if name == s.name {
                        s.unknown = true;
                        "possible recursion"
                    } else if matches!(
                        (d, name.as_str()),
                        (Python, "sorted" | "sort")
                            | (Js | Ts | Tsx, "sort" | "toSorted")
                            | (Swift, "sort" | "sorted")
                            | (
                                Kotlin,
                                "sort"
                                    | "sorted"
                                    | "sortBy"
                                    | "sortedBy"
                                    | "sortDescending"
                                    | "sortedDescending"
                            )
                            | (Ruby, "sort" | "sort!" | "sort_by" | "sort_by!")
                            | (Lua | Zig, "sort")
                            | (Java | Dart, "sort")
                            | (Cs, "Sort")
                            | (
                                Php,
                                "sort"
                                    | "rsort"
                                    | "asort"
                                    | "arsort"
                                    | "ksort"
                                    | "krsort"
                                    | "usort"
                                    | "uasort"
                                    | "uksort"
                            )
                            | (Cpp, "sort" | "stable_sort")
                    ) || (d == Zig
                        && matches!(
                            text(func, source),
                            "std.sort.pdq" | "std.sort.heap" | "std.sort.block"
                        ))
                    {
                        s.account(
                            work.unwrap_or_default(),
                            (work.map(|_| Growth::SORT), "assume comparison sort"),
                            line,
                            format!("call {name}"),
                        );
                        ""
                    } else if matches!(
                        (d, name.as_str()),
                        (Java | Kotlin | Zig, "binarySearch")
                            | (Ruby, "bsearch" | "bsearch_index")
                            | (Cs, "BinarySearch")
                            | (Dart, "binarySearch")
                    ) {
                        s.account(
                            work.unwrap_or_default(),
                            (
                                work.map(|_| Growth::LOG),
                                "assume binary search with random access",
                            ),
                            line,
                            format!("call {name}"),
                        );
                        ""
                    } else if matches!(
                        (d, name.as_str()),
                        (Php, "array_search" | "in_array")
                            | (Ts | Tsx, "includes" | "indexOf")
                            | (Java | Dart, "indexOf")
                            | (Kotlin | Swift, "contains" | "indexOf" | "firstIndex")
                            | (Ruby, "include?" | "index")
                            | (Cs, "IndexOf")
                    ) {
                        s.account(
                            work.unwrap_or_default(),
                            (work.map(|_| Growth::LINEAR), "assume linear scan"),
                            line,
                            format!("call {name}"),
                        );
                        ""
                    } else if matches!(
                        (d, name.as_str()),
                        (
                            Swift | Kotlin,
                            "forEach"
                                | "map"
                                | "filter"
                                | "reduce"
                                | "compactMap"
                                | "forEachIndexed"
                                | "fold"
                        ) | (
                            Ruby,
                            "each"
                                | "each_with_index"
                                | "map"
                                | "collect"
                                | "select"
                                | "filter"
                                | "reduce"
                                | "times"
                        )
                    ) {
                        // Apply the multiplier only to the closure, never to the receiver.
                        let block = match d {
                            Ruby => field(n, &["block"]),
                            Kotlin => n.named_child(1).filter(|v| v.kind() == "annotated_lambda"),
                            Swift => n.named_child(1).filter(|v| v.kind() == "call_suffix"),
                            _ => None,
                        };
                        let estimate = if name == "times"
                            && let Some(count) = field(n, &["receiver"])
                        {
                            growth::product(text(count, source))
                        } else {
                            growth::LINEAR
                        };
                        let total = s.account(
                            work.unwrap_or_default(),
                            (work.and(estimate.0), estimate.1),
                            line,
                            format!("call {name}"),
                        );
                        callback = block.map(|body| (body, work.map(|_| total)));
                        ""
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
                    } else if selection.is_some() {
                        s.note(func.start_position().row + 1, format!("call {name}"), false);
                    }
                }
            }
            _ => {}
        }
        let mut cursor = n.walk();
        // Python stores comprehension clauses as siblings, with the result
        // expression first. Each later clause executes inside earlier ones.
        if d == Python
            && matches!(
                n.kind(),
                "list_comprehension"
                    | "dictionary_comprehension"
                    | "set_comprehension"
                    | "generator_expression"
            )
            && let Some(body) = field(n, &["body"])
        {
            let start = todo.len();
            for child in n
                .children(&mut cursor)
                .filter(|c| c.is_named() || c.is_missing())
            {
                if child == body {
                    continue;
                }
                todo.push((child, owner, depth, work));
                if child.kind() == "for_in_clause"
                    && child
                        .child(0)
                        .is_some_and(|kw| included(selection, kw.byte_range()))
                {
                    depth += 1;
                    work = work
                        .zip(loop_cost(d, child, source).0)
                        .map(|(outer, inner)| outer.nested(inner));
                }
            }
            if n.kind() != "generator_expression" {
                s.record_space(n.kind(), work, line);
            }
            todo.push((body, owner, depth, work));
            todo[start..].reverse();
            continue;
        }
        let once = if depth > enclosing.0 {
            iterable(d, n)
        } else {
            None
        };
        let start = todo.len();
        todo.extend(
            n.children(&mut cursor)
                .filter(|c| c.is_named() || c.is_missing())
                .map(|child| {
                    let (level, cost) = if Some(child) == once {
                        enclosing
                    } else if let Some((body, cost)) = callback
                        && child == body
                    {
                        (depth, cost)
                    } else {
                        (depth, work)
                    };
                    (child, owner, level, cost)
                }),
        );
        todo[start..].reverse();
    }
    if selection.is_none() && root.has_error() {
        return Err(format!("Incomplete {} syntax", d.name()));
    }
    if rows.len() > 1 && rows[0].findings.is_empty() && rows[0].calls == 0 {
        rows.remove(0);
    }
    Ok(rows)
}

pub(super) fn recover_function_context(
    d: Dialect,
    source: &str,
    root: Node<'_>,
    selection: Span,
    cancel: &Cancellation,
) -> Vec<Scope> {
    let Some(mut node) =
        root.descendant_for_byte_range(selection.start, selection.end.saturating_sub(1))
    else {
        return vec![];
    };
    loop {
        if function(node).is_some() && !node.has_error() {
            let span = Span::new(node.start_byte(), node.end_byte());
            return inventory(d, source, node, cancel, Some(span)).unwrap_or_default();
        }
        let Some(parent) = node.parent() else {
            return vec![];
        };
        node = parent;
    }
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

#[cfg(test)]
mod regression {
    use super::*;
    #[test]
    fn separates_closures_and_ignores_loop_text() {
        let input = r#"function pairs(xs) {
          // for (;;) { let fake = 9 }
          const label = "while true";
          for (const a of xs) {
            for (const b of xs) { consume(a,b); }
          }
          const inner = () => { while (active) { wait(); } };
        }"#;
        let rows = scopes(Js, input, &Cancellation::default()).unwrap();
        let outer = rows.iter().find(|s| s.name == "pairs").unwrap();
        assert_eq!((outer.loops, outer.depth, outer.bindings), (2, 2, 5));
        assert_eq!(outer.complexity(), "O(n²)");
        assert_eq!(outer.callees, ["consume"]);
        let inner = rows.iter().find(|s| s.name == "inner").unwrap();
        assert_eq!(inner.complexity(), "Unknown");
        assert_eq!(inner.depth, 1);
    }

    #[test]
    fn mixed_folder_summary_and_rescan() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let file = "def one(n):\n    unused = 42\n    x = 0\n    for i in range(n):\n        x += i\n    return x\n";
        std::fs::write(root.join("one.py"), file).unwrap();
        std::fs::write(root.join("two.py"), file.replace("one(", "two(")).unwrap();
        std::fs::write(
            root.join("a.ts"),
            "export function run(n: number) { return n; }",
        )
        .unwrap();
        std::fs::write(root.join("bad.go"), "func {").unwrap();
        let report = crate::analysis::scan(root, &Cancellation::default());
        assert_eq!(
            (report.files, report.languages.len(), report.issues.len()),
            (3, 2, 1)
        );
        assert_eq!(report.languages["Python"].functions, 2);
        let second = report.scopes.iter().find(|s| s.name == "two").unwrap();
        assert!(
            second
                .findings
                .iter()
                .any(|f| f.label.contains("possibly unused"))
        );
        assert!(
            second
                .findings
                .iter()
                .any(|f| f.label.contains("Repeated interior"))
        );
    }
}

#[cfg(test)]
mod workspace {
    #[test]
    fn all_languages_scan_together_without_running_tools() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let exts = [
            "c", "cpp", "py", "js", "ts", "tsx", "go", "java", "cs", "swift", "kt", "dart", "php",
            "rb", "lua", "zig",
        ];
        assert_eq!(crate::dialect::EXAMPLES.len(), exts.len());
        for ((d, src), ext) in crate::dialect::EXAMPLES.iter().zip(exts) {
            assert_eq!(crate::dialect::Dialect::detect(ext), Some(*d));
            std::fs::write(root.join(format!("test.{ext}")), src).unwrap();
        }
        std::fs::write(root.join("main.rs"), "fn main() {}").unwrap();
        std::fs::write(root.join("test.mini"), "let x = 1; print(x);").unwrap();
        let report = crate::analysis::scan(root, &Default::default());
        assert!(report.issues.is_empty(), "{:?}", report.issues);
        assert_eq!(report.languages.len(), 17);
        assert_eq!(report.files, 18);
        assert_eq!(report.languages["TypeScript"].files, 2);
        for scope in &report.scopes {
            match scope.language {
                "Mini" => assert_eq!(scope.complexity(), "O(1)"),
                "Zig" | "TypeScript" | "Java" | "C#" | "Dart" | "PHP" | "Swift" | "Kotlin"
                | "Ruby" | "Lua"
                    if !scope.module =>
                {
                    assert_eq!(scope.complexity(), "O(n)", "{}", scope.language)
                }
                _ => {}
            }
        }
        for (lang, totals) in report.languages {
            if !matches!(lang, "Rust" | "Mini") {
                assert_eq!(totals.functions, totals.files, "{lang}");
                assert_eq!(totals.loops, totals.files, "{lang}");
            }
        }
    }
}
