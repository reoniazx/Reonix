mod analysis;
mod cycles;
mod file_graph;
mod lab;
mod profiler;
mod selection;
mod settings;
mod shell;
mod terminal;
use crate::app::ToggleInspector;
use crate::{
    app::*,
    diagram::{DetailMode, GraphNode},
    project::RowKind,
    rust::{self, Language},
};
use compiler_core::{EXAMPLES, trace::*};
use gpui_kit::component::{
    button::{Button, ButtonVariants},
    input::{Editor, Input},
    menu::DropdownMenu,
    resizable::{h_resizable, resizable_panel, v_resizable},
    slider::Slider,
    *,
};
use gpui_kit::{prelude::*, *};
use std::sync::Arc;

pub(super) const PANE_HEADER_HEIGHT: Pixels = px(42.);

#[derive(Clone, Copy)]
pub struct Palette {
    pub background: Hsla,
    pub panel: Hsla,
    pub canvas: Hsla,
    pub line: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub blue: Hsla,
    pub green: Hsla,
    pub amber: Hsla,
    pub red: Hsla,
    pub purple: Hsla,
}
impl Palette {
    fn new(cx: &App, settings: &AppSettings) -> Self {
        let mut palette = if cx.theme().is_dark() {
            Self {
                background: rgb(0x151a21).into(),
                panel: rgb(0x1b222c).into(),
                canvas: rgb(0x10151c).into(),
                line: rgb(0x343f4e).into(),
                text: rgb(0xe3e9f2).into(),
                muted: rgb(0xa0aebe).into(),
                blue: rgb(0x86b2ff).into(),
                green: rgb(0x83d7ba).into(),
                amber: rgb(0xedc583).into(),
                red: rgb(0xff939b).into(),
                purple: rgb(0xc8adf1).into(),
            }
        } else {
            Self {
                background: rgb(0xf2f4f7).into(),
                panel: rgb(0xffffff).into(),
                canvas: rgb(0xf8fafc).into(),
                line: rgb(0xd8dee8).into(),
                text: rgb(0x202d3f).into(),
                muted: rgb(0x5c6b7f).into(),
                blue: rgb(0x275fb4).into(),
                green: rgb(0x146a50).into(),
                amber: rgb(0x8e5a12).into(),
                red: rgb(0xb62c43).into(),
                purple: rgb(0x7144a3).into(),
            }
        };
        let alpha = settings.surface_alpha();
        if alpha < 1. {
            palette.background = palette.background.alpha(alpha);
            palette.panel = palette.panel.alpha(alpha);
            palette.canvas = palette.canvas.alpha(alpha);
        }
        palette
    }
    fn phase(self, phase: Phase) -> Hsla {
        match phase {
            Phase::Lexing => self.blue,
            Phase::Parsing => self.purple,
            Phase::Semantic => self.green,
            Phase::Ir => self.blue,
            Phase::Optimization => self.amber,
            Phase::Codegen => self.green,
            Phase::Native => self.blue,
        }
    }
}

fn mono(text: impl Into<SharedString>) -> Div {
    div().font_family("Menlo").child(text.into())
}
fn divider(p: Palette) -> Div {
    div().h(px(20.)).w(px(1.)).mx_2().bg(p.line)
}
fn hint(text: impl Into<SharedString>, p: Palette) -> Div {
    div()
        .text_size(px(11.))
        .text_color(p.muted)
        .child(text.into())
}

