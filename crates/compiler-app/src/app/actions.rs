//! Discover commands from saved metadata only. No tool runs during discovery.
use super::{
    BottomTab, Cancellation, Context, Duration, Language, Message, PathBuf, Section, Workbench,
    native, project, rust, thread,
};
use crate::dialect::Dialect::*;
use std::path::Path;

#[derive(Clone, Debug)]
pub(crate) struct Task {
    pub label: String,
    dir: PathBuf,
    pub missing: bool,
    tool: &'static str,
    args: &'static [&'static str],
}

impl Task {
    pub fn description(&self) -> String {
        if self.missing {
            return format!(
                "Cannot find {}. Install it or add it to PATH, then refresh the project.",
                self.tool
            );
        }
        format!(
            "{} {} · {}",
            self.tool,
            self.args.join(" "),
            self.dir.display()
        )
    }

    fn command(&self) -> anyhow::Result<std::process::Command> {
        let executable = if self.tool == "cargo" {
            rust::tool("cargo")
        } else {
            crate::external::tool(self.tool)?
        };
        let mut command = std::process::Command::new(&executable);
        // npm and other scripts often use /usr/bin/env to find their runtime.
        if let Some(bin) = executable.parent().filter(|p| p.is_absolute()) {
            let path = std::env::var_os("PATH").unwrap_or_default();
            command.env(
                "PATH",
                std::env::join_paths(
                    std::iter::once(bin.to_owned()).chain(std::env::split_paths(&path)),
                )?,
            );
        }
        command.current_dir(&self.dir).args(self.args);
        Ok(command)
    }
}

#[derive(Clone, Default)]
pub(crate) struct Tasks {
    pub build: Option<Task>,
    pub run: Option<Task>,
    pub test: Option<Task>,
}

fn task(
    dir: &Path,
    label: impl Into<String>,
    tool: &'static str,
    args: &'static [&'static str],
) -> Task {
    Task {
        label: label.into(),
        dir: dir.into(),
        missing: tool != "cargo" && crate::external::tool(tool).is_err(),
        tool,
        args,
    }
}

fn javascript(dir: &Path) -> Option<Tasks> {
    let json: serde_json::Value =
        serde_json::from_str(&project::read_file(&dir.join("package.json")).ok()?).ok()?;
    let scripts = json.get("scripts")?.as_object()?;
    let has = |name: &str| {
        scripts
            .get(name)
            .and_then(|s| s.as_str())
            .is_some_and(|s| !s.trim().is_empty() && !s.contains("Error: no test specified"))
    };
    let manager = match json
        .get("packageManager")
        .and_then(|v| v.as_str())
        .map(|s| s.split('@').next().unwrap_or_default())
    {
        Some("bun") => "bun",
        Some("pnpm") => "pnpm",
        Some("yarn") => "yarn",
        Some("npm") => "npm",
        Some(_) => return None,
        None if dir.join("bun.lock").is_file() || dir.join("bun.lockb").is_file() => "bun",
        None if dir.join("pnpm-lock.yaml").is_file() => "pnpm",
        None if dir.join("yarn.lock").is_file() => "yarn",
        None => "npm",
    };
    let script = |label: &str, args| task(dir, format!("{manager} {label}"), manager, args);
    Some(Tasks {
        build: has("build").then(|| script("Build", &["run", "build"])),
        run: if has("dev") {
            Some(script("Dev", &["run", "dev"]))
        } else {
            has("start").then(|| script("Start", &["run", "start"]))
        },
        test: has("test").then(|| script("Test", &["run", "test"])),
    })
}

