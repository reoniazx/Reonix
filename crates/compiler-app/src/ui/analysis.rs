use super::*;
use gpui_kit::component::tooltip::Tooltip;

fn stat_pill(label: &'static str, value: impl Into<SharedString>, color: Hsla, p: Palette) -> Div {
    div()
        .px_2()
        .py_1()
        .rounded_md()
        .bg(p.panel)
        .border_1()
        .border_color(p.line)
        .flex()
        .items_center()
        .gap_1p5()
        .child(hint(label, p))
        .child(
            mono(value)
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color),
        )
}

impl Workbench {
    pub(super) fn analysis_panel(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let mut panel = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.canvas)
            .text_color(p.text)
            .text_size(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_none()
                    .gap_2()
                    .px_4()
                    .h(PANE_HEADER_HEIGHT)
                    .bg(p.panel)
                    .border_b_1()
                    .border_color(p.line)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(if self.analysis.graph_visible {
                                        "File graph"
                                    } else {
                                        "Codebase analysis"
                                    }),
                            )
                            .when_some(
                                self.project
                                    .as_ref()
                                    .and_then(|proj| proj.root.file_name())
                                    .map(|name| name.to_string_lossy().into_owned()),
                                |el, name| {
                                    el.child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_sm()
                                            .bg(p.background)
                                            .border_1()
                                            .border_color(p.line)
                                            .text_size(px(11.))
                                            .text_color(p.muted)
                                            .truncate()
                                            .child(name),
                                    )
                                },
                            ),
                    )
                    .when(self.dirty(), |el| {
                        el.child(hint("Unsaved edits excluded", p))
                    })
                    .child(
                        Button::new("rescan")
                            .small()
                            .outline()
                            .icon(IconName::RefreshCw)
                            .disabled(self.analysis.running)
                            .label(if self.analysis.running {
                                format!("Scanning {}%", self.analysis.percent)
                            } else if self.analysis.report.is_some() {
                                "Rescan".to_owned()
                            } else {
                                "Analyze".to_owned()
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.analysis.report.is_some() {
                                    this.refresh_project(cx);
                                }
                                this.analyze_project(cx);
                            })),
                    ),
            );
        let Some(report) = &self.analysis.report else {
            return panel
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .p_6()
                        .when(self.analysis.running, |el| {
                            el.child(
                                div().text_size(px(14.)).child(format!(
                                    "Analyzing codebase · {}%",
                                    self.analysis.percent
                                )),
                            )
                            .child(
                                div().w(px(240.)).h(px(4.)).bg(p.line).child(
                                    div()
                                        .h_full()
                                        .w(relative(self.analysis.percent as f32 / 100.))
                                        .bg(p.blue),
                                ),
                            )
                        })
                        .when(!self.analysis.running, |el| {
                            el.child(hint(
                                if self.analysis.graph_visible {
                                    "Click Analyze to build the file graph."
                                } else {
                                    "Click Analyze to scan saved project files."
                                },
                                p,
                            ))
                        }),
                )
                .into_any_element();
        };
        if self.analysis.graph_visible {
            return panel
                .child(self.file_graph(report, p, cx))
                .into_any_element();
        }
        let bindings: usize = report.scopes.iter().map(|s| s.bindings).sum();
        let loops: usize = report.scopes.iter().map(|s| s.loops).sum();
        let active_tab = if self.analysis.issues {
            2
        } else if self.analysis.overview {
            1
        } else {
            0
        };
        panel = panel.child(
            div()
                .px_4()
                .py_2()
                .flex_none()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .bg(p.background)
                .border_b_1()
                .border_color(p.line)
                .child(stat_pill("Files", report.files.to_string(), p.text, p))
                .child(stat_pill("Lines", report.lines.to_string(), p.text, p))
                .child(stat_pill(
                    "Scopes",
                    report.scopes.len().to_string(),
                    p.text,
                    p,
                ))
                .child(stat_pill("Bindings", bindings.to_string(), p.blue, p))
                .child(stat_pill("Loops", loops.to_string(), p.text, p)),
        );
        panel = panel.child(
            div()
                .px_4()
                .h(PANE_HEADER_HEIGHT)
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .bg(p.panel)
                .border_b_1()
                .border_color(p.line)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_0p5()
                        .p_0p5()
                        .rounded_md()
                        .bg(p.background)
                        .border_1()
                        .border_color(p.line)
                        .child(
                            Button::new("analysis-scopes-tab")
                                .xsmall()
                                .ghost()
                                .label(format!("Scopes ({})", report.scopes.len()))
                                .when(active_tab == 0, |b| b.text_color(p.blue).bg(p.panel))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.analysis.overview = false;
                                    this.analysis.issues = false;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("language-overview")
                                .xsmall()
                                .ghost()
                                .label(format!("Languages ({})", report.languages.len()))
                                .when(active_tab == 1, |b| b.text_color(p.blue).bg(p.panel))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.analysis.overview = true;
                                    this.analysis.issues = false;
                                    cx.notify();
                                })),
                        )
                        .when(!report.issues.is_empty(), |el| {
                            el.child(
                                Button::new("analysis-issues")
                                    .xsmall()
                                    .ghost()
                                    .label(format!("Issues ({})", report.issues.len()))
                                    .when(active_tab == 2, |b| b.text_color(p.amber).bg(p.panel))
                                    .when(active_tab != 2, |b| b.text_color(p.amber))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.analysis.issues = true;
                                        this.analysis.overview = false;
                                        cx.notify();
                                    })),
                            )
                        }),
                )
                .when_some(self.analysis.language, |el, lang| {
                    el.child(
                        Button::new("clear-language-filter")
                            .xsmall()
                            .outline()
                            .icon(IconName::Close)
                            .label(lang)
                            .tooltip("Clear language filter")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.analysis.select_language(None);
                                cx.notify();
                            })),
                    )
                })
                .child(div().flex_1())
                .when(active_tab == 0, |el| {
                    el.child(hint(format!("{} shown", self.analysis.filtered.len()), p).flex_none())
                        .child(
                            Input::new(&self.analysis_search)
                                .small()
                                .w(px(260.))
                                .h(px(28.)),
                        )
                }),
        );
        let unsupported = report
            .languages
            .keys()
            .copied()
            .filter(|lang| {
                crate::analysis::big_o_unsupported(lang)
                    && (active_tab != 0
                        || self.analysis.language.is_none_or(|filter| filter == *lang))
            })
            .collect::<Vec<_>>();
        if !unsupported.is_empty() {
            let languages = unsupported.join(", ");
            let warning = format!(
                "Big O analysis is not yet supported for {languages}. Other code metrics are available."
            );
            panel = panel.child(
                div()
                    .flex_none()
                    .px_4()
                    .py_1()
                    .text_color(p.amber)
                    .text_size(px(12.))
                    .child(warning),
            );
        }
        if self.analysis.issues {
            return panel
                .child(
                    div()
                        .id("scan-issues")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(report.issues.iter().map(|error| {
                            div()
                                .px_3()
                                .py_2()
                                .rounded_md()
                                .bg(p.panel)
                                .border_1()
                                .border_color(p.line)
                                .child(mono(error.clone()).text_size(px(11.)).text_color(p.amber))
                        })),
                )
                .into_any_element();
        }
        if self.analysis.overview {
            let mut table = div()
                .id("language-table")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p_4()
                .child(
                    div()
                        .rounded_md()
                        .border_1()
                        .border_color(p.line)
                        .bg(p.panel)
                        .overflow_hidden()
                        .child(
                            div()
                                .flex()
                                .h(px(36.))
                                .px_3()
                                .items_center()
                                .bg(p.background)
                                .border_b_1()
                                .border_color(p.line)
                                .children(
                                    [
                                        "Language",
                                        "Files",
                                        "Lines",
                                        "Functions",
                                        "Bindings",
                                        "Loops",
                                        "Flags",
                                    ]
                                    .into_iter()
                                    .map(|v| hint(v, p).flex_1()),
                                ),
                        )
                        .children(report.languages.iter().enumerate().map(|(i, (&lang, s))| {
                            let before = self.analysis.previous.as_ref().and_then(|m| m.get(lang));
                            let values =
                                [s.files, s.lines, s.functions, s.bindings, s.loops, s.alerts];
                            let old = before.map(|t| {
                                [t.files, t.lines, t.functions, t.bindings, t.loops, t.alerts]
                            });
                            div()
                                .id(("language-row", i))
                                .test_support()
                                .h(px(48.))
                                .px_3()
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .when(i > 0, |el| el.border_t_1().border_color(p.line))
                                .hover(|el| el.bg(p.blue.alpha(0.08)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.analysis.select_language(Some(lang));
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .flex_1()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.blue)
                                        .child(lang),
                                )
                                .children(values.into_iter().enumerate().map(|(index, n)| {
                                    let delta = old.map_or(0, |v| n as i64 - v[index] as i64);
                                    div()
                                        .flex_1()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(mono(n.to_string()))
                                        .when(delta != 0, |el| {
                                            el.child(hint(format!("{delta:+}"), p))
                                        })
                                }))
                        })),
                );
            if self.analysis.language.is_some() {
                table = table.child(
                    div().pt_3().child(
                        Button::new("all-scopes")
                            .small()
                            .outline()
                            .label("Show all languages")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.analysis.select_language(None);
                                cx.notify();
                            })),
                    ),
                );
            }
            return panel.child(table).into_any_element();
        }
        let Some(scope) = report.scopes.get(self.analysis.selected) else {
            return panel
                .child(div().p_6().child(hint(
                    if report.scopes.is_empty() {
                        "No supported source files with readable syntax found."
                    } else {
                        "No matching scopes"
                    },
                    p,
                )))
                .into_any_element();
        };
        let by_bindings = self.analysis.by_bindings;
        let sort_ascending = self.analysis.sort_ascending;
        let sort_key = usize::from(by_bindings) * 2 + usize::from(sort_ascending);
        let list = uniform_list(
            ("scope-list", sort_key),
            self.analysis.filtered.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let Some(report) = &this.analysis.report else {
                    return vec![];
                };
                range
                    .map(|i| {
                        let i = this.analysis.filtered[i];
                        let row = &report.scopes[i];
                        let path = format!("{}:{}", row.file.display(), row.start);
                        let full = format!("{} · {path}", row.name);
                        div()
                            .id(("scope-row", i))
                            .test_support()
                            .cursor_pointer()
                            .w_full()
                            .flex()
                            .flex_col()
                            .justify_center()
                            .h(px(58.))
                            .px_3()
                            .border_b_1()
                            .border_color(p.line)
                            .hover(|el| el.bg(p.blue.alpha(0.08)))
                            .when(i == this.analysis.selected, |el| el.bg(p.blue.alpha(0.14)))
                            .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.analysis.selected = i;
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        mono(row.name.clone())
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .font_weight(FontWeight::SEMIBOLD),
                                    )
                                    .child(
                                        mono(format!("{}", row.bindings))
                                            .flex_none()
                                            .text_color(p.blue),
                                    )
                                    .child(
                                        mono(row.complexity())
                                            .flex_none()
                                            .min_w(px(84.))
                                            .text_right()
                                            .text_color(if row.needs_review() {
                                                p.amber
                                            } else {
                                                p.text
                                            }),
                                    ),
                            )
                            .child(hint(path, p).truncate())
                    })
                    .collect()
            }),
        )
        .size_full();
        let left = div()
            .w(relative(0.40))
            .flex_none()
            .flex()
            .flex_col()
            .bg(p.panel)
            .border_r_1()
            .border_color(p.line)
            .child(
                div()
                    .h(px(38.))
                    .px_3()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_2()
                    .bg(p.background)
                    .border_b_1()
                    .border_color(p.line)
                    .child(hint("Sort by", p).flex_1())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_0p5()
                            .p_0p5()
                            .rounded_md()
                            .bg(p.panel)
                            .border_1()
                            .border_color(p.line)
                            .children(["Bindings", "Loop O"].into_iter().enumerate().map(
                                |(i, label)| {
                                    let active = by_bindings == (i == 0);
                                    let label = if active {
                                        format!(
                                            "{label} {}",
                                            if sort_ascending { "↑" } else { "↓" }
                                        )
                                    } else {
                                        label.to_owned()
                                    };
                                    Button::new(("scope-order", i))
                                        .ghost()
                                        .xsmall()
                                        .label(label)
                                        .tooltip(if active {
                                            if sort_ascending {
                                                "Ascending · Click for descending"
                                            } else {
                                                "Descending · Click for ascending"
                                            }
                                        } else if i == 0 {
                                            "Sort by binding count"
                                        } else {
                                            "Sort by estimated loop complexity"
                                        })
                                        .when(active, |b| b.text_color(p.blue).bg(p.background))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if this.analysis.by_bindings == (i == 0) {
                                                this.analysis.sort_ascending =
                                                    !this.analysis.sort_ascending;
                                            } else {
                                                this.analysis.by_bindings = i == 0;
                                            }
                                            this.analysis.sort();
                                            cx.notify();
                                        }))
                                },
                            )),
                    ),
            )
            .child(div().flex_1().min_h_0().child(list));
        let file = self
            .project
            .as_ref()
            .expect("active project")
            .root
            .join(&scope.file);
        let line = scope.start;
        let detail_file = file.clone();
        let findings = uniform_list(
            ("scope-detail", self.analysis.selected * 4 + sort_key),
            scope.findings.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let Some(scope) = this
                    .analysis
                    .report
                    .as_ref()
                    .and_then(|r| r.scopes.get(this.analysis.selected))
                else {
                    return vec![];
                };
                range
                    .map(|i| {
                        let f = &scope.findings[i];
                        let file = detail_file.clone();
                        let line = f.line;
                        let code = f.code.clone();
                        div()
                            .id(("finding", i))
                            .test_support()
                            .cursor_pointer()
                            .w_full()
                            .px_4()
                            .h(px(54.))
                            .flex()
                            .flex_col()
                            .justify_center()
                            .border_b_1()
                            .border_color(p.line)
                            .hover(|el| el.bg(p.blue.alpha(0.08)))
                            .tooltip(move |window, cx| Tooltip::new(code.clone()).build(window, cx))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_at(file.clone(), Some(line), window, cx)
                            }))
                            .child(
                                div()
                                    .text_color(if f.attention { p.amber } else { p.blue })
                                    .truncate()
                                    .child(format!("L{line}    {}", f.label)),
                            )
                            .child(
                                mono(f.code.clone())
                                    .text_size(px(11.))
                                    .text_color(p.muted)
                                    .truncate(),
                            )
                    })
                    .collect()
            }),
        )
        .size_full();
        let detail = if self.analysis.links {
            let mut links = div()
                .id(("scope-links", self.analysis.selected))
                .size_full()
                .overflow_y_scroll()
                .p_4()
                .flex()
                .flex_col()
                .gap_1()
                .child(hint("Possible callers and callees", p));
            let mut edges = std::collections::BTreeSet::new();
            for (index, other) in report
                .scopes
                .iter()
                .enumerate()
                .filter(|(_, s)| s.language == scope.language)
            {
                for (direction, linked) in [
                    ("Calls", scope.callees.contains(&other.name)),
                    ("Called by", other.callees.contains(&scope.name)),
                ] {
                    if !linked {
                        continue;
                    }
                    edges.insert(other.name.as_str());
                    let path = self.project.as_ref().unwrap().root.join(&other.file);
                    let start = other.start;
                    links = links.child(
                        div()
                            .id((direction, index))
                            .cursor_pointer()
                            .px_2()
                            .py_1p5()
                            .rounded_md()
                            .text_color(p.blue)
                            .hover(|el| el.bg(p.blue.alpha(0.10)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_at(path.clone(), Some(start), window, cx)
                            }))
                            .child(format!(
                                "{direction}  →  {} · {}:{start}",
                                other.name,
                                other.file.display()
                            )),
                    );
                }
            }
            let external = scope
                .callees
                .iter()
                .map(String::as_str)
                .filter(|name| !edges.contains(name))
                .collect::<std::collections::BTreeSet<_>>();
            if edges.is_empty() {
                links = links.child(div().py_2().child("No name matches in this project."));
            }
            for name in external {
                links = links.child(
                    mono(format!("Unresolved  →  {name}"))
                        .py_1()
                        .text_size(px(11.))
                        .text_color(p.muted),
                );
            }
            links = links.child(
                div()
                    .pt_3()
                    .mt_2()
                    .border_t_1()
                    .border_color(p.line)
                    .child(hint("File imports", p)),
            );
            for import in report
                .scopes
                .iter()
                .filter(|s| s.file == scope.file)
                .flat_map(|s| &s.dependencies)
            {
                links = links.child(mono(import.clone()).py_0p5().text_size(px(11.)));
            }
            links.into_any_element()
        } else {
            findings.into_any_element()
        };
        let file_count: usize = report
            .scopes
            .iter()
            .filter(|s| s.file == scope.file)
            .map(|s| s.bindings)
            .sum();
        let right = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .bg(p.panel)
                    .border_b_1()
                    .border_color(p.line)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                mono(scope.name.clone())
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .flex_1()
                                    .min_w_0()
                                    .truncate(),
                            )
                            .child(
                                Button::new("open-scope")
                                    .small()
                                    .outline()
                                    .label("Open source")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_at(file.clone(), Some(line), window, cx)
                                    })),
                            ),
                    )
                    .child(hint(
                        format!(
                            "{} · {} · L{}–{} · {file_count} bindings in file",
                            scope.language,
                            scope.file.display(),
                            scope.start,
                            scope.end
                        ),
                        p,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1p5()
                            .child(stat_pill(
                                "Bindings",
                                if scope.language == "Rust" {
                                    format!("{} ({} mut)", scope.bindings, scope.mutable)
                                } else {
                                    scope.bindings.to_string()
                                },
                                p.blue,
                                p,
                            ))
                            .child(stat_pill("Branches", scope.branches.to_string(), p.text, p))
                            .child(stat_pill("Calls", scope.calls.to_string(), p.text, p))
                            .child(stat_pill(
                                "Loops",
                                format!("{} (d{})", scope.loops, scope.depth),
                                if scope.depth > 1 { p.amber } else { p.text },
                                p,
                            ))
                            .child(stat_pill(
                                "Decision",
                                (1 + scope.loops + scope.branches).to_string(),
                                p.text,
                                p,
                            ))
                            .child(stat_pill(
                                "Est. loop O",
                                scope.complexity(),
                                if scope.needs_review() {
                                    p.amber
                                } else {
                                    p.green
                                },
                                p,
                            )),
                    ),
            )
            .child(
                div()
                    .h(px(38.))
                    .flex_none()
                    .px_4()
                    .flex()
                    .items_center()
                    .gap_2()
                    .bg(p.background)
                    .border_b_1()
                    .border_color(p.line)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_0p5()
                            .p_0p5()
                            .rounded_md()
                            .bg(p.panel)
                            .border_1()
                            .border_color(p.line)
                            .child(
                                Button::new("scope-findings-tab")
                                    .xsmall()
                                    .ghost()
                                    .label(format!("Findings ({})", scope.findings.len()))
                                    .when(!self.analysis.links, |b| {
                                        b.text_color(p.blue).bg(p.background)
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.analysis.links = false;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("scope-links-toggle")
                                    .xsmall()
                                    .ghost()
                                    .label("Calls & imports")
                                    .when(self.analysis.links, |b| {
                                        b.text_color(p.blue).bg(p.background)
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.analysis.links = true;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(div().flex_1().min_h_0().child(detail));
        panel
            .child(div().flex_1().min_h_0().flex().child(left).child(right))
            .into_any_element()
    }
}
