use crate::{
    diagram::{DetailMode, Diagram},
    native::{self, NativeArtifact, StopReason, Stream},
    project::{self, Project, RowKind},
    rust::{self, Language},
    rust_pipeline,
};
use compiler_core::{
    CompilationReport, CompileOptions, EXAMPLES, Optimization, compile,
    lexer::{TokenKind, tokens_for_highlighting},
    trace::*,
};
use gpui_kit::component::{
    ActiveTheme, Theme, ThemeMode,
    input::{
        EditorState, GutterDecorationCollection, InputEvent, InputState, RangeDecoration,
        RangeDecorationCollection, RangeDecorationStyle, RopeExt, TabSize, TextDecoration,
        TextDecorationCollection,
    },
    slider::{SliderEvent, SliderState, SliderValue},
};
use gpui_kit::{prelude::*, *};
use std::{
    cell::Cell,
    collections::BTreeMap,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

mod actions;
mod documents;
mod lab;
use lab::LabView;
pub(crate) use lab::{LabAction, LabResult};
mod selection;
mod settings;
mod terminal;
use documents::DocumentTab;
pub use selection::SelectionView;
pub use settings::{AppSettings, BackgroundPreference, ThemePreference};
use terminal::TerminalPane;

actions!(
    lab,
    [
        Compile,
        NewFile,
        NewRust,
        CloseTab,
        NextTab,
        PreviousTab,
        TogglePipeline,
        ShowEditor,
        ShowCompiler,
        ShowAnalysis,
        ShowProfiler,
        ShowLab,
        ToggleOutput,
        ToggleTerminal,
        Format,
        Run,
        Stop,
        NextStep,
        PreviousStep,
        NextPhase,
        PreviousPhase,
        TogglePlayback,
        Reset,
        Open,
        OpenProject,
        ToggleExplorer,
        RefreshProject,
        ExplorerNext,
        ExplorerPrevious,
        ExplorerOpen,
        ExplorerExpand,
        ExplorerCollapse,
        Save,
        SaveAs,
        ToggleInspector,
        ToggleTheme,
        OpenSettings,
        SelectNext,
        SelectPrevious,
        FocusSelection,
        InspectSelection,
        Quit
    ]
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Editor,
    Compiler,
    Analysis,
    Graph,
    Profiler,
    Lab,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BottomTab {
    Trace,
    Diagnostics,
    Build,
    Output,
    Terminal,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveMode {
    Current,
    As,
}
enum Message {
    Colored(u64, crate::external::Colors),
    Inspected(u64, Result<String, String>, crate::external::Colors),
    Profiled(u64, Result<crate::profile::Report, String>),
    LabProgress(String),
    LabCompleted(PathBuf, Box<Result<LabResult, String>>),
    AnalysisProgress(u64, u8),
    Analyzed(u64, crate::analysis::Report, crate::analysis::ScanCache),
    SelectionInspected(u64, Box<crate::analysis::SelectionReport>),
    SelectionMachine(u64, Result<Vec<crate::analysis::MachineRow>, String>),
    RustCompiled(u64, Result<Box<rust::Compilation>, String>),
    Formatted(u64, Result<String, String>),
    Compiled(u64, Box<CompilationReport>),
    Built(u64, Result<NativeArtifact, String>),
    Output(u64, Stream, String),
    Finished(u64, Result<native::Captured, String>),
    Opened(u64, PathBuf, Result<String, String>),
    DirectoryLoaded(u64, PathBuf, Result<Vec<project::Entry>, String>),
    Saved(u64, String, PathBuf, Result<(), String>),
}

pub struct ConsoleLine {
    pub stream: Stream,
    pub text: String,
    complete: bool,
}

pub struct Workbench {
    pub editor: Entity<EditorState>,
    pub search: Entity<InputState>,
    pub graph_search: Entity<InputState>,
    pub analysis_search: Entity<InputState>,
    pub rust_output: Entity<EditorState>,
    source_colors: crate::external::Colors,
    color_due: Option<Instant>,
    color_cancellation: Cancellation,
    pub inspection: Option<&'static str>,
    pub slider: Entity<SliderState>,
    pub focus: FocusHandle,
    pub document_open: bool,
    tabs: Vec<DocumentTab>,
    next_document_id: u64,
    editor_subscription: Option<Subscription>,
    editor_observer: Option<Subscription>,
    pending_saves: BTreeMap<u64, Option<PathBuf>>,
    pub pipeline_visible: bool,
    pub output_visible: bool,
    pub terminal: TerminalPane,
    pub word_wrap: bool,
    pub settings: AppSettings,
    pub settings_open: bool,
    pub settings_focus: FocusHandle,
    pub settings_save_error: Option<String>,
    settings_previous_focus: Option<FocusHandle>,
    editor_surface_defaults: Option<(Option<Hsla>, Option<Hsla>)>,
    settings_path: Option<PathBuf>,
    pub tab_scroll: ScrollHandle,
    pub source: String,
    pub saved_source: String,
    pub path: Option<PathBuf>,
    pub project: Option<Project>,
    task_cache: actions::Cache,
    project_document: Option<u64>,
    pub analysis: crate::analysis::Browser,
    pub selection_inspection: selection::SelectionInspection,
    open_line: Option<(u64, usize)>,
    pub project_generation: u64,
    pub explorer_visible: bool,
    pub explorer_focus: FocusHandle,
    pub explorer_cursor: Option<PathBuf>,
    pub explorer_scroll: UniformListScrollHandle,
    open_request: u64,
    pub example: usize,
    pub language: Language,
    pub rust_report: Option<rust::Compilation>,
    pub rust_artifact: usize,
    pub formatting: bool,
    pub run_after_build: bool,
    pub report: Option<CompilationReport>,
    pub state: VisualState,
    pub cursor: usize,
    pub phase: Phase,
    pub selected: Option<ArtifactId>,
    pub diagram: Diagram,
    pub mode: DetailMode,
    pub text_view: bool,
    pub cycles_view: bool,
    pub cost_order: bool,
    pub inspector: bool,
    pub narrow_inspector: bool,
    pub zoom: f32,
    pub pan: (f32, f32),
    pub drag: Option<(Point<Pixels>, (f32, f32))>,
    pub viewport: Rc<Cell<Size<Pixels>>>,
    pub fit_zoom_floor: Option<f32>,
    pub playing: bool,
    pub speed: usize,
    pub last_step: Instant,
    pub optimizing: bool,
    pub compiling: bool,
    pub running: bool,
    pub profiler: crate::profile::View,
    pub(crate) lab: LabView,
    profile_history: [Vec<(String, String)>; 2],
    pub native: Option<Arc<NativeArtifact>>,
    pub build_log: String,
    pub stdout: String,
    pub stderr: String,
    pub console: Vec<ConsoleLine>,
    pub status: String,
    pub bottom: BottomTab,
    pub trace_rows: Vec<usize>,
    pub trace_scroll: UniformListScrollHandle,
    pub query: String,
    pub all_phases: bool,
    pub generation: u64,
    pub document_id: u64,
    pub close_pending: bool,
    pub cancellation: Cancellation,
    pub run_cancellation: Cancellation,
    sender: mpsc::Sender<Message>,
    receiver: mpsc::Receiver<Message>,
    pub syntax: TextDecorationCollection,
    pub highlight: RangeDecorationCollection,
    pub errors: TextDecorationCollection,
    document_gutter: Option<GutterDecorationCollection>,
    rust_output_gutter: Option<GutterDecorationCollection>,
    subscriptions: Vec<Subscription>,
    poll_task: Option<Task<()>>,
}

impl Workbench {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_inner(window, cx, Language::Rust, None)
    }
    fn new_inner(
        window: &mut Window,
        cx: &mut Context<Self>,
        language: Language,
        initial_source: Option<&str>,
    ) -> Self {
        let document_open = initial_source.is_some();
        let initial_source = initial_source.unwrap_or_default();
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(if language == Language::Rust {
                    "rust"
                } else {
                    "mini"
                })
                .line_number(true)
                .folding(false)
                .tab_size(TabSize {
                    tab_size: 4,
                    hard_tabs: false,
                })
                .default_value(initial_source)
        });
        let rust_output = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("text")
                .line_number(true)
                .folding(false)
        });
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Find an operation or artifact…"));
        let slider = cx.new(|_| SliderState::new().min(0.).max(1.).step(0.00001));
        let syntax = editor.update(cx, |state, cx| {
            state.create_decorations_collection(vec![], cx)
        });
        let highlight = editor.update(cx, |state, cx| {
            state.create_range_decorations_collection(vec![], cx)
        });
        let errors = editor.update(cx, |state, cx| {
            state.create_decorations_collection(vec![], cx)
        });
        let (sender, receiver) = mpsc::channel();
        let mut this = Self {
            editor,
            rust_output,
            inspection: None,
            source_colors: vec![],
            color_due: None,
            color_cancellation: Cancellation::default(),
            search,
            graph_search: cx.new(|cx| InputState::new(window, cx).placeholder("Find file…")),
            analysis_search: cx.new(|cx| {
                InputState::new(window, cx).placeholder("File, function, variable or finding…")
            }),
            slider,
            focus: cx.focus_handle(),
            document_open,
            tabs: vec![],
            next_document_id: 1,
            editor_subscription: None,
            editor_observer: None,
            pending_saves: BTreeMap::new(),
            pipeline_visible: document_open,
            output_visible: document_open,
            terminal: TerminalPane::new(cx),
            word_wrap: true,
            settings: AppSettings::default(),
            settings_open: false,
            settings_focus: cx.focus_handle(),
            settings_save_error: None,
            settings_previous_focus: None,
            editor_surface_defaults: None,
            settings_path: None,
            tab_scroll: ScrollHandle::new(),
            source: initial_source.into(),
            saved_source: initial_source.into(),
            path: None,
            project: None,
            task_cache: Default::default(),
            project_document: None,
            analysis: Default::default(),
            selection_inspection: Default::default(),
            open_line: None,
            project_generation: 0,
            explorer_visible: !document_open,
            explorer_focus: cx.focus_handle(),
            explorer_cursor: None,
            explorer_scroll: UniformListScrollHandle::new(),
            open_request: 0,
            example: 1,
            language,
            rust_report: None,
            rust_artifact: 0,
            formatting: false,
            run_after_build: false,
            report: None,
            state: VisualState::default(),
            cursor: 0,
            phase: Phase::Parsing,
            selected: None,
            diagram: Diagram::default(),
            mode: DetailMode::Main,
            text_view: false,
            cycles_view: true,
            cost_order: false,
            inspector: true,
            narrow_inspector: false,
            zoom: 1.,
            pan: (24., 24.),
            drag: None,
            viewport: Rc::new(Cell::new(size(px(720.), px(480.)))),
            fit_zoom_floor: Some(0.75),
            playing: false,
            speed: 4,
            last_step: Instant::now(),
            optimizing: true,
            compiling: false,
            running: false,
            profiler: Default::default(),
            lab: LabView::new(window, cx),
            profile_history: Default::default(),
            native: None,
            build_log: String::new(),
            stdout: String::new(),
            stderr: String::new(),
            console: vec![],
            status: if document_open {
                "Ready"
            } else {
                "Open a project or create a file"
            }
            .into(),
            bottom: if document_open {
                BottomTab::Trace
            } else {
                BottomTab::Output
            },
            trace_rows: vec![],
            trace_scroll: UniformListScrollHandle::new(),
            query: String::new(),
            all_phases: false,
            generation: 0,
            document_id: 0,
            close_pending: false,
            cancellation: Cancellation::default(),
            run_cancellation: Cancellation::default(),
            sender,
            receiver,
            syntax,
            highlight,
            errors,
            document_gutter: None,
            rust_output_gutter: None,
            subscriptions: vec![],
            poll_task: None,
        };
        this.install_gutters(cx);
        this.subscribe_editor(window, cx);
        let appearance_owner = cx.weak_entity();
        this.subscriptions
            .push(window.observe_window_appearance(move |window, cx| {
                let _ = appearance_owner.update(cx, |this, cx| {
                    if this.settings.theme == ThemePreference::System {
                        this.apply_theme_preference(window, cx);
                        cx.notify();
                    }
                });
            }));
        this.subscriptions.push(cx.subscribe_in(
            &this.graph_search,
            window,
            |_, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        ));
        this.subscriptions.push(cx.subscribe_in(
            &this.analysis_search,
            window,
            |this, search, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.analysis.query = search.read(cx).value().to_string();
                    this.analysis.filter();
                    cx.notify();
                }
            },
        ));
        this.subscriptions.push(cx.subscribe_in(
            &this.search,
            window,
            |this, search, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.query = search.read(cx).value().to_string();
                    this.filter_trace();
                    cx.notify();
                }
            },
        ));
        this.subscriptions.push(cx.subscribe_in(
            &this.slider,
            window,
            |this, _, event: &SliderEvent, window, cx| {
                if let SliderEvent::Change(SliderValue::Single(value)) = event {
                    this.playing = false;
                    let n = this.event_count();
                    this.seek((*value * n as f32).round() as usize, window, cx);
                }
            },
        ));
        this.poll_task = Some(cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(25))
                    .await;
                if view
                    .update_in(cx, |this, window, cx| this.tick(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
        this.configure_language(cx);
        this.color_source(cx);
        if document_open {
            this.editor.update(cx, |state, cx| state.focus(window, cx));
        } else {
            window.focus(&this.explorer_focus, cx);
        }
        let owner = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            owner
                .update(cx, |this, cx| this.can_close(window, cx))
                .unwrap_or(true)
        });
        this
    }
    pub fn event_count(&self) -> usize {
        self.report.as_ref().map_or(0, |r| r.trace.events.len())
    }
    pub fn dirty(&self) -> bool {
        self.source != self.saved_source
    }
    pub fn current_event(&self) -> Option<&TraceEvent> {
        self.cursor
            .checked_sub(1)
            .and_then(|i| self.report.as_ref()?.trace.events.get(i))
    }
    pub fn selected_item(&self) -> Option<Arc<VisualItem>> {
        self.selected
            .and_then(|id| self.state.items.get(&id).cloned())
    }
    pub fn phase_available(&self, phase: Phase) -> bool {
        self.report
            .as_ref()
            .is_some_and(|r| r.trace.events.iter().any(|e| e.phase == phase))
    }
    // Drop the backing buffers too: one verbose build should not reserve
    // its peak console and trace capacity for the rest of the session.
    fn reset_compilation(&mut self, cx: &mut Context<Self>) {
        self.report = None;
        self.rust_report = None;
        self.run_after_build = false;
        self.formatting = false;
        self.native = None;
        self.state = VisualState::default();
        self.diagram = Diagram::default();
        self.trace_rows = Default::default();
        self.cursor = 0;
        self.selected = None;
        self.highlight.clear(cx);
        self.errors.clear(cx);
        self.stdout = Default::default();
        self.stderr = Default::default();
        self.console = Default::default();
        self.build_log = Default::default();
    }

    fn invalidate(&mut self, cx: &mut Context<Self>) {
        self.selection_inspection.dismiss();
        self.inspection = None;
        self.source_colors.clear();
        self.color_due = None;
        self.color_cancellation.cancel();
        self.profiler = Default::default();
        self.generation += 1;
        self.open_request += 1;
        self.cancellation.cancel();
        self.run_cancellation.cancel();
        self.compiling = false;
        self.running = false;
        self.playing = false;
        self.reset_compilation(cx);
        self.status = if !self.language.compilable() {
            "Edited · ⌘S save"
        } else if self.language == Language::Rust {
            "Edited · ⌘B build or ⌘R build and run"
        } else {
            "Edited · compile to refresh the trace"
        }
        .into();
        cx.notify();
    }
    fn configure_language(&mut self, cx: &mut Context<Self>) {
        let rust = self.language == Language::Rust;
        let highlighter = if self.language == Language::Text {
            self.path
                .as_deref()
                .and_then(|p| p.extension())
                .and_then(|ext| ext.to_str())
                .map_or("text", |ext| match ext {
                    "json" | "jsonc" => "json",
                    "toml" => "toml",
                    "yaml" | "yml" => "yaml",
                    "md" | "markdown" | "mdx" => "markdown",
                    "html" | "htm" => "html",
                    "css" | "scss" => "css",
                    "sh" | "bash" | "zsh" => "bash",
                    "sql" => "sql",
                    _ => "text",
                })
        } else {
            self.language.highlighter()
        };
        self.editor.update(cx, |state, cx| {
            state.set_highlighter(highlighter, cx);
            state.lsp_mut().completion_provider = if rust {
                Some(Rc::new(rust::Completions))
            } else {
                None
            };
        });
    }
    fn schedule_colors(&mut self) {
        if matches!(self.language, Language::Other(_)) {
            self.color_due = Some(Instant::now() + Duration::from_millis(120));
        }
    }
    pub fn color_source(&mut self, cx: &mut Context<Self>) {
        let colors = crate::theme::Colors::new(cx.theme().is_dark());
        let keyword: Hsla = rgb(colors.accent).into();
        let literal: Hsla = rgb(colors.secondary).into();
        let comment: Hsla = rgb(colors.muted).into();
        if self.language != Language::Mini {
            use crate::external::Tone;
            let colors = self
                .source_colors
                .iter()
                .map(|(range, tone)| {
                    let color = match tone {
                        Tone::Keyword => keyword,
                        Tone::Literal => literal,
                        Tone::Comment => comment,
                    };
                    TextDecoration::new(
                        range.clone(),
                        HighlightStyle {
                            color: Some(color),
                            ..Default::default()
                        },
                    )
                })
                .collect();
            self.syntax.set(colors, cx);
            return;
        }
        let mut decorations = vec![];
        let mut previous = 0;
        for token in tokens_for_highlighting(&self.source) {
            let gap = &self.source[previous..token.span.start];
            if gap.contains("//") || gap.contains("/*") {
                decorations.push(TextDecoration::new(
                    previous..token.span.start,
                    HighlightStyle {
                        color: Some(comment),
                        ..Default::default()
                    },
                ));
            }
            let color = match token.kind {
                TokenKind::Let
                | TokenKind::If
                | TokenKind::Else
                | TokenKind::While
                | TokenKind::Print => Some(keyword),
                TokenKind::Integer(_) | TokenKind::True | TokenKind::False => Some(literal),
                _ => None,
            };
            if let Some(color) = color {
                decorations.push(TextDecoration::new(
                    token.span.range(),
                    HighlightStyle {
                        color: Some(color),
                        ..Default::default()
                    },
                ));
            }
            previous = token.span.end;
        }
        self.syntax.set(decorations, cx);
    }
    pub fn external_target(&self) -> Option<(crate::dialect::Dialect, PathBuf)> {
        let Language::Other(d) = self.language else {
            return None;
        };
        let path = self.path.as_ref()?;
        d.runnable(path).then(|| (d, path.clone()))
    }

    pub fn inspect_file(&mut self, artifact: bool, cx: &mut Context<Self>) {
        if self.lab.active.is_some() {
            return;
        }
        self.lab.visible = false;
        let Language::Other(d) = self.language else {
            return;
        };
        if self.running {
            return;
        }
        if artifact && self.dirty() {
            self.status = "Save changes before requesting compiler output".into();
            cx.notify();
            return;
        }
        self.cancellation.cancel();
        self.cancellation = Cancellation::default();
        self.generation += 1;
        let token = self.cancellation.clone();
        let generation = self.generation;
        let sender = self.sender.clone();
        let source = self.source.clone();
        let path = self.path.clone();
        let optimized = self.optimizing;
        self.compiling = true;
        self.inspection = if artifact {
            d.artifact()
        } else {
            Some("Syntax tree")
        };
        self.status = format!("Inspecting {}…", d.name());
        thread::spawn(move || {
            let mut colors = vec![];
            let result = if artifact {
                path.ok_or_else(|| anyhow::anyhow!("Save your source first"))
                    .and_then(|path| d.inspect(&path, optimized, &token))
            } else {
                crate::external::syntax(d, &source, &token, &mut colors)
            };
            let _ = sender.send(Message::Inspected(
                generation,
                result.map_err(|e| format!("{e:#}")),
                colors,
            ));
        });
        cx.notify();
    }
    pub fn start_compile(&mut self, cx: &mut Context<Self>) {
        if let Some(task) = self.toolbar_tasks().build {
            return self.start_task(task, cx);
        }
        if self.lab.active.is_some() {
            return;
        }
        self.lab.visible = false;
        if !self.document_open {
            return;
        }
        if self.language == Language::Text {
            self.status = "Select a supported source file to compile or inspect".into();
            cx.notify();
            return;
        }
        let cargo = self.cargo_compile_root().map(PathBuf::from);
        if let Some(root) = &cargo
            && self.tab_infos().iter().any(|tab| {
                tab.dirty && tab.path.as_ref().is_some_and(|path| path.starts_with(root))
            })
        {
            self.status = "Save project changes with ⌘S before compiling Cargo".into();
            cx.notify();
            return;
        }
        self.selection_inspection.dismiss();
        self.pipeline_visible = true;
        self.output_visible = true;
        self.analysis.visible = false;
        self.profiler.visible = false;
        if matches!(self.language, Language::Other(_)) {
            self.inspect_file(false, cx);
            return;
        }
        self.profiler = Default::default();
        self.cancellation.cancel();
        self.run_cancellation.cancel();
        self.generation += 1;
        self.cancellation = Cancellation::default();
        self.run_cancellation = Cancellation::default();
        self.compiling = true;
        self.running = false;
        self.playing = false;
        self.reset_compilation(cx);
        self.status = "Compiling source…".into();
        let generation = self.generation;
        let source = self.source.clone();
        let token = self.cancellation.clone();
        let options = CompileOptions {
            optimization: if self.optimizing {
                Optimization::Basic
            } else {
                Optimization::None
            },
            cancellation: token.clone(),
            ..Default::default()
        };
        let sender = self.sender.clone();
        if self.language == Language::Rust {
            let optimizing = self.optimizing;
            let path = self.path.clone();
            self.status = if cargo.is_some() {
                "Building Cargo project…".into()
            } else {
                "Building Rust with rustc…".into()
            };
            thread::spawn(move || {
                let result = match (cargo, path) {
                    (Some(root), Some(path)) => {
                        rust_pipeline::build_cargo(&root, &path, &source, &token)
                    }
                    _ => rust::build(&source, optimizing, &token),
                }
                .map(Box::new)
                .map_err(|e| format!("{e:#}"));
                let _ = sender.send(Message::RustCompiled(generation, result));
            });
            cx.notify();
            return;
        }
        thread::spawn(move || {
            let report = compile(&source, &options);
            let assembly = report.assembly.as_ref().map(|a| a.text.clone());
            let succeeded = report.succeeded();
            if sender
                .send(Message::Compiled(generation, Box::new(report)))
                .is_err()
            {
                return;
            }
            if succeeded && !token.is_cancelled() {
                let result = native::build(
                    &source,
                    &assembly.expect("successful compilation has assembly"),
                    &token,
                )
                .map_err(|e| format!("{e:#}"));
                let _ = sender.send(Message::Built(generation, result));
            }
        });
        cx.notify();
    }
    pub fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Invalidation can happen without a Window. Release the old editor
        // buffer on the next tick, before processing new inspection results.
        if self.rust_report.is_none() && self.inspection.is_none() {
            self.clear_artifact_editor(window, cx);
        }
        self.tick_selection(window, cx);
        if self.terminal.poll(cx.theme().is_dark())
            && self.output_visible
            && self.bottom == BottomTab::Terminal
        {
            cx.notify();
        }
        if self.color_due.is_some_and(|due| Instant::now() >= due)
            && let Language::Other(dialect) = self.language
        {
            self.color_due = None;
            self.color_cancellation = Cancellation::default();
            let token = self.color_cancellation.clone();
            let generation = self.generation;
            let sender = self.sender.clone();
            let source = self.source.clone();
            thread::spawn(move || {
                if let Ok(colors) = crate::external::syntax_colors(dialect, &source, &token) {
                    let _ = sender.send(Message::Colored(generation, colors));
                }
            });
        }
        let mut changed = false;
        while let Ok(message) = self.receiver.try_recv() {
            match message {
                Message::Colored(generation, colors) if generation == self.generation => {
                    self.source_colors = colors;
                    self.color_source(cx);
                    changed = true;
                }
                Message::Inspected(generation, result, colors)
                    if generation == self.generation && !self.cancellation.is_cancelled() =>
                {
                    self.compiling = false;
                    if self.inspection == Some("Syntax tree") {
                        self.source_colors = colors;
                        self.color_source(cx);
                    }
                    self.status = if result.is_ok() {
                        format!(
                            "{} · {}",
                            self.language.name(),
                            self.inspection.unwrap_or("Ready")
                        )
                    } else {
                        "Inspection failed".into()
                    };
                    self.rust_output.update(cx, |state, cx| {
                        state.set_value(result.unwrap_or_else(|e| e), window, cx)
                    });
                    self.refresh_rust_output_gutter(cx);
                    changed = true;
                }
                Message::RustCompiled(generation, result) if generation == self.generation => {
                    self.compiling = false;
                    if self.cancellation.is_cancelled() {
                        self.run_after_build = false;
                        self.inspection = None;
                        self.status = "Compilation stopped".into();
                        changed = true;
                        continue;
                    }
                    match result {
                        Ok(mut report) => {
                            self.build_log = report.log.clone();
                            let succeeded = report.succeeded();
                            let cargo = report.cargo_success.is_some();
                            self.native = report.native.take().map(Arc::new);
                            let warnings = report.diagnostics.iter().filter(|d| d.warning).count();
                            let name = if cargo { "Cargo" } else { "Rust" };
                            self.status = if succeeded {
                                if cargo {
                                    self.bottom = BottomTab::Build;
                                }
                                format!("{name} build ready · {warnings} warnings")
                            } else {
                                if report.diagnostics.is_empty() {
                                    self.bottom = BottomTab::Build;
                                    format!("{name} build failed · inspect build log")
                                } else {
                                    self.bottom = BottomTab::Diagnostics;
                                    format!("{name} build failed · inspect diagnostics")
                                }
                            };
                            let styles = report
                                .diagnostics
                                .iter()
                                .filter_map(|d| {
                                    let span = d.span?;
                                    Some(TextDecoration::new(
                                        span.range(),
                                        HighlightStyle {
                                            underline: Some(UnderlineStyle {
                                                thickness: px(1.),
                                                color: Some(
                                                    rgb(if d.warning {
                                                        crate::theme::Colors::new(
                                                            cx.theme().is_dark(),
                                                        )
                                                        .warning
                                                    } else {
                                                        crate::theme::Colors::new(
                                                            cx.theme().is_dark(),
                                                        )
                                                        .error
                                                    })
                                                    .into(),
                                                ),
                                                wavy: true,
                                            }),
                                            ..Default::default()
                                        },
                                    ))
                                })
                                .collect();
                            self.errors.set(styles, cx);
                            self.report = Some(rust_pipeline::take_visual_report(
                                &self.source,
                                &mut report,
                                succeeded,
                            ));
                            if cargo && !self.phase_available(self.phase) {
                                self.phase = Phase::Native;
                            }
                            self.rust_report = Some(*report);
                            let cursor = self
                                .report
                                .as_ref()
                                .and_then(|r| r.trace.last_in(self.phase))
                                .unwrap_or_else(|| self.event_count());
                            self.filter_trace();
                            self.seek(cursor, window, cx);
                            self.fit_graph();
                            if std::mem::take(&mut self.run_after_build) && self.native.is_some() {
                                self.run_program(cx);
                            }
                        }
                        Err(message) => {
                            self.run_after_build = false;
                            self.build_log = message;
                            self.bottom = BottomTab::Build;
                            self.status = "Rust build failed · inspect build log".into();
                        }
                    }
                    changed = true;
                }
                Message::Formatted(generation, result) if generation == self.generation => {
                    self.formatting = false;
                    match result {
                        Ok(source) => {
                            if source != self.source {
                                let position = self.editor.read(cx).cursor_position();
                                self.source = source.clone();
                                self.invalidate(cx);
                                self.editor.update(cx, |state, cx| {
                                    state.replace_all(source, window, cx);
                                    state.set_cursor_position(position, window, cx);
                                });
                            }
                            self.status = "Rust source formatted".into();
                        }
                        Err(message) => {
                            self.build_log = message;
                            self.bottom = BottomTab::Build;
                            self.status = "Formatting failed · inspect build log".into();
                        }
                    }
                    changed = true;
                }
                Message::Compiled(generation, report) if generation == self.generation => {
                    let succeeded = report.succeeded();
                    let cursor = report
                        .trace
                        .last_in(self.phase)
                        .unwrap_or(report.trace.events.len());
                    self.status = if succeeded {
                        "Assembling and linking ARM64…".into()
                    } else {
                        "Compilation stopped · inspect diagnostics".into()
                    };
                    self.compiling = succeeded;
                    if self.cancellation.is_cancelled() {
                        self.compiling = false;
                        self.inspection = None;
                        self.status = "Compilation stopped".into();
                    }
                    if !succeeded {
                        self.bottom = BottomTab::Diagnostics;
                    }
                    let error_styles = report
                        .diagnostics
                        .iter()
                        .map(|d| {
                            let end = if d.span.start == d.span.end {
                                self.source[d.span.start..]
                                    .chars()
                                    .next()
                                    .map_or(d.span.end, |c| d.span.end + c.len_utf8())
                            } else {
                                d.span.end
                            };
                            TextDecoration::new(
                                d.span.start..end,
                                HighlightStyle {
                                    underline: Some(UnderlineStyle {
                                        thickness: px(1.),
                                        color: Some(
                                            rgb(crate::theme::Colors::new(cx.theme().is_dark())
                                                .error)
                                            .into(),
                                        ),
                                        wavy: true,
                                    }),
                                    ..Default::default()
                                },
                            )
                        })
                        .collect();
                    self.errors.set(error_styles, cx);
                    self.report = Some(*report);
                    self.filter_trace();
                    self.seek(cursor, window, cx);
                    self.fit_graph();
                    changed = true;
                }
                Message::Built(generation, result) if generation == self.generation => {
                    self.compiling = false;
                    if self.cancellation.is_cancelled() {
                        self.native = None;
                        self.inspection = None;
                        self.status = "Compilation stopped".into();
                        changed = true;
                        continue;
                    }
                    match result {
                        Ok(artifact) => {
                            self.build_log = artifact.log.clone();
                            self.status = "Build ready · ARM64 native".into();
                            self.native = Some(Arc::new(artifact));
                            self.append_build(
                                "Assemble",
                                "Apple clang assembled program.s into program.o",
                                0,
                            );
                            self.append_build(
                                "Link",
                                "Linked the generated object with the bundled runtime",
                                1,
                            );
                            self.append_build(
                                "Disassemble",
                                "Read instruction bytes from the native Mach-O executable",
                                2,
                            );
                        }
                        Err(message) => {
                            self.build_log = message.clone();
                            self.status = "Native build failed · inspect build log".into();
                            self.bottom = BottomTab::Build;
                            self.append_build("Build failed", &message, 0);
                        }
                    }
                    self.filter_trace();
                    let value = if self.event_count() == 0 {
                        0.
                    } else {
                        self.cursor as f32 / self.event_count() as f32
                    };
                    self.slider
                        .update(cx, |state, cx| state.set_value(value, window, cx));
                    changed = true;
                }
                Message::Output(generation, stream, text) if generation == self.generation => {
                    match stream {
                        Stream::Stdout => self.stdout.push_str(&text),
                        Stream::Stderr => self.stderr.push_str(&text),
                    }
                    self.append_console(stream, &text);
                    changed = true;
                }
                Message::LabProgress(message) => {
                    self.lab_progress(message);
                    changed = true;
                }
                Message::LabCompleted(directory, result) => {
                    self.lab_completed(directory, *result);
                    changed = true;
                }
                Message::Profiled(generation, result) if generation == self.generation => {
                    self.running = false;
                    self.profiler.active = None;
                    self.status = if self.run_cancellation.is_cancelled() {
                        "Profile stopped"
                    } else if result.is_ok() {
                        "Profile ready"
                    } else {
                        "Profile failed"
                    }
                    .into();
                    if let Ok(report) = &result
                        && !self.run_cancellation.is_cancelled()
                    {
                        let slot = usize::from(report.mode == crate::profile::Mode::Heap);
                        self.profiler.previous = std::mem::replace(
                            &mut self.profile_history[slot],
                            report.metrics.clone(),
                        );
                    }
                    self.profiler.result = Some(if self.run_cancellation.is_cancelled() {
                        Err("Capture stopped".into())
                    } else {
                        result
                    });
                    changed = true;
                }
                Message::Finished(generation, result) if generation == self.generation => {
                    self.running = false;
                    self.status = match result {
                        Ok(result) => match result.stopped {
                            Some(StopReason::Cancelled) => "Program stopped".into(),
                            Some(StopReason::Timeout) => {
                                "Program stopped · 10-second timeout".into()
                            }
                            Some(StopReason::OutputLimit) => {
                                "Program stopped · 1 MiB output limit".into()
                            }
                            None => format!(
                                "Program exited with status {}",
                                result.code.map_or("signal".into(), |c| c.to_string())
                            ),
                        },
                        Err(message) => {
                            self.append_console(Stream::Stderr, &message);
                            self.stderr.push_str(&message);
                            "Could not run executable".into()
                        }
                    };
                    changed = true;
                }
                Message::AnalysisProgress(generation, percent)
                    if generation == self.project_generation && self.analysis.running =>
                {
                    self.analysis.percent = percent;
                    changed = true;
                }
                Message::Analyzed(generation, report, cache)
                    if generation == self.project_generation =>
                {
                    self.analysis.running = false;
                    self.analysis.percent = 100;
                    self.analysis.issues = report.scopes.is_empty() && !report.issues.is_empty();
                    self.analysis.query = self.analysis_search.read(cx).value().to_string();
                    self.analysis.cache = cache;
                    self.analysis.report = Some(report);
                    self.analysis.sort();
                    changed = true;
                }
                Message::SelectionInspected(request, report)
                    if self.selection_inspection.accepts(request) =>
                {
                    self.selection_inspection.report = Some(report);
                    changed = true;
                }
                Message::SelectionMachine(request, result)
                    if self.selection_inspection.accepts(request) =>
                {
                    self.selection_inspection.machine_running = false;
                    if let Some(report) = &mut self.selection_inspection.report {
                        report.machine = result;
                    }
                    changed = true;
                }
                Message::Opened(request, path, result) if request == self.open_request => {
                    match result {
                        Ok(source) => {
                            self.replace_source(source, Some(path), window, cx);
                            self.pipeline_visible = false;
                            if self.bottom != BottomTab::Terminal {
                                self.output_visible = false;
                            }
                            if let Some((id, line)) = self.open_line.take()
                                && id == request
                            {
                                self.select_line(line, window, cx);
                            }
                            if self.cargo_root().is_some() {
                                self.status = "Cargo project · ⌘R runs the saved project".into();
                            } else {
                                self.status =
                                    format!("{} file opened · ⌘S save", self.language.name());
                            }
                        }
                        Err(message) => {
                            self.status = format!("Could not open file: {message}");
                        }
                    }
                    changed = true;
                }
                Message::DirectoryLoaded(generation, path, result)
                    if generation == self.project_generation =>
                {
                    if let Some(project) = &mut self.project {
                        project.loaded(path, result);
                    }
                    changed = true;
                }
                Message::Saved(document_id, source, path, result) => {
                    self.pending_saves.remove(&document_id);
                    match result {
                        Ok(()) => {
                            let in_project = self
                                .project
                                .as_ref()
                                .is_some_and(|project| path.starts_with(&project.root));
                            let language = Language::from_path(&path);
                            if self.document_open && document_id == self.document_id {
                                if self.language != language || self.path.as_ref() != Some(&path) {
                                    self.invalidate(cx);
                                    self.language = language;
                                }
                                self.path = Some(path);
                                self.configure_language(cx);
                                self.color_source(cx);
                                self.schedule_colors();
                                self.saved_source = source;
                                self.status = "Source saved".into();
                            } else if let Some(tab) =
                                self.tabs.iter_mut().find(|tab| tab.id == document_id)
                            {
                                tab.path = Some(path);
                                tab.saved_source = source;
                                tab.language = language;
                                self.status = "Source saved".into();
                            }
                            if in_project {
                                self.refresh_project(cx);
                            }
                        }
                        Err(message) => self.status = format!("Could not save: {message}"),
                    };
                    changed = true;
                }
                _ => {}
            }
        }
        if self.playing
            && self.last_step.elapsed() >= Duration::from_secs_f32(1. / self.speed as f32)
        {
            if self.cursor < self.event_count() {
                self.seek(self.cursor + 1, window, cx);
            } else {
                self.playing = false;
            }
            self.last_step = Instant::now();
            changed = true;
        }
        if changed {
            self.update_title(window);
            cx.notify();
        }
    }
    fn append_build(&mut self, operation: &str, detail: &str, index: usize) {
        if let Some(report) = &mut self.report {
            let id = ArtifactId::Native(index);
            let item = VisualItem {
                id,
                phase: Phase::Native,
                kind: ItemKind::Build,
                label: operation.into(),
                detail: detail.into(),
                span: None,
                parent: None,
                links: if index < 2 {
                    vec![ArtifactId::Native(index + 1)]
                } else {
                    vec![]
                },
                changed: false,
            };
            report.trace.append(TraceEvent {
                phase: Phase::Native,
                operation: operation.into(),
                explanation: detail.into(),
                span: None,
                focus: Some(id),
                changes: vec![Change::put(item)],
            });
        }
    }
    pub fn filter_trace(&mut self) {
        let query = self.query.to_lowercase();
        self.trace_rows = self
            .report
            .as_ref()
            .map(|r| {
                r.trace
                    .events
                    .iter()
                    .enumerate()
                    .filter(|(i, e)| {
                        (self.all_phases || e.phase == self.phase)
                            && (query.is_empty()
                                || e.operation.to_lowercase().contains(&query)
                                || e.explanation.to_lowercase().contains(&query)
                                || format!("{}", i + 1).contains(&query))
                    })
                    .map(|(i, _)| i)
                    .collect()
            })
            .unwrap_or_default();
    }
    pub fn seek(&mut self, cursor: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(report) = &self.report else {
            return;
        };
        self.cursor = cursor.min(report.trace.events.len());
        self.state = report.trace.state_at(self.cursor);
        let (phase, focus, span) = self
            .current_event()
            .map_or((Phase::Lexing, None, None), |e| (e.phase, e.focus, e.span));
        let old_phase = self.phase;
        self.phase = phase;
        self.selected = focus;
        if self.phase != old_phase {
            self.mode = DetailMode::Main;
            self.filter_trace();
        }
        self.diagram = if self.language == Language::Rust {
            Diagram::build_rust(&self.state, self.phase)
        } else {
            Diagram::build(&self.state, self.phase, self.mode)
        };
        if self.phase != old_phase {
            self.fit_graph();
        }
        self.highlight_span(span, cx);
        let value = if self.event_count() == 0 {
            0.
        } else {
            self.cursor as f32 / self.event_count() as f32
        };
        self.slider
            .update(cx, |state, cx| state.set_value(value, window, cx));
        if let Some(index) = self.trace_rows.iter().position(|i| *i + 1 == self.cursor) {
            self.trace_scroll
                .scroll_to_item(index, ScrollStrategy::Center);
        }
        if self.language == Language::Rust && (self.text_view || self.phase != old_phase) {
            self.show_rust_artifact(0, window, cx);
        }
        cx.notify();
    }
    pub fn jump_phase(&mut self, phase: Phase, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(cursor) = self.report.as_ref().and_then(|r| r.trace.last_in(phase)) {
            self.playing = false;
            self.seek(cursor, window, cx);
            self.fit_graph();
        } else if self.language == Language::Rust {
            self.phase = phase;
            self.diagram = Diagram::default();
            self.selected = None;
            self.highlight.clear(cx);
            self.show_rust_artifact(0, window, cx);
            self.filter_trace();
            cx.notify();
        }
    }
    pub fn step(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        self.playing = false;
        self.seek(self.cursor.saturating_add_signed(delta), window, cx);
    }
    pub fn phase_step(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let index = Phase::ALL
            .iter()
            .position(|p| *p == self.phase)
            .unwrap_or(0);
        let next = index.saturating_add_signed(delta).min(Phase::ALL.len() - 1);
        self.jump_phase(Phase::ALL[next], window, cx);
    }
    pub fn select(&mut self, id: ArtifactId, cx: &mut Context<Self>) {
        self.selected = Some(id);
        let span = self.state.items.get(&id).and_then(|v| v.span);
        self.highlight_span(span, cx);
        cx.notify();
    }
    fn highlight_span(&mut self, span: Option<Span>, cx: &mut Context<Self>) {
        let color: Hsla = rgb(crate::theme::Colors::new(cx.theme().is_dark()).accent).into();
        self.highlight.set(
            span.filter(|s| s.start < s.end)
                .map(|s| {
                    vec![
                        RangeDecoration::new(s.range())
                            .with_style(RangeDecorationStyle::Fill)
                            .with_color(color.alpha(0.2)),
                    ]
                })
                .unwrap_or_default(),
            cx,
        );
    }
    pub fn fit_graph(&mut self) {
        // Phase changes favor readable labels; very large graphs remain pannable.
        self.fit_zoom_floor = Some(0.75);
        self.refit_graph();
        if self.language == Language::Rust
            && matches!(self.phase, Phase::Parsing | Phase::Semantic)
            && let Some(root) = self
                .diagram
                .nodes
                .iter()
                .find(|node| node.item.parent.is_none())
        {
            self.pan = (
                f32::from(self.viewport.get().width) * 0.5
                    - (root.x + root.width * 0.5) * self.zoom,
                24. - root.y * self.zoom,
            );
        }
    }
    pub fn fit_overview(&mut self) {
        self.fit_zoom_floor = Some(0.15);
        self.refit_graph();
    }
    pub fn refit_graph(&mut self) {
        let Some(minimum_zoom) = self.fit_zoom_floor else {
            return;
        };
        let viewport = self.viewport.get();
        let width = f32::from(viewport.width).max(300.);
        let height = f32::from(viewport.height).max(200.);
        self.zoom = ((width - 48.) / self.diagram.width.max(1.))
            .min((height - 48.) / self.diagram.height.max(1.))
            .clamp(minimum_zoom, 1.2);
        self.pan = (
            ((width - self.diagram.width * self.zoom) * 0.5).max(0.),
            ((height - self.diagram.height * self.zoom) * 0.5).max(0.),
        );
    }
    pub fn zoom_by(&mut self, factor: f32) {
        self.fit_zoom_floor = None;
        let old = self.zoom;
        let next = (old * factor).clamp(0.12, 2.);
        let size = self.viewport.get();
        let center = (f32::from(size.width) * 0.5, f32::from(size.height) * 0.5);
        self.pan = (
            center.0 - (center.0 - self.pan.0) * next / old,
            center.1 - (center.1 - self.pan.1) * next / old,
        );
        self.zoom = next;
    }
    pub fn focus_selection(&mut self, cx: &mut Context<Self>) {
        if let Some(node) = self.diagram.nodes.iter().find(|n| {
            Some(n.item.id) == self.selected || n.rows.iter().any(|r| Some(r.id) == self.selected)
        }) {
            self.fit_zoom_floor = None;
            self.zoom = 1.;
            let size = self.viewport.get();
            self.pan = (
                f32::from(size.width) * 0.5 - node.x - node.width * 0.5,
                f32::from(size.height) * 0.5 - node.y - node.height * 0.5,
            );
            cx.notify();
        }
    }
    pub fn navigate_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let items = self
            .diagram
            .nodes
            .iter()
            .flat_map(|n| std::iter::once(n.item.id).chain(n.rows.iter().map(|r| r.id)))
            .collect::<Vec<_>>();
        if items.is_empty() {
            return;
        }
        let current = items
            .iter()
            .position(|v| Some(*v) == self.selected)
            .unwrap_or(0);
        let index = current.saturating_add_signed(delta).min(items.len() - 1);
        self.select(items[index], cx);
        self.focus_selection(cx);
    }
    pub fn change_mode(&mut self, mode: DetailMode, cx: &mut Context<Self>) {
        self.mode = mode;
        self.diagram = if self.language == Language::Rust {
            Diagram::build_rust(&self.state, self.phase)
        } else {
            Diagram::build(&self.state, self.phase, self.mode)
        };
        self.fit_graph();
        cx.notify();
    }
    pub fn toggle_playback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.event_count() == 0 {
            return;
        }
        if self.cursor == self.event_count() {
            self.seek(0, window, cx);
        }
        self.playing = !self.playing;
        self.last_step = Instant::now();
        cx.notify();
    }
    pub fn cargo_compile_root(&self) -> Option<&std::path::Path> {
        if self.language != Language::Rust {
            return None;
        }
        // A module can belong to a Cargo package even when opened directly.
        self.path
            .as_ref()?
            .ancestors()
            .skip(1)
            .find(|dir| dir.join("Cargo.toml").is_file())
    }

    pub fn cargo_root(&self) -> Option<&std::path::Path> {
        if let Some(root) = self.cargo_compile_root() {
            return Some(root);
        }
        let project = self.project.as_ref()?;
        if !project.cargo || matches!(self.language, Language::Mini | Language::Other(_)) {
            return None;
        }
        match &self.path {
            Some(path) if path == &project.root.join("Cargo.toml") => Some(&project.root),
            None if self.project_document == Some(self.document_id) && !self.dirty() => {
                Some(&project.root)
            }
            _ => None,
        }
    }

    pub fn profile_program(&mut self, mode: crate::profile::Mode, cx: &mut Context<Self>) {
        if self.lab.active.is_some() {
            return;
        }
        self.lab.visible = false;
        let root = self.cargo_root().map(std::path::Path::to_owned);
        let external = self.external_target();
        if self.running
            || self.compiling
            || ((root.is_some() || external.is_some()) && self.dirty())
            || (root.is_none() && self.native.is_none() && external.is_none())
        {
            return;
        }
        let artifact = self.native.clone();
        self.run_cancellation = Cancellation::default();
        let token = self.run_cancellation.clone();
        let sender = self.sender.clone();
        let generation = self.generation;
        self.playing = false;
        self.running = true;
        self.console.clear();
        self.stdout.clear();
        self.stderr.clear();
        self.bottom = BottomTab::Output;
        let release = if external.is_some() {
            self.optimizing
        } else {
            self.profiler.release
        };
        self.profiler = crate::profile::View {
            release,
            visible: true,
            active: Some(mode),
            ..Default::default()
        };
        self.status = "Profiling…".into();
        thread::spawn(move || {
            let result = crate::profile::capture(
                mode,
                release,
                root.as_deref(),
                artifact.as_ref().map(|a| a.executable.as_path()),
                external.as_ref().map(|(d, path)| (*d, path.as_path())),
                &token,
                |stream, text| {
                    let _ = sender.send(Message::Output(generation, stream, text.into()));
                },
            )
            .map_err(|e| format!("{e:#}"));
            let _ = sender.send(Message::Profiled(generation, result));
        });
        cx.notify();
    }
    pub fn run_program(&mut self, cx: &mut Context<Self>) {
        if let Some(task) = self.toolbar_tasks().run {
            return self.start_task(task, cx);
        }
        if self.lab.active.is_some() {
            return;
        }
        self.lab.visible = false;
        if self.running || (!self.document_open && self.cargo_root().is_none()) {
            return;
        }
        self.profiler.visible = false;
        self.analysis.visible = false;
        self.output_visible = true;
        if let Some((d, path)) = self.external_target() {
            if self.dirty() {
                self.status = "Save edits with ⌘S before running".into();
                cx.notify();
                return;
            }
            if self.compiling {
                return;
            }
            self.running = true;
            self.stdout.clear();
            self.stderr.clear();
            self.console.clear();
            self.bottom = BottomTab::Output;
            self.status = format!("Running {}…", d.name());
            self.run_cancellation = Cancellation::default();
            let token = self.run_cancellation.clone();
            let generation = self.generation;
            let sender = self.sender.clone();
            let optimized = self.optimizing;
            thread::spawn(move || {
                let result = (|| -> anyhow::Result<_> {
                    let dir = tempfile::tempdir()?;
                    let mut cmd = d.prepare(&path, dir.path(), optimized, &token)?;
                    anyhow::ensure!(!token.is_cancelled(), "Stopped");
                    native::execute(&mut cmd, &token, Duration::from_secs(10), |stream, text| {
                        let _ = sender.send(Message::Output(generation, stream, text.into()));
                    })
                })()
                .map_err(|e| format!("{e:#}"));
                let _ = sender.send(Message::Finished(generation, result));
            });
            cx.notify();
            return;
        }
        let root = self.cargo_root().map(std::path::Path::to_owned);
        if root.is_some() {
            if self.dirty() {
                self.status = "Save changes with ⌘S before running Cargo".into();
                cx.notify();
                return;
            }
            self.invalidate(cx);
        } else if self.native.is_none() {
            if self.language == Language::Rust {
                if !self.compiling {
                    let pipeline_visible = self.pipeline_visible;
                    self.start_compile(cx);
                    self.pipeline_visible = pipeline_visible;
                }
                self.run_after_build = true;
                self.bottom = BottomTab::Output;
                self.status = "Building Rust before running…".into();
                cx.notify();
            }
            return;
        }
        let artifact = self.native.clone();
        self.stdout.clear();
        self.stderr.clear();
        self.console.clear();
        self.bottom = BottomTab::Output;
        self.running = true;
        self.status = if let Some(root) = &root {
            format!("cargo run · {}", root.display())
        } else {
            "Running native executable…".into()
        };
        self.run_cancellation = Cancellation::default();
        let token = self.run_cancellation.clone();
        let sender = self.sender.clone();
        let generation = self.generation;
        thread::spawn(move || {
            let (mut command, timeout) = if let Some(root) = root {
                let mut command = std::process::Command::new(rust::tool("cargo"));
                command
                    .current_dir(&root)
                    .arg("run")
                    .arg("--manifest-path")
                    .arg(root.join("Cargo.toml"));
                (command, Duration::MAX)
            } else {
                let binary = &artifact
                    .as_ref()
                    .expect("checked native artifact")
                    .executable;
                (std::process::Command::new(binary), Duration::from_secs(10))
            };
            let result = native::execute(&mut command, &token, timeout, |stream, text| {
                let _ = sender.send(Message::Output(generation, stream, text.into()));
            })
            .map_err(|e| format!("{e:#}"));
            let _ = sender.send(Message::Finished(generation, result));
        });
        cx.notify();
    }
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.lab.cancel.cancel();
        self.run_after_build = false;
        self.run_cancellation.cancel();
        if self.compiling {
            self.cancellation.cancel();
            self.compiling = false;
            self.inspection = None;
            self.status = "Compilation stopped".into();
        }
        self.playing = false;
        cx.notify();
    }
    fn append_console(&mut self, stream: Stream, text: &str) {
        for piece in text.split_inclusive('\n') {
            let complete = piece.ends_with('\n');
            let content = piece.strip_suffix('\n').unwrap_or(piece);
            if let Some(last) = self
                .console
                .last_mut()
                .filter(|line| line.stream == stream && !line.complete)
            {
                last.text.push_str(content);
                last.complete = complete;
            } else {
                self.console.push(ConsoleLine {
                    stream,
                    text: content.into(),
                    complete,
                });
            }
        }
    }
    pub fn can_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.pending_saves.is_empty() {
            self.status = "Save in progress…".into();
            cx.notify();
            return false;
        }
        if !self.tab_infos().iter().any(|tab| tab.dirty) {
            return true;
        }
        if self.close_pending {
            return false;
        }
        self.close_pending = true;
        let answer = window.prompt(
            PromptLevel::Warning,
            "Discard unsaved source changes?",
            Some("Save your source before closing to keep your edits."),
            &["Cancel", "Discard edits"],
            cx,
        );
        cx.spawn_in(window, async move |view, cx| {
            let discard = answer.await == Ok(1);
            let _ = view.update_in(cx, |this, window, cx| {
                this.close_pending = false;
                if discard {
                    this.saved_source = this.source.clone();
                    for tab in &mut this.tabs {
                        tab.saved_source = tab.source.clone();
                    }
                    window.remove_window();
                }
                cx.notify();
            });
        })
        .detach();
        false
    }
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.can_close(window, cx) {
            window.remove_window();
        }
    }
    pub fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let theme = if cx.theme().is_dark() {
            ThemePreference::Light
        } else {
            ThemePreference::Dark
        };
        self.set_theme_preference(theme, window, cx);
    }
    pub fn active_section(&self) -> Section {
        if self.lab.visible {
            Section::Lab
        } else if self.profiler.visible {
            Section::Profiler
        } else if self.analysis.visible && self.analysis.graph_visible {
            Section::Graph
        } else if self.analysis.visible {
            Section::Analysis
        } else if self.pipeline_visible {
            Section::Compiler
        } else {
            Section::Editor
        }
    }
    pub fn show_section(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        self.lab.visible = false;
        match section {
            Section::Lab => {
                self.show_lab(window, cx);
                return;
            }
            Section::Editor => {
                self.profiler.visible = false;
                self.analysis.visible = false;
                self.pipeline_visible = false;
                if self.document_open {
                    self.editor.update(cx, |state, cx| state.focus(window, cx));
                } else {
                    window.focus(&self.focus, cx);
                }
            }
            Section::Compiler => {
                self.profiler.visible = false;
                self.analysis.visible = false;
                self.pipeline_visible = true;
                self.selection_inspection.dismiss();
                if self.document_open {
                    self.editor.update(cx, |state, cx| state.focus(window, cx));
                } else {
                    window.focus(&self.focus, cx);
                }
            }
            Section::Analysis | Section::Graph => {
                self.analysis.graph_visible = section == Section::Graph;
                if self.analysis.graph_visible && !self.analysis.visible {
                    self.analysis.graph_focus = self.project.as_ref().and_then(|project| {
                        self.path
                            .as_ref()?
                            .strip_prefix(&project.root)
                            .ok()
                            .map(PathBuf::from)
                    });
                }
                self.profiler.visible = false;
                self.selection_inspection.dismiss();
                if section == Section::Analysis && self.project.is_some() {
                    self.analyze_project(cx);
                    return;
                }
                self.playing = false;
                self.analysis.visible = true;
            }
            Section::Profiler => {
                self.analysis.visible = false;
                self.playing = false;
                self.selection_inspection.dismiss();
                self.profiler.visible = true;
            }
        }
        cx.notify();
    }
    pub fn toggle_inspector(&mut self, window: &Window, cx: &mut Context<Self>) {
        if window.viewport_size().width < px(if self.explorer_visible { 1420. } else { 1200. }) {
            self.narrow_inspector = !self.narrow_inspector;
        } else {
            self.inspector = !self.inspector;
        }
        cx.notify();
    }
    fn replace_source(
        &mut self,
        source: String,
        path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let language = path.as_deref().map_or(self.language, Language::from_path);
        self.open_document(source, path, language, window, cx);
    }
    pub fn load_example(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.load_language_example(Language::Mini, index, window, cx);
    }
    pub fn load_language_example(
        &mut self,
        language: Language,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let examples = if language == Language::Rust {
            rust::EXAMPLES
        } else {
            EXAMPLES
        };
        self.open_document(examples[index].1.into(), None, language, window, cx);
        self.example = index;
        self.phase = Phase::Parsing;
        self.bottom = BottomTab::Trace;
        self.start_compile(cx);
    }
    pub fn open_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_picker(window, cx);
    }
    pub fn open_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open project folder".into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Ok(Some(paths))) = answer.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = view.update_in(cx, |this, window, cx| {
                    this.set_project(path, cx);
                    window.focus(&this.explorer_focus, cx);
                });
            }
        })
        .detach();
    }
    fn set_project(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let section = self.active_section();
        self.analysis.cancel.cancel();
        self.analysis = Default::default();
        self.project_generation += 1;
        if self.profiler.active.is_some() {
            self.run_cancellation.cancel();
            self.generation += 1;
            self.running = false;
        }
        self.profiler = Default::default();
        self.profile_history = Default::default();
        self.project_document = Some(self.document_id);
        self.project = Some(Project::new(path.clone()));
        self.explorer_visible = true;
        self.explorer_cursor = Some(path.clone());
        self.explorer_scroll = UniformListScrollHandle::new();
        if !self.document_open {
            self.status = if self.cargo_root().is_some() {
                "Cargo project · ⌘R runs the saved project"
            } else {
                "Project opened · select a file or analyze codebase"
            }
            .into();
        }
        self.load_directory(path);
        self.analysis.visible = matches!(section, Section::Graph | Section::Analysis);
        self.analysis.graph_visible = section == Section::Graph;
        cx.notify();
    }
    fn load_directory(&self, path: PathBuf) {
        let generation = self.project_generation;
        let sender = self.sender.clone();
        thread::spawn(move || {
            let result = project::read_directory(&path).map_err(|error| error.to_string());
            let _ = sender.send(Message::DirectoryLoaded(generation, path, result));
        });
    }
    pub fn refresh_project(&mut self, cx: &mut Context<Self>) {
        if let Some(project) = &mut self.project {
            self.analysis.cancel.cancel();
            let previous = self
                .analysis
                .report
                .take()
                .map(|r| r.languages)
                .or_else(|| self.analysis.previous.take());
            self.analysis = crate::analysis::Browser {
                cache: std::mem::take(&mut self.analysis.cache),
                visible: self.analysis.visible,
                graph_visible: self.analysis.graph_visible,
                graph_focus: self.analysis.graph_focus.take(),
                by_bindings: self.analysis.by_bindings,
                sort_ascending: self.analysis.sort_ascending,
                previous,
                ..Default::default()
            };
            self.project_generation += 1;
            for path in project.refresh() {
                self.load_directory(path);
            }
            cx.notify();
        }
    }
    pub fn toggle_explorer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.explorer_visible = !self.explorer_visible;
        if self.explorer_visible {
            window.focus(&self.explorer_focus, cx);
        } else if self.document_open {
            self.editor.update(cx, |state, cx| state.focus(window, cx));
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }
    pub fn activate_project_row(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self
            .project
            .as_ref()
            .and_then(|project| project.rows.get(index))
            .cloned()
        else {
            return;
        };
        if matches!(row.kind, RowKind::Notice(_)) {
            return;
        }
        self.explorer_cursor = Some(row.path.clone());
        window.focus(&self.explorer_focus, cx);
        match row.kind {
            RowKind::Directory { .. } => {
                if self
                    .project
                    .as_mut()
                    .is_some_and(|project| project.toggle(&row.path))
                {
                    self.load_directory(row.path);
                }
            }
            RowKind::File => self.open_path(row.path, window, cx),
            RowKind::Notice(_) => {}
        }
        cx.notify();
    }
    pub fn move_in_explorer(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(project) = &self.project else {
            return;
        };
        let selectable: Vec<_> = project
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| !matches!(row.kind, RowKind::Notice(_)))
            .collect();
        if selectable.is_empty() {
            return;
        }
        let current = selectable
            .iter()
            .position(|(_, row)| Some(&row.path) == self.explorer_cursor.as_ref());
        let next = current.map_or(0, |index| {
            index.saturating_add_signed(delta).min(selectable.len() - 1)
        });
        let (index, row) = selectable[next];
        self.explorer_cursor = Some(row.path.clone());
        self.explorer_scroll
            .scroll_to_item(index, ScrollStrategy::Center);
        cx.notify();
    }
    pub fn open_in_explorer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.project.as_ref().and_then(|project| {
            project
                .rows
                .iter()
                .position(|row| Some(&row.path) == self.explorer_cursor.as_ref())
        }) {
            self.activate_project_row(index, window, cx);
        }
    }
    pub fn expand_in_explorer(
        &mut self,
        expand: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = &self.project else {
            return;
        };
        let Some(index) = project
            .rows
            .iter()
            .position(|row| Some(&row.path) == self.explorer_cursor.as_ref())
        else {
            return;
        };
        let row = &project.rows[index];
        if let RowKind::Directory { expanded } = row.kind {
            if expanded != expand {
                self.activate_project_row(index, window, cx);
                return;
            }
            if expand
                && project.rows.get(index + 1).is_some_and(|next| {
                    next.depth > row.depth && !matches!(next.kind, RowKind::Notice(_))
                })
            {
                self.move_in_explorer(1, cx);
                return;
            }
        }
        if !expand && row.path != project.root {
            self.explorer_cursor = row.path.parent().map(PathBuf::from);
            cx.notify();
        }
    }
    pub fn analyze_project(&mut self, cx: &mut Context<Self>) {
        if self.lab.active.is_some() {
            self.status = "Stop the lab experiment before rescanning".into();
            cx.notify();
            return;
        }
        let Some(project) = &self.project else { return };
        self.profiler.visible = false;
        self.analysis.visible = true;
        self.playing = false;
        if !self.analysis.running && self.analysis.report.is_none() {
            self.analysis.running = true;
            self.analysis.percent = 0;
            let root = project.root.clone();
            let generation = self.project_generation;
            let cancel = self.analysis.cancel.clone();
            let mut cache = std::mem::take(&mut self.analysis.cache);
            let sender = self.sender.clone();
            let worker = thread::Builder::new()
                .stack_size(32 * 1024 * 1024)
                .spawn(move || {
                    let report = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        crate::analysis::scan_with_progress(
                            &root,
                            &cancel,
                            Some(&mut cache),
                            |percent| {
                                let _ = sender.send(Message::AnalysisProgress(generation, percent));
                            },
                        )
                    }))
                    .unwrap_or_else(|_| crate::analysis::Report {
                        issues: vec!["Analysis stopped while parsing a file".into()],
                        ..Default::default()
                    });
                    if !cancel.is_cancelled() {
                        let _ = sender.send(Message::Analyzed(generation, report, cache));
                    }
                });
            if let Err(error) = worker {
                self.analysis.running = false;
                self.analysis.visible = false;
                self.status = format!("Cannot start analysis: {error}");
            }
        }
        cx.notify();
    }
    fn select_line(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        let start = self
            .source
            .split_inclusive('\n')
            .take(line.saturating_sub(1))
            .map(str::len)
            .sum::<usize>();
        let end = start + self.source[start..].lines().next().unwrap_or("").len();
        self.editor.update(cx, |state, cx| {
            state.set_selected_range(start..end, cx);
            state.focus(window, cx);
        });
    }
    pub fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_at(path, None, window, cx);
    }
    pub fn open_at(
        &mut self,
        path: PathBuf,
        line: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.lab.visible = false;
        self.analysis.visible = false;
        if let Some(id) = self.tab_for_path(&path) {
            self.select_tab(id, window, cx);
            if let Some(line) = line {
                self.select_line(line, window, cx);
            }
            self.status = format!("{} file selected", self.language.name());
            self.editor.update(cx, |state, cx| state.focus(window, cx));
            cx.notify();
            return;
        }
        if let Some((&id, _)) = self
            .pending_saves
            .iter()
            .find(|(_, pending)| pending.as_ref() == Some(&path))
        {
            self.select_tab(id, window, cx);
            return;
        }
        self.read_path(path, line, cx);
    }
    fn read_path(&mut self, path: PathBuf, line: Option<usize>, cx: &mut Context<Self>) {
        self.open_request += 1;
        let request = self.open_request;
        self.open_line = line.map(|line| (request, line));
        let sender = self.sender.clone();
        thread::spawn(move || {
            let result = project::read_file(&path).map_err(|error| error.to_string());
            let _ = sender.send(Message::Opened(request, path, result));
        });
        self.status = "Opening file…".into();
        cx.notify();
    }
    fn open_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open a UTF-8 text file".into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Ok(Some(paths))) = answer.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = view.update_in(cx, |this, window, cx| this.open_path(path, window, cx));
            }
        })
        .detach();
    }
    pub fn save_file(&mut self, mode: SaveMode, window: &mut Window, cx: &mut Context<Self>) {
        if !self.document_open || self.pending_saves.contains_key(&self.document_id) {
            return;
        }
        let source = self.source.clone();
        let document_id = self.document_id;
        if mode == SaveMode::Current
            && let Some(path) = self.path.clone()
        {
            self.write_document(document_id, source, path, cx);
            return;
        }
        let directory = self
            .path
            .as_ref()
            .and_then(|p| p.parent())
            .map(PathBuf::from)
            .or_else(|| self.project.as_ref().map(|project| project.root.clone()))
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/tmp")));
        let filename = self
            .path
            .as_ref()
            .and_then(|path| path.file_name())
            .and_then(|name| name.to_str())
            .unwrap_or(self.language.filename());
        let answer = cx.prompt_for_new_path(&directory, Some(filename));
        self.pending_saves.insert(document_id, None);
        cx.spawn_in(window, async move |view, cx| {
            let answer = answer.await;
            let _ = view.update_in(cx, |this, _, cx| {
                if let Ok(Ok(Some(path))) = answer {
                    this.write_document(document_id, source, path, cx);
                } else {
                    this.pending_saves.remove(&document_id);
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn write_document(&mut self, id: u64, source: String, path: PathBuf, cx: &mut Context<Self>) {
        let conflict = self.tab_for_path(&path).is_some_and(|other| other != id)
            || self
                .pending_saves
                .iter()
                .any(|(other, pending)| *other != id && pending.as_ref() == Some(&path));
        if conflict {
            self.pending_saves.remove(&id);
            self.status = "That file is already open in another tab".into();
            cx.notify();
            return;
        }
        self.pending_saves.insert(id, Some(path.clone()));
        self.status = "Saving…".into();
        let sender = self.sender.clone();
        thread::spawn(move || {
            let result = project::write_file(&path, &source).map_err(|e| e.to_string());
            let _ = sender.send(Message::Saved(id, source, path, result));
        });
        cx.notify();
    }
    fn clear_artifact_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.rust_output.read(cx).text().len() > 0 {
            self.rust_output
                .update(cx, |state, cx| state.set_value("", window, cx));
            self.refresh_rust_output_gutter(cx);
        }
    }

    pub fn show_rust_artifact(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.rust_artifact = index;
        if !self.text_view {
            self.clear_artifact_editor(window, cx);
        } else if let Some(report) = &self.rust_report {
            let text = if self.phase == Phase::Ir && index == 1 {
                &report.llvm
            } else if self.phase == Phase::Optimization && index == 1 {
                report.raw.get(&Phase::Ir).unwrap_or(&report.mir)
            } else if self.phase == Phase::Optimization {
                self.current_event()
                    .and_then(|event| event.explanation.split(" · ").next())
                    .and_then(|name| report.mir_snapshots.get(name))
                    .or_else(|| report.raw.get(&self.phase))
                    .unwrap_or(&report.mir)
            } else if self.phase == Phase::Native && index == 1 {
                self.native
                    .as_ref()
                    .map(|n| &n.disassembly)
                    .unwrap_or(&report.log)
            } else {
                report.raw.get(&self.phase).unwrap_or(&report.log)
            };
            self.rust_output
                .update(cx, |state, cx| state.set_value(text.clone(), window, cx));
            self.refresh_rust_output_gutter(cx);
        }
        cx.notify();
    }
    pub fn format_source(&mut self, cx: &mut Context<Self>) {
        if !self.document_open || self.language != Language::Rust || self.formatting {
            return;
        }
        self.formatting = true;
        self.status = "Formatting Rust source…".into();
        let source = self.source.clone();
        let generation = self.generation;
        let sender = self.sender.clone();
        thread::spawn(move || {
            let result =
                rust::format(&source, &Cancellation::default()).map_err(|e| format!("{e:#}"));
            let _ = sender.send(Message::Formatted(generation, result));
        });
        cx.notify();
    }
    pub fn new_rust(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_document(
            "fn main() {\n    \n}\n".into(),
            None,
            Language::Rust,
            window,
            cx,
        );
        self.saved_source.clear();
        if self.bottom != BottomTab::Terminal {
            self.bottom = BottomTab::Output;
        }
        self.status = "New Rust file · ⌘R to build and run".into();
        self.update_title(window);
        self.editor.update(cx, |state, cx| state.focus(window, cx));
        cx.notify();
    }
    pub fn export_executable(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(artifact) = self.native.clone() else {
            return;
        };
        let answer = cx.prompt_for_new_path(
            &std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/tmp")),
            Some(if self.language == Language::Rust {
                "rust-program"
            } else {
                "mini-program"
            }),
        );
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Ok(Some(path))) = answer.await {
                let result = cx
                    .background_executor()
                    .spawn(async move { std::fs::copy(&artifact.executable, path) })
                    .await;
                let _ = view.update_in(cx, |this, _, cx| {
                    this.status = match result {
                        Ok(_) => "Executable exported".into(),
                        Err(e) => format!("Export failed: {e}"),
                    };
                    cx.notify();
                });
            }
        })
        .detach();
    }
}
impl Drop for Workbench {
    fn drop(&mut self) {
        self.lab.cancel.cancel();
        self.cancellation.cancel();
        self.run_cancellation.cancel();
    }
}

#[cfg(test)]
mod tests;