fn discover(root: &Path, path: &Path, language: Language) -> Tasks {
    use Language::{Other, Text};
    let mut tasks = Tasks::default();
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let Some(parent) = path.parent() else {
        return tasks;
    };
    for dir in parent.ancestors().take_while(|d| d.starts_with(root)) {
        let has = |file: &str| dir.join(file).is_file();
        if (matches!(language, Other(Js | Ts | Tsx)) || name == "package.json")
            && has("package.json")
        {
            return javascript(dir).unwrap_or_default();
        }
        if (language == Other(Go) || name == "go.mod") && has("go.mod") {
            tasks.build = Some(task(dir, "Go Build", "go", &["build", "./..."]));
            if language == Other(Go)
                && !name.ends_with("_test.go")
                && project::read_file(path).is_ok_and(|s| {
                    s.lines()
                        .any(|l| l.split_whitespace().take(2).eq(["package", "main"]))
                })
            {
                tasks.run = Some(task(parent, "Go Run", "go", &["run", "."]));
            }
            tasks.test = Some(task(dir, "Go Test", "go", &["test", "./..."]));
            break;
        }
        if language == Other(Swift) && has("Package.swift") {
            tasks.build = Some(task(dir, "Swift Build", "swift", &["build"]));
            tasks.run = Some(task(dir, "Swift Run", "swift", &["run"]));
            tasks.test = Some(task(dir, "Swift Test", "swift", &["test"]));
            break;
        }
        if (matches!(language, Other(C | Cpp)) || name == "CMakeLists.txt")
            && has("CMakeLists.txt")
            && has("build/CMakeCache.txt")
        {
            tasks.build = Some(task(dir, "CMake Build", "cmake", &["--build", "build"]));
            if has("build/CTestTestfile.cmake") {
                tasks.test = Some(task(
                    dir,
                    "CTest",
                    "ctest",
                    &["--test-dir", "build", "--output-on-failure"],
                ));
            }
            break;
        }
        if (language == Other(Python) || matches!(name, "pyproject.toml" | "pytest.ini"))
            && (has("pytest.ini") || has("pyproject.toml"))
        {
            if has("pytest.ini")
                || project::read_file(&dir.join("pyproject.toml")).is_ok_and(|s| {
                    s.lines()
                        .any(|l| matches!(l.trim(), "[tool.pytest.ini_options]" | "[tool.pytest]"))
                })
            {
                tasks.test = Some(task(dir, "Pytest", "python3", &["-m", "pytest"]));
            }
            break;
        }
        if language == Text && name == "Cargo.toml" && dir == parent {
            tasks.build = Some(task(dir, "Cargo Build", "cargo", &["build"]));
            tasks.run = Some(task(dir, "Cargo Run", "cargo", &["run"]));
            tasks.test = Some(task(dir, "Cargo Test", "cargo", &["test"]));
            break;
        }
    }
    tasks
}

// With no active document avoid guessing between unrelated root projects.
fn folder_tasks(root: &Path) -> Tasks {
    if root.join("Cargo.toml").is_file() {
        return discover(root, &root.join("Cargo.toml"), Language::Text);
    }
    let mut manifests = [
        "package.json",
        "go.mod",
        "Package.swift",
        "CMakeLists.txt",
        "pyproject.toml",
    ]
    .into_iter()
    .map(|name| root.join(name))
    .filter(|p| p.is_file());
    let Some(path) = manifests.next() else {
        return Tasks::default();
    };
    if manifests.next().is_some() {
        return Tasks::default();
    }
    discover(root, &path, Language::from_path(&path))
}

#[derive(PartialEq)]
struct Key {
    generation: u64,
    path: Option<PathBuf>,
    language: Language,
}
#[derive(Default)]
pub(super) struct Cache(std::cell::RefCell<Option<(Key, Tasks)>>);

impl Workbench {
    pub(crate) fn toolbar_tasks(&self) -> Tasks {
        if let Some(dir) = self.cargo_compile_root() {
            return Tasks {
                test: Some(task(dir, "Cargo Test", "cargo", &["test"])),
                ..Default::default()
            };
        }
        let Some(project) = &self.project else {
            return Tasks::default();
        };
        if self.document_open && self.path.is_none() {
            return Tasks::default();
        }
        let key = Key {
            generation: self.project_generation,
            path: self.path.clone(),
            language: self.language,
        };
        let mut cache = self.task_cache.0.borrow_mut();
        if cache.as_ref().is_none_or(|(old, _)| old != &key) {
            let tasks = match &self.path {
                Some(path) => discover(&project.root, path, self.language),
                None => folder_tasks(&project.root),
            };
            *cache = Some((key, tasks));
        }
        let mut tasks = cache.as_ref().unwrap().1.clone();
        if self.active_section() == Section::Compiler && matches!(self.language, Language::Other(_))
        {
            tasks.build = None;
            tasks.run = None;
        }
        tasks
    }

