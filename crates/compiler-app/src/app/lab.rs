//! Performance Lab state and asynchronous commands for the GPUI workbench.
use super::*;
pub(crate) use crate::lab::LabResult;
use crate::lab::{self, HistoryEntry, Recipe, SourceScope, TraceTemplate};
use anyhow::Context as _;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug)]
pub(crate) enum LabAction {
    Test,
    Benchmark,
    Cpu,
    Heap,
    Binary,
    Compiler,
    Trace(TraceTemplate),
    ExportTable,
    DiffArtifacts,
}

impl LabAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Test => "Run tests",
            Self::Benchmark => "Benchmark",
            Self::Cpu => "CPU profile",
            Self::Heap => "Heap profile",
            Self::Binary => "Binary size",
            Self::Compiler => "Compiler artifacts",
            Self::Trace(template) => template.name(),
            Self::ExportTable => "Export trace table",
            Self::DiffArtifacts => "Compare artifacts",
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Baselines {
    benchmark: Option<PathBuf>,
    cpu: Option<PathBuf>,
    heap: Option<PathBuf>,
    compiler: Option<PathBuf>,
    binary: Option<PathBuf>,
}

pub(crate) struct LabView {
    pub visible: bool,
    pub active: Option<LabAction>,
    pub editor: Entity<EditorState>,
    pub progress: String,
    pub log: String,
    pub error: Option<String>,
    pub result: Option<LabResult>,
    pub directory: Option<PathBuf>,
    pub history: Vec<HistoryEntry>,
    pub baseline: Option<LabResult>,
    pub baseline_path: Option<PathBuf>,
    pub show_log: bool,
    pub allocations: crate::profile::AllocationView,
    pub profile_focus: usize,
    pub show_difference: bool,
    pub case_index: usize,
    pub cancel: Cancellation,
    pub trace_template: TraceTemplate,
    loaded: bool,
    pub(super) root_override: Option<PathBuf>,
    baselines: Baselines,
}

impl LabView {
    pub fn new(window: &mut Window, cx: &mut Context<Workbench>) -> Self {
        let recipe = serde_json::to_string_pretty(&Recipe::default()).unwrap_or_default();
        Self {
            visible: false,
            active: None,
            editor: cx.new(|cx| {
                EditorState::new(window, cx)
                    .language("json")
                    .line_number(true)
                    .soft_wrap(true)
                    .default_value(recipe)
            }),
            progress: String::new(),
            log: String::new(),
            error: None,
            result: None,
            directory: None,
            history: vec![],
            baseline: None,
            baseline_path: None,
            show_log: false,
            allocations: Default::default(),
            profile_focus: 0,
            show_difference: false,
            case_index: 0,
            cancel: Cancellation::default(),
            loaded: false,
            root_override: None,
            baselines: Baselines::default(),
            trace_template: TraceTemplate::TimeProfiler,
        }
    }

    fn storage(&self) -> anyhow::Result<PathBuf> {
        if let Some(path) = &self.root_override {
            std::fs::create_dir_all(path)?;
            Ok(path.clone())
        } else {
            lab::storage()
        }
    }

    fn refresh_history(&mut self) -> anyhow::Result<()> {
        let root = self.storage()?;
        self.history = lab::history(&root)?;
        Ok(())
    }

    fn select_baseline(&mut self) {
        self.baseline = None;
        self.baseline_path = match self.result.as_ref() {
            Some(LabResult::Benchmark(_)) => self.baselines.benchmark.clone(),
            Some(LabResult::Profile(capture)) => match capture.report.mode {
                crate::profile::Mode::Cpu => self.baselines.cpu.clone(),
                crate::profile::Mode::Heap => self.baselines.heap.clone(),
            },
            Some(LabResult::Artifacts(report)) if report.title == "Compiler artifacts" => {
                self.baselines.compiler.clone()
            }
            Some(LabResult::Artifacts(report)) if report.title == "Binary size" => {
                self.baselines.binary.clone()
            }
            _ => None,
        };
        if let Some(path) = &self.baseline_path {
            match lab::read_result(path) {
                Ok(result) => self.baseline = Some(result),
                Err(error) => self.error = Some(format!("Baseline unavailable: {error:#}")),
            }
        }
    }
}

