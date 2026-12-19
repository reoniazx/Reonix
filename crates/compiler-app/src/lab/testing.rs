//! Select real libtest cases by their source declarations, then launch only those cases.
use super::*;
use std::{collections::BTreeSet, ops::Range, sync::Arc};
use syn::{Item, spanned::Spanned};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SourceScope {
    File,
    Selection,
    Function,
}

impl SourceScope {
    pub fn label(self) -> &'static str {
        match self {
            Self::File => "Current file",
            Self::Selection => "Selected code",
            Self::Function => "Containing function",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RustTests {
    pub file: PathBuf,
    /// Names relative to the source file's module, including inline modules.
    /// None selects every registered test declared in this file.
    pub functions: Option<Vec<String>>,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub include_ignored: bool,
    #[serde(default)]
    pub driver: Option<String>,
    #[serde(default = "default_optimized")]
    pub optimized: bool,
}

fn default_optimized() -> bool {
    true
}

struct Function {
    name: String,
    range: Range<usize>,
    test: bool,
    simple_call: bool,
}

fn functions(items: &[Item], source: &str, prefix: &str, result: &mut Vec<Function>) {
    for item in items {
        match item {
            Item::Fn(f) => result.push(Function {
                name: format!("{prefix}{}", f.sig.ident),
                range: f.span().byte_range(),
                test: f.attrs.iter().any(|attr| {
                    attr.path()
                        .segments
                        .last()
                        .is_some_and(|s| s.ident == "test")
                }),
                simple_call: f.sig.inputs.is_empty()
                    && f.sig.generics.params.is_empty()
                    && f.sig.asyncness.is_none()
                    && f.sig.unsafety.is_none(),
            }),
            Item::Mod(module) => {
                if let Some((_, children)) = &module.content {
                    functions(
                        children,
                        source,
                        &format!("{prefix}{}::", module.ident),
                        result,
                    );
                }
            }
            Item::Impl(implementation) => {
                let Some(owner) = source.get(implementation.self_ty.span().byte_range()) else {
                    continue;
                };
                for item in &implementation.items {
                    let syn::ImplItem::Fn(f) = item else {
                        continue;
                    };
                    result.push(Function {
                        name: format!("{prefix}{owner}::{}", f.sig.ident),
                        range: f.span().byte_range(),
                        test: false,
                        simple_call: f.sig.inputs.is_empty()
                            && f.sig.generics.params.is_empty()
                            && implementation.generics.params.is_empty()
                            && f.sig.asyncness.is_none()
                            && f.sig.unsafety.is_none(),
                    });
                }
            }
            _ => {}
        }
    }
}

fn source_functions(source: &str) -> Result<Vec<Function>> {
    let file = syn::parse_file(source).context("Unable to parse Rust source for test selection")?;
    let mut result = vec![];
    functions(&file.items, source, "", &mut result);
    Ok(result)
}

/// Freeze function names rather than line offsets, so editing another part of
/// the file cannot silently retarget a saved workload.
pub(crate) fn select_rust(
    file: PathBuf,
    source: &str,
    scope: SourceScope,
    range: Range<usize>,
    cargo_root: Option<&Path>,
) -> Result<(RustTests, String)> {
    let all = source_functions(source)?;
    let selection = match scope {
        SourceScope::File => all.iter().collect::<Vec<_>>(),
        SourceScope::Selection => {
            ensure!(
                range.start < range.end,
                "Select source code in the editor first"
            );
            all.iter()
                .filter(|f| f.range.start < range.end && range.start < f.range.end)
                .collect()
        }
        SourceScope::Function => {
            let f = all
                .iter()
                .filter(|f| f.range.start <= range.start && range.start <= f.range.end)
                .min_by_key(|f| f.range.len())
                .context("Place the cursor inside a Rust function")?;
            vec![f]
        }
    };
    let selected_names: Vec<_> = selection.iter().map(|f| f.name.clone()).collect();
    if scope != SourceScope::File {
        ensure!(
            selected_names
                .iter()
                .all(|name| all.iter().filter(|f| &f.name == name).count() == 1),
            "A conditionally compiled function has multiple declarations with the same name. Choose file tests or a custom test command."
        );
    }
    let title = match scope {
        SourceScope::File => file
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        SourceScope::Selection => {
            let (start, _) = compiler_core::trace::line_column(source, range.start);
            let (end, _) = compiler_core::trace::line_column(
                source,
                source.floor_char_boundary(range.end.saturating_sub(1)),
            );
            format!(
                "{} · L{start}–{end}",
                file.file_name().unwrap_or_default().to_string_lossy()
            )
        }
        SourceScope::Function => selected_names[0].clone(),
    };
    let mut driver = None;
    // Exercise an ordinary function with an explicit test body. Standalone
    // files retain their definitions; Cargo drivers invoke public library APIs.
    if !selection.iter().any(|f| f.test) && (cargo_root.is_none() || scope != SourceScope::File) {
        let selected = match scope {
            SourceScope::File => selection.iter().find(|f| f.name == "main").copied(),
            SourceScope::Function => selection.first().copied(),
            SourceScope::Selection => selection.first().copied().filter(|f| {
                selection.len() == 1 && range.start <= f.range.start && f.range.end <= range.end
            }),
        };
        driver = Some(if let Some(f) = selected {
            let args = if f.simple_call {
                ""
            } else {
                "/* supply arguments */"
            };
            let name = if let Some(root) = cargo_root {
                let relative = file.strip_prefix(root.join("src")).ok();
                let mut parts = relative
                    .map(|path| path.with_extension(""))
                    .into_iter()
                    .flat_map(|path| {
                        path.iter()
                            .map(|part| part.to_string_lossy().into_owned())
                            .collect::<Vec<_>>()
                    })
                    .collect::<Vec<_>>();
                if parts
                    .last()
                    .is_some_and(|part| matches!(part.as_str(), "lib" | "mod"))
                {
                    parts.pop();
                }
                parts.push(f.name.clone());
                format!("target::{}", parts.join("::"))
            } else {
                f.name.clone()
            };
            let setup = if f.simple_call {
                ""
            } else {
                "compile_error!(\"Complete the driver invocation and remove this placeholder\");\n"
            };
            format!(
                "// Supply inputs and add assertions for the result.\n{setup}let _ = std::hint::black_box({name}({args}));"
            )
        } else if scope == SourceScope::Selection && selection.len() <= 1 {
            format!(
                "// Add any required local setup and assertions.\n{}",
                source
                    .get(range.clone())
                    .context("Invalid source selection")?
            )
        } else {
            "// Provide the calls, setup and assertions to exercise this source.\ncompile_error!(\"Specify the test workload in driver\");".into()
        });
    }
    ensure!(
        scope == SourceScope::File || driver.is_some() || !selected_names.is_empty(),
        "No Rust function intersects this selection. Select a test declaration or configure a custom workload."
    );
    Ok((
        RustTests {
            file,
            functions: (scope != SourceScope::File && driver.is_none()).then_some(selected_names),
            target: None,
            include_ignored: false,
            driver,
            optimized: false,
        },
        title,
    ))
}

impl RustTests {
    pub fn validate(&mut self, recipe_directory: &Path, cargo: bool) -> Result<()> {
        self.file = recipe_directory
            .join(&self.file)
            .canonicalize()
            .context("Rust test source")?;
        ensure!(
            self.file.starts_with(recipe_directory)
                && self.file.extension().is_some_and(|ext| ext == "rs"),
            "Rust test source must be a .rs file inside the workload directory"
        );
        ensure!(
            self.functions.as_ref().is_none_or(
                |names| !names.is_empty() && names.iter().all(|name| !name.trim().is_empty())
            ),
            "Choose at least one function, or set functions to null for file tests"
        );
        if let Some(body) = &self.driver {
            ensure!(!body.trim().is_empty(), "Enter a test driver body");
            ensure!(
                self.functions.is_none(),
                "Specify either functions or a driver"
            );
            ensure!(
                !cargo || self.target.is_none(),
                "Cargo library drivers select their own test target. Clear rust_tests.target."
            );
        }
        Ok(())
    }
}

pub(super) fn same_scope(a: &Option<RustTests>, b: &Option<RustTests>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => {
            a.file == b.file
                && a.functions == b.functions
                && a.driver == b.driver
                && a.target == b.target
                && a.include_ignored == b.include_ignored
        }
        (None, None) => true,
        _ => false,
    }
}

struct Harness {
    label: String,
    root: PathBuf,
    directory: PathBuf,
    executable: PathBuf,
}

fn cargo_harnesses(
    recipe: &Recipe,
    target: &CargoTarget,
    driver: Option<(&Path, &Path)>,
    token: &Cancellation,
    mut log: impl FnMut(&str),
) -> Result<Vec<Harness>> {
    let mut build = recipe.cargo_command("test", target);
    if let Some((manifest, target_dir)) = driver {
        build
            .arg("--manifest-path")
            .arg(manifest)
            .arg("--target-dir")
            .arg(target_dir);
    }
    build.args([
        "--no-run",
        "--message-format=json-render-diagnostics",
        "--color=never",
    ]);
    log(&format!("$ {build:?}"));
    let mut harnesses = BTreeMap::new();
    let mut consume = |line: &[u8]| {
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(line) else {
            return;
        };
        if value["reason"] != "compiler-artifact" || value["profile"]["test"] != true {
            return;
        }
        let (Some(executable), Some(root), Some(manifest), Some(package), Some(kind), Some(name)) = (
            value["executable"].as_str(),
            value["target"]["src_path"].as_str(),
            value["manifest_path"].as_str(),
            value["package_id"].as_str(),
            value["target"]["kind"][0].as_str(),
            value["target"]["name"].as_str(),
        ) else {
            return;
        };
        let Some(directory) = Path::new(manifest).parent() else {
            return;
        };
        harnesses.insert(
            executable.to_owned(),
            Harness {
                label: format!("{package} · {kind} {name}"),
                root: PathBuf::from(root),
                directory: directory.to_owned(),
                executable: PathBuf::from(executable),
            },
        );
    };
    let mut pending = vec![];
    checked(native::execute_observed(
        &mut build,
        token,
        Duration::from_secs(1800),
        |_, text| log(text),
        |_| {},
        Some(&mut |chunk| {
            pending.extend_from_slice(chunk);
            if let Some(end) = pending.iter().rposition(|&b| b == b'\n') {
                for line in pending[..end].split(|&b| b == b'\n') {
                    consume(line);
                }
                pending.drain(..=end);
            }
        }),
    )?)?;
    if !pending.is_empty() {
        consume(&pending);
    }
    Ok(harnesses.into_values().collect())
}

/// Build a public API driver as a separate Cargo package. Its dependency points
/// to the actual saved library; the project's source and manifest stay intact.
fn cargo_driver(
    recipe: &Recipe,
    target: &CargoTarget,
    body: &str,
    token: &Cancellation,
    mut log: impl FnMut(&str),
) -> Result<(Arc<tempfile::TempDir>, Vec<Harness>)> {
    let mut metadata = Command::new(rust::tool("cargo"));
    metadata
        .current_dir(&recipe.directory)
        .envs(&recipe.build_env)
        .args(["metadata", "--format-version=1", "--no-deps"]);
    let output = checked(native::execute(
        &mut metadata,
        token,
        Duration::from_secs(120),
        |_, _| {},
    )?)?;
    let metadata: serde_json::Value = serde_json::from_str(&output.stdout)?;
    let manifest = recipe.directory.join("Cargo.toml").canonicalize()?;
    let package = metadata["packages"]
        .as_array()
        .context("Cargo metadata has no packages")?
        .iter()
        .find(|p| {
            if let Some(name) = &target.package {
                p["name"] == *name
            } else {
                p["manifest_path"]
                    .as_str()
                    .is_some_and(|path| Path::new(path) == manifest)
            }
        })
        .context("Select a Cargo library package in the workload")?;
    ensure!(
        package["targets"]
            .as_array()
            .is_some_and(|targets| targets.iter().any(|t| {
                t["crate_types"].as_array().is_some_and(|types| {
                    types
                        .iter()
                        .any(|kind| kind == "lib" || kind == "rlib" || kind == "dylib")
                })
            })),
        "Cargo drivers call public library functions. For binary or private functions, add a #[test] in the source module and select it."
    );
    let name = package["name"]
        .as_str()
        .context("Missing Cargo package name")?;
    let root = Path::new(
        package["manifest_path"]
            .as_str()
            .context("Missing Cargo manifest")?,
    )
    .parent()
    .context("Missing Cargo package directory")?;
    let features = if target.all_features {
        package["features"]
            .as_object()
            .context("Missing Cargo features")?
            .keys()
            .cloned()
            .collect::<Vec<_>>()
    } else {
        target.features.clone()
    };
    let directory = Arc::new(tempfile::tempdir()?);
    std::fs::create_dir(directory.path().join("src"))?;
    // JSON string/array quoting is valid TOML for these path and feature values.
    let dependency = format!(
        "[package]\nname = \"reonix_scope_driver\"\nversion = \"0.0.0\"\nedition = \"2024\"\n[workspace]\n[dependencies.reonix_target]\npackage = {}\npath = {}\ndefault-features = {}\nfeatures = {}\n",
        serde_json::to_string(name)?,
        serde_json::to_string(root)?,
        !target.no_default_features,
        serde_json::to_string(&features)?
    );
    let driver_manifest = directory.path().join("Cargo.toml");
    std::fs::write(&driver_manifest, dependency)?;
    std::fs::write(
        directory.path().join("src/lib.rs"),
        format!(
            "#[test]\nfn reonix_selected_workload() {{\nuse reonix_target as target;\n{body}\n}}\n"
        ),
    )?;
    if let Some(workspace) = metadata["workspace_root"].as_str() {
        let lock = Path::new(workspace).join("Cargo.lock");
        if lock.is_file() {
            std::fs::copy(lock, directory.path().join("Cargo.lock"))?;
        }
    }
    let target_dir = Path::new(
        metadata["target_directory"]
            .as_str()
            .context("Missing Cargo target directory")?,
    );
    let driver_target = CargoTarget {
        package: None,
        bin: None,
        features: vec![],
        all_features: false,
        no_default_features: false,
        ..target.clone()
    };
    log("Building a temporary test package against the saved Cargo library.");
    let mut harnesses = cargo_harnesses(
        recipe,
        &driver_target,
        Some((&driver_manifest, target_dir)),
        token,
        &mut log,
    )?;
    for harness in &mut harnesses {
        harness.label = format!("Cargo library driver · {name}");
        harness.directory = root.to_owned();
    }
    Ok((directory, harnesses))
}

fn path_attribute(module: &syn::ItemMod) -> Option<PathBuf> {
    use syn::{Expr, ExprLit, Lit, Meta};
    module.attrs.iter().find_map(|attr| {
        if !attr.path().is_ident("path") {
            return None;
        }
        let Meta::NameValue(value) = &attr.meta else {
            return None;
        };
        let Expr::Lit(ExprLit {
            lit: Lit::Str(path),
            ..
        }) = &value.value
        else {
            return None;
        };
        Some(PathBuf::from(path.value()))
    })
}

struct ModuleSearch<'a> {
    file: &'a Path,
    local_names: &'a BTreeSet<String>,
    found: BTreeSet<String>,
    active: BTreeSet<PathBuf>,
    prefixes: BTreeMap<String, BTreeSet<PathBuf>>,
    matched_prefixes: BTreeSet<String>,
    compiled: Option<BTreeSet<PathBuf>>,
    token: &'a Cancellation,
}

