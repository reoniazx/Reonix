use super::*;
use crate::dialect::Dialect;
use std::{ops::Range, sync::Arc};
use tree_sitter::Node;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PythonTests {
    pub file: PathBuf,
    pub functions: Option<Vec<String>>,
    #[serde(default)]
    pub driver: Option<String>,
}

struct Function {
    name: String,
    range: Range<usize>,
    test: bool,
    simple_call: bool,
    is_async: bool,
}

fn functions(node: Node<'_>, source: &str, prefix: &str, result: &mut Vec<Function>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "class_definition" => {
                if let (Some(name), Some(body)) = (
                    child.child_by_field_name("name"),
                    child.child_by_field_name("body"),
                ) {
                    functions(
                        body,
                        source,
                        &format!("{prefix}{}.", &source[name.byte_range()]),
                        result,
                    );
                }
            }
            "function_definition" => {
                if let Some(name) = child.child_by_field_name("name") {
                    let is_async = source[child.start_byte()..name.start_byte()]
                        .trim_start()
                        .starts_with("async");
                    let name = &source[name.byte_range()];
                    let range = if node.kind() == "decorated_definition" {
                        node.byte_range()
                    } else {
                        child.byte_range()
                    };
                    result.push(Function {
                        name: format!("{prefix}{name}"),
                        range,
                        test: !prefix.is_empty() && name.starts_with("test"),
                        simple_call: child
                            .child_by_field_name("parameters")
                            .is_some_and(|p| p.named_child_count() == 0),
                        is_async,
                    });
                }
            }
            "decorated_definition" => functions(child, source, prefix, result),
            _ => {}
        }
    }
}

pub(crate) fn select_python(
    file: PathBuf,
    source: &str,
    scope: SourceScope,
    range: Range<usize>,
) -> Result<(PythonTests, String)> {
    let tree = Dialect::Python.parse(source).map_err(anyhow::Error::msg)?;
    ensure!(
        !tree.root_node().has_error(),
        "Fix Python syntax before selecting tests"
    );
    let mut all = vec![];
    functions(tree.root_node(), source, "", &mut all);
    let selected = match scope {
        SourceScope::File => all.iter().collect::<Vec<_>>(),
        SourceScope::Selection => {
            ensure!(range.start < range.end, "Select code first");
            all.iter()
                .filter(|f| f.range.start < range.end && range.start < f.range.end)
                .collect()
        }
        SourceScope::Function => vec![
            all.iter()
                .filter(|f| f.range.start <= range.start && range.start <= f.range.end)
                .min_by_key(|f| f.range.len())
                .context("Place the cursor inside a Python function")?,
        ],
    };
    let title = match scope {
        SourceScope::File => file
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        SourceScope::Selection => {
            let (first, _) = compiler_core::trace::line_column(source, range.start);
            let (last, _) = compiler_core::trace::line_column(
                source,
                source.floor_char_boundary(range.end.saturating_sub(1)),
            );
            format!(
                "{} · L{first}–{last}",
                file.file_name().unwrap_or_default().to_string_lossy()
            )
        }
        SourceScope::Function => selected[0].name.clone(),
    };
    let driver = if selected.iter().any(|f| f.test) {
        None
    } else {
        let f = match scope {
            SourceScope::File => selected.iter().find(|f| f.name == "main").copied(),
            SourceScope::Function => selected.first().copied(),
            SourceScope::Selection => selected.first().copied().filter(|f| {
                selected.len() == 1 && range.start <= f.range.start && f.range.end <= range.end
            }),
        };
        Some(if let Some(f) = f {
            let input = if f.simple_call {
                ""
            } else {
                "__reonix_supply_arguments__  # replace with actual arguments"
            };
            if f.is_async {
                let input = if f.simple_call {
                    ""
                } else {
                    "__reonix_supply_arguments__"
                };
                format!(
                    "# Supply inputs and add assertions.\nimport asyncio\nasyncio.run({}({input}))",
                    f.name
                )
            } else if f.simple_call {
                format!("# Add assertions for the result.\n{}()", f.name)
            } else {
                format!(
                    "# Supply inputs and add assertions.\n{}(\n    {input}\n)",
                    f.name
                )
            }
        } else if scope == SourceScope::Selection && selected.len() <= 1 {
            // Dedent an indented editor selection for execution as a test body.
            let snippet = source
                .get(range.clone())
                .context("Invalid code selection")?;
            let indent = snippet
                .lines()
                .filter(|line| !line.trim().is_empty())
                .map(|line| line.len() - line.trim_start_matches([' ', '\t']).len())
                .min()
                .unwrap_or(0);
            let body = snippet
                .lines()
                .map(|line| line.get(indent..).unwrap_or(line))
                .collect::<Vec<_>>()
                .join("\n");
            format!("# Add required setup and assertions.\n{body}")
        } else {
            "# Provide calls and assertions for this file.\nraise RuntimeError('Specify the test workload in driver')".into()
        })
    };
    let functions = (scope != SourceScope::File && driver.is_none())
        .then(|| selected.iter().map(|f| f.name.clone()).collect());
    Ok((
        PythonTests {
            file,
            functions,
            driver,
        },
        title,
    ))
}

