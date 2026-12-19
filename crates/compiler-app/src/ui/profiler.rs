use super::*;
use crate::profile::{Graph, Mode, bytes};
use gpui_kit::component::tooltip::Tooltip;

fn amount(mode: Mode, n: u64) -> String {
    if mode == Mode::Heap {
        bytes(n)
    } else {
        format!("{n} samples")
    }
}

impl Workbench {
    pub(super) fn profiler_panel(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let view = &self.profiler;
        let root = self.cargo_root();
        let external = self.external_target();
        let target = if let Some((d, path)) = &external {
            format!("{} · {}", d.name(), path.display())
        } else if let Some(dir) = root {
            format!("Cargo · {}", dir.display())
        } else {
            format!("{} · current build", self.language.name())
        };
        let unavailable = if self.compiling {
            Some("Waiting for compilation…")
        } else if (root.is_some() || external.is_some()) && self.dirty() {
            Some("Save edits with ⌘S to profile this target.")
        } else if root.is_none() && external.is_none() && self.native.is_none() {
            Some("Open a runnable source file, compile Rust or Mini, or select a Cargo target.")
        } else {
            None
        };
        let mut panel = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.canvas)
            .text_size(px(12.))
            .text_color(p.text)
            .child(
                div()
                    .h(PANE_HEADER_HEIGHT)
                    .flex_none()
                    .px_4()
                    .flex()
                    .gap_3()
                    .items_center()
                    .bg(p.panel)
                    .border_b_1()
                    .border_color(p.line)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Runtime profiler"),
                            )
                            .child(hint(target, p).truncate()),
                    )
                    .when(root.is_some(), |el| {
                        el.child(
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
                                    Button::new("profile-build-dev")
                                        .xsmall()
                                        .ghost()
                                        .label("Dev")
                                        .disabled(self.running)
                                        .when(!view.release, |b| b.text_color(p.accent).bg(p.panel))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.profiler.release = false;
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("profile-build-mode")
                                        .xsmall()
                                        .ghost()
                                        .label("Release")
                                        .disabled(self.running)
                                        .when(view.release, |b| b.text_color(p.accent).bg(p.panel))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.profiler.release = true;
                                            cx.notify();
                                        })),
                                ),
                        )
                    })
                    .child(
                        div().flex().items_center().gap_1p5().children(
                            [(Mode::Cpu, "Run CPU"), (Mode::Heap, "Run Heap")]
                                .into_iter()
                                .enumerate()
                                .map(|(i, (mode, label))| {
                                    let mut btn = Button::new(("capture", i))
                                        .small()
                                        .label(label)
                                        .disabled(self.running || unavailable.is_some())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.profile_program(mode, cx)
                                        }));
                                    if i == 0 {
                                        btn = btn.primary();
                                    } else {
                                        btn = btn.outline();
                                    }
                                    btn
                                }),
                        ),
                    ),
            );
        if let Some(message) = unavailable {
            panel = panel.child(
                div()
                    .flex_none()
                    .px_4()
                    .py_2()
                    .bg(p.warning.alpha(0.08))
                    .border_b_1()
                    .border_color(p.line)
                    .text_color(p.warning)
                    .child(message),
            );
        }
        if let Some(mode) = view.active {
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
                        .child(div().text_size(px(14.)).child(if mode == Mode::Cpu {
                            "Collecting timing counters and stack samples…"
                        } else {
                            "Recording and processing allocation history…"
                        })),
                )
                .into_any_element();
        }
        let report = match &view.result {
            Some(Ok(r)) => r,
            Some(Err(error)) => {
                return panel
                    .child(
                        div()
                            .id("profile-error")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p_4()
                            .text_color(p.error)
                            .child(error.clone()),
                    )
                    .into_any_element();
            }
            None => {
                return panel
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .p_6()
                            .child(
                                div()
                                    .text_size(px(18.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Choose a measurement"),
                            ),
                    )
                    .into_any_element();
            }
        };
        let graph = &report.graph;
        let mode = report.mode;
        let focus = view.focus;
        let frame = &graph.frames[focus];
        let parent = frame.parent;
        panel = panel
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .px_4()
                    .py_3()
                    .bg(p.background)
                    .children(report.metrics.iter().map(|(label, value)| {
                        let old = view.previous.iter().find(|(k, _)| k == label);
                        div()
                            .min_w(px(120.))
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .bg(p.panel)
                            .border_1()
                            .border_color(p.line)
                            .child(hint(label.clone(), p))
                            .child(
                                mono(value.clone())
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .when_some(old, |el, (_, before)| {
                                el.child(hint(format!("Prev. {before}"), p))
                            })
                    })),
            )
            .when(
                graph.frames[0].weight == 0 || report.note.contains("partial"),
                |el| {
                    el.child(
                        div()
                            .px_4()
                            .pb_2()
                            .text_color(p.warning)
                            .child(report.note.clone()),
                    )
                },
            );
        if graph.frames[0].weight == 0 {
            return panel.into_any_element();
        }
        let share = 100. * frame.weight as f64 / graph.frames[0].weight as f64;
        let calls = if mode == Mode::Heap && frame.calls > 0 {
            format!(" · {} blocks", frame.calls)
        } else {
            String::new()
        };
        panel = panel.child(
            div()
                .flex_none()
                .flex()
                .px_4()
                .py_2()
                .gap_2()
                .items_center()
                .bg(p.panel)
                .border_y_1()
                .border_color(p.line)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            mono(format!("{}  /  {}", report.target, frame.name))
                                .id("profile-capture-details")
                                .truncate()
                                .tooltip({
                                    let detail = report.note.clone();
                                    move |window, cx| Tooltip::new(detail.clone()).build(window, cx)
                                }),
                        )
                        .child(hint(
                            format!(
                                "{share:.1}% of total · {} inclusive · {} self{calls}",
                                amount(mode, frame.weight),
                                amount(mode, graph.own(focus))
                            ),
                            p,
                        )),
                )
                .child(
                    Button::new("profile-parent")
                        .small()
                        .outline()
                        .disabled(focus == 0)
                        .label("Parent")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.profiler.focus = parent;
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("profile-reset")
                        .small()
                        .ghost()
                        .disabled(focus == 0)
                        .label("Reset")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.profiler.focus = 0;
                            cx.notify();
                        })),
                ),
        );
        panel
            .child(
                div()
                    .id(("flame-scroll", focus))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_3()
                    .when(mode == Mode::Heap, |el| {
                        el.child(self.allocation_table(report, None, p, cx))
                    })
                    .child(self.flames(graph, focus, mode, p, cx)),
            )
            .into_any_element()
    }

    fn flames(
        &self,
        graph: &Graph,
        focus: usize,
        mode: Mode,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let total = graph.frames[focus].weight as f64;
        let mut level = vec![(focus, 0u64)];
        let mut rows = vec![];
        while !level.is_empty() {
            let mut next = vec![];
            let mut row = div().relative().w_full().h(px(25.)).flex_none();
            for (id, start) in level {
                let frame = &graph.frames[id];
                let width = frame.weight as f64 / total;
                if width < 0.001 {
                    continue;
                }
                let mut offset = start;
                for &child in &frame.children {
                    next.push((child, offset));
                    offset += graph.frames[child].weight;
                }
                let percent = width * 100.;
                let color = if mode == Mode::Cpu {
                    [p.warning, p.error, p.secondary][id % 3]
                } else {
                    [p.success, p.accent, p.secondary][id % 3]
                };
                let tooltip = format!(
                    "{} · {:.2}% · {}",
                    frame.name,
                    percent,
                    amount(mode, frame.weight)
                );
                row = row.child(
                    div()
                        .absolute()
                        .left(relative((start as f64 / total) as f32))
                        .w(relative(width as f32))
                        .h(px(24.))
                        .id(("flame", id))
                        .test_support()
                        .cursor_pointer()
                        .bg(color.alpha(0.24))
                        .border_r_1()
                        .border_color(p.canvas)
                        .hover(move |s| s.bg(color.alpha(0.43)))
                        .overflow_hidden()
                        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.profiler.focus = id;
                            cx.notify();
                        }))
                        .when(width > 0.04, |el| {
                            el.child(
                                mono(format!("{percent:.1}%  {}", frame.name))
                                    .px_1()
                                    .text_size(px(11.))
                                    .line_height(px(24.))
                                    .truncate(),
                            )
                        }),
                );
            }
            rows.push(row);
            level = next;
        }
        div()
            .w_full()
            .flex()
            .flex_col()
            .children(rows.into_iter().rev())
    }
}

