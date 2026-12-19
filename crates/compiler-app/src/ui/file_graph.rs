use super::*;
use crate::analysis::Report;
use gpui_kit::component::tooltip::Tooltip;
use std::path::{Path, PathBuf};

fn file_label(path: &Path, p: Palette) -> Div {
    let parent = path
        .parent()
        .filter(|s| !s.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            mono(
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            )
            .truncate()
            .text_color(p.text),
        )
        .child(hint(parent.display().to_string(), p).truncate())
}

impl Workbench {
    pub(super) fn file_graph(
        &self,
        report: &Report,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let graph = &report.graph;
        let query = self.graph_search.read(cx).value().to_lowercase();
        let mut body = div().flex_1().min_h_0().flex().flex_col().child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(p.line)
                .child(
                    Input::new(&self.graph_search)
                        .small()
                        .w(px(186.))
                        .h(px(28.)),
                )
                .child(hint(
                    format!(
                        "{} files  ·  {} links  ·  Saved files only",
                        graph.files.len(),
                        graph.count
                    ),
                    p,
                ))
                .when(!report.issues.is_empty(), |el| {
                    el.child(
                        hint(
                            format!("{} scan issues · see Analyze", report.issues.len()),
                            p,
                        )
                        .text_color(p.warning),
                    )
                }),
        );
        let Some((focus, links)) = self
            .analysis
            .graph_focus
            .as_ref()
            .and_then(|path| graph.files.get_key_value(path))
            .or_else(|| {
                graph
                    .files
                    .iter()
                    .max_by_key(|(_, l)| l.incoming.len() + l.outgoing.len())
            })
        else {
            return body
                .child(
                    div()
                        .p_6()
                        .child("No supported files could be analyzed in this project."),
                )
                .into_any_element();
        };
        let files = graph
            .files
            .keys()
            .filter(|path| {
                query.is_empty() || path.to_string_lossy().to_lowercase().contains(&query)
            })
            .cloned()
            .collect::<Vec<_>>();
        let selected = focus.clone();
        let sidebar = div()
            .w(px(210.))
            .flex_none()
            .h_full()
            .bg(p.panel)
            .border_r_1()
            .border_color(p.line)
            .when(files.is_empty(), |el| {
                el.child(hint("No matching files", p).p_3())
            })
            .child(
                uniform_list(
                    "graph-files",
                    files.len(),
                    cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|i| {
                                let path = files[i].clone();
                                let title = path.display().to_string();
                                div()
                                    .id(("graph-file", i))
                                    .test_support()
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .px_3()
                                    .h(px(54.))
                                    .when(path == selected, |el| el.bg(p.accent.alpha(0.14)))
                                    .hover(|el| el.bg(p.accent.alpha(0.09)))
                                    .tooltip(move |window, cx| {
                                        Tooltip::new(title.clone()).build(window, cx)
                                    })
                                    .child(file_label(&path, p))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.analysis.graph_focus = Some(path.clone());
                                        cx.notify();
                                    }))
                            })
                            .collect()
                    }),
                )
                .size_full(),
            );
        let path = self.project.as_ref().unwrap().root.join(focus);
        let center = div()
            .flex_1()
            .min_w(px(144.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .child(
                div()
                    .w_full()
                    .p_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(p.accent)
                    .bg(p.accent.alpha(0.10))
                    .child(hint("Selected file", p).text_color(p.accent).mb_2())
                    .child(mono(focus.display().to_string()).whitespace_normal())
                    .child(
                        Button::new("graph-open")
                            .small()
                            .outline()
                            .mt_3()
                            .label("Open in Editor")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.show_section(Section::Editor, window, cx);
                                this.open_path(path.clone(), window, cx);
                            })),
                    ),
            );
        let connector = |color: Hsla| div().flex_none().w(px(12.)).h(px(1.)).bg(color);
        let diagram = div()
            .id("file-diagram")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_x_scroll()
            .child(
                div()
                    .flex()
                    .items_center()
                    .size_full()
                    .min_w(px(558.))
                    .p_3()
                    .child(self.graph_neighbors("Used by", &links.incoming, p.success, p, cx))
                    .when(!links.incoming.is_empty(), |el| {
                        el.child(connector(p.success))
                    })
                    .child(center)
                    .when(!links.outgoing.is_empty(), |el| {
                        el.child(connector(p.secondary))
                    })
                    .child(self.graph_neighbors("Uses", &links.outgoing, p.secondary, p, cx)),
            );
        body = body.child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(sidebar)
                .child(diagram),
        );
        body.child(hint("Select a file to follow its links. Possible calls match a function name in one file only.",p).px_3().py_2().border_t_1().border_color(p.line)).into_any_element()
    }

    fn graph_neighbors(
        &self,
        title: &'static str,
        links: &std::collections::BTreeMap<PathBuf, String>,
        color: Hsla,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let incoming = title == "Used by";
        let count = links.len();
        let rows = links
            .iter()
            .map(|(path, reason)| (path.clone(), reason.clone()))
            .collect::<Vec<_>>();
        div()
            .flex_1()
            .min_w(px(178.))
            .h_full()
            .flex()
            .flex_col()
            .justify_center()
            .gap_2()
            .child(
                div()
                    .text_center()
                    .h(px(18.))
                    .text_color(color)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{title}  ·  {}", links.len())),
            )
            .when(links.is_empty(), |el| {
                el.child(hint("No links found", p).text_center())
            })
            .when(!links.is_empty(), |el| {
                el.child(
                    uniform_list(
                        title,
                        rows.len(),
                        cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                            range
                                .map(|i| {
                                    let (path, reason) = rows[i].clone();
                                    let full = format!("{} · {reason}", path.display());
                                    let arrow = || {
                                        let segment = |visible: bool| {
                                            div()
                                                .h(px(44.))
                                                .w(px(1.))
                                                .when(visible, |el| el.bg(color))
                                        };
                                        let spine = || {
                                            div()
                                                .flex()
                                                .flex_col()
                                                .child(segment(i > 0))
                                                .child(segment(i + 1 < count))
                                        };
                                        div()
                                            .flex()
                                            .items_center()
                                            .when(!incoming, |el| el.child(spine()))
                                            .child(
                                                div()
                                                    .text_size(px(18.))
                                                    .text_color(color)
                                                    .child("→"),
                                            )
                                            .when(incoming, |el| el.child(spine()))
                                    };
                                    div()
                                        .flex()
                                        .w_full()
                                        .h(px(88.))
                                        .items_center()
                                        .when(!incoming, |el| el.child(arrow()))
                                        .child(
                                            div()
                                                .id((title, i))
                                                .test_support()
                                                .cursor_pointer()
                                                .flex_1()
                                                .min_w_0()
                                                .rounded_md()
                                                .p_2()
                                                .bg(p.panel)
                                                .border_1()
                                                .border_color(p.line)
                                                .hover(move |el| el.border_color(color))
                                                .tooltip(move |window, cx| {
                                                    Tooltip::new(full.clone()).build(window, cx)
                                                })
                                                .child(file_label(&path, p))
                                                .child(
                                                    hint(reason, p)
                                                        .text_color(color)
                                                        .truncate()
                                                        .mt_1(),
                                                )
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.analysis.graph_focus = Some(path.clone());
                                                    cx.notify();
                                                })),
                                        )
                                        .when(incoming, |el| el.child(arrow()))
                                })
                                .collect()
                        }),
                    )
                    .w_full()
                    .h(px(88. * links.len() as f32))
                    .max_h(relative(0.87)),
                )
            })
            .child(div().h(px(18.)))
    }
}
