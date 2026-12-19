use super::*;
use gpui_kit::{
    assets::IconName as LucideIcon,
    component::{menu::PopupMenuItem, tooltip::Tooltip},
};

struct RailItem {
    id: &'static str,
    section: Section,
    label: &'static str,
    tooltip: &'static str,
    icon: LucideIcon,
}

const RAIL_SECTIONS: [RailItem; 6] = [
    RailItem {
        id: "section-editor",
        section: Section::Editor,
        label: "Editor",
        tooltip: "Source editor · ⌘⇧B",
        icon: LucideIcon::Code,
    },
    RailItem {
        id: "section-compiler",
        section: Section::Compiler,
        label: "Compiler",
        tooltip: "Compiler pipeline & syntax inspection · ⌘⇧B",
        icon: LucideIcon::Workflow,
    },
    RailItem {
        id: "analyze-codebase",
        section: Section::Analysis,
        label: "Analysis",
        tooltip: "Codebase analysis",
        icon: LucideIcon::ScanSearch,
    },
    RailItem {
        id: "section-graph",
        section: Section::Graph,
        label: "Graph",
        tooltip: "File dependencies and possible calls",
        icon: LucideIcon::Network,
    },
    RailItem {
        id: "profile",
        section: Section::Profiler,
        label: "Profile",
        tooltip: "Runtime CPU & heap profiler",
        icon: LucideIcon::Gauge,
    },
    RailItem {
        id: "performance-lab-section",
        section: Section::Lab,
        label: "Lab",
        tooltip: "Performance Lab · ⌘⇧L",
        icon: LucideIcon::FlaskConical,
    },
];

