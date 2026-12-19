//! Single-size model n^power * (log n)^logs. Field order makes max select
//! the dominant sequential cost, including n vs. any fixed power of log n.
use regex::Regex;
use std::sync::LazyLock;

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Growth(pub usize, pub usize);

impl Growth {
    pub const FIXED: Self = Self(0, 0);
    pub const LOG: Self = Self(0, 1);
    pub const LINEAR: Self = Self(1, 0);
    pub const SORT: Self = Self(1, 1);

    pub fn nested(self, inner: Self) -> Self {
        Self(self.0 + inner.0, self.1 + inner.1)
    }

    pub fn order(self) -> String {
        let n = match self.0 {
            0 => String::new(),
            1 => "n".into(),
            2 => "n²".into(),
            d => format!("n^{d}"),
        };
        match (self.0, self.1) {
            (0, 0) => "O(1)".into(),
            (_, 0) => format!("O({n})"),
            (_, logs) => {
                let space = if n.is_empty() { "" } else { " " };
                let power = match logs {
                    1 => String::new(),
                    2 => "²".into(),
                    d => format!("^{d}"),
                };
                format!("O({n}{space}log{power} n)")
            }
        }
    }
}

pub(super) type Estimate = (Option<Growth>, &'static str);
pub(super) const UNKNOWN: Estimate = (None, "unknown bound");
pub(super) const LINEAR: Estimate = (Some(Growth::LINEAR), "assume n iterations");
pub(super) const FIXED: Estimate = (Some(Growth::FIXED), "fixed bound");

// Only products of simple names and decimal constants. A name denotes
// one input dimension, so n*m and n*n both have degree two in this model.
pub(super) fn product(bound: &str) -> Estimate {
    let mut power = 0;
    for term in bound.split('*').map(str::trim) {
        let term = term.strip_prefix('$').unwrap_or(term);
        if term.parse::<u64>().is_ok() {
            continue;
        }
        if !term.starts_with(char::is_alphabetic)
            || !term.chars().all(|v| v.is_alphanumeric() || v == '_')
        {
            return LINEAR;
        }
        power += 1;
    }
    match power {
        0 => FIXED,
        1 => LINEAR,
        d => (
            Some(Growth(d, 0)),
            "assume each variable factor scales with n",
        ),
    }
}

// Only match complete condition and update expressions extracted by the parser.
// Assume positive input, no overflow and no other changes to the bounds.
pub(super) fn counter(condition: &str, update: &str, init: Option<&str>) -> Estimate {
    static TEST: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"^(\$?[a-zA-Z_]\w*)(<=|>=|<|>)(\d+|(?:count|sizeof)\(\$[a-zA-Z_]\w*\)|\$?[a-zA-Z_]\w*(?:\.\w+)*(?:\(\))?)(?:\*\$?[a-zA-Z_0-9]\w*)*$").unwrap()
    });
    static STEP: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(\$?[a-zA-Z_]\w*)(?:=(\$?[a-zA-Z_]\w*))?(<<|>>|//|~/|[+*/-])(=?)(\d+)$")
            .unwrap()
    });
    let compact = |s: &str| s.split_whitespace().collect::<String>();
    let test = compact(condition);
    let test = test
        .strip_prefix('(')
        .and_then(|v| v.strip_suffix(')'))
        .unwrap_or(&test);
    let Some(c) = TEST.captures(test) else {
        return UNKNOWN;
    };
    let var = &c[1];
    let bound = &test[c.get(3).unwrap().start()..];
    if var == bound {
        return UNKNOWN;
    }
    let rising = c[2].starts_with('<');
    let step = compact(update);
    let step = step.trim_end_matches(';');
    let geometric = if let Some(s) = STEP.captures(step) {
        if &s[1] != var
            || s.get(2).is_some_and(|v| v.as_str() != var)
            || s.get(2).is_some() != s[4].is_empty()
        {
            return UNKNOWN;
        }
        let Ok(k) = s[5].parse::<u64>() else {
            return UNKNOWN;
        };
        match (&s[3], rising) {
            ("+", true) | ("-", false) if k > 0 => false,
            ("<<", true) | (">>", false) if k > 0 => true,
            ("*", true) | ("/" | "//" | "~/", false) if k > 1 => true,
            _ => return UNKNOWN,
        }
    } else {
        let op = if rising { "++" } else { "--" };
        if step.strip_prefix(op) != Some(var) && step.strip_suffix(op) != Some(var) {
            return UNKNOWN;
        }
        false
    };
    if !rising && &c[2] == ">=" && bound == "0" && geometric {
        return UNKNOWN;
    }
    if let Some(init) = init {
        let Some((lhs, rhs)) = init.trim().trim_end_matches(';').split_once('=') else {
            return UNKNOWN;
        };
        if lhs.trim_end_matches(':').split_whitespace().last() != Some(var) {
            return UNKNOWN;
        }
        if let Ok(start) = rhs.trim().parse::<u64>() {
            if geometric && rising && start == 0 {
                return UNKNOWN;
            }
            if product(bound).0 == Some(Growth::FIXED) {
                return FIXED;
            }
        }
    }
    if geometric {
        (Some(Growth::LOG), "geometric step · assume positive input")
    } else if rising && bound.contains('*') {
        product(bound)
    } else {
        LINEAR
    }
}

