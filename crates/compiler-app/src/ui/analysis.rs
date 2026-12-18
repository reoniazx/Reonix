use super::*;
use gpui_kit::component::tooltip::Tooltip;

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
                    .px_3()
                    .h(px(46.))
                    .bg(p.panel)
                    .border_b_1()
                    .border_color(p.line)
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Codebase analysis"),
                    )
                    .child(hint(
                        if self.dirty() {
                            "Saved files only · edits excluded"
                        } else {
                            "Saved files"
                        },
                        p,
                    ))
                    .child(
                        Button::new("rescan")
                            .small()
                            .ghost()
                            .disabled(self.analysis.running)
                            .label("Rescan")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.refresh_project(cx);
                                this.analyze_project(cx);
                            })),
                    )
                    .child(
                        Button::new("close-analysis")
                            .small()
                            .ghost()
                            .label("Back to editor")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.analysis.visible = false;
                                cx.notify();
                            })),
                    ),
            );
        let Some(report) = &self.analysis.report else {
            return panel
                .child(
                    div()
                        .p_4()
                        .child("Reading project files… You can keep working in the editor."),
                )
                .into_any_element();
        };
        let bindings: usize = report.scopes.iter().map(|s| s.bindings).sum();
        let loops: usize = report.scopes.iter().map(|s| s.loops).sum();
        panel = panel.child(
            div()
                .px_3()
                .h(px(42.))
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    mono(format!(
                        "{} files   {} lines   {} scopes   {bindings} bindings   {loops} loops",
                        report.files,
                        report.lines,
                        report.scopes.len()
                    ))
                    .flex_1()
                    .min_w_0()
                    .truncate(),
                )
                .child(
                    Button::new("language-overview")
                        .xsmall()
                        .ghost()
                        .label(if self.analysis.overview {
                            "Scopes".to_owned()
                        } else {
                            self.analysis.language.map_or_else(
                                || format!("Languages ({})", report.languages.len()),
                                str::to_owned,
                            )
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.analysis.overview = !this.analysis.overview;
                            this.analysis.issues = false;
                            cx.notify();
                        })),
                )
                .when(!report.issues.is_empty(), |el| {
                    el.child(
                        Button::new("analysis-issues")
                            .ghost()
                            .xsmall()
                            .text_color(p.amber)
                            .label(if self.analysis.issues {
                                "Show results".into()
                            } else {
                                format!("{} issues", report.issues.len())
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.analysis.issues = !this.analysis.issues;
                                cx.notify();
                            })),
                    )
                }),
        );
        if self.analysis.issues {
            return panel
                .child(
                    div()
                        .id("scan-issues")
                        .overflow_y_scroll()
                        .p_3()
                        .children(report.issues.iter().map(|error| mono(error.clone()).py_1())),
                )
                .into_any_element();
        }
        if self.analysis.overview {
            let mut table = div()
                .id("language-table")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px_3()
                .child(
                    div().py_2().child(
                        Button::new("all-scopes")
                            .small()
                            .ghost()
                            .label("All languages")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.analysis.select_language(None);
                                cx.notify();
                            })),
                    ),
                )
                .child(
                    div().flex().h(px(32.)).items_center().children(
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
                );
            for (i, (&lang, s)) in report.languages.iter().enumerate() {
                let before = self.analysis.previous.as_ref().and_then(|m| m.get(lang));
                let values = [s.files, s.lines, s.functions, s.bindings, s.loops, s.alerts];
                let old =
                    before.map(|t| [t.files, t.lines, t.functions, t.bindings, t.loops, t.alerts]);
                table = table.child(
                    div()
                        .id(("language-row", i))
                        .test_support()
                        .h(px(52.))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .border_t_1()
                        .border_color(p.line)
                        .hover(|el| el.bg(p.blue.alpha(0.1)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.analysis.select_language(Some(lang));
                            cx.notify();
                        }))
                        .child(div().flex_1().text_color(p.blue).child(lang))
                        .children(values.into_iter().enumerate().map(|(index, n)| {
                            let delta = old.map_or(0, |v| n as i64 - v[index] as i64);
                            div()
                                .flex_1()
                                .child(mono(n.to_string()))
                                .when(delta != 0, |el| el.child(hint(format!("{delta:+}"), p)))
                        })),
                );
            }
            return panel.child(table).child(div().p_3().child(hint("Select a language to filter scopes. Signed changes compare the previous scan. Flags are review prompts.",p))).into_any_element();
        }
        panel = panel.child(
            div()
                .px_3()
                .pb_2()
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Input::new(&self.analysis_search)
                        .small()
                        .w(px(300.))
                        .h(px(28.)),
                )
                .child(hint(
                    format!("{} matching scopes", self.analysis.filtered.len()),
                    p,
                )),
        );
        let Some(scope) = report.scopes.get(self.analysis.selected) else {
            return panel
                .child(div().p_4().child(if report.scopes.is_empty() {
                    "No supported source files with readable syntax found."
                } else {
                    "No matches. Try another file or binding name."
                }))
                .into_any_element();
        };
        let by_bindings = self.analysis.by_bindings;
        let list = uniform_list(
            ("scope-list", usize::from(by_bindings)),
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
                            .flex()
                            .flex_col()
                            .justify_center()
                            .h(px(58.))
                            .px_3()
                            .border_b_1()
                            .border_color(p.line)
                            .hover(|el| el.bg(p.blue.alpha(0.09)))
                            .when(i == this.analysis.selected, |el| el.bg(p.blue.alpha(0.16)))
                            .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.analysis.selected = i;
                                cx.notify();
                            }))
                            .child(
                                div()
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
                                    .child(mono(format!("{}", row.bindings)).text_color(p.blue))
                                    .child(
                                        mono(row.complexity()).w(px(64.)).text_right().text_color(
                                            if row.depth > 1 { p.amber } else { p.text },
                                        ),
                                    ),
                            )
                            .child(hint(path, p).truncate())
                    })
                    .collect()
            }),
        )
        .size_full();
        let left =
            div()
                .w(relative(0.42))
                .flex_none()
                .flex()
                .flex_col()
                .bg(p.panel)
                .border_r_1()
                .border_color(p.line)
                .child(
                    div()
                        .h(px(38.))
                        .px_2()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_1()
                        .border_y_1()
                        .border_color(p.line)
                        .child(hint("Scope", p).flex_1())
                        .children(["Bindings", "Loop O"].into_iter().enumerate().map(
                            |(i, label)| {
                                Button::new(("scope-order", i))
                                    .ghost()
                                    .xsmall()
                                    .label(label)
                                    .when(by_bindings == (i == 0), |b| b.text_color(p.blue))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.analysis.by_bindings = i == 0;
                                        this.analysis.sort();
                                        cx.notify();
                                    }))
                            },
                        )),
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
            (
                "scope-detail",
                self.analysis.selected * 2 + usize::from(by_bindings),
            ),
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
                            .px_3()
                            .h(px(54.))
                            .flex()
                            .flex_col()
                            .justify_center()
                            .border_b_1()
                            .border_color(p.line)
                            .hover(|el| el.bg(p.blue.alpha(0.1)))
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
                            .child(mono(f.code.clone()).truncate())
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
                .p_3()
                .child(hint(
                    "Possible callers and callees · matched by name within the language",
                    p,
                ));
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
                            .py_2()
                            .text_color(p.blue)
                            .hover(|el| el.bg(p.blue.alpha(0.12)))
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
                links = links.child(mono(format!("Unresolved  →  {name}")).py_1());
            }
            links = links.child(div().py_2().child(hint("File imports", p)));
            for import in report
                .scopes
                .iter()
                .filter(|s| s.file == scope.file)
                .flat_map(|s| &s.dependencies)
            {
                links = links.child(mono(import.clone()).py_1());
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
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .border_y_1()
                    .border_color(p.line)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                mono(scope.name.clone())
                                    .text_size(px(15.))
                                    .flex_1()
                                    .min_w_0()
                                    .truncate(),
                            )
                            .child(
                                Button::new("scope-links-toggle")
                                    .xsmall()
                                    .ghost()
                                    .label(if self.analysis.links {
                                        "Findings"
                                    } else {
                                        "Calls & imports"
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.analysis.links = !this.analysis.links;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("open-scope")
                                    .small()
                                    .ghost()
                                    .label("Open source")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_at(file.clone(), Some(line), window, cx)
                                    })),
                            ),
                    )
                    .child(hint(
                        format!(
                            "{} · L{}–{} · {file_count} bindings in file",
                            scope.file.display(),
                            scope.start,
                            scope.end
                        ),
                        p,
                    ))
                    .child(format!(
                        "{} · {} bindings{} · {} branches · {} calls",
                        scope.language,
                        scope.bindings,
                        if scope.language == "Rust" {
                            format!(" · {} mutable", scope.mutable)
                        } else {
                            String::new()
                        },
                        scope.branches,
                        scope.calls
                    ))
                    .child(format!(
                        "{} loops · max depth {} · loop model {}",
                        scope.loops,
                        scope.depth,
                        scope.complexity()
                    )),
            )
            .child(div().flex_1().min_h_0().child(detail));
        panel.child(div().flex_1().min_h_0().flex().child(left).child(right))
            .child(div().flex_none().bg(p.panel).border_t_1().border_color(p.line).p_3()
                .child(hint("Loop O estimates explicit loops only. Each variable bound is n. Calls are excluded. Unknown means a bound or hidden work needs review.",p))
                .child(hint("Bindings include parameters and pattern names. Click a finding to open its saved line.",p)))
            .into_any_element()
    }
}