impl ModuleSearch<'_> {
    fn visit_file(&mut self, file: &Path, prefix: &str, module_dir: PathBuf) {
        if self.token.is_cancelled() || self.active.len() >= 128 {
            return;
        }
        let Ok(path) = file.canonicalize() else {
            return;
        };
        if self
            .compiled
            .as_ref()
            .is_some_and(|files| !files.contains(&path))
        {
            return;
        }
        self.prefixes
            .entry(prefix.to_owned())
            .or_default()
            .insert(path.clone());
        if path == self.file {
            self.matched_prefixes.insert(prefix.to_owned());
            self.found.extend(
                self.local_names
                    .iter()
                    .map(|name| format!("{prefix}{name}")),
            );
            return;
        }
        if !self.active.insert(path.clone()) {
            return;
        }
        if let Ok(source) = std::fs::read_to_string(&path)
            && let Ok(parsed) = syn::parse_file(&source)
        {
            self.visit_items(
                &parsed.items,
                prefix,
                &module_dir,
                path.parent().unwrap_or(&module_dir),
            );
        }
        self.active.remove(&path);
    }

    fn visit_items(&mut self, items: &[Item], prefix: &str, module_dir: &Path, path_dir: &Path) {
        for item in items {
            let Item::Mod(module) = item else {
                continue;
            };
            use syn::ext::IdentExt;
            let name = module.ident.unraw().to_string();
            let prefix = format!("{prefix}{}::", module.ident);
            if let Some((_, children)) = &module.content {
                let directory = path_attribute(module)
                    .map_or_else(|| module_dir.join(&name), |path| path_dir.join(path));
                self.visit_items(children, &prefix, &directory, &directory);
            } else if let Some(path) = path_attribute(module) {
                let file = path_dir.join(path);
                let directory = file.parent().unwrap_or(module_dir).to_owned();
                self.visit_file(&file, &prefix, directory);
            } else {
                let directory = module_dir.join(&name);
                // Rust accepts either foo.rs or foo/mod.rs. The compiler has
                // already checked the module declarations used by this target.
                self.visit_file(
                    &module_dir.join(format!("{name}.rs")),
                    &prefix,
                    directory.clone(),
                );
                self.visit_file(&directory.join("mod.rs"), &prefix, directory.clone());
            }
        }
    }
}