use crate::profile::{AllocationView, Rank, Report};

fn rank_label(rank: Rank, basis: &str) -> &'static str {
    match rank {
        Rank::Bytes => match basis {
            "allocated" => "Allocated",
            "python_live" => "Live",
            "v8_sampled" => "Sampled",
            _ => "Recorded",
        },
        Rank::Live => "Live at exit",
        Rank::Peak => "Peak live",
        Rank::Blocks => "Blocks",
        Rank::Largest => "Largest block",
        Rank::Freed => "Freed",
    }
}

impl Workbench {
    fn allocation_state(&mut self, lab: bool) -> &mut AllocationView {
        if lab {
            &mut self.lab.allocations
        } else {
            &mut self.profiler.allocations
        }
    }

    pub(super) fn allocation_table(
        &self,
        report: &Report,
        directory: Option<&std::path::Path>,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        const PAGE: usize = 8;
        let lab = directory.is_some();
        let view = if lab {
            &self.lab.allocations
        } else {
            &self.profiler.allocations
        };
        let rank = view.rank;
        let basis = report.basis();
        let target_only = view.target_only;
        let mut rows = report.sites(rank, "");
        let has_target = rows.iter().any(|s| s.has_target_frame == Some(true));
        if target_only {
            rows.retain(|s| s.has_target_frame == Some(true));
        }
        let offset = view.offset;
        let end = (offset + PAGE).min(rows.len());
        let max = rows.first().map_or(1, |s| s.value(rank).max(1));
        let total = report.graph.frames[0].weight;
        let pages = [
            ("Previous", offset.saturating_sub(PAGE), offset == 0),
            ("Next", end, end >= rows.len()),
        ];
        let header = div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Allocation paths"),
            )
            .when(has_target, |el| {
                el.child(
                    Button::new("allocation-target")
                        .xsmall()
                        .outline()
                        .label("Target only")
                        .when(target_only, |b| b.primary())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            *this.allocation_state(lab) = AllocationView {
                                rank,
                                target_only: !target_only,
                                ..Default::default()
                            };
                            cx.notify();
                        })),
                )
            })
            .child(hint(format!("{}–{end} of {}", offset + 1, rows.len()), p))
            .children(pages.into_iter().map(|(label, next, disabled)| {
                Button::new(label)
                    .xsmall()
                    .ghost()
                    .label(label)
                    .disabled(disabled)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let state = this.allocation_state(lab);
                        state.offset = next;
                        state.selected = None;
                        cx.notify();
                    }))
            }));
        let controls = div()
            .flex()
            .flex_wrap()
            .gap_1()
            .items_center()
            .child(hint("Rank by", p))
            .children(report.ranks().iter().enumerate().map(|(i, &key)| {
                Button::new(("allocation-rank", i))
                    .xsmall()
                    .outline()
                    .label(rank_label(key, basis))
                    .when(key == rank, |b| b.primary())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        *this.allocation_state(lab) = AllocationView {
                            rank: key,
                            target_only,
                            ..Default::default()
                        };
                        cx.notify();
                    }))
            }));
        let description = match basis {
            "python_live" => "Live traced blocks after the script · share of recorded bytes",
            "v8_sampled" => "V8 samples at shutdown · share of sampled bytes",
            "allocated" => {
                "Share of cumulative bytes · each path peaks independently · live blocks may still be in use"
            }
            _ => "Share of recorded bytes",
        };
        let mut table = div()
            .flex()
            .flex_col()
            .gap_1()
            .pb_2()
            .min_w_0()
            .child(header)
            .child(controls)
            .child(hint(description, p));
        for site in rows.iter().skip(offset).take(PAGE) {
            let id = site.id;
            let expanded = view.selected == Some(id);
            let value = site.value(rank);
            let amount = if rank == Rank::Blocks {
                value.to_string()
            } else {
                bytes(value)
            };
            let mut row = div().border_b_1().border_color(p.line).py_1().child(
                div()
                    .id(("allocation-site", id))
                    .test_support()
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.accent.alpha(0.08)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.allocation_state(lab).selected = (!expanded).then_some(id);
                        cx.notify();
                    }))
                    .child(hint(if expanded { "▾" } else { "▸" }, p))
                    .child(mono(site.symbol.to_owned()).flex_1().min_w_0().truncate())
                    .child(
                        mono(format!("{:.1}%", site.bytes as f64 * 100. / total as f64))
                            .text_size(px(11.))
                            .text_color(p.muted),
                    )
                    .child(
                        div().w(px(76.)).h(px(5.)).bg(p.line).child(
                            div()
                                .h_full()
                                .w(relative(value as f32 / max as f32))
                                .bg(p.success),
                        ),
                    )
                    .child(mono(amount).text_size(px(12.)).w(px(100.)).text_right()),
            );
            if expanded {
                let mut details = div().pl_4().py_1().flex().flex_col().gap_1();
                let mut metrics = report
                    .ranks()
                    .iter()
                    .map(|&key| {
                        let n = site.value(key);
                        format!(
                            "{} {}",
                            rank_label(key, basis),
                            if key == Rank::Blocks {
                                n.to_string()
                            } else {
                                bytes(n)
                            }
                        )
                    })
                    .collect::<Vec<_>>();
                if let Some(n) = site.live_blocks {
                    metrics.push(format!("{n} live blocks"));
                }
                details = details.child(hint(metrics.join("  ·  "), p));
                let stack = report.callers(id).collect::<Vec<_>>();
                let base = directory
                    .or_else(|| self.cargo_root())
                    .unwrap_or(std::path::Path::new("."));
                for (i, name) in stack.into_iter().rev().enumerate() {
                    let location = crate::lab::location(name, base);
                    details = details.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                mono(name.to_owned())
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(11.))
                                    .id(("allocation-frame", i))
                                    .truncate()
                                    .tooltip({
                                        let label = name.to_owned();
                                        move |window, cx| {
                                            Tooltip::new(label.clone()).build(window, cx)
                                        }
                                    }),
                            )
                            .when_some(location, |el, (path, line)| {
                                el.child(
                                    Button::new(("allocation-source", i))
                                        .ghost()
                                        .xsmall()
                                        .label("Source")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_at(path.clone(), Some(line), window, cx)
                                        })),
                                )
                            }),
                    );
                }
                row = row.child(details);
            }
            table = table.child(row);
        }
        table
    }
}