impl Workbench {
    pub(super) fn toolbar(&self, p: Palette, compact: bool, cx: &mut Context<Self>) -> AnyElement {
        let owner = cx.weak_entity();
        let rust_owner = owner.clone();
        let project_owner = owner.clone();
        let file_owner = owner.clone();
        let test_owner = owner.clone();
        let section = self.active_section();
        let has_selection = self.selected_code(cx).is_some();
        let cargo_compile = self.cargo_compile_root().is_some();
        let tasks = self.toolbar_tasks();
        let cargo_run = self.cargo_root().is_some();
        let busy = self.running || self.compiling || self.lab.active.is_some();
        let scoped = self.document_open
            && self.path.is_some()
            && self.language != Language::Text
            && !self.dirty()
            && !self.analysis.running;
        let build_label = if self.compiling {
            "Compiling…".to_owned()
        } else if let Some(task) = &tasks.build {
            if compact {
                "Build".into()
            } else {
                task.label.clone()
            }
        } else if cargo_compile && !compact {
            "Cargo Build".into()
        } else if matches!(self.language, Language::Other(_)) {
            "Inspect".into()
        } else {
            "Compile".into()
        };
        let run_label = if section == Section::Lab {
            "Benchmark".into()
        } else if let Some(task) = &tasks.run {
            if compact {
                "Run".into()
            } else {
                task.label.clone()
            }
        } else if cargo_run {
            if compact {
                "Cargo".into()
            } else {
                "Cargo Run".into()
            }
        } else if !compact && self.language != Language::Text {
            format!("Run {}", self.language.name())
        } else {
            "Run".into()
        };
        let test_label = if compact {
            "Test".into()
        } else if let Some(task) = &tasks.test {
            task.label.clone()
        } else if matches!(
            self.language,
            Language::Rust | Language::Other(crate::dialect::Dialect::Python)
        ) {
            format!("{} Test", self.language.name())
        } else {
            "Test".into()
        };
        let can_optimize = self.lab.active.is_none()
            && tasks.build.is_none()
            && self.document_open
            && !cargo_compile
            && (self.language.compilable()
                || matches!(self.language, Language::Other(d) if d.artifact() == Some("Assembly")));
        let controls = div()
            .size_full()
            .pr_3()
            .flex()
            .items_center()
            .when(compact, |el| el.gap_1())
            .when(!compact, |el| el.gap_2())
            .child(
                Button::new("new-file")
                    .small()
                    .ghost()
                    .icon(LucideIcon::FilePlus)
                    .label(if compact { "New" } else { "New File" })
                    .tooltip("New file · ⌘N")
                    .on_click(cx.listener(|this, _, window, cx| this.new_file(window, cx))),
            )
            .child(
                Button::new("open")
                    .small()
                    .ghost()
                    .icon(IconName::FolderOpen)
                    .when(!compact, |b| b.label("Open"))
                    .tooltip("Open project or file · ⌘⇧O / ⌘O")
                    .dropdown_menu(move |menu, _, _| {
                        let project_owner = project_owner.clone();
                        let file_owner = file_owner.clone();
                        menu.item(PopupMenuItem::new("Open Project…").on_click(
                            move |_, window, cx| {
                                let _ = project_owner
                                    .update(cx, |this, cx| this.open_project(window, cx));
                            },
                        ))
                        .item(
                            PopupMenuItem::new("Open File…").on_click(move |_, window, cx| {
                                let _ =
                                    file_owner.update(cx, |this, cx| this.open_file(window, cx));
                            }),
                        )
                    }),
            )
            .child(
                Button::new("save")
                    .small()
                    .ghost()
                    .icon(LucideIcon::Save)
                    .disabled(!self.document_open)
                    .tooltip("Save source · ⌘S")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.save_file(SaveMode::Current, window, cx)
                    })),
            )
            .child(
                Button::new("examples")
                    .small()
                    .ghost()
                    .label("Examples")
                    .icon(IconName::ChevronDown)
                    .dropdown_menu(move |mut menu, _, _| {
                        menu = menu.item(PopupMenuItem::label("Rust 2024"));
                        for (index, (title, _)) in rust::EXAMPLES.iter().enumerate() {
                            let owner = rust_owner.clone();
                            menu = menu.item(PopupMenuItem::new(*title).on_click(
                                move |_, window, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        this.load_language_example(
                                            Language::Rust,
                                            index,
                                            window,
                                            cx,
                                        )
                                    });
                                },
                            ));
                        }
                        menu = menu
                            .item(PopupMenuItem::separator())
                            .item(PopupMenuItem::label("Mini language"));
                        for (index, (title, _)) in EXAMPLES.iter().enumerate() {
                            let owner = owner.clone();
                            menu = menu.item(PopupMenuItem::new(*title).on_click(
                                move |_, window, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        this.load_example(index, window, cx)
                                    });
                                },
                            ));
                        }
                        menu
                    }),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                Button::new("toolbar-analyze-codebase")
                                    .small()
                                    .ghost()
                                    .icon(LucideIcon::ScanSearch)
                                    .label(if self.analysis.running {
                                        format!("Analyze · {}%", self.analysis.percent)
                                    } else {
                                        "Analyze".to_owned()
                                    })
                                    .when(
                                        section == Section::Analysis || self.analysis.running,
                                        |b| b.text_color(p.accent),
                                    )
                                    .tooltip("Codebase analysis")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.show_section(Section::Analysis, window, cx)
                                    })),
                            )
                            .when(self.analysis.running, |el| {
                                el.child(
                                    div()
                                        .id("analysis-progress")
                                        .test_support()
                                        .mx_2()
                                        .h(px(3.))
                                        .rounded_full()
                                        .overflow_hidden()
                                        .bg(p.line)
                                        .child(
                                            div()
                                                .h_full()
                                                .w(relative(self.analysis.percent as f32 / 100.))
                                                .bg(p.accent),
                                        ),
                                )
                            }),
                    )
                    .when(
                        self.project.is_some()
                            && matches!(section, Section::Analysis | Section::Graph)
                            && (self.analysis.report.is_some() || section == Section::Graph),
                        |el| {
                            el.child(
                                Button::new("rescan")
                                    .small()
                                    .ghost()
                                    .icon(IconName::RefreshCw)
                                    .when(self.analysis.report.is_none(), |b| b.label("Scan"))
                                    .when(self.analysis.report.is_some() && !compact, |b| {
                                        b.label("Rescan")
                                    })
                                    .disabled(self.analysis.running)
                                    .tooltip("Rescan saved project files")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if this.analysis.report.is_some() {
                                            this.refresh_project(cx);
                                        }
                                        this.analyze_project(cx);
                                    })),
                            )
                        },
                    ),
            )
            .child(
                Button::new("optimization")
                    .small()
                    .ghost()
                    .label(if cargo_compile {
                        "Cargo profile"
                    } else if self.language == Language::Rust {
                        if self.optimizing { "-O2" } else { "-O0" }
                    } else if compact {
                        if self.optimizing { "Opt" } else { "No opt" }
                    } else if self.optimizing {
                        "Optimization on"
                    } else {
                        "Optimization off"
                    })
                    .disabled(!can_optimize)
                    .icon(if self.optimizing {
                        IconName::Check
                    } else {
                        IconName::Minus
                    })
                    .tooltip(if cargo_compile {
                        "Optimization uses the Cargo project profile"
                    } else {
                        "Toggle optimizations and rebuild"
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.optimizing = !this.optimizing;
                        this.start_compile(cx);
                    })),
            )
            .child(divider(p))
            .child(
                Button::new("compile")
                    .small()
                    .primary()
                    .icon(LucideIcon::Hammer)
                    .label(build_label)
                    .disabled(
                        busy || tasks.build.as_ref().is_some_and(|t| t.missing)
                            || (tasks.build.is_none()
                                && (!self.document_open || self.language == Language::Text)),
                    )
                    .tooltip(if let Some(task) = &tasks.build {
                        format!("{} · ⌘B", task.description())
                    } else if cargo_compile {
                        "Build saved Cargo project · ⌘B".into()
                    } else {
                        "Compile source or inspect syntax · ⌘B".into()
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.start_compile(cx))),
            )
            .child(
                Button::new("run")
                    .small()
                    .ghost()
                    .icon(IconName::Play)
                    .label(run_label)
                    .disabled(if section == Section::Lab {
                        busy || self.analysis.running
                    } else {
                        busy || tasks.run.as_ref().is_some_and(|t| t.missing)
                            || (tasks.run.is_none()
                                && !cargo_run
                                && self.external_target().is_none()
                                && (!self.document_open
                                    || !self.language.compilable()
                                    || (self.language == Language::Mini && self.native.is_none())))
                    })
                    .tooltip(if section == Section::Lab {
                        "Run the configured benchmark · ⌘R".into()
                    } else if let Some(task) = &tasks.run {
                        format!("{} · ⌘R", task.description())
                    } else if cargo_run {
                        "Run saved project with cargo run · ⌘R".into()
                    } else {
                        format!("Run {} file · ⌘R", self.language.name())
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.lab.visible {
                            this.start_lab(LabAction::Benchmark, cx);
                        } else {
                            this.run_program(cx);
                        }
                    })),
            )
            .when(
                matches!(section, Section::Editor | Section::Compiler),
                |controls| {
                    controls.child(
                        Button::new("test-scope")
                            .small()
                            .ghost()
                            .label(test_label)
                            .icon(IconName::ChevronDown)
                            .disabled(
                                busy || (!scoped && tasks.test.as_ref().is_none_or(|t| t.missing)),
                            )
                            .tooltip(if let Some(task) = &tasks.test {
                                task.description()
                            } else if !scoped {
                                "Save a supported source file to select a test scope".into()
                            } else {
                                "Select a test and performance workload from the editor".into()
                            })
                            .dropdown_menu(move |menu, _, _| {
                                use crate::lab::SourceScope;
                                let menu =
                                    if let Some(task) = tasks.test.clone() {
                                        let owner = test_owner.clone();
                                        menu.item(
                                            PopupMenuItem::new(format!(
                                                "Run project tests · {}",
                                                task.label
                                            ))
                                            .disabled(task.missing)
                                            .on_click(move |_, _, cx| {
                                                let _ = owner.update(cx, |this, cx| {
                                                    this.start_task(task.clone(), cx)
                                                });
                                            }),
                                        )
                                    } else {
                                        menu
                                    };
                                if !scoped {
                                    return menu;
                                }
                                let menu = if tasks.test.is_some() {
                                    menu.item(PopupMenuItem::separator())
                                        .item(PopupMenuItem::label("Open in Lab"))
                                } else {
                                    menu
                                };
                                [
                                    SourceScope::File,
                                    SourceScope::Selection,
                                    SourceScope::Function,
                                ]
                                .into_iter()
                                .fold(menu, |menu, scope| {
                                    let owner = test_owner.clone();
                                    menu.item(
                                        PopupMenuItem::new(scope.label())
                                            .disabled(
                                                scope == SourceScope::Selection && !has_selection,
                                            )
                                            .on_click(move |_, window, cx| {
                                                let _ = owner.update(cx, |this, cx| {
                                                    this.lab_use_scope(scope, window, cx)
                                                });
                                            }),
                                    )
                                })
                            }),
                    )
                },
            )
            .child(
                Button::new("stop")
                    .small()
                    .ghost()
                    .icon(IconName::Square)
                    .disabled(
                        self.lab.active.is_none()
                            && !self.running
                            && !self.compiling
                            && !self.playing,
                    )
                    .tooltip("Stop process and playback · ⌘.")
                    .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
            )
            .child(divider(p))
            .child(
                Button::new("theme")
                    .small()
                    .ghost()
                    .icon(if cx.theme().is_dark() {
                        IconName::Sun
                    } else {
                        IconName::Moon
                    })
                    .tooltip("Switch light / dark appearance")
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_theme(window, cx))),
            )
            .child(
                Button::new("inspector-toggle")
                    .small()
                    .ghost()
                    .icon(IconName::PanelRight)
                    .disabled(!self.document_open || section != Section::Compiler)
                    .when(
                        self.document_open && section == Section::Compiler && self.inspector,
                        |b| b.text_color(p.accent),
                    )
                    .tooltip("Toggle inspector · ⌘I")
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_inspector(window, cx))),
            );
        TitleBar::new()
            .h(px(52.))
            .bg(p.background)
            .border_color(p.line)
            .child(controls)
            .into_any_element()
    }

    pub(super) fn activity_rail(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let current = self.active_section();
        let output_active = self.output_visible && self.bottom != BottomTab::Terminal;
        let terminal_active = self.output_visible && self.bottom == BottomTab::Terminal;
        div()
            .id("activity-rail")
            .test_support()
            .role(Role::TabList)
            .aria_label("Workspace sections")
            .w(px(58.))
            .flex_none()
            .h_full()
            .py_2()
            .px_1()
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .bg(p.background)
            .border_r_1()
            .border_color(p.line)
            .children(RAIL_SECTIONS.iter().map(|item| {
                let active = current == item.section;
                let section = item.section;
                let tooltip = item.tooltip;
                div()
                    .id(item.id)
                    .test_support()
                    .role(Role::Tab)
                    .aria_label(item.label)
                    .aria_selected(active)
                    .w_full()
                    .h(px(46.))
                    .rounded_md()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .cursor_pointer()
                    .border_1()
                    .border_color(if active {
                        p.accent.alpha(0.32)
                    } else {
                        transparent_black()
                    })
                    .bg(if active {
                        p.accent.alpha(0.14)
                    } else {
                        transparent_black()
                    })
                    .text_color(if active { p.accent } else { p.muted })
                    .hover(move |style| {
                        style
                            .bg(p.accent.alpha(if active { 0.16 } else { 0.08 }))
                            .text_color(if active { p.accent } else { p.text })
                    })
                    .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show_section(section, window, cx)
                    }))
                    .child(Icon::new(item.icon).size(px(16.)))
                    .child(
                        div()
                            .text_size(px(10.))
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .child(item.label),
                    )
            }))
            .child(div().flex_1())
            .child(div().w(px(32.)).h(px(1.)).my_1().bg(p.line))
            .child(
                Button::new("explorer-toggle")
                    .small()
                    .ghost()
                    .icon(IconName::PanelLeft)
                    .tooltip("Toggle project explorer · ⌘⇧E")
                    .when(self.explorer_visible, |b| b.text_color(p.accent))
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_explorer(window, cx))),
            )
            .child(
                Button::new("toggle-output")
                    .small()
                    .ghost()
                    .icon(IconName::PanelBottom)
                    .tooltip("Toggle output panel · ⌘J")
                    .when(output_active, |b| b.text_color(p.accent))
                    .on_click(cx.listener(|this, _, _, cx| this.show_output_drawer(cx))),
            )
            .child(
                Button::new("toggle-terminal")
                    .small()
                    .ghost()
                    .icon(LucideIcon::Terminal)
                    .tooltip("Toggle Terminal · ⌃`")
                    .when(terminal_active, |b| b.text_color(p.accent))
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_terminal(window, cx))),
            )
            .child(
                Button::new("settings-open")
                    .small()
                    .ghost()
                    .icon(IconName::Settings)
                    .tooltip("Settings · ⌘,")
                    .when(self.settings_open, |b| b.text_color(p.accent))
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_settings(window, cx))),
            )
            .into_any_element()
    }

    pub(super) fn document_tabs(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        div()
            .h(PANE_HEADER_HEIGHT)
            .flex_none()
            .flex()
            .items_center()
            .bg(p.background)
            .border_b_1()
            .border_color(p.line)
            .child(
                div()
                    .id("document-tabs")
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .overflow_x_scroll()
                    .track_scroll(&self.tab_scroll)
                    .children(self.tab_infos().into_iter().map(|tab| {
                        let active = tab.id == self.document_id;
                        let id = tab.id;
                        let tooltip = tab
                            .path
                            .as_ref()
                            .map_or_else(|| tab.name.clone(), |p| p.display().to_string());
                        div()
                            .flex_none()
                            .h_full()
                            .flex()
                            .items_center()
                            .px_1()
                            .gap_1()
                            .border_r_1()
                            .border_color(p.line)
                            .bg(if active { p.panel } else { p.background })
                            .child(
                                Button::new(("document-tab", id))
                                    .small()
                                    .ghost()
                                    .label(tab.name)
                                    .tooltip(tooltip)
                                    .when(active, |button| {
                                        button.text_color(p.accent).font_weight(FontWeight::MEDIUM)
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.select_tab(id, window, cx)
                                    })),
                            )
                            .when(tab.dirty, |el| {
                                el.child(div().size(px(6.)).rounded_full().bg(p.warning))
                            })
                            .child(
                                Button::new(("close-document-tab", id))
                                    .xsmall()
                                    .ghost()
                                    .icon(IconName::Close)
                                    .tooltip("Close tab · ⌘W")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.close_tab(id, window, cx)
                                    })),
                            )
                    }))
                    .child(
                        Button::new("new-tab")
                            .small()
                            .ghost()
                            .icon(IconName::Plus)
                            .tooltip("New file · ⌘N")
                            .on_click(cx.listener(|this, _, window, cx| this.new_file(window, cx))),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn empty_surface(&self, id: &'static str, p: Palette) -> AnyElement {
        div()
            .id(id)
            .test_support()
            .track_focus(&self.focus)
            .size_full()
            .bg(p.canvas)
            .into_any_element()
    }

    pub(super) fn analysis_empty_state(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("analysis-empty-state")
            .test_support()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .p_6()
            .bg(p.canvas)
            .child(
                Icon::new(LucideIcon::ScanSearch)
                    .size(px(34.))
                    .text_color(p.muted),
            )
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if self.analysis.graph_visible {
                        "Open a project to explore file dependencies"
                    } else {
                        "Open a project to analyze"
                    }),
            )
            .child(
                div().mt_2().child(
                    Button::new("analysis-open-project")
                        .primary()
                        .icon(IconName::FolderOpen)
                        .label("Open Project…")
                        .on_click(cx.listener(|this, _, window, cx| this.open_project(window, cx))),
                ),
            )
            .into_any_element()
    }

    pub(super) fn status_bar(&self, p: Palette, location: String) -> AnyElement {
        let rust = self.language == Language::Rust;
        let section = self.active_section();
        div()
            .id("compiler-status")
            .role(Role::Status)
            .aria_label(self.status.clone())
            .h(px(28.))
            .bg(p.background)
            .flex_none()
            .px_4()
            .flex()
            .items_center()
            .gap_2()
            .border_t_1()
            .border_color(p.line)
            .child(
                div().size(px(5.)).rounded_full().bg(
                    if self.lab.active.is_some()
                        || self.compiling
                        || self.running
                        || self.analysis.running
                    {
                        p.warning
                    } else if self.native.is_some()
                        || self
                            .rust_report
                            .as_ref()
                            .is_some_and(|report| report.cargo_success == Some(true))
                    {
                        p.success
                    } else {
                        p.muted
                    },
                ),
            )
            .child(hint(self.status.clone(), p))
            .child(div().flex_1())
            .when(!location.is_empty(), |el| {
                el.child(mono(location).text_size(px(10.)).text_color(p.muted))
                    .child(divider(p))
            })
            .child(
                mono(if section == Section::Graph {
                    "File graph"
                } else if section == Section::Analysis {
                    "Codebase analysis"
                } else if section == Section::Profiler {
                    "Runtime profiler"
                } else if section == Section::Lab {
                    "Performance Lab"
                } else if !self.document_open {
                    if self.project.is_some() {
                        "Project"
                    } else {
                        "Workspace"
                    }
                } else if !self.language.compilable() {
                    self.language.name()
                } else if rust && self.cargo_compile_root().is_some() {
                    "Rust / Cargo"
                } else if rust {
                    "Rust 2024 / native"
                } else {
                    "Mini / ARM64"
                })
                .text_size(px(10.))
                .text_color(p.muted),
            )
            .into_any_element()
    }
}