// Cargo's rustc dependency file records the sources actually compiled for a
// particular executable. It excludes inactive out-of-line #[cfg] modules.
fn compiled_sources(harness: &Harness) -> Option<BTreeSet<PathBuf>> {
    let text = std::fs::read_to_string(harness.executable.with_extension("d")).ok()?;
    let mut paths = BTreeSet::new();
    for line in text.lines().filter_map(|line| line.strip_suffix(':')) {
        let mut decoded = String::new();
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                decoded.push(chars.next().unwrap_or('\\'));
            } else {
                decoded.push(c);
            }
        }
        if let Ok(path) = harness.directory.join(decoded).canonicalize() {
            paths.insert(path);
        }
    }
    paths
        .contains(&harness.root.canonicalize().ok()?)
        .then_some(paths)
}

fn registered_tests(
    harness: &Harness,
    recipe: &Recipe,
    ignored: bool,
    token: &Cancellation,
) -> Result<BTreeSet<String>> {
    let mut list = Command::new(&harness.executable);
    list.current_dir(&harness.directory)
        .envs(&recipe.env)
        .args(["--list", "--format", "terse"]);
    if ignored {
        list.arg("--ignored");
    }
    let output = checked(native::execute(
        &mut list,
        token,
        recipe.timeout(),
        |_, _| {},
    )?)?;
    Ok(output
        .stdout
        .lines()
        .filter_map(|line| line.strip_suffix(": test").map(str::to_owned))
        .collect())
}

