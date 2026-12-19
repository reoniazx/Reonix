use super::*;
use crate::analysis::{
    SelectionReport, can_generate_machine, generate_machine_rows, inspect_selection,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum SelectionView {
    #[default]
    Selection,
    Function,
    Machine,
}

#[derive(Default)]
pub struct SelectionInspection {
    observed: Option<Span>,
    request: u64,
    due: Option<Instant>,
    cancel: Cancellation,
    pub selecting: bool,
    pub selection_gesture: bool,
    pub position: Option<Point<Pixels>>,
    pub drag_offset: Option<Point<Pixels>>,
    pub visible: bool,
    pub span: Span,
    pub report: Option<Box<SelectionReport>>,
    pub view: SelectionView,
    pub machine_running: bool,
}

impl SelectionInspection {
    pub(super) fn accepts(&self, request: u64) -> bool {
        self.visible && self.request == request && !self.cancel.is_cancelled()
    }

    pub fn dismiss(&mut self) {
        self.position = None;
        self.drag_offset = None;
        self.cancel.cancel();
        self.request += 1;
        self.due = None;
        self.visible = false;
        self.report = None;
        self.machine_running = false;
        self.view = SelectionView::Selection;
    }
}

impl Workbench {
    pub fn selected_code(&self, cx: &App) -> Option<Span> {
        if !self.document_open {
            return None;
        }
        let range = self.editor.read(cx).selected_range();
        self.source
            .get(range.clone())
            .filter(|code| !code.trim().is_empty())?;
        Some(Span::new(range.start, range.end))
    }

    pub fn dismiss_selection(&mut self, cx: &mut Context<Self>) {
        self.selection_inspection.observed = self.selected_code(cx);
        self.selection_inspection.dismiss();
        cx.notify();
    }

    pub fn begin_code_selection(&mut self, cx: &mut Context<Self>) {
        let inspection = &mut self.selection_inspection;
        inspection.dismiss();
        inspection.observed = None;
        inspection.selecting = true;
        cx.notify();
    }

    pub fn finish_pointer_gesture(&mut self, cx: &mut Context<Self>) {
        let inspection = &mut self.selection_inspection;
        if std::mem::take(&mut inspection.selecting) {
            inspection.selection_gesture = true;
        }
        if inspection.drag_offset.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn tick_selection(&mut self, window: &Window, cx: &mut Context<Self>) {
        let selected = self.selected_code(cx);
        let visible_editor = self.document_open && !self.analysis.visible && !self.profiler.visible;
        let editor = self.editor.read(cx);
        let can_auto = visible_editor
            && !self.pipeline_visible
            && self.settings.auto_inspect
            && self.language != Language::Text
            && !editor.search_session().open
            && editor.focus_handle(cx).is_focused(window);
        let inspection = &mut self.selection_inspection;
        if inspection.selecting {
            return;
        }
        let gesture = std::mem::take(&mut inspection.selection_gesture);
        if !visible_editor {
            if inspection.visible || inspection.due.is_some() {
                inspection.dismiss();
                cx.notify();
            }
            inspection.observed = selected;
            return;
        }
        if inspection.observed != selected {
            inspection.dismiss();
            inspection.observed = selected;
            if gesture && selected.is_some() && can_auto {
                inspection.due = Some(Instant::now() + Duration::from_millis(350));
            }
            cx.notify();
        }
        if !can_auto {
            inspection.due = None;
        }
        if inspection.due.is_some_and(|due| Instant::now() >= due) {
            self.inspect_selected_code(cx);
        }
    }

    pub fn inspect_selected_code(&mut self, cx: &mut Context<Self>) {
        let Some(span) = self.selected_code(cx) else {
            self.status = "Select code in the editor to inspect it".into();
            cx.notify();
            return;
        };
        if self.analysis.visible || self.profiler.visible {
            return;
        }
        let inspection = &mut self.selection_inspection;
        inspection.dismiss();
        inspection.observed = Some(span);
        inspection.span = span;
        inspection.visible = true;
        inspection.cancel = Cancellation::default();
        let cancel = inspection.cancel.clone();
        let request = inspection.request;
        let source = self.source.clone();
        let language = self.language;
        let optimizing = self.optimizing;
        let compiled = self
            .report
            .as_ref()
            .filter(|report| {
                language == Language::Rust
                    && report.source == source
                    && report.trace.last_in(Phase::Codegen).is_some()
            })
            .map(|report| report.trace.state_at(report.trace.events.len()));
        let sender = self.sender.clone();
        if let Err(error) = thread::Builder::new()
            .name("selection-analysis".into())
            .stack_size(32 * 1024 * 1024)
            .spawn(move || {
                let report = inspect_selection(
                    language,
                    &source,
                    span,
                    optimizing,
                    compiled.as_ref(),
                    &cancel,
                );
                if !cancel.is_cancelled() {
                    let _ = sender.send(Message::SelectionInspected(request, Box::new(report)));
                }
            })
        {
            inspection.dismiss();
            self.status = format!("Could not analyze selection: {error}");
        }
        cx.notify();
    }

    pub fn generate_selection_machine_code(&mut self, cx: &mut Context<Self>) {
        let inspection = &mut self.selection_inspection;
        if !can_generate_machine(self.language)
            || !inspection.visible
            || inspection.report.is_none()
            || inspection.machine_running
        {
            return;
        }
        inspection.machine_running = true;
        let source = self.source.clone();
        let span = inspection.span;
        let request = inspection.request;
        let cancel = inspection.cancel.clone();
        let optimizing = self.optimizing;
        let language = self.language;
        let sender = self.sender.clone();
        let worker = thread::Builder::new()
            .name("selection-assembly".into())
            .spawn(move || {
                let result = generate_machine_rows(language, &source, span, optimizing, &cancel);
                if !cancel.is_cancelled() {
                    let _ = sender.send(Message::SelectionMachine(request, result));
                }
            });
        if let Err(error) = worker {
            inspection.machine_running = false;
            if let Some(report) = &mut inspection.report {
                report.machine = Err(format!("Could not start compiler: {error}"));
            }
        }
        cx.notify();
    }
}