    pub(crate) fn start_task(&mut self, task: Task, cx: &mut Context<Self>) {
        if self.running || self.compiling || self.lab.active.is_some() {
            return;
        }
        let scope = self
            .project
            .as_ref()
            .map(|p| p.root.as_path())
            .filter(|root| task.dir.starts_with(root))
            .unwrap_or(&task.dir);
        if self
            .tab_infos()
            .iter()
            .any(|tab| tab.dirty && tab.path.as_ref().is_some_and(|p| p.starts_with(scope)))
        {
            self.status = "Save project changes before running this command".into();
            cx.notify();
            return;
        }
        if task.missing {
            self.status = task.description();
            cx.notify();
            return;
        }
        self.output_visible = true;
        self.analysis.visible = false;
        self.profiler.visible = false;
        self.lab.visible = false;
        self.bottom = BottomTab::Output;
        self.stdout.clear();
        self.stderr.clear();
        self.console.clear();
        self.status = task.description();
        self.running = true;
        self.run_cancellation = Cancellation::default();
        let token = self.run_cancellation.clone();
        let generation = self.generation;
        let sender = self.sender.clone();
        thread::spawn(move || {
            let result = task
                .command()
                .and_then(|mut cmd| {
                    native::execute(&mut cmd, &token, Duration::MAX, |stream, text| {
                        let _ = sender.send(Message::Output(generation, stream, text.into()));
                    })
                })
                .map_err(|e| format!("{e:#}"));
            let _ = sender.send(Message::Finished(generation, result));
        });
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{create_dir, write};

    #[test]
    fn nearest_package_controls_scripts_and_manager() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let sub = root.join("web");
        create_dir(&sub).unwrap();
        let file = sub.join("index.ts");
        write(root.join("package.json"), r#"{"scripts":{"build":"tsc"}}"#).unwrap();
        assert_eq!(folder_tasks(root).build.unwrap().label, "npm Build");
        assert!(discover(&sub, &file, Language::Other(Ts)).build.is_none());
        write(sub.join("bun.lock"), "").unwrap();
        write(sub.join("package.json"),r#"{"packageManager":"pnpm@9","scripts":{"dev":"vite","start":"node .","test":"echo Error: no test specified"}}"#).unwrap();
        let plan = discover(root, &file, Language::Other(Ts));
        assert!(plan.build.is_none() && plan.test.is_none());
        let run = plan.run.unwrap();
        assert_eq!(run.dir, sub);
        assert_eq!(run.tool, "pnpm");
        assert_eq!(run.args, ["run", "dev"]);
        write(
            sub.join("package.json"),
            r#"{"scripts":{"test":"bun test","start":"bun .","build":"bun build"}}"#,
        )
        .unwrap();
        let plan = discover(root, &file, Language::Other(Ts));
        assert_eq!(plan.run.unwrap().args, ["run", "start"]);
        assert_eq!(plan.build.unwrap().tool, "bun");
        assert_eq!(plan.test.unwrap().args, ["run", "test"]);
        write(sub.join("package.json"), "{").unwrap();
        assert!(discover(root, &file, Language::Other(Ts)).build.is_none());
    }

    #[test]
    #[ignore = "requires npm"]
    fn live_npm_project_task() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path().join("package.json"),
            r#"{"scripts":{"test":"node -e \"console.log(42)\""}} "#,
        )
        .unwrap();
        let mut command = folder_tasks(tmp.path()).test.unwrap().command().unwrap();
        let output = native::execute(
            &mut command,
            &Cancellation::default(),
            Duration::from_secs(15),
            |_, _| {},
        )
        .unwrap();
        assert!(
            output.success() && output.stdout.lines().any(|line| line == "42"),
            "{}",
            output.stderr
        );
    }

    #[test]
    fn mixed_project_uses_matching_manifest_and_configured_tests() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let plan = |name: &str| {
            discover(
                root,
                &root.join(name),
                Language::from_path(&root.join(name)),
            )
        };
        for marker in [
            "Cargo.toml",
            "Package.swift",
            "go.mod",
            "CMakeLists.txt",
            "pyproject.toml",
        ] {
            write(root.join(marker), "").unwrap();
        }
        assert!(plan("README.md").run.is_none());
        assert_eq!(plan("Cargo.toml").test.unwrap().tool, "cargo");
        assert_eq!(plan("main.swift").run.unwrap().tool, "swift");
        assert!(plan("main.py").test.is_none());
        write(root.join("pyproject.toml"), "[tool.pytest.ini_options]").unwrap();
        assert_eq!(plan("main.py").test.unwrap().args, ["-m", "pytest"]);
        assert!(plan("main.cpp").build.is_none());
        create_dir(root.join("build")).unwrap();
        write(root.join("build/CMakeCache.txt"), "").unwrap();
        assert!(plan("main.cpp").test.is_none());
        write(root.join("build/CTestTestfile.cmake"), "").unwrap();
        assert_eq!(plan("main.cpp").test.unwrap().tool, "ctest");
        create_dir(root.join("cmd")).unwrap();
        write(root.join("cmd/main.go"), "package main").unwrap();
        assert_eq!(plan("cmd/main.go").run.unwrap().dir, root.join("cmd"));
        assert_eq!(plan("cmd/main.go").test.unwrap().dir, root);
        assert!(plan("cmd/main_test.go").run.is_none());
    }
}