impl Workbench {
    pub(crate) fn lab_use_scope(
        &mut self,
        scope: SourceScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.lab.active.is_some() || self.running || self.compiling || self.analysis.running {
            return;
        }
        let prepared = (|| -> anyhow::Result<_> {
            let path = self
                .path
                .as_ref()
                .context("Save the source file before choosing a test scope")?
                .canonicalize()?;
            anyhow::ensure!(
                !self.dirty() && std::fs::read_to_string(&path)? == self.source,
                "Save or reload the source file before choosing a test scope"
            );
            let editor = self.editor.read(cx);
            let range = if scope == SourceScope::Function {
                let selection = editor.selected_range();
                let cursor = if selection.start < selection.end {
                    // A popup is also available for a selection ending just
                    // after the closing brace of its containing function.
                    self.source
                        .floor_char_boundary(editor.cursor().min(selection.end - 1))
                } else {
                    editor.cursor()
                };
                cursor..cursor
            } else {
                editor.selected_range()
            };
            let root = self
                .cargo_compile_root()
                .map(std::path::Path::canonicalize)
                .transpose()?;
            let directory = root
                .clone()
                .or_else(|| {
                    self.project
                        .as_ref()
                        .filter(|_| self.language != Language::Rust)
                        .and_then(|project| project.root.canonicalize().ok())
                        .filter(|root| path.starts_with(root))
                })
                .unwrap_or_else(|| path.parent().unwrap_or(&path).to_owned());
            if self.language == Language::Rust {
                let (tests, title) =
                    lab::select_rust(path, &self.source, scope, range, root.as_deref())?;
                let driver = tests.driver.is_some();
                let cargo_driver = driver && root.is_some();
                Ok((
                    Recipe {
                        name: format!("{title} · {} tests", scope.label()),
                        directory,
                        cargo: root.map(|_| lab::CargoTarget {
                            profile: "dev".into(),
                            ..Default::default()
                        }),
                        rust_tests: Some(tests),
                        command: vec![],
                        verify_stdout: false,
                        ..Default::default()
                    },
                    if cargo_driver {
                        Some("Edit driver to call the library's public API via target:: and assert the result. For private functions, select a unit test in their module.".into())
                    } else if driver {
                        Some("Edit driver to provide inputs, calls and assertions. Run tests, Benchmark, CPU and Heap use that same body.".into())
                    } else {
                        None
                    },
                ))
            } else if self.language == Language::Other(crate::dialect::Dialect::Python) {
                let (tests, title) = lab::select_python(path, &self.source, scope, range)?;
                let driver = tests.driver.is_some();
                Ok((
                    Recipe {
                        name: format!("{title} · {} tests", scope.label()),
                        directory,
                        python_tests: Some(tests),
                        command: vec![],
                        verify_stdout: false,
                        ..Default::default()
                    },
                    if driver {
                        Some("Edit driver to provide inputs and assertions. All test and performance actions use the same body.".into())
                    } else {
                        None
                    },
                ))
            } else {
                let (command, title, message) =
                    lab::select_external_tests(self.language, &path, &self.source, scope, range)?;
                Ok((
                    Recipe {
                        name: format!("{title} · {} tests", scope.label()),
                        directory,
                        command,
                        verify_stdout: false,
                        ..Default::default()
                    },
                    message,
                ))
            }
        })();
        match prepared {
            Ok((recipe, message)) => {
                self.show_lab(window, cx);
                let text = serde_json::to_string_pretty(&recipe).expect("serialize test recipe");
                self.lab
                    .editor
                    .update(cx, |editor, cx| editor.set_value(text, window, cx));
                self.lab.error = None;
                self.lab.progress = message.unwrap_or_else(|| {
                    "Test scope ready. Run tests or choose a performance capture.".into()
                });
                self.lab.show_log = false;
                self.lab.log.clear();
                self.lab.result = None;
                self.lab.directory = None;
                self.lab.select_baseline();
                cx.notify();
            }
            Err(error) => {
                self.status = format!("{error:#}");
                cx.notify();
            }
        }
    }

    pub fn show_lab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.lab.visible = true;
        self.profiler.visible = false;
        self.analysis.visible = false;
        self.playing = false;
        self.selection_inspection.dismiss();
        if !self.lab.loaded {
            self.lab.loaded = true;
            match self.lab.storage() {
                Ok(root) => {
                    if let Ok(text) = std::fs::read_to_string(root.join("recipe.json")) {
                        self.lab
                            .editor
                            .update(cx, |editor, cx| editor.set_value(text, window, cx));
                    }
                    if let Ok(data) = std::fs::read(root.join("baselines.json"))
                        && let Ok(baselines) = serde_json::from_slice(&data)
                    {
                        self.lab.baselines = baselines;
                    }
                }
                Err(error) => self.lab.error = Some(error.to_string()),
            }
        }
        self.lab_refresh_history(cx);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(crate) fn lab_refresh_history(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = self.lab.refresh_history() {
            self.lab.error = Some(format!("Could not refresh Lab history: {error:#}"));
        }
        cx.notify();
    }