impl Workbench {
    fn phases(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        div()
            .h(px(48.))
            .flex_none()
            .px_3()
            .flex()
            .items_center()
            .gap_1()
            .bg(p.panel)
            .border_b_1()
            .border_color(p.line)
            .children(Phase::ALL.into_iter().enumerate().map(|(index, phase)| {
                let active = self.phase == phase;
                let available = self.phase_available(phase);
                div()
                    .id(("phase", index))
                    .role(Role::Button)
                    .aria_label(phase.title())
                    .aria_selected(active)
                    .flex_1()
                    .h(px(34.))
                    .px_2()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .rounded_md()
                    .text_size(px(12.))
                    .cursor_pointer()
                    .bg(if active {
                        p.phase(phase).alpha(0.10)
                    } else {
                        p.panel
                    })
                    .text_color(if active {
                        p.phase(phase)
                    } else if available {
                        p.text
                    } else {
                        p.muted
                    })
                    .border_1()
                    .border_color(if active {
                        p.phase(phase).alpha(0.45)
                    } else {
                        p.panel
                    })
                    .hover(move |style| style.bg(p.phase(phase).alpha(0.08)))
                    .child(
                        mono(format!("{}", index + 1))
                            .text_size(px(10.))
                            .text_color(if active { p.phase(phase) } else { p.muted }),
                    )
                    .child(phase.short())
                    .when(active, |el| el.font_weight(FontWeight::SEMIBOLD))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.jump_phase(phase, window, cx)),
                    )
            }))
            .into_any_element()
    }
    fn source_panel(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let file = self.path.as_ref().map_or_else(
            || self.document_name(),
            |path| {
                self.project
                    .as_ref()
                    .and_then(|project| path.strip_prefix(&project.root).ok())
                    .unwrap_or(path)
                    .display()
                    .to_string()
            },
        );
        div()
            .id("source-editor-panel")
            .test_support()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.panel)
            .child(
                div()
                    .h(PANE_HEADER_HEIGHT)
                    .flex_none()
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(p.line)
                    .child(Icon::new(IconName::File).size_4().text_color(p.muted))
                    .child(mono(file).text_size(px(12.)).min_w_0().truncate())
                    .when(self.dirty(), |el| {
                        el.child(div().size(px(5.)).rounded_full().bg(p.amber))
                    })
                    .child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_sm()
                            .bg(p.background)
                            .border_1()
                            .border_color(p.line)
                            .text_size(px(10.))
                            .text_color(p.muted)
                            .child(self.language.name()),
                    )
                    .child(div().flex_1())
                    .when(!self.pipeline_visible, |header| {
                        header
                            .child(
                                Button::new("find-in-file")
                                    .xsmall()
                                    .ghost()
                                    .icon(gpui_kit::assets::IconName::Search)
                                    .label("Find")
                                    .tooltip("Find in file · ⌘F")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.editor
                                            .update(cx, |state, cx| state.open_search(false, cx));
                                    })),
                            )
                            .child(
                                Button::new("replace-in-file")
                                    .xsmall()
                                    .ghost()
                                    .icon(gpui_kit::assets::IconName::Replace)
                                    .label("Replace")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.editor
                                            .update(cx, |state, cx| state.open_search(true, cx));
                                    })),
                            )
                            .child(
                                Button::new("word-wrap")
                                    .xsmall()
                                    .ghost()
                                    .label("Wrap")
                                    .when(self.word_wrap, |b| b.text_color(p.blue))
                                    .tooltip("Toggle word wrap")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.toggle_word_wrap(window, cx)
                                    })),
                            )
                            .child(divider(p))
                    })
                    .when(self.language == Language::Rust, |el| {
                        el.child(
                            Button::new("format-rust")
                                .xsmall()
                                .ghost()
                                .label(if self.formatting {
                                    "Formatting…"
                                } else {
                                    "Format"
                                })
                                .disabled(self.formatting)
                                .tooltip("Format Rust source · ⌘⇧F")
                                .on_click(cx.listener(|this, _, _, cx| this.format_source(cx))),
                        )
                    })
                    .child(
                        Button::new("inspect-selected-code")
                            .xsmall()
                            .ghost()
                            .label("Inspect")
                            .disabled(self.selected_code(cx).is_none())
                            .tooltip("Inspect selected code · ⌘⇧I")
                            .on_click(cx.listener(|this, _, _, cx| this.inspect_selected_code(cx))),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .pt_3()
                    .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                        if event.button == MouseButton::Left
                            && this
                                .editor
                                .read(cx)
                                .input_bounds()
                                .contains(&event.position)
                        {
                            this.begin_code_selection(cx);
                        }
                    }))
                    .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, _| {
                        let key = &event.keystroke;
                        if key.modifiers.shift
                            || (key.key == "a" && (key.modifiers.platform || key.modifiers.control))
                        {
                            this.selection_inspection.selection_gesture = true;
                        }
                    }))
                    .child(
                        Editor::new(&self.editor)
                            .size_full()
                            .text_size(px(f32::from(self.settings.editor_font_size)))
                            .font_family("Menlo")
                            .appearance(self.settings.background == BackgroundPreference::Opaque)
                            .bordered(false)
                            .aria_label(format!("{} source code", self.language.name())),
                    ),
            )
            .when(self.pipeline_visible, |el| {
                el.child(
                    div()
                        .px_3()
                        .py_3()
                        .border_t_1()
                        .border_color(p.line)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(12.))
                                .child(if !self.language.compilable() {
                                    "UTF-8 text"
                                } else if self.cargo_compile_root().is_some() {
                                    "Rust · Cargo project"
                                } else if self.language == Language::Rust {
                                    "Rust 2024 · single file"
                                } else if self.path.is_none()
                                    && self.source == EXAMPLES[self.example].1
                                {
                                    EXAMPLES[self.example].0
                                } else {
                                    "Mini source"
                                }),
                        ),
                )
            })
            .into_any_element()
    }
    fn explorer_panel(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let count = self
            .project
            .as_ref()
            .map_or(0, |project| project.rows.len());
        let content = if self.project.is_some() {
            uniform_list(
                "project-files",
                count,
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    let Some(project) = &this.project else {
                        return vec![];
                    };
                    range
                        .map(|index| {
                            let row = &project.rows[index];
                            let selected = this.explorer_cursor.as_ref() == Some(&row.path);
                            let active = this.path.as_ref() == Some(&row.path)
                                && matches!(row.kind, RowKind::File);
                            let unsaved = matches!(row.kind, RowKind::File)
                                && this.has_unsaved_path(&row.path);
                            let name = row
                                .path
                                .file_name()
                                .unwrap_or(row.path.as_os_str())
                                .to_string_lossy()
                                .into_owned();
                            let expanded =
                                matches!(row.kind, RowKind::Directory { expanded: true });
                            let notice = matches!(row.kind, RowKind::Notice(_));
                            div()
                                .id(("project-entry", index))
                                .test_support()
                                .role(if notice { Role::Status } else { Role::TreeItem })
                                .aria_label(match &row.kind {
                                    RowKind::Notice(text) => text.clone(),
                                    _ => row.path.display().to_string(),
                                })
                                .aria_selected(!notice && selected)
                                .when(matches!(row.kind, RowKind::Directory { .. }), |el| {
                                    el.aria_expanded(expanded)
                                })
                                .h(px(28.))
                                .w_full()
                                .pr_2()
                                .pl(px(8. + row.depth as f32 * 14.))
                                .flex()
                                .items_center()
                                .gap_1()
                                .text_size(px(12.))
                                .bg(if !notice && selected {
                                    p.blue.alpha(0.12)
                                } else {
                                    p.panel
                                })
                                .text_color(if notice { p.muted } else { p.text })
                                .when(!notice, |el| {
                                    el.cursor_pointer()
                                        .hover(move |style| style.bg(p.blue.alpha(0.08)))
                                })
                                .child(div().w(px(14.)).flex_none().when(!notice, |el| {
                                    el.when(matches!(row.kind, RowKind::Directory { .. }), |el| {
                                        el.child(
                                            Icon::new(if expanded {
                                                IconName::ChevronDown
                                            } else {
                                                IconName::ChevronRight
                                            })
                                            .size(px(12.))
                                            .text_color(p.muted),
                                        )
                                    })
                                }))
                                .when(!notice, |el| {
                                    el.child(
                                        Icon::new(match row.kind {
                                            RowKind::Directory { expanded: true } => {
                                                IconName::FolderOpen
                                            }
                                            RowKind::Directory { .. } => IconName::Folder,
                                            _ => IconName::File,
                                        })
                                        .size(px(14.))
                                        .text_color(if active { p.blue } else { p.muted }),
                                    )
                                })
                                .child(div().min_w_0().flex_1().truncate().child(match &row.kind {
                                    RowKind::Notice(text) => text.clone(),
                                    _ => name,
                                }))
                                .when(unsaved, |el| {
                                    el.child(
                                        div().size(px(5.)).flex_none().rounded_full().bg(p.amber),
                                    )
                                })
                                .when(!unsaved && active, |el| {
                                    el.child(
                                        div().size(px(5.)).flex_none().rounded_full().bg(p.blue),
                                    )
                                })
                                .when(!notice, |el| {
                                    el.on_click(cx.listener(move |this, _, window, cx| {
                                        this.activate_project_row(index, window, cx);
                                    }))
                                })
                        })
                        .collect()
                }),
            )
            .track_scroll(&self.explorer_scroll)
            .size_full()
            .into_any_element()
        } else {
            div()
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(div().text_size(px(13.)).child("Open a project folder"))
                .child(
                    Button::new("open-project-empty")
                        .small()
                        .outline()
                        .label("Open Project…")
                        .on_click(cx.listener(|this, _, window, cx| this.open_project(window, cx))),
                )
                .into_any_element()
        };
        div()
            .id("project-explorer")
            .test_support()
            .key_context("ProjectExplorer")
            .track_focus(&self.explorer_focus)
            .role(Role::Tree)
            .aria_label("Project files")
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(p.panel)
            .on_action(cx.listener(|this, _: &ExplorerNext, _, cx| this.move_in_explorer(1, cx)))
            .on_action(
                cx.listener(|this, _: &ExplorerPrevious, _, cx| this.move_in_explorer(-1, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ExplorerOpen, window, cx| this.open_in_explorer(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ExplorerExpand, window, cx| {
                this.expand_in_explorer(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ExplorerCollapse, window, cx| {
                this.expand_in_explorer(false, window, cx)
            }))
            .child(
                div()
                    .h(PANE_HEADER_HEIGHT)
                    .flex_none()
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_1()
                    .border_b_1()
                    .border_color(p.line)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(
                                self.project
                                    .as_ref()
                                    .and_then(|project| project.root.file_name())
                                    .map(|name| name.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| "Project".into()),
                            ),
                    )
                    .child(
                        Button::new("open-project")
                            .xsmall()
                            .ghost()
                            .icon(IconName::FolderOpen)
                            .tooltip("Open project folder · ⌘⇧O")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.open_project(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("refresh-project")
                            .xsmall()
                            .ghost()
                            .icon(IconName::RefreshCw)
                            .disabled(self.project.is_none())
                            .tooltip("Refresh project files")
                            .on_click(cx.listener(|this, _, _, cx| this.refresh_project(cx))),
                    ),
            )
            .child(div().flex_1().min_h_0().py_1().child(content))
            .into_any_element()
    }
    fn rust_panel(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let title = match self.phase {
            Phase::Lexing => "rustc lexer · UTF-8 tokens",
            Phase::Parsing => "rustc parser · AST",
            Phase::Semantic => "rustc semantic · HIR / typed THIR",
            Phase::Ir => "rustc MIR · control flow",
            Phase::Optimization => "rustc MIR · recorded optimization snapshots",
            Phase::Codegen => "rustc LLVM backend · ARM64",
            Phase::Native if self.cargo_compile_root().is_some() => "Cargo build · tool results",
            Phase::Native => "Native build · tool results",
        };
        let mut tabs = div()
            .h(PANE_HEADER_HEIGHT)
            .flex_none()
            .px_3()
            .flex()
            .items_center()
            .gap_1()
            .bg(p.panel)
            .border_b_1()
            .border_color(p.line)
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .text_size(px(12.))
                    .truncate()
                    .child(title),
            );
        let cycles = self.phase == Phase::Codegen && self.cycles_view;
        let mut view_group = div()
            .flex()
            .items_center()
            .gap_0p5()
            .p_0p5()
            .rounded_md()
            .bg(p.background)
            .border_1()
            .border_color(p.line);
        if self.phase == Phase::Codegen {
            view_group = view_group.child(self.cycles_button(p, cx));
        }
        for (index, label) in ["Diagram", "Raw output"].into_iter().enumerate() {
            let active = !cycles && self.text_view == (index == 1);
            view_group = view_group.child(
                Button::new(("rust-view", index))
                    .xsmall()
                    .ghost()
                    .label(label)
                    .when(active, |b| b.text_color(p.blue).bg(p.panel))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.phase == Phase::Codegen {
                            this.cycles_view = false;
                        }
                        this.text_view = index == 1;
                        this.show_rust_artifact(0, window, cx);
                    })),
            );
        }
        tabs = tabs.child(view_group);
        if cycles {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(tabs)
                .child(div().flex_1().min_h_0().child(self.cycles_panel(p, cx)))
                .into_any_element();
        }
        tabs = tabs.child(divider(p));
        if self.text_view && self.rust_report.is_some() {
            let alternate = match self.phase {
                _ if self
                    .rust_report
                    .as_ref()
                    .is_some_and(|report| report.cargo_success.is_some()) =>
                {
                    None
                }
                Phase::Ir => Some("LLVM IR"),
                Phase::Optimization => Some("MIR before"),
                Phase::Native => Some("Disassembly"),
                _ => None,
            };
            if let Some(label) = alternate {
                tabs = tabs.child(
                    Button::new("rust-alternate-output")
                        .xsmall()
                        .ghost()
                        .label(label)
                        .when(self.rust_artifact == 1, |b| b.text_color(p.blue))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.show_rust_artifact(1, window, cx)
                        })),
                );
            }
            tabs = tabs.child(
                Button::new("copy-rust-artifact")
                    .xsmall()
                    .ghost()
                    .icon(IconName::Copy)
                    .tooltip("Copy actual compiler output")
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            this.rust_output.read(cx).value().to_string(),
                        ))
                    })),
            );
        } else {
            tabs = tabs.child(
                Button::new("rust-fit")
                    .xsmall()
                    .ghost()
                    .icon(IconName::Maximize)
                    .tooltip("Fit diagram overview")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.fit_overview();
                        cx.notify();
                    })),
            );
        }
        let content = if self.text_view && self.rust_report.is_some() {
            Editor::new(&self.rust_output)
                .readonly(true)
                .size_full()
                .bordered(false)
                .font_family("Menlo")
                .text_size(px(f32::from(self.settings.editor_font_size)))
                .appearance(self.settings.background == BackgroundPreference::Opaque)
                .aria_label("Actual rustc stage output")
                .into_any_element()
        } else {
            self.graph_panel(p, cx)
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.canvas)
            .child(tabs)
            .child(div().flex_1().min_h_0().child(content))
            .into_any_element()
    }
    fn rust_diagnostics(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let diagnostics = self
            .rust_report
            .as_ref()
            .map(|r| r.diagnostics.as_slice())
            .unwrap_or_default();
        if diagnostics.is_empty() {
            return div()
                .p_4()
                .child(hint(
                    if self.rust_report.is_some() {
                        "No Rust compiler diagnostics."
                    } else {
                        "No build data"
                    },
                    p,
                ))
                .into_any_element();
        }
        div()
            .id("rust-diagnostics")
            .size_full()
            .overflow_y_scroll()
            .children(diagnostics.iter().enumerate().map(|(index, diagnostic)| {
                let span = diagnostic.span;
                let color = if diagnostic.warning { p.amber } else { p.red };
                let location = span
                    .map(|span| {
                        let (line, column) = line_column(&self.source, span.start);
                        format!("{line}:{column}")
                    })
                    .unwrap_or_else(|| "rustc".into());
                div()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(p.line)
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    .child(
                        Button::new(("rust-diagnostic", index))
                            .small()
                            .ghost()
                            .icon(IconName::CircleAlert)
                            .text_color(color)
                            .label(format!("{location}  {}", diagnostic.message))
                            .tooltip("Go to this diagnostic in the source")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(span) = span {
                                    this.editor.update(cx, |state, cx| {
                                        state.set_selected_range(span.range(), cx);
                                        state.focus(window, cx);
                                    });
                                }
                            })),
                    )
                    .child(
                        mono(diagnostic.rendered.clone())
                            .text_size(px(11.))
                            .text_color(p.muted),
                    )
            }))
            .into_any_element()
    }
    fn center_panel(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        if let Language::Other(d) = self.language {
            let mut view_group = div()
                .flex()
                .items_center()
                .gap_0p5()
                .p_0p5()
                .rounded_md()
                .bg(p.background)
                .border_1()
                .border_color(p.line);
            for (i, label) in [Some("Syntax tree"), d.artifact()]
                .into_iter()
                .flatten()
                .enumerate()
            {
                let active = self.inspection == Some(label);
                view_group = view_group.child(
                    Button::new(("inspect-file", i))
                        .xsmall()
                        .ghost()
                        .label(label)
                        .when(active, |b| b.text_color(p.blue).bg(p.panel))
                        .disabled(self.running || self.compiling)
                        .on_click(cx.listener(move |this, _, _, cx| this.inspect_file(i != 0, cx))),
                );
            }
            let tabs = div()
                .h(PANE_HEADER_HEIGHT)
                .flex_none()
                .px_3()
                .flex()
                .gap_2()
                .items_center()
                .bg(p.panel)
                .border_b_1()
                .border_color(p.line)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate()
                        .child(format!("{} inspection", d.name())),
                )
                .child(view_group);
            let content = if self.compiling || self.inspection.is_none() {
                div()
                    .p_4()
                    .child(if self.compiling {
                        "Inspecting…"
                    } else {
                        "Press ⌘B to refresh the syntax tree."
                    })
                    .into_any_element()
            } else {
                Editor::new(&self.rust_output)
                    .readonly(true)
                    .size_full()
                    .bordered(false)
                    .font_family("Menlo")
                    .text_size(px(f32::from(self.settings.editor_font_size)))
                    .appearance(self.settings.background == BackgroundPreference::Opaque)
                    .into_any_element()
            };
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(tabs)
                .child(div().flex_1().min_h_0().child(content))
                .into_any_element();
        }
        if self.language == Language::Text {
            return div()
                .size_full()
                .p_4()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .bg(p.canvas)
                .child(Icon::new(IconName::File).size(px(32.)).text_color(p.muted))
                .child(div().text_size(px(16.)).child("Text file"))
                .into_any_element();
        }
        if self.language == Language::Rust {
            return self.rust_panel(p, cx);
        }
        let subviews = match self.phase {
            Phase::Semantic => Some(("Scopes", "Typed AST")),
            Phase::Optimization => Some(("Flow graph", "Compare IR")),
            Phase::Codegen => Some(("Instructions", "Stack frame")),
            Phase::Native => Some(("Build stages", "Disassembly")),
            _ => None,
        };
        let mut header = div()
            .h(PANE_HEADER_HEIGHT)
            .flex_none()
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(p.line)
            .bg(p.panel)
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.phase.title()),
            )
            .child(div().flex_1());
        let cycles = self.phase == Phase::Codegen && self.cycles_view;
        let mut view_group = div()
            .flex()
            .items_center()
            .gap_0p5()
            .p_0p5()
            .rounded_md()
            .bg(p.background)
            .border_1()
            .border_color(p.line);
        if self.phase == Phase::Codegen {
            view_group = view_group.child(self.cycles_button(p, cx));
        }
        if let Some((main, alternate)) = subviews {
            view_group = view_group
                .child(
                    Button::new("detail-main")
                        .xsmall()
                        .ghost()
                        .label(main)
                        .when(!cycles && self.mode == DetailMode::Main, |b| {
                            b.text_color(p.blue).bg(p.panel)
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.phase == Phase::Codegen {
                                this.cycles_view = false;
                            }
                            this.change_mode(DetailMode::Main, cx)
                        })),
                )
                .child(
                    Button::new("detail-alternate")
                        .xsmall()
                        .ghost()
                        .label(alternate)
                        .when(!cycles && self.mode == DetailMode::Alternate, |b| {
                            b.text_color(p.blue).bg(p.panel)
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.phase == Phase::Codegen {
                                this.cycles_view = false;
                            }
                            this.change_mode(DetailMode::Alternate, cx)
                        })),
                );
        }
        if self.phase == Phase::Codegen || subviews.is_some() {
            header = header.child(view_group);
        }
        if cycles {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(header)
                .child(div().flex_1().min_h_0().child(self.cycles_panel(p, cx)))
                .into_any_element();
        }
        header = header
            .child(divider(p))
            .child(
                Button::new("text-view")
                    .xsmall()
                    .ghost()
                    .label(if self.text_view { "Graph" } else { "Text" })
                    .tooltip("Switch between diagram and searchable text")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.text_view = !this.text_view;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("copy-representation")
                    .xsmall()
                    .ghost()
                    .icon(IconName::Copy)
                    .tooltip("Copy this representation")
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            this.representation_text(),
                        ));
                    })),
            )
            .child(
                Button::new("focus-selection")
                    .xsmall()
                    .ghost()
                    .icon(IconName::Frame)
                    .tooltip("Focus selected node · Return in graph")
                    .disabled(self.selected.is_none())
                    .on_click(cx.listener(|this, _, _, cx| this.focus_selection(cx))),
            )
            .child(
                Button::new("fit")
                    .xsmall()
                    .ghost()
                    .icon(IconName::Maximize)
                    .tooltip("Fit overview")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.fit_overview();
                        cx.notify();
                    })),
            );
        let content = if self.phase == Phase::Optimization && self.mode == DetailMode::Alternate {
            self.compare_panel(p, cx)
        } else if self.phase == Phase::Native && self.mode == DetailMode::Alternate {
            self.code_lines(
                "disassembly",
                self.native.as_ref().map_or_else(
                    || vec!["Compile a program to inspect native instruction bytes.".into()],
                    |n| n.disassembly.lines().map(String::from).collect(),
                ),
                p,
                cx,
            )
        } else if self.text_view {
            self.artifact_table(p, cx)
        } else {
            self.graph_panel(p, cx)
        };
        div()
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(p.canvas)
            .child(header)
            .child(div().flex_1().min_h_0().child(content))
            .into_any_element()
    }
    fn graph_panel(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        if self.diagram.nodes.is_empty() {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(
                    Icon::new(IconName::Network)
                        .size(px(36.))
                        .text_color(p.muted),
                )
                .child(div().text_size(px(16.)).child(if self.compiling {
                    "Collecting actual compiler artifacts…"
                } else {
                    if self.language == Language::Rust && self.rust_report.is_some() {
                        "Compiler did not emit this stage"
                    } else {
                        "Compile to explore the pipeline"
                    }
                }))
                .into_any_element();
        }
        let viewport = self.viewport.clone();
        let view = cx.entity().downgrade();
        let nodes = self.diagram.nodes.clone();
        let edges = self.diagram.edges.clone();
        let zoom = self.zoom;
        let pan = self.pan;
        let mut surface = div()
            .id("compiler-diagram")
            .role(Role::Group)
            .aria_label(format!("{} diagram", self.phase.title()))
            .size_full()
            .relative()
            .overflow_hidden()
            .key_context("CompilerGraph")
            .track_focus(&self.focus)
            .cursor(CursorStyle::OpenHand)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.drag = Some((event.position, this.pan));
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if let Some((start, pan)) = this.drag {
                    this.fit_zoom_floor = None;
                    this.pan = (
                        pan.0 + f32::from(event.position.x - start.x),
                        pan.1 + f32::from(event.position.y - start.y),
                    );
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag = None),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag = None),
            )
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                let delta = event.delta.pixel_delta(px(18.));
                if event.modifiers.control || event.modifiers.platform {
                    this.zoom_by((1. + f32::from(delta.y) * 0.004).max(0.1));
                } else {
                    this.fit_zoom_floor = None;
                    this.pan.0 += f32::from(delta.x);
                    this.pan.1 += f32::from(delta.y);
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .child(
                canvas(
                    move |bounds, _, cx| {
                        if viewport.replace(bounds.size) != bounds.size {
                            cx.defer(move |cx| {
                                let _ = view.update(cx, |this, cx| {
                                    if this.fit_zoom_floor.is_some() {
                                        this.refit_graph();
                                        cx.notify();
                                    }
                                });
                            });
                        }
                    },
                    move |bounds, _, window, _| {
                        for edge in &edges {
                            let from = &nodes[edge.from];
                            let to = &nodes[edge.to];
                            let start = point(
                                bounds.left() + px(pan.0 + (from.x + from.width * 0.5) * zoom),
                                bounds.top() + px(pan.1 + (from.y + from.height) * zoom),
                            );
                            let end = point(
                                bounds.left() + px(pan.0 + (to.x + to.width * 0.5) * zoom),
                                bounds.top() + px(pan.1 + to.y * zoom),
                            );
                            let mut path = PathBuilder::stroke(px(1.25));
                            path.move_to(start);
                            if to.y > from.y {
                                let mid = start.y + (end.y - start.y) * 0.5;
                                path.line_to(point(start.x, mid));
                                path.line_to(point(end.x, mid));
                            } else {
                                let lane =
                                    bounds.left() + px(pan.0 + (from.x + from.width + 22.) * zoom);
                                path.line_to(point(lane, start.y + px(12. * zoom)));
                                path.line_to(point(lane, end.y - px(14. * zoom)));
                                path.line_to(point(end.x, end.y - px(14. * zoom)));
                            }
                            path.line_to(end);
                            path.move_to(point(end.x - px(3.), end.y - px(5.)));
                            path.line_to(end);
                            path.line_to(point(end.x + px(3.), end.y - px(5.)));
                            if let Ok(path) = path.build() {
                                window.paint_path(path, p.muted.alpha(0.8));
                            }
                        }
                    },
                )
                .absolute()
                .size_full(),
            );
        let viewport_size = self.viewport.get();
        let width = f32::from(viewport_size.width);
        let height = f32::from(viewport_size.height);
        for (index, node) in self.diagram.nodes.iter().enumerate() {
            let x = self.pan.0 + node.x * self.zoom;
            let y = self.pan.1 + node.y * self.zoom;
            if x + node.width * self.zoom >= 0.
                && y + node.height * self.zoom >= 0.
                && x <= width
                && y <= height
            {
                surface = surface.child(self.graph_node(index, node, p, cx));
            }
        }
        for (index, edge) in self
            .diagram
            .edges
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.label.is_empty())
        {
            let from = &self.diagram.nodes[edge.from];
            let to = &self.diagram.nodes[edge.to];
            let x =
                self.pan.0 + (from.x + from.width * 0.5 + to.x + to.width * 0.5) * 0.5 * self.zoom;
            let y = self.pan.1 + (from.y + from.height + to.y) * 0.5 * self.zoom;
            surface = surface.child(
                div()
                    .id(("edge-label", index))
                    .absolute()
                    .left(px(x + 4.))
                    .top(px(y - 8.))
                    .px_1()
                    .bg(p.canvas)
                    .text_size(px(10.))
                    .text_color(p.muted)
                    .child(edge.label.clone()),
            );
        }
        surface = surface
            .child(
                div()
                    .absolute()
                    .bottom_3()
                    .left_3()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(p.panel)
                    .border_1()
                    .border_color(p.line)
                    .child(hint(
                        format!(
                            "{} nodes · {} edges",
                            self.diagram.nodes.len(),
                            self.diagram.edges.len()
                        ),
                        p,
                    )),
            )
            .child(
                div()
                    .absolute()
                    .bottom_3()
                    .right_3()
                    .flex()
                    .items_center()
                    .gap_1()
                    .bg(p.panel)
                    .rounded_md()
                    .border_1()
                    .border_color(p.line)
                    .child(
                        Button::new("zoom-out")
                            .xsmall()
                            .ghost()
                            .icon(IconName::Minus)
                            .tooltip("Zoom out")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.zoom_by(1. / 1.2);
                                cx.notify();
                            })),
                    )
                    .child(
                        mono(format!("{}%", (self.zoom * 100.).round() as u32))
                            .text_size(px(10.))
                            .min_w(px(32.))
                            .text_center(),
                    )
                    .child(
                        Button::new("zoom-in")
                            .xsmall()
                            .ghost()
                            .icon(IconName::Plus)
                            .tooltip("Zoom in")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.zoom_by(1.2);
                                cx.notify();
                            })),
                    ),
            );
        surface.into_any_element()
    }
    fn graph_node(
        &self,
        index: usize,
        node: &GraphNode,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = node.item.id;
        let selected =
            self.selected == Some(id) || node.rows.iter().any(|row| Some(row.id) == self.selected);
        let accent = if node.item.changed {
            p.amber
        } else {
            p.phase(self.phase)
        };
        let zoom = self.zoom;
        // A readable phase view keeps native-sized text. Explicit overview zooms
        // can shrink labels with their nodes; Focus restores a 100% reading view.
        let label_size = if zoom >= 0.7 {
            (14. * zoom).max(12.)
        } else {
            14. * zoom
        };
        let detail_size = if zoom >= 0.7 {
            (12. * zoom).max(10.)
        } else {
            12. * zoom
        };
        let mut content = div()
            .id(("graph-node", index))
            .role(Role::Button)
            .aria_label(format!("{} · {}", node.item.label, node.item.id))
            .aria_selected(selected)
            .when(self.selected == Some(id), |el| el.aria_active_descendant())
            .absolute()
            .left(px(self.pan.0 + node.x * zoom))
            .top(px(self.pan.1 + node.y * zoom))
            .w(px(node.width * zoom))
            .h(px(node.height * zoom))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(6. * zoom))
            .border_1()
            .border_color(if selected { accent } else { p.line })
            .bg(if selected {
                p.panel.blend(accent.alpha(0.12))
            } else {
                p.panel
            })
            .cursor_pointer()
            .hover(move |s| s.border_color(accent))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| this.select(id, cx)));
        if node.rows.is_empty() {
            content = content
                .justify_center()
                .px(px(10. * zoom))
                .gap(px(4. * zoom))
                .child(
                    mono(node.item.label.clone())
                        .text_size(px(label_size))
                        .line_height(px(label_size * 1.2))
                        .text_color(if selected { accent } else { p.text })
                        .truncate(),
                )
                .child(
                    div()
                        .text_size(px(detail_size))
                        .line_height(px(detail_size * 1.2))
                        .text_color(p.muted)
                        .truncate()
                        .child(if node.item.kind == ItemKind::Token {
                            node.item
                                .detail
                                .split(" · ")
                                .next()
                                .unwrap_or_default()
                                .to_string()
                        } else {
                            node.item.id.to_string()
                        }),
                );
        } else {
            content = content.child(
                div()
                    .h(px(36. * zoom))
                    .flex_none()
                    .px(px(10. * zoom))
                    .flex()
                    .items_center()
                    .bg(accent.alpha(0.07))
                    .border_b_1()
                    .border_color(p.line)
                    .child(
                        mono(node.item.label.clone())
                            .text_size(px(label_size))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate(),
                    ),
            );
            let row_top = self.pan.1 + (node.y + 36.) * zoom;
            let row_height = 24. * zoom;
            let start = ((-row_top / row_height).floor().max(0.) as usize).min(node.rows.len());
            let end = (((f32::from(self.viewport.get().height) - row_top) / row_height)
                .ceil()
                .max(0.) as usize)
                .min(node.rows.len())
                .max(start);
            if start > 0 {
                content = content.child(div().h(px(start as f32 * row_height)).flex_none());
            }
            for (row_index, row) in node.rows.iter().enumerate().take(end).skip(start) {
                let row_id = row.id;
                let active = self.selected == Some(row_id);
                content = content.child(
                    div()
                        .id(("graph-row", index * 100_001 + row_index))
                        .role(Role::Button)
                        .aria_label(row.label.clone())
                        .aria_selected(active)
                        .when(active, |el| el.aria_active_descendant())
                        .h(px(24. * zoom))
                        .flex_none()
                        .px(px(10. * zoom))
                        .flex()
                        .items_center()
                        .bg(if active { accent.alpha(0.16) } else { p.panel })
                        .hover(move |s| s.bg(accent.alpha(0.08)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.select(row_id, cx);
                        }))
                        .child(
                            mono(row.label.clone())
                                .text_size(px(11. * zoom))
                                .text_color(if row.changed { p.amber } else { p.text })
                                .truncate(),
                        ),
                );
            }
            if end < node.rows.len() {
                content = content.child(
                    div()
                        .h(px((node.rows.len() - end) as f32 * row_height))
                        .flex_none(),
                );
            }
            if node.item.kind == ItemKind::Block {
                content = content.child(
                    div()
                        .h(px(36. * zoom))
                        .px(px(10. * zoom))
                        .flex()
                        .items_center()
                        .border_t_1()
                        .border_color(p.line)
                        .child(
                            mono(node.item.detail.clone())
                                .text_size(px(10. * zoom))
                                .text_color(p.muted)
                                .truncate(),
                        ),
                );
            }
        }
        content.into_any_element()
    }
    fn artifact_table(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let query = self.query.to_lowercase();
        let items: Vec<_> = self
            .state
            .items
            .values()
            .filter(|v| {
                v.phase == self.phase
                    && (query.is_empty()
                        || v.label.to_lowercase().contains(&query)
                        || v.detail.to_lowercase().contains(&query))
            })
            .cloned()
            .collect();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(30.))
                    .px_3()
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(p.line)
                    .child(hint(format!("{} artifacts", items.len()), p)),
            )
            .child(
                uniform_list(
                    "artifact-table",
                    items.len(),
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|index| {
                                let item = &items[index];
                                let id = item.id;
                                div()
                                    .id(("artifact", index))
                                    .role(Role::Button)
                                    .aria_label(item.label.clone())
                                    .w_full()
                                    .h(px(32.))
                                    .px_3()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .border_b_1()
                                    .border_color(p.line.alpha(0.4))
                                    .bg(if this.selected == Some(id) {
                                        p.blue.alpha(0.10)
                                    } else {
                                        p.canvas
                                    })
                                    .cursor_pointer()
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| this.select(id, cx)),
                                    )
                                    .child(
                                        mono(id.to_string())
                                            .w(px(108.))
                                            .flex_none()
                                            .text_size(px(10.))
                                            .text_color(p.muted),
                                    )
                                    .child(mono(item.label.clone()).text_size(px(12.)).truncate())
                                    .into_any_element()
                            })
                            .collect()
                    }),
                )
                .flex_1()
                .min_h_0(),
            )
            .into_any_element()
    }
    fn compare_panel(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let before: Vec<_> = self
            .state
            .items
            .values()
            .filter(|v| v.phase == Phase::Ir && v.kind == ItemKind::Instruction)
            .cloned()
            .collect();
        let after: Vec<_> = self
            .state
            .items
            .values()
            .filter(|v| v.phase == Phase::Optimization && v.kind == ItemKind::Instruction)
            .cloned()
            .collect();
        let column = |title: &'static str, items: Vec<Arc<VisualItem>>, cx: &mut Context<Self>| {
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(36.))
                        .px_3()
                        .flex()
                        .items_center()
                        .bg(p.panel)
                        .border_b_1()
                        .border_color(p.line)
                        .child(hint(title, p)),
                )
                .child(
                    uniform_list(
                        title,
                        items.len(),
                        cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                            range
                                .map(|i| {
                                    let item = &items[i];
                                    let id = item.id;
                                    div()
                                        .id((title, i))
                                        .h(px(28.))
                                        .px_3()
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| this.select(id, cx)),
                                        )
                                        .child(
                                            mono(item.label.clone())
                                                .text_size(px(11.))
                                                .text_color(if item.changed {
                                                    p.amber
                                                } else {
                                                    p.text
                                                })
                                                .truncate(),
                                        )
                                        .into_any_element()
                                })
                                .collect()
                        }),
                    )
                    .flex_1()
                    .min_h_0(),
                )
        };
        div()
            .size_full()
            .child(
                h_resizable("compare-ir")
                    .child(resizable_panel().child(column("Original IR", before, cx)))
                    .child(resizable_panel().child(column("After this step", after, cx))),
            )
            .into_any_element()
    }
    fn inspector_panel(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let event = self.current_event();
        let selected = self.selected_item();
        let mut body = div()
            .id("inspector-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_4()
            .flex()
            .flex_col()
            .gap_4();
        if let Some(event) = event {
            body = body
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(event.operation.clone()),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(19.))
                        .text_color(p.muted)
                        .child(event.explanation.clone()),
                );
        } else {
            body = body.child(hint("No artifact selected", p));
        }
        if let Some(item) = selected {
            body = body
                .child(div().h(px(1.)).bg(p.line))
                .child(
                    mono(item.id.to_string())
                        .text_size(px(11.))
                        .text_color(p.phase(item.phase)),
                )
                .child(mono(item.label.clone()).text_size(px(13.)))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child(item.detail.clone()),
                );
            if let Some(span) = item.span {
                let (line, column) = line_column(&self.source, span.start);
                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(hint("Source location", p))
                        .child(
                            mono(format!("{line}:{column}  ·  {}..{}", span.start, span.end))
                                .text_size(px(11.)),
                        ),
                );
                if let Some(snippet) = self.source.get(span.range()) {
                    body = body.child(
                        mono(snippet.lines().take(6).collect::<Vec<_>>().join("\n"))
                            .p_2()
                            .rounded_md()
                            .bg(p.canvas)
                            .border_1()
                            .border_color(p.line)
                            .text_size(px(11.)),
                    );
                }
            }
            if !item.links.is_empty() {
                body = body.child(hint("Related artifacts", p)).child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .children(item.links.iter().map(|related| {
                            let id = *related;
                            Button::new(SharedString::from(format!("related-{id}")))
                                .xsmall()
                                .outline()
                                .label(id.to_string())
                                .on_click(cx.listener(move |this, _, _, cx| this.select(id, cx)))
                        })),
                );
            }
        }
        body = body.child(div().flex_1()).child(
            div()
                .pt_3()
                .border_t_1()
                .border_color(p.line)
                .flex()
                .flex_col()
                .gap_2()
                .child(hint("Target", p))
                .child(
                    mono(if self.cargo_compile_root().is_some() {
                        "Cargo configured target"
                    } else {
                        "arm64-apple-darwin"
                    })
                    .text_size(px(11.)),
                )
                .child(hint(
                    if self.cargo_compile_root().is_some() {
                        "Rust · Cargo project profile"
                    } else if self.language == Language::Rust {
                        "Rust 2024 · nightly rustc artifacts"
                    } else {
                        "64-bit integers · lexical scopes"
                    },
                    p,
                )),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.panel)
            .child(
                div()
                    .h(PANE_HEADER_HEIGHT)
                    .flex_none()
                    .px_3()
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(p.line)
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(12.))
                            .child("Inspector"),
                    )
                    .child(
                        Button::new("inspector-close")
                            .xsmall()
                            .ghost()
                            .icon(IconName::Close)
                            .tooltip("Hide inspector · ⌘I")
                            .on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.toggle_inspector(window, cx)
                                }),
                            ),
                    ),
            )
            .child(body)
            .into_any_element()
    }
    fn transport(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        div()
            .h(px(50.))
            .flex_none()
            .px_3()
            .flex()
            .items_center()
            .gap_1()
            .bg(p.panel)
            .border_t_1()
            .border_color(p.line)
            .child(
                Button::new("reset")
                    .small()
                    .ghost()
                    .icon(IconName::RotateCw)
                    .disabled(self.report.is_none())
                    .tooltip("Reset trace")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.playing = false;
                        this.seek(0, window, cx);
                    })),
            )
            .child(
                Button::new("previous-phase")
                    .small()
                    .ghost()
                    .icon(IconName::ArrowLeft)
                    .disabled(self.cursor == 0)
                    .tooltip("Previous phase · ⌥←")
                    .on_click(cx.listener(|this, _, window, cx| this.phase_step(-1, window, cx))),
            )
            .child(
                Button::new("previous-step")
                    .small()
                    .ghost()
                    .icon(IconName::ChevronLeft)
                    .disabled(self.cursor == 0)
                    .tooltip("Previous operation · ⇧F10")
                    .on_click(cx.listener(|this, _, window, cx| this.step(-1, window, cx))),
            )
            .child(
                Button::new("replay")
                    .small()
                    .primary()
                    .icon(if self.playing {
                        IconName::Pause
                    } else {
                        IconName::Play
                    })
                    .label(if self.playing { "Pause" } else { "Replay" })
                    .disabled(self.event_count() == 0)
                    .tooltip(if self.language == Language::Rust {
                        "Replay recorded artifacts; does not step inside rustc · F5"
                    } else {
                        "Play / pause trace · F5"
                    })
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_playback(window, cx))),
            )
            .child(
                Button::new("next-step")
                    .small()
                    .ghost()
                    .icon(IconName::ChevronRight)
                    .disabled(self.cursor >= self.event_count())
                    .tooltip("Next operation · F10")
                    .on_click(cx.listener(|this, _, window, cx| this.step(1, window, cx))),
            )
            .child(
                Button::new("next-phase")
                    .small()
                    .ghost()
                    .icon(IconName::ArrowRight)
                    .disabled(self.cursor >= self.event_count())
                    .tooltip("Next phase · ⌥→")
                    .on_click(cx.listener(|this, _, window, cx| this.phase_step(1, window, cx))),
            )
            .child(divider(p))
            .child(
                mono(format!("{} / {}", self.cursor, self.event_count()))
                    .w(px(118.))
                    .flex_none()
                    .text_size(px(11.))
                    .text_color(p.muted),
            )
            .child(
                div().flex_1().px_3().child(
                    Slider::new(&self.slider)
                        .disabled(self.report.is_none())
                        .accessibility_label("Compiler trace position"),
                ),
            )
            .child(
                Button::new("speed")
                    .small()
                    .ghost()
                    .label(format!(
                        "{} {}",
                        self.speed,
                        if self.language == Language::Rust {
                            "records/s"
                        } else {
                            "steps/s"
                        }
                    ))
                    .tooltip("Change playback speed")
                    .on_click(cx.listener(|this, _, _, cx| {
                        let speed = match this.speed {
                            1 => 2,
                            2 => 4,
                            4 => 8,
                            _ => 1,
                        };
                        this.set_replay_speed(speed, cx);
                    })),
            )
            .into_any_element()
    }
    fn bottom_panel(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let mut tabs = div()
            .h(px(38.))
            .flex_none()
            .px_3()
            .flex()
            .items_center()
            .gap_1()
            .bg(p.background)
            .border_b_1()
            .border_color(p.line);
        let diagnostic_count = if self.language == Language::Rust {
            self.rust_report.as_ref().map_or(0, |r| r.diagnostics.len())
        } else {
            self.report.as_ref().map_or(0, |r| r.diagnostics.len())
        };
        let has_errors = if self.language == Language::Rust {
            self.rust_report
                .as_ref()
                .is_some_and(|r| r.diagnostics.iter().any(|d| !d.warning))
        } else {
            diagnostic_count > 0
        };
        let show_trace = self.language.compilable() || self.bottom == BottomTab::Trace;
        let primary_tabs: Vec<(BottomTab, String)> = [
            show_trace.then(|| (BottomTab::Trace, "Trace".to_string())),
            Some((
                BottomTab::Diagnostics,
                if diagnostic_count > 0 {
                    format!("Diagnostics ({diagnostic_count})")
                } else {
                    "Diagnostics".to_string()
                },
            )),
            Some((BottomTab::Build, "Build log".to_string())),
            Some((BottomTab::Output, "Output".to_string())),
        ]
        .into_iter()
        .flatten()
        .collect();
        for (index, (tab, label)) in primary_tabs.into_iter().enumerate() {
            let active = self.bottom == tab;
            let tint = if tab == BottomTab::Diagnostics && diagnostic_count > 0 {
                if has_errors { p.red } else { p.amber }
            } else {
                p.blue
            };
            tabs = tabs.child(
                Button::new(("bottom-tab", index))
                    .xsmall()
                    .ghost()
                    .label(label)
                    .when(active, |b| b.text_color(tint).bg(p.panel))
                    .when(
                        !active && tab == BottomTab::Diagnostics && diagnostic_count > 0,
                        |b| b.text_color(tint),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let from_terminal = this.bottom == BottomTab::Terminal;
                        this.bottom = tab;
                        if from_terminal {
                            this.focus_workspace(window, cx);
                        }
                        cx.notify();
                    })),
            );
        }
        tabs = tabs.child(divider(p)).child(
            Button::new(("bottom-tab", 99usize))
                .xsmall()
                .ghost()
                .icon(gpui_kit::assets::IconName::Terminal)
                .label("Terminal")
                .when(self.bottom == BottomTab::Terminal, |b| {
                    b.text_color(p.blue).bg(p.panel)
                })
                .on_click(cx.listener(|this, _, window, cx| this.show_terminal(window, cx))),
        );
        tabs = tabs.child(div().flex_1());
        if self.bottom == BottomTab::Trace {
            tabs = tabs
                .child(
                    Button::new("all-phases")
                        .xsmall()
                        .ghost()
                        .label(if self.all_phases {
                            "All phases"
                        } else {
                            "This phase"
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.all_phases = !this.all_phases;
                            this.filter_trace();
                            cx.notify();
                        })),
                )
                .child(Input::new(&self.search).small().w(px(240.)).h(px(28.)));
        }
        if self.bottom == BottomTab::Build && self.native.is_some() {
            tabs = tabs
                .child(
                    Button::new("export-native")
                        .xsmall()
                        .ghost()
                        .icon(IconName::HardDrive)
                        .label("Export executable")
                        .on_click(
                            cx.listener(|this, _, window, cx| this.export_executable(window, cx)),
                        ),
                )
                .child(
                    Button::new("reveal-build")
                        .xsmall()
                        .ghost()
                        .icon(IconName::FolderOpen)
                        .tooltip("Reveal generated source, object, and executable")
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(artifact) = &this.native {
                                cx.reveal_path(artifact.directory.path());
                            }
                        })),
                );
        }
        if self.bottom == BottomTab::Terminal {
            tabs = tabs.child(self.terminal_controls(p, cx));
        }
        tabs = tabs.child(divider(p)).child(
            Button::new("bottom-close")
                .xsmall()
                .ghost()
                .icon(IconName::Close)
                .tooltip("Hide panel · ⌘J / ⌃`")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.output_visible = false;
                    this.focus_workspace(window, cx);
                    cx.notify();
                })),
        );
        let content = match self.bottom {
            BottomTab::Terminal => self.terminal_panel(p, cx),
            BottomTab::Trace => self.trace_list(p, cx),
            BottomTab::Diagnostics if self.language == Language::Rust => {
                self.rust_diagnostics(p, cx)
            }
            BottomTab::Diagnostics => {
                let diagnostics = self
                    .report
                    .as_ref()
                    .map(|r| r.diagnostics.clone())
                    .unwrap_or_default();
                if diagnostics.is_empty() {
                    div()
                        .size_full()
                        .px_4()
                        .py_4()
                        .child(hint(
                            if self.report.is_some() {
                                "No compiler diagnostics."
                            } else {
                                "No build data"
                            },
                            p,
                        ))
                        .into_any_element()
                } else {
                    div()
                        .size_full()
                        .children(diagnostics.into_iter().enumerate().map(|(index, d)| {
                            let span = d.span;
                            let (line, column) = d.location(&self.source);
                            div()
                                .id(("diagnostic", index))
                                .px_4()
                                .py_3()
                                .flex()
                                .gap_3()
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.highlight.set(
                                        vec![
                                            gpui_kit::component::input::RangeDecoration::new(
                                                span.range(),
                                            )
                                            .with_color(p.red),
                                        ],
                                        cx,
                                    );
                                }))
                                .child(Icon::new(IconName::CircleAlert).size_4().text_color(p.red))
                                .child(
                                    mono(format!("{line}:{column}"))
                                        .text_size(px(11.))
                                        .text_color(p.red),
                                )
                                .child(div().text_size(px(12.)).child(d.message))
                        }))
                        .into_any_element()
                }
            }
            BottomTab::Build => self.code_lines(
                "build-log",
                if self.build_log.is_empty() {
                    vec![if self.compiling {
                        if self.language == Language::Rust {
                            "rustc is building the Rust source…"
                        } else {
                            "Apple toolchain is assembling and linking…"
                        }
                        .into()
                    } else {
                        "Compile a program to generate a native executable.".into()
                    }]
                } else {
                    self.build_log.lines().map(String::from).collect()
                },
                p,
                cx,
            ),
            BottomTab::Output => {
                if self.console.is_empty() {
                    div()
                        .p_4()
                        .child(hint(
                            if self.running {
                                "Program is running…"
                            } else {
                                "No output"
                            },
                            p,
                        ))
                        .into_any_element()
                } else {
                    uniform_list(
                        "program-output",
                        self.console.len(),
                        cx.processor(move |this, range: std::ops::Range<usize>, _, _| {
                            range
                                .map(|index| {
                                    let line = &this.console[index];
                                    div()
                                        .id(("console-line", index))
                                        .role(Role::Label)
                                        .aria_label(line.text.clone())
                                        .w_full()
                                        .h(px(23.))
                                        .px_4()
                                        .flex()
                                        .items_center()
                                        .child(
                                            mono(line.text.clone()).text_size(px(11.)).text_color(
                                                if line.stream == crate::native::Stream::Stderr {
                                                    p.red
                                                } else {
                                                    p.text
                                                },
                                            ),
                                        )
                                        .into_any_element()
                                })
                                .collect()
                        }),
                    )
                    .size_full()
                    .into_any_element()
                }
            }
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.canvas)
            .child(tabs)
            .child(div().flex_1().min_h_0().child(content))
            .into_any_element()
    }
    fn trace_list(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        if self.trace_rows.is_empty() {
            return div()
                .p_4()
                .child(hint(
                    if self.report.is_some() {
                        "No matching operations."
                    } else {
                        "No trace data"
                    },
                    p,
                ))
                .into_any_element();
        }
        uniform_list(
            "compiler-trace",
            self.trace_rows.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let Some(report) = &this.report else {
                    return vec![];
                };
                range
                    .filter_map(|row| {
                        let index = *this.trace_rows.get(row)?;
                        let event = &report.trace.events[index];
                        let selected = this.cursor == index + 1;
                        let phase = event.phase;
                        Some(
                            div()
                                .id(("trace-event", index))
                                .role(Role::Button)
                                .aria_label(format!("{}: {}", index + 1, event.explanation))
                                .w_full()
                                .h(px(27.))
                                .px_3()
                                .flex()
                                .items_center()
                                .gap_3()
                                .bg(if selected {
                                    p.blue.alpha(0.10)
                                } else {
                                    p.canvas
                                })
                                .border_b_1()
                                .border_color(p.line.alpha(0.35))
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.blue.alpha(0.06)))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.playing = false;
                                    this.seek(index + 1, window, cx);
                                }))
                                .child(
                                    mono(format!("{:04}", index + 1))
                                        .w(px(48.))
                                        .flex_none()
                                        .text_size(px(10.))
                                        .text_color(p.muted),
                                )
                                .child(
                                    div()
                                        .w(px(70.))
                                        .flex_none()
                                        .text_size(px(10.))
                                        .text_color(p.phase(phase))
                                        .child(phase.short()),
                                )
                                .child(
                                    div()
                                        .w(px(176.))
                                        .flex_none()
                                        .text_size(px(11.))
                                        .child(event.operation.clone()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(11.))
                                        .text_color(p.muted)
                                        .truncate()
                                        .child(event.explanation.clone()),
                                )
                                .into_any_element(),
                        )
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.trace_scroll)
        .size_full()
        .into_any_element()
    }
    fn code_lines(
        &self,
        id: &'static str,
        lines: Vec<String>,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        uniform_list(
            id,
            lines.len(),
            cx.processor(move |_, range: std::ops::Range<usize>, _, _| {
                range
                    .map(|index| {
                        div()
                            .id((id, index))
                            .role(Role::Label)
                            .aria_label(lines[index].clone())
                            .w_full()
                            .h(px(23.))
                            .px_4()
                            .flex()
                            .items_center()
                            .child(mono(lines[index].clone()).text_size(px(11.)).text_color(
                                if lines[index].starts_with("stderr:") {
                                    p.red
                                } else {
                                    p.text
                                },
                            ))
                            .into_any_element()
                    })
                    .collect()
            }),
        )
        .size_full()
        .into_any_element()
    }
    fn representation_text(&self) -> String {
        if self.phase == Phase::Native && self.mode == DetailMode::Alternate {
            return self
                .native
                .as_ref()
                .map(|v| v.disassembly.clone())
                .unwrap_or_default();
        }
        self.state
            .items
            .values()
            .filter(|v| v.phase == self.phase)
            .map(|v| format!("{}  {}\n{}", v.id, v.label, v.detail))
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

impl Workbench {
    fn document_panel(&self, p: Palette, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let narrow =
            window.viewport_size().width < px(if self.explorer_visible { 1420. } else { 1200. });
        let rust = self.language == Language::Rust;
        let show_inspector = self.inspector && !narrow;
        let middle = if narrow && !matches!(self.language, Language::Other(_)) {
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(PANE_HEADER_HEIGHT)
                        .flex_none()
                        .px_2()
                        .flex()
                        .items_center()
                        .gap_1()
                        .bg(p.panel)
                        .border_b_1()
                        .border_color(p.line)
                        .child(
                            Button::new("narrow-diagram")
                                .xsmall()
                                .ghost()
                                .label("Diagram")
                                .when(!self.narrow_inspector, |b| b.text_color(p.blue))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.narrow_inspector = false;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("narrow-inspector")
                                .xsmall()
                                .ghost()
                                .label("Inspector")
                                .when(self.narrow_inspector, |b| b.text_color(p.blue))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.narrow_inspector = true;
                                    cx.notify();
                                })),
                        ),
                )
                .child(div().flex_1().min_h_0().child(if self.narrow_inspector {
                    self.inspector_panel(p, cx)
                } else {
                    self.center_panel(p, cx)
                }))
                .into_any_element()
        } else {
            self.center_panel(p, cx)
        };
        let mut horizontal = h_resizable(if rust {
            "rust-columns"
        } else {
            "workbench-columns"
        })
        .child(
            resizable_panel()
                .size(px(if rust { 400. } else { 330. }))
                .size_range(px(260.)..px(1400.))
                .fixed()
                .child(self.source_panel(p, cx)),
        )
        .child(
            resizable_panel()
                .size_range(px(330.)..px(4000.))
                .child(middle),
        );
        if show_inspector && !narrow && !matches!(self.language, Language::Other(_)) {
            horizontal = horizontal.child(
                resizable_panel()
                    .size(px(260.))
                    .size_range(px(220.)..px(500.))
                    .fixed()
                    .child(self.inspector_panel(p, cx)),
            );
        }
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(div().flex_1().min_h_0().child(horizontal))
            .when(self.language.compilable(), |el| {
                el.child(self.transport(p, cx))
            })
            .into_any_element()
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::new(cx, &self.settings);
        let rust = self.language == Language::Rust;
        let section = self.active_section();
        let show_phases =
            section == Section::Compiler && self.document_open && self.language.compilable();
        let show_doc_tabs =
            self.document_open && matches!(section, Section::Editor | Section::Compiler);
        let upper = match section {
            Section::Profiler => self.profiler_panel(p, cx),
            Section::Lab => self.lab_panel(p, cx),
            Section::Analysis | Section::Graph => {
                if self.project.is_some() {
                    self.analysis_panel(p, cx)
                } else {
                    self.analysis_empty_state(p, cx)
                }
            }
            Section::Compiler => {
                if !self.document_open || self.language == Language::Text {
                    self.empty_surface("empty-compiler", p)
                } else {
                    self.document_panel(p, window, cx)
                }
            }
            Section::Editor => {
                if self.document_open {
                    self.source_panel(p, cx)
                } else {
                    self.empty_surface("empty-editor", p)
                }
            }
        };
        let body = if self.output_visible
            && (self.bottom == BottomTab::Terminal
                || !matches!(
                    section,
                    Section::Profiler | Section::Analysis | Section::Graph | Section::Lab
                )) {
            v_resizable("workbench-rows")
                .child(
                    resizable_panel()
                        .size_range(px(260.)..px(4000.))
                        .child(upper),
                )
                .child(
                    resizable_panel()
                        .size(px(218.))
                        .size_range(px(100.)..px(520.))
                        .fixed()
                        .child(self.bottom_panel(p, cx)),
                )
                .into_any_element()
        } else {
            upper
        };
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .when(show_doc_tabs, |el| el.child(self.document_tabs(p, cx)))
            .when(show_phases, |el| el.child(self.phases(p, cx)))
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element();
        let workspace = if self.explorer_visible {
            h_resizable("project-layout")
                .child(
                    resizable_panel()
                        .size(px(220.))
                        .size_range(px(180.)..px(360.))
                        .fixed()
                        .child(self.explorer_panel(p, cx)),
                )
                .child(
                    resizable_panel()
                        .size_range(px(660.)..px(4000.))
                        .child(body),
                )
                .into_any_element()
        } else {
            body
        };
        let shell = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .child(self.activity_rail(p, cx))
            .child(div().flex_1().min_w_0().h_full().child(workspace));
        let span = self
            .selected_item()
            .and_then(|v| v.span)
            .or_else(|| self.current_event().and_then(|e| e.span));
        let location = (if !self.document_open
            || matches!(
                section,
                Section::Graph | Section::Analysis | Section::Profiler | Section::Lab
            ) {
            None
        } else if rust || section != Section::Compiler {
            Some(Span {
                start: self.editor.read(cx).cursor(),
                end: self.editor.read(cx).cursor(),
            })
        } else {
            span
        })
        .map(|s| {
            let (l, c) = line_column(&self.source, s.start);
            format!("Ln {l}, Col {c}")
        })
        .unwrap_or_default();
        div()
            .size_full()
            .flex()
            .flex_col()
            .text_color(p.text)
            .text_size(px(13.))
            .bg(
                if self.settings.background == BackgroundPreference::Opaque {
                    p.background
                } else {
                    p.background.alpha(0.)
                },
            )
            .key_context("Reonix")
            .capture_any_mouse_up(cx.listener(|this, event: &MouseUpEvent, _, cx| {
                if event.button == MouseButton::Left {
                    this.finish_pointer_gesture(cx);
                }
            }))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.finish_pointer_gesture(cx);
                }),
            )
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key != "escape" {
                    return;
                }
                if this.settings_open {
                    this.close_settings(window, cx);
                } else if this.selection_inspection.visible
                    && !this.terminal.focus.is_focused(window)
                {
                    this.dismiss_selection(cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &InspectSelection, _, cx| this.inspect_selected_code(cx)),
            )
            .on_action(cx.listener(|this, _: &NewFile, window, cx| this.new_file(window, cx)))
            .on_action(cx.listener(|this, _: &NewRust, window, cx| this.new_rust(window, cx)))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                this.close_tab(this.document_id, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| this.cycle_tab(1, window, cx)))
            .on_action(
                cx.listener(|this, _: &PreviousTab, window, cx| this.cycle_tab(-1, window, cx)),
            )
            .on_action(cx.listener(|this, _: &ShowEditor, window, cx| {
                this.show_section(Section::Editor, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowCompiler, window, cx| {
                this.show_section(Section::Compiler, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowAnalysis, window, cx| {
                this.show_section(Section::Analysis, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowProfiler, window, cx| {
                this.show_section(Section::Profiler, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowLab, window, cx| {
                this.show_section(Section::Lab, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &TogglePipeline, window, cx| {
                    this.toggle_pipeline(window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &ToggleOutput, window, cx| this.toggle_output(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ToggleTerminal, window, cx| {
                    this.toggle_terminal(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &Format, _, cx| this.format_source(cx)))
            .on_action(cx.listener(|this, _: &Compile, _, cx| this.start_compile(cx)))
            .on_action(cx.listener(|this, _: &Run, _, cx| {
                if this.lab.visible {
                    this.start_lab(LabAction::Benchmark, cx);
                } else {
                    this.run_program(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Quit, window, cx| this.close(window, cx)))
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.navigate_selection(1, cx)))
            .on_action(
                cx.listener(|this, _: &SelectPrevious, _, cx| this.navigate_selection(-1, cx)),
            )
            .on_action(cx.listener(|this, _: &FocusSelection, _, cx| this.focus_selection(cx)))
            .on_action(cx.listener(|this, _: &Stop, _, cx| this.stop(cx)))
            .on_action(cx.listener(|this, _: &NextStep, window, cx| this.step(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousStep, window, cx| this.step(-1, window, cx)))
            .on_action(
                cx.listener(|this, _: &NextPhase, window, cx| this.phase_step(1, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &PreviousPhase, window, cx| this.phase_step(-1, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &TogglePlayback, window, cx| {
                    this.toggle_playback(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &Reset, window, cx| {
                this.playing = false;
                this.seek(0, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Open, window, cx| this.open_file(window, cx)))
            .on_action(
                cx.listener(|this, _: &OpenProject, window, cx| this.open_project(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ToggleExplorer, window, cx| {
                    this.toggle_explorer(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &RefreshProject, _, cx| this.refresh_project(cx)))
            .on_action(cx.listener(|this, _: &Save, window, cx| {
                if this.lab.visible {
                    this.lab_save_recipe(cx);
                } else {
                    this.save_file(SaveMode::Current, window, cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &SaveAs, window, cx| {
                    this.save_file(SaveMode::As, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &ToggleInspector, window, cx| {
                this.toggle_inspector(window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &ToggleTheme, window, cx| this.toggle_theme(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &OpenSettings, window, cx| this.toggle_settings(window, cx)),
            )
            .child(self.toolbar(p, window.viewport_size().width < px(1150.), cx))
            .child(shell)
            .child(self.status_bar(p, location))
            .when(
                self.selection_inspection.visible
                    && !self.analysis.visible
                    && !self.profiler.visible,
                |el| el.child(self.selection_popup(p, window, cx)),
            )
            .when(self.settings_open, |el| {
                el.child(self.settings_panel(p, cx))
            })
    }
}
