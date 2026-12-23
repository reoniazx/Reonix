//! Link explicit paths and known receiver types after collecting the whole scan.
//! Parse cache entries stay independent of changes in other files.
use super::*;
use std::collections::{HashMap, HashSet};
type Imports = Vec<(String, Vec<String>)>;
#[derive(Clone, Default)]
pub(super) struct Calls {
    pub sites: Vec<(Vec<String>, Growth, usize)>,
    pub bindings: HashSet<String>,
    pub imports: Imports,
    pub owner: Option<String>,
    pub trait_name: Option<String>,
    pub nested: bool,
}
pub(super) fn imports(tree: &syn::UseTree, mut prefix: Vec<String>, out: &mut Imports) {
    use syn::UseTree;
    match tree {
        UseTree::Group(g) => {
            for item in &g.items {
                imports(item, prefix.clone(), out)
            }
        }
        UseTree::Path(p) => {
            prefix.push(p.ident.to_string());
            imports(&p.tree, prefix, out);
        }
        UseTree::Name(n) => {
            prefix.push(n.ident.to_string());
            out.push((n.ident.to_string(), prefix));
        }
        UseTree::Rename(r) => {
            prefix.push(r.ident.to_string());
            out.push((r.rename.to_string(), prefix));
        }
        UseTree::Glob(_) => {}
    }
}

pub(super) fn compose(scopes: &mut [Scope], graph: &graph::FileGraph) {
    let mut symbols: HashMap<_, Vec<usize>> = HashMap::new();
    let mut aliases: HashMap<_, Vec<_>> = HashMap::new();
    for (i, s) in scopes.iter().enumerate() {
        if s.language != "Rust" || s.direct.nested {
            continue;
        }
        if !s.module {
            symbols.entry(s.name.as_str()).or_default().push(i);
        }
        for (alias, path) in &s.direct.imports {
            aliases
                .entry((&s.file, alias.as_str()))
                .or_default()
                .push(path);
        }
    }
    let mut parents = vec![Vec::new(); scopes.len()];
    let mut pending = vec![0usize; scopes.len()];
    let mut ambiguous = vec![];
    for (caller, s) in scopes.iter().enumerate() {
        for (parts, outer, line) in &s.direct.sites {
            if parts.len() == 1 && s.direct.bindings.contains(&parts[0]) {
                continue;
            }
            let mut path = parts.clone();
            {
                let file = &s.file;
                if let Some(paths) = aliases.get(&(file, path[0].as_str())) {
                    if paths.len() != 1 {
                        ambiguous.push((caller, *line));
                        continue;
                    }
                    path.splice(..1, paths[0].iter().cloned());
                }
            }
            let Some(name) = path.pop() else { continue };
            let Some(targets) = symbols.get(name.as_str()) else {
                continue;
            };
            let mut module = graph.rust_module(&s.file, &path);
            let qualified = module.as_ref().is_some_and(|m| {
                m.file_stem() == path.last().map(std::ffi::OsStr::new)
                    || m.file_name().is_some_and(|n| n == "mod.rs")
                        && m.parent().and_then(Path::file_name)
                            == path.last().map(std::ffi::OsStr::new)
            });
            let method = !qualified
                && path
                    .last()
                    .is_some_and(|p| !matches!(p.as_str(), "self" | "super" | "crate"));
            if method {
                module = graph.rust_module(&s.file, &path[..path.len() - 1]);
            }
            let qualified_owner = module.as_ref().is_some_and(|file| {
                path.len() >= 2
                    && (file.file_stem() == Some(std::ffi::OsStr::new(&path[path.len() - 2]))
                        || file.file_name().is_some_and(|name| name == "mod.rs"))
            });
            let mut matches = targets.iter().copied().filter(|&i| {
                let t = &scopes[i];
                if let Some(file) = &module {
                    if &t.file != file {
                        return false;
                    }
                } else if !method && t.file != s.file {
                    return false;
                }
                if method {
                    let owner = path.last();
                    t.direct.owner.is_some()
                        && (t.direct.owner.as_ref() == owner
                            || (t.direct.trait_name.as_ref() == owner
                                && (path.len() == 1
                                    || qualified_owner
                                    || t.direct.owner.as_ref() == path.get(path.len() - 2))))
                } else {
                    t.direct.owner.is_none()
                }
            });
            if let Some(target) = matches.next() {
                if matches.next().is_some() {
                    ambiguous.push((caller, *line));
                    continue;
                }
                parents[target].push((caller, *outer, *line));
                pending[caller] += 1;
            }
        }
    }
    for (caller, line) in ambiguous {
        scopes[caller].unknown = true;
        scopes[caller].note(line, "Unknown · ambiguous call target", true);
    }
    let mut ready: Vec<_> = (0..scopes.len()).filter(|&i| pending[i] == 0).collect();
    while let Some(i) = ready.pop() {
        for &(caller, outer, line) in &parents[i] {
            let callee = &scopes[i];
            let factor = (!callee.unknown).then_some(callee.growth);
            if factor != Some(Growth::FIXED) {
                let context = format!(
                    "call {} · {} L{}",
                    callee.name,
                    callee.file.display(),
                    callee.start
                );
                scopes[caller].account(
                    outer,
                    (factor, "assume resolved call and shared input scale"),
                    line,
                    context,
                );
            }
            pending[caller] -= 1;
            if pending[caller] == 0 {
                ready.push(caller);
            }
        }
    }
    for (s, left) in scopes.iter_mut().zip(pending) {
        if left > 0 && !s.unknown {
            s.unknown = true;
            s.note(s.start, "Unknown · possible recursive call chain", true);
        }
    }
}
