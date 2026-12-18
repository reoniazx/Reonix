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
                    .h(px(52.))
                    .flex_none()
                    .px_4()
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
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Runtime profiler"),
                            )
                            .child(hint(target, p).truncate()),
                    )
                    .when(root.is_some(), |el| {
                        el.child(
                            Button::new("profile-build-mode")
                                .small()
                                .ghost()
                                .label(if view.release { "Release" } else { "Dev" })
                                .disabled(self.running)
                                .tooltip("Switch Cargo build profile for the next capture")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.profiler.release = !this.profiler.release;
                                    cx.notify();
                                })),
                        )
                    })
                    .children(
                        [(Mode::Cpu, "Run CPU"), (Mode::Heap, "Run Heap")]
                            .into_iter()
                            .enumerate()
                            .map(|(i, (mode, label))| {
                                Button::new(("capture", i))
                                    .small()
                                    .label(label)
                                    .disabled(self.running || unavailable.is_some())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.profile_program(mode, cx)
                                    }))
                            }),
                    )
                    .child(
                        Button::new("exit-profile")
                            .small()
                            .ghost()
                            .label("Back to editor")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.profiler.visible = false;
                                cx.notify();
                            })),
                    ),
            );
        if let Some(message) = unavailable {
            panel = panel.child(div().px_4().py_2().text_color(p.amber).child(message));
        }
        if external.is_some() {
            panel=panel.child(div().px_4().py_1().child(hint("Native process metrics include runtime overhead. Managed objects and script functions may not appear in native stacks.",p)));
        }
        if let Some(mode) = view.active {
            return panel
                .child(div().p_4().child(if mode == Mode::Cpu {
                    "Collecting timing counters and stack samples…"
                } else {
                    "Recording and processing allocation history…"
                }))
                .child(div().px_4().child(hint(
                    "Cargo targets build first. Stop cancels the capture.",
                    p,
                )))
                .into_any_element();
        }
        let report=match &view.result{
            Some(Ok(r))=>r,
            Some(Err(error))=>return panel.child(div().id("profile-error").overflow_y_scroll().p_4().text_color(p.red).child(error.clone())).into_any_element(),
            None=>return panel.child(div().p_6().flex().flex_col().gap_3()
                .child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child("Choose a measurement"))
                .child("Run CPU records process time, available hardware counters and thread stacks sampled every 2 ms.")
                .child("Run Heap tracks allocations, frees and peak live bytes. Stack logging adds overhead and uses temporary disk space.")
                .child(hint("Each button runs the target once, for up to 30 seconds. Cargo builds the saved project first. Run only trusted projects.",p))).into_any_element(),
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
                    .gap_4()
                    .px_4()
                    .py_3()
                    .children(report.metrics.iter().map(|(label, value)| {
                        div().child(hint(label.clone(), p)).child(
                            mono(value.clone())
                                .text_size(px(15.))
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                    })),
            )
            .child(
                div()
                    .px_4()
                    .pb_2()
                    .flex_none()
                    .child(hint(report.note.clone(), p)),
            );
        if graph.frames[0].weight == 0 {
            return panel.into_any_element();
        }
        let share = 100. * frame.weight as f64 / graph.frames[0].weight as f64;
        let calls = if mode == Mode::Heap {
            format!(" · {} allocations", frame.calls)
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
                        .child(mono(format!("{}  /  {}", report.target, frame.name)).truncate())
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
                        .ghost()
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
        panel.child(div().id(("flame-scroll",focus)).flex_1().min_h_0().overflow_y_scroll().p_3()
            .child(self.flames(graph,focus,mode,p,cx)))
            .child(div().px_4().py_2().flex_none().child(hint("Flame graph · Read from the bottom up. Click a frame to zoom. Hover for the full symbol and weight.",p)))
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
                    [p.amber, p.red, p.purple][id % 3]
                } else {
                    [p.green, p.blue, p.purple][id % 3]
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