#[cfg(test)]
mod tests {
    use super::super::{rust_scopes, trees};
    use crate::dialect::Dialect::*;
    use compiler_core::trace::Cancellation;

    #[test]
    fn counter_and_call_costs_compose() {
        for (body, expected) in [
            ("for i in 0..n*n {}", "O(n²)"),
            ("while n > 1 { n /= 2; }", "O(log n)"),
            ("while n > 1 { n /= 1; }", "Unknown"),
            ("while n > 1 { m /= 2; }", "Unknown"),
            ("while n > 1 { n -= 1; }", "O(n)"),
            ("for i in 0..n { a.binary_search(&i); }", "O(n log n)"),
            ("for i in 0..n { a.sort_unstable(); }", "O(n² log n)"),
            ("a.sort(); for i in 0..n { for j in 0..i {} }", "O(n²)"),
            ("a.sort(); f(n);", "Unknown"),
            ("for i in a.iter().cycle() {}", "Unknown"),
        ] {
            let scopes = rust_scopes(&format!("fn f(mut n:usize){{{body}}}")).unwrap();
            assert_eq!(scopes[0].complexity(), expected, "{body}");
        }
    }

    #[test]
    fn parser_specific_bounds() {
        for (d, src, expected) in [
            (Zig, "fn f() void { for (0..10) |i| { use(i); } }", "O(1)"),
            (
                Zig,
                "fn f(n: usize) void { for (0..n) |i| { for (0..n) |j| { use(i,j); } } }",
                "O(n²)",
            ),
            (
                Zig,
                "fn f(n: usize) void { var i: usize = 1; while (i < n) : (i *= 2) { use(i); } }",
                "O(log n)",
            ),
            (
                Zig,
                "fn f(n: usize) void { while (n > 1) { n /= 2; } }",
                "O(log n)",
            ),
            (
                Zig,
                "fn f(xs: []u8) void { std.mem.sort(u8, xs, {}, cmp); }",
                "O(n log n)",
            ),
            (Zig, "fn f() void { while (active) { work(); } }", "Unknown"),
            (
                Kotlin,
                "fun f(n:Int){ repeat(n) { repeat(n) { print(it) } } }",
                "O(n²)",
            ),
            (Kotlin, "fun f(){ repeat(10) { print(it) } }", "O(1)"),
            (
                Swift,
                "func f() { repeat { work() } while active }",
                "Unknown",
            ),
            (Ruby, "def f; work while active; end", "Unknown"),
            (
                Kotlin,
                "fun f(){ for(i in 0 until 10) { print(i) } }",
                "O(1)",
            ),
            (Swift, "func f() { for i in 0..<10 { print(i) } }", "O(1)"),
            (Lua, "function f() for i=1,10 do print(i) end end", "O(1)"),
            (Ruby, "def f; for i in 1..10 do puts i end; end", "O(1)"),
            (
                Kotlin,
                "fun f(){ xs.forEach { ys.forEach { print(it) } } }",
                "O(n²)",
            ),
            (
                Swift,
                "func f() { xs.forEach { x in ys.forEach { print($0) } } }",
                "O(n²)",
            ),
            (
                Ruby,
                "def f(n); n.times { xs.each { |x| puts x } }; end",
                "O(n²)",
            ),
            (
                Lua,
                "function f(n) for i=1,n do for j=1,n do print(j) end end end",
                "O(n²)",
            ),
            (
                Kotlin,
                "fun f(){ for(i in xs.sorted()) { print(i) } }",
                "O(n log n)",
            ),
            (
                Swift,
                "func f() { for i in xs.sorted() { print(i) } }",
                "O(n log n)",
            ),
            (Lua, "function f(xs) table.sort(xs) end", "O(n log n)"),
            (
                Ruby,
                "def f(xs); xs.sort.each { |x| puts x }; end",
                "O(n log n)",
            ),
            (Kotlin, "fun f(){ while(n>1){ n /= 2 } }", "O(log n)"),
            (Swift, "func f() { while n > 1 { n /= 2 } }", "O(log n)"),
            (Lua, "function f(n) while n>1 do n=n//2 end end", "O(log n)"),
            (Ruby, "def f(n); while n>1 do n/=2 end; end", "O(log n)"),
            (
                Lua,
                "function f(n) for i=1,n,0 do print(i) end end",
                "Unknown",
            ),
            (
                Python,
                "def f(xs): return [(i,j) for i in xs for j in xs]",
                "O(n²)",
            ),
            (
                Python,
                "def f(xs): return [sorted(x) for x in xs]",
                "O(n² log n)",
            ),
            (
                Python,
                "def f(xs): return [x for x in sorted(xs)]",
                "O(n log n)",
            ),
            (Js, "function f(n){for(let i=0;i<n*n;i++){}}", "O(n²)"),
            (Python, "def f(n):\n for i in range(n * n): pass", "O(n²)"),
            (Js, "function f(n){for(let i=1;i<n;i*=2){}}", "O(log n)"),
            (Js, "function f(n){for(let i=0;i<n;i*=2){}}", "Unknown"),
            (Js, "function f(n){for(let i=1;i<n;j*=2){}}", "Unknown"),
            (
                Js,
                "function f(n){for(let i=1;i<n;i++){for(let j=1;j<n;j*=2){}}}",
                "O(n log n)",
            ),
            (C, "void f(int n){for(int i=n;i>0;i--){}}", "O(n)"),
            (C, "void f(int n){for(int i=10;i>0;i--){}}", "O(1)"),
            (
                Cpp,
                "void f(int n){for(int i=n;i>1;i>>=1){for(int j=1;j<n;j*=2){}}}",
                "O(log² n)",
            ),
            (
                Go,
                "package main\nfunc f(n int){for i:=1;i<n;i*=2 {}}",
                "O(log n)",
            ),
            (Python, "def f(n):\n while n > 1:\n  n //= 2", "O(log n)"),
            (
                Python,
                "def f(n):\n for i in range(10, 0, -1): pass",
                "O(1)",
            ),
            (Python, "def f(n):\n for i in range(n, 0, -1): pass", "O(n)"),
            (Python, "def f(n):\n for i in sorted(n): pass", "O(n log n)"),
            (Python, "def f(n):\n for i in n: sorted(n)", "O(n² log n)"),
        ] {
            let rows = trees::scopes(d, src, &Cancellation::default()).unwrap();
            let f = rows.iter().find(|s| s.name == "f").unwrap();
            assert_eq!(f.complexity(), expected, "{src}");
        }
    }
}