    pub fn lab_use_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let directory = self
            .cargo_root()
            .map(PathBuf::from)
            .or_else(|| self.project.as_ref().map(|p| p.root.clone()))
            .or_else(|| {
                self.path
                    .as_ref()
                    .and_then(|p| p.parent().map(PathBuf::from))
            });
        let Some(directory) = directory else {
            self.lab.error = Some("Open a project or saved file first.".into());
            cx.notify();
            return;
        };
        let mut recipe = Recipe {
            name: directory
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            directory,
            ..Default::default()
        };
        if recipe.directory.join("Cargo.toml").is_file() {
            recipe.cargo = Some(lab::CargoTarget::default());
            recipe.command.clear();
        } else if let Some(path) = &self.path {
            use crate::dialect::Dialect::*;
            let source = path.to_string_lossy().into_owned();
            recipe.name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let native_compiler = match self.language {
                Language::Rust => Some(vec![
                    "rustc".into(),
                    "--edition=2024".into(),
                    "-Copt-level=3".into(),
                    "-Cdebuginfo=1".into(),
                    source.clone(),
                    "-o".into(),
                ]),
                Language::Other(C) => Some(vec![
                    "clang".into(),
                    "-O3".into(),
                    "-g".into(),
                    source.clone(),
                    "-o".into(),
                ]),
                Language::Other(Cpp) => Some(vec![
                    "clang++".into(),
                    "-std=c++20".into(),
                    "-O3".into(),
                    "-g".into(),
                    source.clone(),
                    "-o".into(),
                ]),
                Language::Other(Swift) => Some(vec![
                    "swiftc".into(),
                    "-O".into(),
                    "-g".into(),
                    source.clone(),
                    "-o".into(),
                ]),
                Language::Other(Go) => Some(vec!["go".into(), "build".into(), "-o".into()]),
                _ => None,
            };
            if let Some(mut build) = native_compiler {
                let output = self.lab.storage().and_then(|root| {
                    let build_dir = tempfile::Builder::new()
                        .prefix("workload-")
                        .tempdir_in(root)?
                        .keep();
                    Ok(build_dir.join("program"))
                });
                match output {
                    Ok(binary) => {
                        build.push(binary.to_string_lossy().into_owned());
                        if self.language == Language::Other(Go) {
                            build.push(source.clone());
                        }
                        recipe.build = build;
                        recipe.command = vec![binary.to_string_lossy().into_owned()];
                        recipe.binary = Some(binary);
                    }
                    Err(error) => {
                        self.lab.error = Some(error.to_string());
                        cx.notify();
                        return;
                    }
                }
            } else {
                recipe.command = match self.language {
                    Language::Other(Python) => vec!["python3".into(), source.clone()],
                    Language::Other(Js | Ts) => vec![
                        if path.extension().is_some_and(|e| e == "jsx") {
                            "bun"
                        } else {
                            "node"
                        }
                        .into(),
                        source.clone(),
                    ],
                    Language::Other(Tsx) => vec!["bun".into(), source.clone()],
                    Language::Other(Ruby) => vec!["ruby".into(), source.clone()],
                    Language::Other(Lua) => vec!["lua".into(), source.clone()],
                    Language::Other(Php) => vec!["php".into(), source.clone()],
                    Language::Other(Dart) => vec!["dart".into(), source.clone()],
                    Language::Other(Cs) => vec![
                        "dotnet".into(),
                        "run".into(),
                        "--file".into(),
                        source.clone(),
                    ],
                    _ => vec![],
                };
                if recipe.command.is_empty()
                    && let Some(native) = &self.native
                {
                    recipe.command = vec![native.executable.to_string_lossy().into_owned()];
                }
            }
        } else {
            recipe.command.clear();
        }
        if let Ok(text) = serde_json::to_string_pretty(&recipe) {
            self.lab
                .editor
                .update(cx, |editor, cx| editor.set_value(text, window, cx));
            self.lab.error = if recipe.cargo.is_none() && recipe.command.is_empty() {
                Some("Set command and optional build for this project or language.".into())
            } else {
                None
            };
        }
        cx.notify();
    }

    pub fn lab_load_recipe(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(directory) = self.lab.directory.as_ref() else {
            return;
        };
        match std::fs::read_to_string(directory.join("recipe.json")) {
            Ok(text) => {
                self.lab
                    .editor
                    .update(cx, |editor, cx| editor.set_value(text, window, cx));
                self.lab.error = None;
                self.lab.progress = "Historical workload loaded".into();
            }
            Err(error) => self.lab.error = Some(error.to_string()),
        }
        cx.notify();
    }

    pub fn lab_save_recipe(&mut self, cx: &mut Context<Self>) {
        let result = (|| -> anyhow::Result<()> {
            let recipe = Recipe::parse(&self.lab.editor.read(cx).value())?;
            lab::write_json(&self.lab.storage()?.join("recipe.json"), &recipe)
        })();
        self.lab.error = result.err().map(|e| format!("{e:#}"));
        if self.lab.error.is_none() {
            self.lab.progress = "Workload saved".into();
        }
        cx.notify();
    }

    pub fn start_lab(&mut self, action: LabAction, cx: &mut Context<Self>) {
        if self.lab.active.is_some() || self.running || self.compiling || self.analysis.running {
            self.lab.error = Some("Stop the active task before starting a lab experiment.".into());
            cx.notify();
            return;
        }
        let prepared = (|| -> anyhow::Result<_> {
            let recipe = Recipe::parse(&self.lab.editor.read(cx).value())?;
            anyhow::ensure!(
                !self.tab_infos().iter().any(|tab| tab.dirty
                    && tab
                        .path
                        .as_ref()
                        .is_some_and(|path| path.starts_with(&recipe.directory))),
                "Save edits in the workload directory first."
            );
            let root = self.lab.storage()?;
            let directory = lab::run_directory(&root)?;
            lab::write_json(&root.join("recipe.json"), &recipe)?;
            lab::write_json(&directory.join("recipe.json"), &recipe)?;
            Ok((recipe, directory))
        })();
        let (recipe, directory) = match prepared {
            Ok(value) => value,
            Err(error) => {
                self.lab.error = Some(format!("{error:#}"));
                cx.notify();
                return;
            }
        };
        self.lab.error = None;
        self.lab.active = Some(action);
        self.lab.progress = format!("Starting {}…", action.label());
        self.lab.log.clear();
        self.lab.cancel = Cancellation::default();
        self.lab.show_log = false;
        let token = self.lab.cancel.clone();
        let sender = self.sender.clone();
        // A temporary standalone compiler artifact remains live for this experiment.
        let artifact = self.native.clone();
        thread::spawn(move || {
            let _artifact = artifact;
            let progress = |message| {
                let _ = sender.send(Message::LabProgress(message));
            };
            let result = match action {
                LabAction::Test => {
                    lab::run_tests(recipe, &directory, &token, progress).map(LabResult::Tests)
                }
                LabAction::Benchmark => {
                    lab::benchmark(recipe, &directory, &token, progress).map(LabResult::Benchmark)
                }
                LabAction::Cpu | LabAction::Heap => lab::capture(
                    recipe,
                    if matches!(action, LabAction::Cpu) {
                        crate::profile::Mode::Cpu
                    } else {
                        crate::profile::Mode::Heap
                    },
                    &directory,
                    &token,
                    progress,
                )
                .map(LabResult::Profile),
                LabAction::Binary | LabAction::Compiler => lab::collect_artifacts(
                    &recipe,
                    &directory,
                    matches!(action, LabAction::Compiler),
                    &token,
                    progress,
                )
                .map(LabResult::Artifacts),
                LabAction::ExportTable | LabAction::DiffArtifacts => {
                    Err(anyhow::anyhow!("Select a result to export or compare"))
                }
                LabAction::Trace(template) => {
                    lab::record_trace(&recipe, template, &directory, &token, progress)
                        .map(LabResult::Artifacts)
                }
            };
            if let Err(error) = &result {
                let _ =
                    crate::project::write_file(&directory.join("error.txt"), &format!("{error:#}"));
            }
            let _ = sender.send(Message::LabCompleted(
                directory,
                Box::new(result.map_err(|error| format!("{error:#}"))),
            ));
        });
        cx.notify();
    }

    pub fn lab_export_table(&mut self, schema: String, cx: &mut Context<Self>) {
        if self.lab.active.is_some() || self.running || self.compiling {
            return;
        }
        let Some(LabResult::Artifacts(report)) = self.lab.result.as_ref() else {
            return;
        };
        let report = report.clone();
        let directory = report.directory.clone();
        self.lab.active = Some(LabAction::ExportTable);
        self.lab.cancel = Cancellation::default();
        self.lab.error = None;
        self.lab.log.clear();
        self.lab.progress = format!("Exporting {schema}…");
        let token = self.lab.cancel.clone();
        let sender = self.sender.clone();
        thread::spawn(move || {
            let result = lab::export_trace_table(report, &schema, &token, |message| {
                let _ = sender.send(Message::LabProgress(message));
            })
            .map(LabResult::Artifacts)
            .map_err(|err| format!("{err:#}"));
            let _ = sender.send(Message::LabCompleted(directory, Box::new(result)));
        });
        cx.notify();
    }

    pub fn lab_diff_artifacts(&mut self, cx: &mut Context<Self>) {
        if self.lab.active.is_some() || self.running || self.compiling {
            return;
        }
        let (Some(LabResult::Artifacts(before)), Some(LabResult::Artifacts(current))) =
            (&self.lab.baseline, &self.lab.result)
        else {
            return;
        };
        let (before, current) = (before.clone(), current.clone());
        let directory = current.directory.clone();
        self.lab.active = Some(LabAction::DiffArtifacts);
        self.lab.cancel = Cancellation::default();
        self.lab.error = None;
        self.lab.log.clear();
        self.lab.progress = "Comparing artifacts…".into();
        let token = self.lab.cancel.clone();
        let sender = self.sender.clone();
        thread::spawn(move || {
            let result = lab::diff_artifacts(&before, current, &token, |message| {
                let _ = sender.send(Message::LabProgress(message));
            })
            .map(LabResult::Artifacts)
            .map_err(|err| format!("{err:#}"));
            let _ = sender.send(Message::LabCompleted(directory, Box::new(result)));
        });
        cx.notify();
    }

    pub(super) fn lab_progress(&mut self, message: String) {
        self.lab.progress = message
            .trim()
            .lines()
            .last()
            .unwrap_or_default()
            .chars()
            .take(180)
            .collect();
        if self.lab.log.len() < 256 * 1024 {
            self.lab.log.push_str(&message);
            self.lab.log.push('\n');
        }
    }

    pub(super) fn lab_completed(&mut self, directory: PathBuf, result: Result<LabResult, String>) {
        self.lab.active = None;
        if !self.lab.log.is_empty() {
            let log = directory.join("lab-log.txt");
            if let Err(error) = crate::project::write_file(&log, &self.lab.log) {
                self.lab.error = Some(format!("Could not save operation log: {error}"));
            }
        }
        self.lab.progress = if let Ok(LabResult::Tests(report)) = &result {
            if report.passed() {
                "Tests passed"
            } else {
                "Tests failed"
            }
        } else if result.is_ok() {
            "Experiment complete"
        } else {
            "Experiment stopped or failed"
        }
        .into();
        match result {
            Ok(result) => {
                self.lab.directory = Some(directory);
                self.lab.result = Some(result);
                self.lab.profile_focus = 0;
                self.lab.allocations = Default::default();
                self.lab.case_index = 0;
                self.lab.show_difference = false;
                self.lab.select_baseline();
            }
            Err(error) => self.lab.error = Some(error),
        }
        if let Err(error) = self.lab.refresh_history() {
            self.lab.error = Some(error.to_string());
        }
    }

    pub fn lab_load_result(&mut self, directory: PathBuf, cx: &mut Context<Self>) {
        self.lab.error = None;
        match lab::read_result(&directory) {
            Ok(result) => {
                self.lab.result = Some(result);
                self.lab.directory = Some(directory);
                self.lab.profile_focus = 0;
                self.lab.allocations = Default::default();
                self.lab.case_index = 0;
                self.lab.show_difference = false;
                self.lab.select_baseline();
            }
            Err(error) => self.lab.error = Some(format!("{error:#}")),
        }
        cx.notify();
    }

    pub fn lab_pin_baseline(&mut self, cx: &mut Context<Self>) {
        let path = self.lab.directory.clone();
        match self.lab.result.as_ref() {
            Some(LabResult::Benchmark(_)) => self.lab.baselines.benchmark = path,
            Some(LabResult::Profile(capture)) => match capture.report.mode {
                crate::profile::Mode::Cpu => self.lab.baselines.cpu = path,
                crate::profile::Mode::Heap => self.lab.baselines.heap = path,
            },
            Some(LabResult::Artifacts(report)) if report.title == "Compiler artifacts" => {
                self.lab.baselines.compiler = path
            }
            Some(LabResult::Artifacts(report)) if report.title == "Binary size" => {
                self.lab.baselines.binary = path
            }
            _ => return,
        };
        if let Err(error) = self
            .lab
            .storage()
            .and_then(|root| lab::write_json(&root.join("baselines.json"), &self.lab.baselines))
        {
            self.lab.error = Some(format!("{error:#}"));
        } else {
            self.lab.error = None;
            self.lab.select_baseline();
        }
        cx.notify();
    }
}
