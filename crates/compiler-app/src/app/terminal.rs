use super::{BottomTab, Workbench};
use crate::terminal::{Session, TerminalSize};
use gpui_kit::{App, Bounds, Context, FocusHandle, Pixels, Window};
use std::{cell::Cell, path::PathBuf, rc::Rc};

pub struct TerminalPane {
    pub session: Option<Session>,
    pub error: Option<String>,
    pub focus: FocusHandle,
    pub bounds: Rc<Cell<Bounds<Pixels>>>,
    pub size: TerminalSize,
}

impl TerminalPane {
    pub fn new(cx: &App) -> Self {
        Self {
            session: None,
            error: None,
            focus: cx.focus_handle(),
            bounds: Rc::new(Cell::new(Bounds::default())),
            size: TerminalSize::default(),
        }
    }

    pub fn poll(&mut self, dark: bool) -> bool {
        self.session
            .as_mut()
            .is_some_and(|session| session.poll(dark))
    }

    pub fn resize(&mut self, size: TerminalSize) {
        self.size = size;
        if let Some(session) = &mut self.session {
            session.resize(size);
        }
    }
}

impl Workbench {
    fn terminal_directory(&self) -> PathBuf {
        self.project
            .as_ref()
            .map(|project| project.root.clone())
            .or_else(|| {
                self.path
                    .as_deref()
                    .and_then(|path| path.parent())
                    .map(PathBuf::from)
            })
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .filter(|path| path.is_dir())
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/")))
    }

    pub fn show_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.bottom = BottomTab::Terminal;
        self.output_visible = true;
        if self.terminal.session.is_none() && self.terminal.error.is_none() {
            self.restart_terminal(window, cx);
        }
        window.focus(&self.terminal.focus, cx);
        cx.notify();
    }

    pub fn restart_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let directory = self.terminal_directory();
        self.terminal.session = None;
        self.terminal.error = None;
        match Session::start(directory, self.terminal.size) {
            Ok(session) => self.terminal.session = Some(session),
            Err(error) => self.terminal.error = Some(format!("{error:#}")),
        }
        window.focus(&self.terminal.focus, cx);
        cx.notify();
    }

    pub fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.output_visible && self.bottom == BottomTab::Terminal {
            self.output_visible = false;
            self.focus_workspace(window, cx);
            cx.notify();
        } else {
            self.show_terminal(window, cx);
        }
    }

    pub fn focus_workspace(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.document_open && !self.analysis.visible && !self.profiler.visible {
            self.editor.update(cx, |state, cx| state.focus(window, cx));
        } else if self.explorer_visible {
            window.focus(&self.explorer_focus, cx);
        } else {
            window.focus(&self.focus, cx);
        }
    }
}
