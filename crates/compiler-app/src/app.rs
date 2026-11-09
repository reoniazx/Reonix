use crate::{
    diagram::{DetailMode, Diagram},
    native::{self, NativeArtifact, StopReason, Stream},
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
        EditorState, InputEvent, InputState, RangeDecoration, RangeDecorationCollection,
        RangeDecorationStyle, TabSize, TextDecoration, TextDecorationCollection,
    },
    slider::{SliderEvent, SliderState, SliderValue},
};
use gpui_kit::{prelude::*, *};
use std::{
    cell::Cell,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

actions!(
    lab,
    [
        Compile,
        NewRust,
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
        Save,
        SaveAs,
        ToggleInspector,
        ToggleTheme,
        SelectNext,
        SelectPrevious,
        FocusSelection,
        Quit
    ]
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BottomTab {
    Trace,
    Diagnostics,
    Build,
    Output,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveMode {
    Current,
    As,
}
enum Message {
    RustCompiled(u64, Result<Box<rust::Compilation>, String>),
    Formatted(u64, Result<String, String>),
    Compiled(u64, Box<CompilationReport>),
    Built(u64, Result<NativeArtifact, String>),
    Output(u64, Stream, String),
    Finished(u64, Result<native::Captured, String>),
    Opened(u64, PathBuf, Result<String, String>),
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
    pub rust_output: Entity<EditorState>,
    pub slider: Entity<SliderState>,
    pub focus: FocusHandle,
    pub source: String,
    pub saved_source: String,
    pub path: Option<PathBuf>,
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
    subscriptions: Vec<Subscription>,
    poll_task: Option<Task<()>>,
}

impl Workbench {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_inner(window, cx, true, Language::Rust)
    }
    fn new_inner(
        window: &mut Window,
        cx: &mut Context<Self>,
        start: bool,
        language: Language,
    ) -> Self {
        let initial_source = if language == Language::Rust {
            rust::EXAMPLES[0].1
        } else {
            EXAMPLES[1].1
        };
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
            search,
            slider,
            focus: cx.focus_handle(),
            source: initial_source.into(),
            saved_source: initial_source.into(),
            path: None,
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
            native: None,
            build_log: String::new(),
            stdout: String::new(),
            stderr: String::new(),
            console: vec![],
            status: "Preparing example…".into(),
            bottom: BottomTab::Trace,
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
            subscriptions: vec![],
            poll_task: None,
        };
        this.subscriptions.push(cx.subscribe_in(
            &this.editor,
            window,
            |this, editor, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    let source = editor.read(cx).value().to_string();
                    if source == this.source {
                        return;
                    }
                    this.source = source;
                    this.invalidate(cx);
                    this.color_source(cx);
                    window.set_window_title(&format!(
                        "{} • — RustPiler",
                        this.path
                            .as_ref()
                            .and_then(|p| p.file_name())
                            .map_or(this.language.untitled().into(), |s| s.to_string_lossy())
                    ));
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
        this.editor.update(cx, |state, cx| state.focus(window, cx));
        let owner = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            owner
                .update(cx, |this, cx| this.can_close(window, cx))
                .unwrap_or(true)
        });
        if start {
            this.start_compile(cx);
        }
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
    fn invalidate(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        self.cancellation.cancel();
        self.run_cancellation.cancel();
        self.compiling = false;
        self.running = false;
        self.playing = false;
        self.report = None;
        self.rust_report = None;
        self.run_after_build = false;
        self.formatting = false;
        self.native = None;
        self.state = VisualState::default();
        self.diagram = Diagram::default();
        self.trace_rows.clear();
        self.cursor = 0;
        self.selected = None;
        self.highlight.clear(cx);
        self.errors.clear(cx);
        self.stdout.clear();
        self.stderr.clear();
        self.console.clear();
        self.build_log.clear();
        self.status = if self.language == Language::Rust {
            "Edited · ⌘B build or ⌘R build and run"
        } else {
            "Edited · compile to refresh the trace"
        }
        .into();
        cx.notify();
    }
    fn configure_language(&mut self, cx: &mut Context<Self>) {
        let rust = self.language == Language::Rust;
        self.editor.update(cx, |state, cx| {
            state.set_highlighter(if rust { "rust" } else { "mini" }, cx);
            state.lsp_mut().completion_provider = if rust {
                Some(Rc::new(rust::Completions))
            } else {
                None
            };
        });
    }
    pub fn color_source(&mut self, cx: &mut Context<Self>) {
        if self.language == Language::Rust {
            self.syntax.clear(cx);
            return;
        }
        let dark = cx.theme().is_dark();
        let keyword: Hsla = rgb(if dark { 0xc8a4f3 } else { 0x7141ac }).into();
        let literal: Hsla = rgb(if dark { 0x80d6ba } else { 0x12664d }).into();
        let comment: Hsla = rgb(if dark { 0x929dab } else { 0x637080 }).into();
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
    pub fn start_compile(&mut self, cx: &mut Context<Self>) {
        self.cancellation.cancel();
        self.run_cancellation.cancel();
        self.generation += 1;
        self.cancellation = Cancellation::default();
        self.run_cancellation = Cancellation::default();
        self.compiling = true;
        self.running = false;
        self.playing = false;
        self.native = None;
        self.report = None;
        self.state = VisualState::default();
        self.diagram = Diagram::default();
        self.trace_rows.clear();
        self.cursor = 0;
        self.selected = None;
        self.highlight.clear(cx);
        self.errors.clear(cx);
        self.build_log.clear();
        self.stdout.clear();
        self.stderr.clear();
        self.console.clear();
        self.rust_report = None;
        self.run_after_build = false;
        self.formatting = false;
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
            self.status = "Building Rust with rustc…".into();
            thread::spawn(move || {
                let result = rust::build(&source, optimizing, &token)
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
        let mut changed = false;
        while let Ok(message) = self.receiver.try_recv() {
            match message {
                Message::RustCompiled(generation, result) if generation == self.generation => {
                    self.compiling = false;
                    if self.cancellation.is_cancelled() {
                        self.run_after_build = false;
                        self.status = "Compilation stopped".into();
                        changed = true;
                        continue;
                    }
                    match result {
                        Ok(mut report) => {
                            self.build_log = report.log.clone();
                            self.native = report.native.take().map(Arc::new);
                            let warnings = report.diagnostics.iter().filter(|d| d.warning).count();
                            self.status = if self.native.is_some() {
                                format!("Rust build ready · {warnings} warnings")
                            } else {
                                self.bottom = BottomTab::Diagnostics;
                                "Rust build failed · inspect diagnostics".into()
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
                                                        0xedc583
                                                    } else {
                                                        0xe05865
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
                            self.report = Some(rust_pipeline::visual_report(
                                &self.source,
                                &report,
                                self.native.is_some(),
                            ));
                            self.rust_report = Some(*report);
                            let cursor = self
                                .report
                                .as_ref()
                                .and_then(|r| r.trace.last_in(self.phase))
                                .unwrap_or_else(|| self.event_count());
                            self.filter_trace();
                            self.seek(cursor, window, cx);
                            self.fit_graph();
                            self.show_rust_artifact(self.rust_artifact, window, cx);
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
                                        color: Some(rgb(0xe05865).into()),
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
                            self.stderr.push_str(&message);
                            "Could not run executable".into()
                        }
                    };
                    changed = true;
                }
                Message::Opened(generation, path, result) if generation == self.generation => {
                    match result {
                        Ok(source) => {
                            self.replace_source(source, Some(path), window, cx);
                            self.start_compile(cx);
                        }
                        Err(message) => {
                            self.status = format!("Could not open file: {message}");
                        }
                    }
                    changed = true;
                }
                Message::Saved(document_id, source, path, result)
                    if document_id == self.document_id =>
                {
                    match result {
                        Ok(()) => {
                            self.path = Some(path);
                            self.saved_source = source;
                            self.status = "Source saved".into();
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
            window.set_window_title(&format!(
                "{}{} — RustPiler",
                self.path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map_or(self.language.untitled().into(), |s| s.to_string_lossy()),
                if self.dirty() { " •" } else { "" }
            ));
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
                changes: vec![Change::Put(item)],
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
        let event = self.current_event().cloned();
        let old_phase = self.phase;
        self.phase = event.as_ref().map_or(Phase::Lexing, |e| e.phase);
        self.selected = event.as_ref().and_then(|e| e.focus);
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
        let span = event.and_then(|e| e.span);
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
        let color: Hsla = rgb(if cx.theme().is_dark() {
            0x77aaff
        } else {
            0x2864c8
        })
        .into();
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
    pub fn run_program(&mut self, cx: &mut Context<Self>) {
        if self.running {
            return;
        }
        let Some(artifact) = self.native.clone() else {
            if self.language == Language::Rust {
                if !self.compiling {
                    self.start_compile(cx);
                }
                self.run_after_build = true;
                self.bottom = BottomTab::Output;
                self.status = "Building Rust before running…".into();
                cx.notify();
            }
            return;
        };
        self.stdout.clear();
        self.stderr.clear();
        self.console.clear();
        self.bottom = BottomTab::Output;
        self.running = true;
        self.status = "Running native executable…".into();
        self.run_cancellation = Cancellation::default();
        let token = self.run_cancellation.clone();
        let sender = self.sender.clone();
        let generation = self.generation;
        thread::spawn(move || {
            let result = native::execute(
                &mut std::process::Command::new(&artifact.executable),
                &token,
                Duration::from_secs(10),
                |stream, text| {
                    let _ = sender.send(Message::Output(generation, stream, text.into()));
                },
            )
            .map_err(|e| format!("{e:#}"));
            let _ = sender.send(Message::Finished(generation, result));
        });
        cx.notify();
    }
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.run_after_build = false;
        self.run_cancellation.cancel();
        if self.compiling {
            self.cancellation.cancel();
            self.compiling = false;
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
        if !self.dirty() {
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
        Theme::change(
            if cx.theme().is_dark() {
                ThemeMode::Light
            } else {
                ThemeMode::Dark
            },
            Some(window),
            cx,
        );
        self.color_source(cx);
        let span = self.selected_item().and_then(|i| i.span);
        self.highlight_span(span, cx);
        cx.notify();
    }
    pub fn toggle_inspector(&mut self, window: &Window, cx: &mut Context<Self>) {
        if window.viewport_size().width < px(1200.) {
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
        self.invalidate(cx);
        self.document_id += 1;
        self.source = source.clone();
        self.saved_source = source.clone();
        if let Some(path) = &path {
            self.language = if path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"))
            {
                Language::Rust
            } else {
                Language::Mini
            };
        }
        self.path = path;
        self.configure_language(cx);
        self.editor
            .update(cx, |state, cx| state.set_value(source, window, cx));
        self.color_source(cx);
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
        if self.dirty() {
            let answer = window.prompt(
                PromptLevel::Warning,
                "Discard unsaved source changes?",
                Some("Save your source first to keep your edits."),
                &["Cancel", "Discard edits"],
                cx,
            );
            cx.spawn_in(window, async move |view, cx| {
                if answer.await == Ok(1) {
                    let _ = view.update_in(cx, |this, window, cx| {
                        this.saved_source = this.source.clone();
                        this.load_language_example(language, index, window, cx);
                    });
                }
            })
            .detach();
            return;
        }
        self.example = index;
        self.language = language;
        let examples = if language == Language::Rust {
            rust::EXAMPLES
        } else {
            EXAMPLES
        };
        self.replace_source(examples[index].1.into(), None, window, cx);
        self.phase = Phase::Parsing;
        self.bottom = BottomTab::Trace;
        self.start_compile(cx);
    }
    pub fn open_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dirty() {
            let answer = window.prompt(
                PromptLevel::Warning,
                "Discard unsaved source changes?",
                Some("Save your source first to keep your edits."),
                &["Cancel", "Discard edits"],
                cx,
            );
            cx.spawn_in(window, async move |view, cx| {
                if answer.await == Ok(1) {
                    let _ = view.update_in(cx, |this, window, cx| {
                        this.open_picker(window, cx);
                    });
                }
            })
            .detach();
            return;
        }
        self.open_picker(window, cx);
    }
    fn open_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let generation = self.generation;
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open Rust (.rs) or Mini (.mini) source".into()),
        });
        let sender = self.sender.clone();
        cx.spawn_in(window, async move |_, _| {
            if let Ok(Ok(Some(paths))) = answer.await
                && let Some(path) = paths.into_iter().next()
            {
                thread::spawn(move || {
                    let result = (|| {
                        use std::io::Read;
                        let mut bytes = vec![];
                        std::fs::File::open(&path)?
                            .take(65_537)
                            .read_to_end(&mut bytes)?;
                        if bytes.len() > 65_536 {
                            return Err(std::io::Error::other("source exceeds 64 KiB"));
                        }
                        String::from_utf8(bytes).map_err(std::io::Error::other)
                    })()
                    .map_err(|e| e.to_string());
                    let _ = sender.send(Message::Opened(generation, path, result));
                });
            }
        })
        .detach();
    }
    pub fn save_file(&mut self, mode: SaveMode, window: &mut Window, cx: &mut Context<Self>) {
        let source = self.source.clone();
        let sender = self.sender.clone();
        let document_id = self.document_id;
        let save = move |path: PathBuf| {
            thread::spawn(move || {
                let result = (|| {
                    use std::io::Write;
                    let mut file = tempfile::NamedTempFile::new_in(
                        path.parent().unwrap_or(std::path::Path::new(".")),
                    )?;
                    file.write_all(source.as_bytes())?;
                    file.persist(&path).map_err(|e| e.error)?;
                    Ok::<_, std::io::Error>(())
                })()
                .map_err(|e| e.to_string());
                let _ = sender.send(Message::Saved(document_id, source, path, result));
            });
        };
        if mode == SaveMode::Current
            && let Some(path) = self.path.clone()
        {
            save(path);
            return;
        }
        let directory = self
            .path
            .as_ref()
            .and_then(|p| p.parent())
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/tmp")));
        let answer = cx.prompt_for_new_path(&directory, Some(self.language.filename()));
        cx.spawn_in(window, async move |_, _| {
            if let Ok(Ok(Some(path))) = answer.await {
                save(path);
            }
        })
        .detach();
    }
    pub fn show_rust_artifact(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.rust_artifact = index;
        if let Some(report) = &self.rust_report {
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
        }
        cx.notify();
    }
    pub fn format_source(&mut self, cx: &mut Context<Self>) {
        if self.language != Language::Rust || self.formatting {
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
        if self.dirty() {
            let answer = window.prompt(
                PromptLevel::Warning,
                "Discard unsaved source changes?",
                Some("Save your source first to keep your edits."),
                &["Cancel", "Discard edits"],
                cx,
            );
            cx.spawn_in(window, async move |view, cx| {
                if answer.await == Ok(1) {
                    let _ = view.update_in(cx, |this, window, cx| {
                        this.saved_source = this.source.clone();
                        this.new_rust(window, cx);
                    });
                }
            })
            .detach();
            return;
        }
        self.language = Language::Rust;
        self.replace_source("fn main() {\n    \n}\n".into(), None, window, cx);
        self.saved_source.clear();
        self.bottom = BottomTab::Output;
        self.status = "New Rust file · ⌘R to build and run".into();
        window.set_window_title("Untitled.rs • — RustPiler");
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
        self.cancellation.cancel();
        self.run_cancellation.cancel();
    }
}

#[cfg(test)]
mod tests;