pub(super) fn prepare_rust_tests(
    recipe: &Recipe,
    scope: &RustTests,
    token: &Cancellation,
    mut log: impl FnMut(&str),
) -> Result<Vec<Prepared>> {
    let started = std::time::Instant::now();
    let selected_file = scope.file.canonicalize()?;
    let source = std::fs::read_to_string(&selected_file).context("Read selected Rust source")?;
    let functions = source_functions(&source)?;
    let local_names: BTreeSet<_> = functions
        .iter()
        .filter(|f| {
            scope
                .functions
                .as_ref()
                .is_none_or(|names| names.contains(&f.name))
        })
        .map(|f| f.name.clone())
        .collect();
    if let Some(names) = &scope.functions {
        ensure!(
            names.iter().all(|name| local_names.contains(name)),
            "Selected function names changed. Select the code again."
        );
    }
    let mut temporary = None;
    let harnesses = if let Some(target) = &recipe.cargo {
        if let Some(body) = &scope.driver {
            let (directory, harnesses) = cargo_driver(recipe, target, body, token, &mut log)?;
            temporary = Some(directory);
            harnesses
        } else {
            cargo_harnesses(recipe, target, None, token, &mut log)?
        }
    } else {
        let directory = Arc::new(tempfile::tempdir()?);
        let executable = directory.path().join("tests");
        let input = if let Some(body) = &scope.driver {
            ensure!(
                !functions
                    .iter()
                    .any(|f| f.name == "reonix_selected_workload"),
                "Source already defines reonix_selected_workload"
            );
            let file = directory.path().join("scoped.rs");
            std::fs::write(
                &file,
                format!("{source}\n#[test]\nfn reonix_selected_workload() {{\n{body}\n}}\n"),
            )?;
            file
        } else {
            scope.file.clone()
        };
        let mut build = Command::new(rust::tool("rustc"));
        build
            .current_dir(&recipe.directory)
            .envs(&recipe.build_env)
            .args([
                "--edition=2024",
                "--test",
                "--crate-name",
                "reonix_tests",
                "-Cdebuginfo=1",
            ])
            .arg(if scope.optimized {
                "-Copt-level=3"
            } else {
                "-Copt-level=0"
            })
            .arg(&input)
            .arg("-o")
            .arg(&executable);
        log(&format!("$ {build:?}"));
        checked(native::execute(
            &mut build,
            token,
            Duration::from_secs(1800),
            |_, text| log(text),
        )?)?;
        temporary = Some(directory);
        vec![Harness {
            label: "Standalone Rust".into(),
            root: scope.file.clone(),
            directory: recipe.directory.clone(),
            executable,
        }]
    };
    let mut prepared = vec![];
    let mut ignored_count = 0;
    for harness in harnesses {
        ensure!(!token.is_cancelled(), "Cancelled");
        if scope
            .target
            .as_ref()
            .is_some_and(|target| *target != harness.label)
        {
            continue;
        }
        let names = if scope.driver.is_some() {
            BTreeSet::from(["reonix_selected_workload".into()])
        } else {
            let mut search = ModuleSearch {
                file: &selected_file,
                local_names: &local_names,
                found: BTreeSet::new(),
                active: BTreeSet::new(),
                prefixes: BTreeMap::new(),
                matched_prefixes: BTreeSet::new(),
                compiled: compiled_sources(&harness),
                token,
            };
            search.visit_file(
                &harness.root,
                "",
                harness
                    .root
                    .parent()
                    .unwrap_or(&harness.directory)
                    .to_owned(),
            );
            ensure!(
                search.matched_prefixes.iter().all(|prefix| search
                    .prefixes
                    .get(prefix)
                    .is_none_or(|paths| paths.len() == 1)),
                "Multiple source files declare the selected module in {}. Choose an unambiguous Cargo test target.",
                harness.label
            );
            search.found
        };
        if names.is_empty() {
            continue;
        }
        let list = registered_tests(&harness, recipe, false, token)
            .with_context(|| format!("Listing tests in {}", harness.label))?;
        let mut names: BTreeSet<_> = names.intersection(&list).cloned().collect();
        if !scope.include_ignored && !names.is_empty() {
            let ignored = registered_tests(&harness, recipe, true, token)?;
            ignored_count += names.intersection(&ignored).count();
            names.retain(|name| !ignored.contains(name));
        }
        if names.is_empty() {
            continue;
        }
        log(&format!(
            "{} · {} tests\n{}",
            harness.label,
            names.len(),
            names.iter().cloned().collect::<Vec<_>>().join("\n")
        ));
        let mut args = vec!["--exact".into(), "--test-threads=1".into()];
        if scope.include_ignored {
            args.push("--include-ignored".into());
        }
        args.extend(names.iter().cloned());
        let selection = std::iter::once(harness.label.clone())
            .chain(names)
            .collect();
        prepared.push(Prepared {
            executable: harness.executable.clone(),
            binary: Some(harness.executable),
            args,
            build_seconds: started.elapsed().as_secs_f64(),
            directory: Some(harness.directory),
            label: Some(harness.label),
            selection: Some(selection),
            _temporary: temporary.clone(),
        });
    }
    if ignored_count > 0 {
        log(&format!(
            "Skipped {ignored_count} ignored tests. Set include_ignored to true to include them."
        ));
    }
    ensure!(
        !prepared.is_empty(),
        "No runnable registered tests match this source scope. Select a #[test] function or module containing tests, check target and features, or supply a workload that invokes the selected code. {ignored_count} ignored tests matched."
    );
    Ok(prepared)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct TestRun {
    pub target: String,
    pub args: Vec<String>,
    pub passed: bool,
    pub status: String,
    pub seconds: f64,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct TestReport {
    pub recipe: Recipe,
    pub runs: Vec<TestRun>,
}

impl TestReport {
    pub fn passed(&self) -> bool {
        !self.runs.is_empty() && self.runs.iter().all(|run| run.passed)
    }
}

pub(crate) fn run_tests(
    recipe: Recipe,
    directory: &Path,
    token: &Cancellation,
    mut log: impl FnMut(String),
) -> Result<TestReport> {
    log("Preparing tests…".into());
    let prepared = if let Some(scope) = &recipe.rust_tests {
        prepare_rust_tests(&recipe, scope, token, |text| log(text.to_owned()))?
    } else {
        vec![recipe.prepare(token, |text| log(text.to_owned()))?]
    };
    let mut runs = vec![];
    for size in recipe.cases() {
        for test in &prepared {
            ensure!(!token.is_cancelled(), "Testing stopped");
            let mut command = test.launch(&recipe, size);
            let target = test.label.clone().unwrap_or_else(|| recipe.name.clone());
            log(format!("Running {target} · {command:?}"));
            let output = native::execute_with_input(
                &mut command,
                token,
                recipe.timeout(),
                recipe.stdin.as_deref(),
                |_, text| log(text.into()),
                |_| {},
                None,
            )?;
            ensure!(!token.is_cancelled(), "Testing stopped");
            let output_matches = recipe
                .expected_stdout
                .as_ref()
                .is_none_or(|expected| *expected == output.stdout);
            let passed = output.success() && output_matches;
            let status = if !output_matches {
                "Expected output differs".into()
            } else if let Some(reason) = output.stopped {
                format!("{reason:?}")
            } else {
                format!(
                    "Exit {}",
                    output.code.map_or("signal".into(), |code| code.to_string())
                )
            };
            runs.push(TestRun {
                target,
                args: command
                    .get_args()
                    .map(|arg| arg.to_string_lossy().into_owned())
                    .collect(),
                passed,
                status,
                seconds: output.elapsed.as_secs_f64(),
                stdout: output.stdout,
                stderr: output.stderr,
            });
        }
    }
    let report = TestReport { recipe, runs };
    write_json(&directory.join("tests.json"), &report)?;
    Ok(report)
}

/// Other frameworks use the Lab's explicit argument-array commands. A source
/// scope names the workload; the command must select the matching test cases.
pub(crate) fn select_external_tests(
    language: rust::Language,
    path: &Path,
    source: &str,
    scope: SourceScope,
    range: Range<usize>,
) -> Result<(Vec<String>, String, Option<String>)> {
    ensure!(
        language != rust::Language::Text,
        "Open a supported source file to choose a test scope"
    );
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    let title = match scope {
        SourceScope::File => file.into_owned(),
        SourceScope::Selection => {
            ensure!(range.start < range.end, "Select code first");
            let (first, _) = compiler_core::trace::line_column(source, range.start);
            let (last, _) = compiler_core::trace::line_column(
                source,
                source.floor_char_boundary(range.end.saturating_sub(1)),
            );
            format!("{file} · L{first}–{last}")
        }
        SourceScope::Function => {
            use compiler_core::trace::Span;
            let (line, _) = compiler_core::trace::line_column(source, range.start);
            let start = source.floor_char_boundary(range.start.min(source.len()));
            let end = source.ceil_char_boundary((start + 1).min(source.len()));
            let report = crate::analysis::inspect_selection(
                language,
                source,
                Span::new(start, end),
                false,
                None,
                &Cancellation::default(),
            );
            report
                .function
                .map(|f| format!("{file} · {}", f.name))
                .unwrap_or_else(|| format!("{file} · L{line}"))
        }
    };
    Ok((vec![], title, Some("Set command and optional build to invoke this scope with your test framework. Run tests checks the exit status; Benchmark, CPU and Heap measure the same invocation.".into())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recipe(directory: &Path, scope: RustTests, cargo: Option<CargoTarget>) -> Recipe {
        Recipe {
            directory: directory.to_owned(),
            rust_tests: Some(scope),
            cargo,
            command: vec![],
            runs: 2,
            warmups: 0,
            verify_stdout: false,
            ..Default::default()
        }
    }

    #[test]
    fn scoped_rust_tests_run_only_exact_selected_functions_and_benchmark() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let source = "mod tests {\n#[test] fn alpha() { assert_eq!(2 + 2, 4); }\n#[test] fn alpha_other() { panic!(\"unselected\"); }\n#[test] #[ignore] fn ignored() { panic!(\"ignored\"); }\n}\n";
        let file = dir.path().join("work.rs");
        std::fs::write(&file, source)?;
        let offset = source.find("alpha()").unwrap();
        let (scope, _) = select_rust(
            file.clone(),
            source,
            SourceScope::Function,
            offset..offset,
            None,
        )?;
        assert_eq!(scope.functions.as_ref().unwrap(), &["tests::alpha"]);
        let workload = Recipe::parse(&serde_json::to_string(&recipe(dir.path(), scope, None))?)?;
        let report = run_tests(
            workload.clone(),
            dir.path(),
            &Cancellation::default(),
            |_| {},
        )?;
        assert!(report.passed(), "{report:?}");
        assert!(report.runs[0].stdout.contains("running 1 test"));
        assert!(report.runs[0].stdout.contains("test tests::alpha ... ok"));
        assert!(!report.runs[0].stdout.contains("alpha_other ..."));
        let benchmark =
            super::super::benchmark(workload, dir.path(), &Cancellation::default(), |_| {})?;
        assert_eq!(benchmark.cases[0].samples.len(), 2);
        assert!(
            benchmark
                .test_selection
                .unwrap()
                .iter()
                .any(|name| name == "tests::alpha")
        );

        let (scope, _) = select_rust(file, source, SourceScope::File, 0..0, None)?;
        let report = run_tests(
            recipe(dir.path(), scope, None),
            dir.path(),
            &Cancellation::default(),
            |_| {},
        )?;
        assert!(!report.passed());
        assert!(
            report.runs[0]
                .stdout
                .contains("tests::alpha_other ... FAILED")
        );
        assert!(!report.runs[0].stdout.contains("tests::ignored ..."));
        Ok(())
    }

    #[test]
    fn scoped_cargo_tests_resolve_modules_and_public_driver() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let src = dir.path().join("src");
        std::fs::create_dir(&src)?;
        std::fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\nname = \"scope_fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )?;
        std::fs::write(
            src.join("lib.rs"),
            "pub mod work;\n#[cfg(test)] mod other { #[test] fn alpha() { panic!(\"wrong module\"); } }\n",
        )?;
        let source = "pub fn double(n: u32) -> u32 { n * 2 }\n#[cfg(test)] mod tests { #[test] fn alpha() { assert_eq!(super::double(4), 8); } #[test] fn alpha_other() { panic!(\"wrong\"); } }\n";
        let path = src.join("work.rs");
        std::fs::write(&path, source)?;
        let offset = source.find("alpha()").unwrap();
        let cargo = CargoTarget {
            profile: "dev".into(),
            ..Default::default()
        };
        let (scope, _) = select_rust(
            path.clone(),
            source,
            SourceScope::Selection,
            offset..offset + 5,
            Some(dir.path()),
        )?;
        let workload = Recipe::parse(&serde_json::to_string(&recipe(
            dir.path(),
            scope,
            Some(cargo.clone()),
        ))?)?;
        let result = run_tests(workload, dir.path(), &Cancellation::default(), |_| {})?;
        assert!(result.passed(), "{result:?}");
        assert!(
            result.runs[0]
                .stdout
                .contains("test work::tests::alpha ... ok")
        );
        let offset = source.find("double(n").unwrap();
        let (mut scope, _) = select_rust(
            path.clone(),
            source,
            SourceScope::Function,
            offset..offset,
            Some(dir.path()),
        )?;
        assert!(
            scope
                .driver
                .as_ref()
                .unwrap()
                .contains("target::work::double")
        );
        scope.driver = Some("assert_eq!(target::work::double(21), 42);".into());
        let workload = Recipe::parse(&serde_json::to_string(&recipe(
            dir.path(),
            scope,
            Some(cargo),
        ))?)?;
        let result = run_tests(workload, dir.path(), &Cancellation::default(), |_| {})?;
        assert!(result.passed(), "{result:?}");
        assert!(result.runs[0].stdout.contains("running 1 test"));
        assert_eq!(std::fs::read_to_string(path)?, source);
        Ok(())
    }
}
