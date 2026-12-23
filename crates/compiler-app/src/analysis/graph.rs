use super::Scope;
use std::{
    collections::{BTreeMap, HashMap},
    path::{Component, Path, PathBuf},
};
use syn::UseTree;

#[derive(Default)]
pub struct FileGraph {
    pub files: BTreeMap<PathBuf, Links>,
    pub count: usize,
}
#[derive(Default)]
pub struct Links {
    pub incoming: BTreeMap<PathBuf, String>,
    pub outgoing: BTreeMap<PathBuf, String>,
}

pub(super) fn use_paths(tree: &UseTree, mut prefix: Vec<String>, out: &mut Vec<Vec<String>>) {
    match tree {
        UseTree::Path(p) => {
            prefix.push(p.ident.to_string());
            use_paths(&p.tree, prefix, out);
            return;
        }
        UseTree::Group(g) => {
            for item in &g.items {
                use_paths(item, prefix.clone(), out);
            }
            return;
        }
        UseTree::Name(n) => prefix.push(n.ident.to_string()),
        UseTree::Rename(n) => prefix.push(n.ident.to_string()),
        UseTree::Glob(_) => {}
    }
    out.push(prefix);
}

impl FileGraph {
    pub(super) fn add(&mut self, path: &Path) {
        self.files.entry(path.into()).or_default();
    }
    fn link(&mut self, from: &Path, to: &Path, reason: String) {
        if from == to || self.files[from].outgoing.contains_key(to) {
            return;
        }
        self.files
            .get_mut(from)
            .unwrap()
            .outgoing
            .insert(to.into(), reason.clone());
        self.files
            .get_mut(to)
            .unwrap()
            .incoming
            .insert(from.into(), reason);
        self.count += 1;
    }
    pub(super) fn connect(&mut self, scopes: &[Scope]) {
        // A name shared by several files cannot identify a call target.
        let mut names = HashMap::new();
        for s in scopes {
            if !s.module {
                names
                    .entry((s.language, &s.name))
                    .and_modify(|file| {
                        if *file != Some(&s.file) {
                            *file = None
                        }
                    })
                    .or_insert(Some(&s.file));
            }
            for parts in &s.rust_paths {
                if let Some(path) = self.rust_module(&s.file, parts) {
                    self.link(&s.file, &path, "Module".into());
                }
            }
            for dep in &s.dependencies {
                for path in self.imports(&s.file, dep) {
                    self.link(&s.file, &path, "Import".into());
                }
            }
        }
        for s in scopes {
            for name in &s.callees {
                if let Some(Some(target)) = names.get(&(s.language, name)) {
                    self.link(&s.file, target, format!("Possible · {name}()"));
                }
            }
        }
    }
    pub(super) fn rust_module(&self, file: &Path, parts: &[String]) -> Option<PathBuf> {
        let dir = file.parent()?;
        let mut base = dir
            .ancestors()
            .find(|p| {
                self.files.contains_key(&p.join("lib.rs"))
                    || self.files.contains_key(&p.join("main.rs"))
            })
            .unwrap_or(dir)
            .to_owned();
        let mut rest = parts;
        match parts.first()?.as_str() {
            "crate" => rest = &parts[1..],
            "self" | "super" => {
                base = dir.into();
                if !matches!(file.file_stem()?.to_str()?, "mod" | "main" | "lib") {
                    base.push(file.file_stem()?);
                }
                while let Some(head) = rest.first() {
                    match head.as_str() {
                        "self" => {}
                        "super" => {
                            if !base.pop() {
                                return None;
                            }
                        }
                        _ => break,
                    }
                    rest = &rest[1..];
                }
            }
            _ => {}
        }
        if rest.is_empty() {
            if parts == ["self"] {
                return Some(file.into());
            }
            return [
                base.join("lib.rs"),
                base.join("main.rs"),
                base.join("mod.rs"),
                base.with_extension("rs"),
            ]
            .into_iter()
            .find(|p| self.files.contains_key(p));
        }
        let mut found = None;
        for part in rest {
            base.push(part);
            if let Some(path) = [base.with_extension("rs"), base.join("mod.rs")]
                .into_iter()
                .find(|p| self.files.contains_key(p))
            {
                found = Some(path);
            }
        }
        found
    }
    fn imports(&self, file: &Path, dep: &str) -> Vec<PathBuf> {
        let dir = file.parent().unwrap_or(Path::new(""));
        let ext = file.extension().and_then(|s| s.to_str()).unwrap_or("");
        if ext == "py" {
            let mut words = dep.split_whitespace();
            let mut paths = vec![];
            let modules = match words.next() {
                Some("from") => vec![words.next().unwrap_or("")],
                Some("import") => dep[6..]
                    .split(',')
                    .filter_map(|s| s.split_whitespace().next())
                    .collect(),
                _ => return paths,
            };
            for module in modules {
                let name = module.trim_start_matches('.');
                let dots = module.len() - name.len();
                let mut base = if dots == 0 {
                    PathBuf::new()
                } else {
                    dir.into()
                };
                for _ in 1..dots {
                    base.pop();
                }
                base.push(name.replace('.', "/"));
                let mut candidates = vec![base.clone()];
                if dots == 0 {
                    candidates.push(dir.join(&base));
                }
                if words.next() == Some("import")
                    && let Some(child) = words.next()
                {
                    candidates.insert(0, base.join(child.trim_end_matches(',')));
                }
                if let Some(path) = candidates
                    .into_iter()
                    .flat_map(|p| [p.with_extension("py"), p.join("__init__.py")])
                    .find(|p| self.files.contains_key(p))
                {
                    paths.push(path);
                }
            }
            return paths;
        }
        let Some(spec) = dep.split(['\'', '"']).nth(1) else {
            return vec![];
        };
        let js = matches!(ext, "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs");
        if !(js && spec.starts_with('.') || dep.starts_with("#include")) {
            return vec![];
        }
        let mut base = dir.to_owned();
        for part in Path::new(spec).components() {
            match part {
                Component::Normal(n) => base.push(n),
                Component::CurDir => {}
                Component::ParentDir if base.pop() => {}
                _ => return vec![],
            }
        }
        if self.files.contains_key(&base) {
            return vec![base];
        }
        if js {
            for ext in ["ts", "tsx", "js", "jsx", "mjs", "cjs"] {
                for path in [
                    PathBuf::from(format!("{}.{ext}", base.display())),
                    base.join(format!("index.{ext}")),
                ] {
                    if self.files.contains_key(&path) {
                        return vec![path];
                    }
                }
            }
        }
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_graph_resolves_modules_imports_and_unique_calls() {
        let root = tempfile::tempdir().unwrap();
        for (name, source) in [
            (
                "main.rs",
                "mod foo; use crate::other::{work, Stuff}; fn main(){ work(); }",
            ),
            ("foo.rs", "fn foo() {}"),
            ("other.rs", "pub fn work(){}"),
            ("a.py", "from b import run\nrun()\nshared()\n"),
            ("b.py", "def run(): pass\ndef shared(): pass\n"),
            ("c.py", "def shared(): pass\ndef other(): run()\n"),
            ("index.ts", "import {\n foo\n} from './utils';"),
            ("utils.ts", "export const foo=3;"),
        ] {
            std::fs::write(root.path().join(name), source).unwrap();
        }
        let report = crate::analysis::scan(root.path(), &Default::default());
        assert!(report.issues.is_empty(), "{:?}", report.issues);
        let g = report.graph;
        let edges = |file: &str| &g.files[Path::new(file)].outgoing;
        assert_eq!(edges("main.rs").len(), 2);
        assert_eq!(edges("index.ts")[Path::new("utils.ts")], "Import");
        assert_eq!(edges("a.py")[Path::new("b.py")], "Import");
        assert_eq!(edges("c.py")[Path::new("b.py")], "Possible · run()");
        assert_eq!(g.files[Path::new("b.py")].incoming.len(), 2);
        assert_eq!(g.count, 5);
    }
}
