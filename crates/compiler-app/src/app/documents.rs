use super::*;

pub(super) struct DocumentTab {
    pub id: u64,
    pub editor: Entity<EditorState>,
    pub path: Option<PathBuf>,
    pub source: String,
    pub saved_source: String,
    pub language: Language,
    example: usize,
    pub(super) word_wrap: bool,
    syntax: TextDecorationCollection,
    highlight: RangeDecorationCollection,
    errors: TextDecorationCollection,
    pub(super) gutter: Option<GutterDecorationCollection>,
}

pub struct TabInfo {
    pub id: u64,
    pub name: String,
    pub path: Option<PathBuf>,
    pub dirty: bool,
}

fn name(path: Option<&std::path::Path>, language: Language, id: u64) -> String {
    path.and_then(|p| p.file_name()).map_or_else(
        || {
            language
                .untitled()
                .replace("Untitled", &format!("Untitled-{id}"))
        },
        |p| p.to_string_lossy().into_owned(),
    )
}

impl Workbench {
    pub fn document_name(&self) -> String {
        name(self.path.as_deref(), self.language, self.document_id)
    }
    pub(super) fn subscribe_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor_subscription = Some(cx.subscribe_in(
            &self.editor,
            window,
            |this, editor, event: &InputEvent, window, cx| {
                if !this.document_open
                    || *editor != this.editor
                    || !matches!(event, InputEvent::Change)
                {
                    return;
                }
                let source = editor.read(cx).value().to_string();
                if source == this.source {
                    return;
                }
                this.source = source;
                this.invalidate(cx);
                this.refresh_document_gutter(cx);
                this.color_source(cx);
                this.schedule_colors();
                this.update_title(window);
            },
        ));
        let mut cursor = self.editor.read(cx).cursor();
        self.editor_observer =
            Some(
                cx.observe_in(&self.editor, window, move |this, editor, _, cx| {
                    let next = editor.read(cx).cursor();
                    if this.document_open && editor == this.editor && cursor != next {
                        cursor = next;
                        cx.notify();
                    }
                }),
            );
    }

    pub(super) fn update_title(&self, window: &mut Window) {
        if self.document_open {
            window.set_window_title(&format!(
                "{}{} — Reonix",
                self.document_name(),
                if self.dirty() { " •" } else { "" }
            ));
        } else {
            window.set_window_title("Reonix");
        }
    }

    pub fn tab_infos(&self) -> Vec<TabInfo> {
        let mut tabs: Vec<_> = self
            .tabs
            .iter()
            .map(|tab| TabInfo {
                id: tab.id,
                name: name(tab.path.as_deref(), tab.language, tab.id),
                path: tab.path.clone(),
                dirty: tab.source != tab.saved_source,
            })
            .collect();
        if self.document_open {
            tabs.push(TabInfo {
                id: self.document_id,
                name: self.document_name(),
                path: self.path.clone(),
                dirty: self.dirty(),
            });
        }
        tabs.sort_by_key(|tab| tab.id);
        tabs
    }

    pub(super) fn tab_for_path(&self, path: &std::path::Path) -> Option<u64> {
        if self.document_open && self.path.as_deref() == Some(path) {
            Some(self.document_id)
        } else {
            self.tabs
                .iter()
                .find(|tab| tab.path.as_deref() == Some(path))
                .map(|tab| tab.id)
        }
    }

    fn park_document(&mut self, cx: &mut Context<Self>) {
        self.lab.visible = false;
        self.invalidate(cx);
        if self.document_open {
            self.tabs.push(DocumentTab {
                id: self.document_id,
                editor: self.editor.clone(),
                path: self.path.take(),
                source: std::mem::take(&mut self.source),
                saved_source: std::mem::take(&mut self.saved_source),
                language: self.language,
                example: self.example,
                word_wrap: self.word_wrap,
                syntax: self.syntax.clone(),
                highlight: self.highlight.clone(),
                errors: self.errors.clone(),
                gutter: self.document_gutter.take(),
            });
        }
        self.editor_subscription = None;
        self.editor_observer = None;
        self.analysis.visible = false;
        self.profile_history = Default::default();
    }

    pub(super) fn open_document(
        &mut self,
        source: String,
        path: Option<PathBuf>,
        language: Language,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.park_document(cx);
        self.document_id = self.next_document_id;
        self.next_document_id += 1;
        self.document_open = true;
        self.source = source.clone();
        self.saved_source = source;
        self.path = path;
        self.language = language;
        self.example = 0;
        self.word_wrap = self.settings.word_wrap;
        self.editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language.highlighter())
                .line_number(self.settings.line_numbers)
                .folding(true)
                .soft_wrap(self.word_wrap)
                .tab_size(self.settings.indentation())
                .default_value(self.source.as_str())
        });
        (self.syntax, self.highlight, self.errors) = self.editor.update(cx, |state, cx| {
            (
                state.create_decorations_collection(vec![], cx),
                state.create_range_decorations_collection(vec![], cx),
                state.create_decorations_collection(vec![], cx),
            )
        });
        if let Some(gutter) = self.document_gutter.take() {
            gutter.dispose(cx);
        }
        if self.settings.line_numbers {
            self.document_gutter = Some(self.editor.update(cx, |state, cx| {
                state.create_gutter_decorations_collection(vec![], cx)
            }));
            self.refresh_document_gutter(cx);
        }
        self.finish_tab_switch(window, cx);
    }

    pub fn select_tab(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.document_open && self.document_id == id {
            self.open_request += 1;
            if self.analysis.visible || self.profiler.visible {
                self.pipeline_visible = false;
            }
            self.analysis.visible = false;
            self.profiler.visible = false;
            self.reveal_active_tab();
            self.editor.update(cx, |state, cx| state.focus(window, cx));
            cx.notify();
            return;
        }
        let Some(index) = self.tabs.iter().position(|tab| tab.id == id) else {
            return;
        };
        let tab = self.tabs.remove(index);
        self.park_document(cx);
        self.document_open = true;
        self.document_id = tab.id;
        self.editor = tab.editor;
        self.path = tab.path;
        self.source = tab.source;
        self.saved_source = tab.saved_source;
        self.language = tab.language;
        self.example = tab.example;
        self.word_wrap = tab.word_wrap;
        self.syntax = tab.syntax;
        self.highlight = tab.highlight;
        self.errors = tab.errors;
        self.document_gutter = tab.gutter;
        self.pipeline_visible = false;
        if self.bottom != BottomTab::Terminal {
            self.output_visible = false;
        }
        self.finish_tab_switch(window, cx);
    }

    fn finish_tab_switch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.phase = Phase::Parsing;
        if self.bottom != BottomTab::Terminal {
            self.bottom = BottomTab::Output;
        }
        self.configure_language(cx);
        self.color_source(cx);
        self.schedule_colors();
        self.subscribe_editor(window, cx);
        self.reveal_active_tab();
        self.status = format!("{} · ⌘S save", self.language.name());
        self.update_title(window);
        self.editor.update(cx, |state, cx| state.focus(window, cx));
        cx.notify();
    }

    pub fn cycle_tab(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let tabs = self.tab_infos();
        if let Some(index) = tabs.iter().position(|tab| tab.id == self.document_id) {
            let next = (index as isize + delta).rem_euclid(tabs.len() as isize) as usize;
            self.select_tab(tabs[next].id, window, cx);
        }
    }

    pub fn new_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_document(String::new(), None, Language::Text, window, cx);
        self.pipeline_visible = false;
        if self.bottom != BottomTab::Terminal {
            self.output_visible = false;
        }
        cx.notify();
    }

    pub fn close_tab(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending_saves.contains_key(&id) {
            self.status = "Save in progress…".into();
            cx.notify();
            return;
        }
        let Some(tab) = self.tab_infos().into_iter().find(|tab| tab.id == id) else {
            return;
        };
        if tab.dirty {
            let answer = window.prompt(
                PromptLevel::Warning,
                &format!("Discard unsaved changes to {}?", tab.name),
                Some("Save the file to keep your edits."),
                &["Cancel", "Discard edits"],
                cx,
            );
            cx.spawn_in(window, async move |view, cx| {
                if answer.await == Ok(1) {
                    let _ = view.update_in(cx, |this, window, cx| this.remove_tab(id, window, cx));
                }
            })
            .detach();
        } else {
            self.remove_tab(id, window, cx);
        }
    }

    fn remove_tab(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending_saves.contains_key(&id) {
            return;
        }
        if self.document_open && self.document_id == id {
            self.invalidate(cx);
            self.document_open = false;
            if let Some(gutter) = self.document_gutter.take() {
                gutter.dispose(cx);
            }
            self.editor_subscription = None;
            self.editor_observer = None;
            self.path = None;
            self.source.clear();
            self.saved_source.clear();
            self.language = Language::Rust;
            self.analysis.visible = false;
            self.profile_history = Default::default();
            let next = self
                .tabs
                .iter()
                .filter(|tab| tab.id < id)
                .map(|tab| tab.id)
                .max()
                .or_else(|| self.tabs.iter().map(|tab| tab.id).min());
            if let Some(next) = next {
                self.select_tab(next, window, cx);
            } else {
                self.editor
                    .update(cx, |state, cx| state.set_value("", window, cx));
                self.pipeline_visible = false;
                if self.bottom != BottomTab::Terminal {
                    self.output_visible = false;
                }
                self.project_document = Some(self.document_id);
                self.status = "No file selected".into();
                self.update_title(window);
                if self.explorer_visible {
                    window.focus(&self.explorer_focus, cx);
                } else {
                    window.focus(&self.focus, cx);
                }
            }
        } else {
            self.tabs.retain(|tab| tab.id != id);
        }
        cx.notify();
    }

    pub fn toggle_pipeline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = match self.active_section() {
            Section::Compiler
            | Section::Graph
            | Section::Analysis
            | Section::Profiler
            | Section::Lab => Section::Editor,
            Section::Editor => Section::Compiler,
        };
        self.show_section(next, window, cx);
    }

    pub fn toggle_output(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bottom == BottomTab::Terminal {
            self.toggle_terminal(window, cx);
            return;
        }
        if self.profiler.visible || self.analysis.visible {
            self.profiler.visible = false;
            self.analysis.visible = false;
            self.output_visible = true;
        } else {
            self.output_visible = !self.output_visible;
        }
        cx.notify();
    }

    pub fn show_output_drawer(&mut self, cx: &mut Context<Self>) {
        if self.profiler.visible || self.analysis.visible {
            self.profiler.visible = false;
            self.analysis.visible = false;
            if self.bottom == BottomTab::Terminal {
                self.bottom = self.default_output_tab();
            }
            self.output_visible = true;
        } else if self.output_visible && self.bottom == BottomTab::Terminal {
            self.bottom = self.default_output_tab();
        } else {
            if !self.output_visible && self.bottom == BottomTab::Terminal {
                self.bottom = self.default_output_tab();
            }
            self.output_visible = !self.output_visible;
        }
        cx.notify();
    }

    fn default_output_tab(&self) -> BottomTab {
        if self.pipeline_visible && self.language.compilable() {
            BottomTab::Trace
        } else if self
            .rust_report
            .as_ref()
            .is_some_and(|r| !r.diagnostics.is_empty())
        {
            BottomTab::Diagnostics
        } else {
            BottomTab::Output
        }
    }

    pub fn has_unsaved_path(&self, path: &std::path::Path) -> bool {
        if self.document_open && self.path.as_deref() == Some(path) && self.dirty() {
            return true;
        }
        self.tabs
            .iter()
            .any(|tab| tab.path.as_deref() == Some(path) && tab.source != tab.saved_source)
    }

    fn reveal_active_tab(&self) {
        if let Some(index) = self
            .tab_infos()
            .iter()
            .position(|tab| tab.id == self.document_id)
        {
            self.tab_scroll.scroll_to_item(index);
        }
    }

    pub fn toggle_word_wrap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.word_wrap = !self.word_wrap;
        self.editor.update(cx, |state, cx| {
            state.set_soft_wrap(self.word_wrap, window, cx)
        });
        cx.notify();
    }
}