impl PythonTests {
    pub fn validate(&mut self, directory: &Path) -> Result<()> {
        self.file = directory
            .join(&self.file)
            .canonicalize()
            .context("Python test source")?;
        ensure!(
            self.file.starts_with(directory)
                && self.file.extension().is_some_and(|ext| ext == "py"),
            "Choose a saved .py file inside the workload directory"
        );
        ensure!(
            self.functions
                .as_ref()
                .is_none_or(|names| !names.is_empty()),
            "Select at least one test method"
        );
        if let Some(body) = &self.driver {
            ensure!(
                self.functions.is_none() && !body.trim().is_empty(),
                "Specify either test methods or a driver body"
            );
        }
        Ok(())
    }
}

pub(super) fn prepare_python_tests(
    recipe: &Recipe,
    scope: &PythonTests,
    token: &Cancellation,
) -> Result<Prepared> {
    ensure!(!token.is_cancelled(), "Cancelled");
    let started = std::time::Instant::now();
    let directory = Arc::new(tempfile::tempdir()?);
    let script = directory.path().join("scoped-python-tests.py");
    std::fs::write(
        &script,
        include_str!("../../support/scoped-python-tests.py"),
    )?;
    let mut payload =
        serde_json::json!({"functions": scope.functions, "driver": scope.driver, "expected": null});
    let selection = if scope.driver.is_none() {
        let mut list = Command::new("python3");
        list.current_dir(&recipe.directory)
            .envs(&recipe.env)
            .arg(&script)
            .arg(&scope.file)
            .arg(payload.to_string())
            .arg("--list");
        let output = checked(native::execute(
            &mut list,
            token,
            recipe.timeout(),
            |_, _| {},
        )?)?;
        let json = output
            .stdout
            .lines()
            .rev()
            .find_map(|line| line.strip_prefix("REONIX_TESTS_JSON="))
            .context("Python runner did not list tests")?;
        let names: Vec<String> = serde_json::from_str(json)?;
        ensure!(!names.is_empty(), "No matching Python tests");
        payload["expected"] = serde_json::to_value(&names)?;
        names
    } else {
        vec!["Python driver".into()]
    };
    Ok(Prepared {
        executable: PathBuf::from("python3"),
        args: vec![
            script.to_string_lossy().into_owned(),
            scope.file.to_string_lossy().into_owned(),
            payload.to_string(),
        ],
        binary: None,
        build_seconds: started.elapsed().as_secs_f64(),
        directory: Some(recipe.directory.clone()),
        label: Some("Python".into()),
        selection: Some(selection),
        _temporary: Some(directory),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Requires python3 and macOS profiler tools"]
    fn live_scoped_python_tests_and_driver_profiles() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let source = "import unittest, time\ndef work(n):\n    end = time.monotonic() + 0.05\n    while time.monotonic() < end: pass\n    return bytearray(n)\nclass Checks(unittest.TestCase):\n    def test_alpha(self):\n        self.assertEqual(len(work(4000)), 4000)\n    def test_alpha_other(self):\n        self.fail('unselected')\n";
        let file = dir.path().join("work.py");
        std::fs::write(&file, source)?;
        let offset = source.find("test_alpha(self)").unwrap();
        let (scope, _) =
            select_python(file.clone(), source, SourceScope::Function, offset..offset)?;
        assert_eq!(scope.functions.as_ref().unwrap(), &["Checks.test_alpha"]);
        let mut recipe = Recipe {
            directory: dir.path().to_owned(),
            python_tests: Some(scope),
            command: vec![],
            verify_stdout: false,
            ..Default::default()
        };
        let report = run_tests(recipe.clone(), dir.path(), &Cancellation::default(), |_| {})?;
        assert!(report.passed(), "{report:?}");
        assert!(report.runs[0].stderr.contains("test_alpha"));
        assert!(!report.runs[0].stderr.contains("alpha_other"));
        let offset = source.find("work(n)").unwrap();
        let (mut scope, _) = select_python(file, source, SourceScope::Function, offset..offset)?;
        scope.driver = Some("assert len(work(4000)) == 4000".into());
        recipe.python_tests = Some(scope);
        for mode in [crate::profile::Mode::Cpu, crate::profile::Mode::Heap] {
            let result = capture(
                recipe.clone(),
                mode,
                dir.path(),
                &Cancellation::default(),
                |_| {},
            )?;
            assert!(result.report.graph.frames[0].weight > 0);
        }
        Ok(())
    }
}
