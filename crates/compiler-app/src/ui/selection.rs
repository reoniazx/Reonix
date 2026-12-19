use super::*;
use crate::analysis::{Scope, SelectionReport, can_generate_machine};
use gpui_kit::component::input::RopeExt;
use gpui_kit::component::tooltip::Tooltip;

fn metric(label: &'static str, value: String, color: Hsla, p: Palette) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .px_3()
        .py_2()
        .rounded_md()
        .bg(p.canvas)
        .child(hint(label, p))
        .child(
            mono(value)
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color),
        )
}

fn active_scope(report: &SelectionReport, view: SelectionView) -> Option<&Scope> {
    match view {
        SelectionView::Selection => report.summary.as_ref().ok(),
        SelectionView::Function => report.function.as_ref(),
        SelectionView::Machine => None,
    }
}

fn paint_inspection_backdrop(
    editor: &gpui_kit::component::input::EditorState,
    bounds: Bounds<Pixels>,
    p: Palette,
    window: &mut Window,
) {
    // GPUI has no backdrop filter. Blur the visible line silhouettes
    // over an opaque base so sharp glyphs never bleed through.

    let mask = bounds.intersect(&editor.input_bounds());
    if mask.size.width > px(0.) && mask.size.height > px(0.) {
        window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
            let text = editor.text();
            let shadow = BoxShadow::new(px(0.), px(0.), p.text.alpha(0.09)).blur_radius(px(14.));
            for row in editor
                .visible_row_range()
                .unwrap_or_default()
                .take_while(|&row| row < text.lines_len())
            {
                let range = text.line_start_offset(row)..text.line_end_offset(row);
                if range.is_empty() {
                    continue;
                }
                if let Some(mut line) = editor.range_to_bounds(&range)
                    && line.size.width > px(0.)
                    && line.intersects(&mask)
                {
                    line.origin.y += line.size.height * 0.3;
                    line.size.height *= 0.4;
                    window.paint_drop_shadows(
                        line,
                        Default::default(),
                        std::slice::from_ref(&shadow),
                    );
                }
            }
        });
    }
}

impl Workbench {
    pub(super) fn selection_popup(
        &self,
        p: Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let inspection = &self.selection_inspection;
        let viewport = window.viewport_size();
        let width = px(510.).min(viewport.width - px(24.));
        let height = px(510.).min(viewport.height - px(98.));
        let editor = self.editor.read(cx);
        let cursor = editor.cursor();
        let caret = editor
            .range_to_bounds(&(cursor..cursor))
            .unwrap_or_else(|| editor.input_bounds());
        let x = if viewport.width - caret.right() >= width + px(16.) {
            caret.right() + px(12.)
        } else if caret.left() >= width + px(16.) {
            caret.left() - width - px(12.)
        } else {
            (viewport.width - width - px(16.)).max(px(12.))
        };
        let y = (caret.bottom() + px(8.))
            .min(viewport.height - height - px(36.))
            .max(px(58.));
        let preferred = inspection.position.unwrap_or(point(x, y));
        let origin = point(
            preferred.x.clamp(px(12.), viewport.width - width - px(12.)),
            preferred
                .y
                .clamp(px(58.), viewport.height - height - px(36.)),
        );
        let view = cx.weak_entity();
        let source_editor = self.editor.clone();
        let report = inspection.report.as_deref();
        let range = if let Some(report) = report {
            format!(
                "{} · L{}–{} · {} chars · {} bytes",
                self.language.name(),
                report.first_line,
                report.last_line,
                report.characters,
                report.span.end - report.span.start
            )
        } else {
            format!("{} · Analyzing selected code…", self.language.name())
        };
        let mut popup = div()
            .id("selection-popup")
            .test_support()
            .role(Role::Dialog)
            .aria_label("Selected code analysis")
            .occlude()
            .w(width)
            .h(height)
            .flex()
            .flex_col()
            .rounded_lg()
            .bg(p.panel.alpha(1.))
            .border_1()
            .border_color(p.line)
            .shadow_lg()
            .overflow_hidden()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        paint_inspection_backdrop(source_editor.read(cx), bounds, p, window);
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                            if phase.capture() && event.pressed_button == Some(MouseButton::Left) {
                                let _ = view.update(cx, |this, cx| {
                                    let inspection = &mut this.selection_inspection;
                                    if let Some(offset) = inspection.drag_offset {
                                        inspection.position = Some(event.position - offset);
                                        cx.notify();
                                    }
                                });
                            }
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(
                div()
                    .id("selection-drag-handle")
                    .test_support()
                    .cursor(if inspection.drag_offset.is_some() {
                        CursorStyle::ClosedHand
                    } else {
                        CursorStyle::OpenHand
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            if event.position.x > origin.x + width - px(40.) {
                                return;
                            }
                            this.selection_inspection.drag_offset = Some(event.position - origin);
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .flex_none()
                    .px_3()
                    .pt_3()
                    .pb_2()
                    .border_b_1()
                    .border_color(p.line)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(IconName::Cpu).size_4().text_color(p.accent))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .flex_1()
                                    .child("Code inspection"),
                            )
                            .child(
                                Button::new("close-selection-popup")
                                    .xsmall()
                                    .ghost()
                                    .icon(IconName::Close)
                                    .tooltip("Close code inspection · Esc")
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.dismiss_selection(cx)),
                                    ),
                            ),
                    )
                    .child(hint(range, p)),
            );
        let Some(report) = report else {
            popup = popup.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(div().size(px(7.)).rounded_full().bg(p.accent))
                    .child("Analyzing syntax and control flow…"),
            );
            return deferred(anchored().position(origin).snap_to_window().child(popup))
                .with_priority(20)
                .into_any_element();
        };
        let current = inspection.view;
        popup = popup.child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_1()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(p.line)
                .children(
                    [
                        (
                            "selection-overview-tab",
                            "Selection",
                            SelectionView::Selection,
                            true,
                        ),
                        (
                            "selection-function-tab",
                            if report.function.is_some() {
                                "Function"
                            } else {
                                "Scopes"
                            },
                            SelectionView::Function,
                            report.function.is_some() || !report.scopes.is_empty(),
                        ),
                        (
                            "selection-machine-tab",
                            "Machine code",
                            SelectionView::Machine,
                            true,
                        ),
                    ]
                    .into_iter()
                    .map(|(id, label, view, enabled)| {
                        Button::new(id)
                            .small()
                            .ghost()
                            .label(label)
                            .disabled(!enabled)
                            .when(current == view, |b| b.text_color(p.accent))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.selection_inspection.view = view;
                                cx.notify();
                            }))
                    }),
                ),
        );
        popup = popup.child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_1()
                .border_b_1()
                .border_color(p.line)
                .child(
                    Button::new("selection-test")
                        .small()
                        .outline()
                        .label("Test selection")
                        .disabled(self.running || self.compiling || self.lab.active.is_some())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.lab_use_scope(crate::lab::SourceScope::Selection, window, cx)
                        })),
                )
                .child(
                    Button::new("function-test")
                        .small()
                        .outline()
                        .label("Test function")
                        .disabled(
                            report.function.is_none()
                                || self.running
                                || self.compiling
                                || self.lab.active.is_some(),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.lab_use_scope(crate::lab::SourceScope::Function, window, cx)
                        })),
                ),
        );
        let body = if current == SelectionView::Machine {
            self.selection_machine(report, p, cx)
        } else if let Some(scope) = active_scope(report, current) {
            self.selection_metrics(report, scope, current, p, cx)
        } else if current == SelectionView::Function && !report.scopes.is_empty() {
            let list = uniform_list("selection-scopes", report.scopes.len(), cx.processor(move |this, range: std::ops::Range<usize>, _, _| {
                let Some(report) = &this.selection_inspection.report else { return vec![]; };
                range.filter_map(|i| report.scopes.get(i).map(|scope| {
                    div().id(("selection-scope", i)).test_support().h(px(60.)).px_3().flex().flex_col().justify_center().gap_1()
                        .border_b_1().border_color(p.line)
                        .child(div().flex().items_center().child(mono(scope.name.clone()).flex_1().min_w_0().truncate().text_color(p.accent))
                            .child(mono(scope.complexity()).text_color(if scope.needs_review() { p.warning } else { p.success })))
                        .child(hint(format!("L{}–{} · {} bindings · {} loops · {} calls · {} operations", scope.start, scope.end, scope.bindings, scope.loops, scope.calls, scope.operations), p).truncate())
                })).collect()
            })).size_full();
            div()
                .size_full()
                .min_h_0()
                .flex()
                .flex_col()
                .child(div().flex_1().min_h_0().child(list))
                .into_any_element()
        } else {
            let error = report
                .summary
                .as_ref()
                .err()
                .map(String::as_str)
                .unwrap_or("No function context available.");
            div()
                .id("selection-error")
                .test_support()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().text_color(p.warning).child(error.to_owned()))
                .child(mono(report.excerpt.clone()).text_color(p.muted))
                .into_any_element()
        };
        popup = popup.child(div().flex_1().min_h_0().flex().flex_col().child(body));
        deferred(anchored().position(origin).snap_to_window().child(popup))
            .with_priority(20)
            .into_any_element()
    }

    fn selection_metrics(
        &self,
        report: &SelectionReport,
        scope: &Scope,
        current: SelectionView,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let complexity = scope.complexity();
        let flags = scope.findings.iter().filter(|f| f.attention).count();
        let complexity_color = if scope.needs_review() {
            p.warning
        } else {
            p.success
        };
        let binding_label = if self.language == Language::Rust {
            format!("{} ({} mut)", scope.bindings, scope.mutable)
        } else {
            scope.bindings.to_string()
        };
        let context = if current == SelectionView::Function {
            format!("{} · L{}–{}", scope.name, scope.start, scope.end)
        } else if let Some(function) = &report.function {
            format!(
                "Inside {} · {} · L{}–{}",
                function.name,
                function.complexity(),
                function.start,
                function.end
            )
        } else if report.scopes.len() > 1 {
            format!(
                "{} function scopes intersect the selection",
                report.scopes.len()
            )
        } else {
            "Selected constructs in original source".into()
        };
        let mut header = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        mono(context)
                            .text_size(px(12.))
                            .min_w_0()
                            .flex_1()
                            .truncate(),
                    )
                    .when(
                        current == SelectionView::Selection && report.function.is_some(),
                        |el| {
                            el.child(
                                Button::new("selection-open-function")
                                    .xsmall()
                                    .ghost()
                                    .label("Full function →")
                                    .text_color(p.accent)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.selection_inspection.view = SelectionView::Function;
                                        cx.notify();
                                    })),
                            )
                        },
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(metric("Est. Loop Big O", complexity, complexity_color, p))
                    .child(metric("Bindings", binding_label, p.accent, p))
                    .child(metric("Calls", scope.calls.to_string(), p.text, p)),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(metric("Loops", scope.loops.to_string(), p.text, p))
                    .child(metric("Loop depth", scope.depth.to_string(), p.text, p))
                    .child(metric("Branches", scope.branches.to_string(), p.text, p)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(hint(
                        format!(
                            "Decision score {} · {} syntax operations",
                            1 + scope.branches + scope.loops,
                            scope.operations
                        ),
                        p,
                    ))
                    .child(div().flex_1())
                    .child(
                        hint(format!("{} review flags", flags), p).text_color(if flags > 0 {
                            p.warning
                        } else {
                            p.muted
                        }),
                    ),
            );
        if let Some(notice) = &report.notice {
            let full = notice.clone();
            header = header.child(
                div()
                    .id("selection-notice")
                    .text_color(p.warning)
                    .text_size(px(11.))
                    .truncate()
                    .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
                    .child(notice.clone()),
            );
        }
        if !scope.callees.is_empty() {
            let mut calls = std::collections::BTreeMap::<&str, usize>::new();
            for callee in &scope.callees {
                *calls.entry(callee).or_default() += 1;
            }
            let calls = calls
                .into_iter()
                .map(|(name, count)| format!("{name} ×{count}"))
                .collect::<Vec<_>>()
                .join(" · ");
            let tooltip = calls.clone();
            header = header.child(
                div()
                    .id("selection-calls")
                    .text_size(px(11.))
                    .text_color(p.muted)
                    .truncate()
                    .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                    .child(format!("Calls  {calls}")),
            );
        }
        let detail = if scope.findings.is_empty() {
            div()
                .flex_1()
                .min_h_0()
                .p_3()
                .child(hint("No findings", p))
                .into_any_element()
        } else {
            let list = uniform_list(
                (
                    "selection-findings",
                    usize::from(current == SelectionView::Function),
                ),
                scope.findings.len(),
                cx.processor(move |this, range: std::ops::Range<usize>, _, _| {
                    let Some(scope) = this
                        .selection_inspection
                        .report
                        .as_deref()
                        .and_then(|r| active_scope(r, current))
                    else {
                        return vec![];
                    };
                    range
                        .filter_map(|i| {
                            scope.findings.get(i).map(|f| {
                                let full = format!("L{} · {}\n{}", f.line, f.label, f.code);
                                div()
                                    .id(("selection-finding", i))
                                    .test_support()
                                    .h(px(44.))
                                    .px_3()
                                    .flex()
                                    .flex_col()
                                    .justify_center()
                                    .border_b_1()
                                    .border_color(p.line)
                                    .tooltip(move |window, cx| {
                                        Tooltip::new(full.clone()).build(window, cx)
                                    })
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(if f.attention {
                                                p.warning
                                            } else {
                                                p.accent
                                            })
                                            .truncate()
                                            .child(format!("L{}   {}", f.line, f.label)),
                                    )
                                    .child(
                                        mono(f.code.clone())
                                            .text_size(px(11.))
                                            .text_color(p.muted)
                                            .truncate(),
                                    )
                            })
                        })
                        .collect()
                }),
            )
            .size_full();
            div().flex_1().min_h_0().child(list).into_any_element()
        };
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .flex_none()
                    .px_3()
                    .py_1()
                    .border_y_1()
                    .border_color(p.line)
                    .child(hint(format!("Findings · {}", scope.findings.len()), p)),
            )
            .child(detail)
            .into_any_element()
    }

    fn selection_machine(
        &self,
        report: &SelectionReport,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.selection_inspection.machine_running {
            return div()
                .flex_1()
                .p_3()
                .child("Generating source-mapped ARM64 instructions…")
                .into_any_element();
        }
        let rows = match &report.machine {
            Ok(rows) => rows,
            Err(error) => {
                return div()
                    .size_full()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .p_3()
                    .gap_3()
                    .child(
                        div()
                            .id("selection-machine-message")
                            .test_support()
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .text_color(p.muted)
                            .child(error.clone()),
                    )
                    .when(can_generate_machine(self.language), |el| {
                        el.child(
                            Button::new("selection-generate-arm64")
                                .label("Generate ARM64")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.generate_selection_machine_code(cx)
                                })),
                        )
                    })
                    .into_any_element();
            }
        };
        let count = rows.iter().map(|row| row.instructions.len()).sum::<usize>();
        let total = rows.iter().map(|row| u64::from(row.cycles)).sum::<u64>();
        let peak = rows.iter().map(|row| row.cycles).max().unwrap_or(1).max(1);
        let list = uniform_list(
            "selection-machine-rows",
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _, _| {
                let Some(Ok(rows)) = this
                    .selection_inspection
                    .report
                    .as_ref()
                    .map(|r| &r.machine)
                else {
                    return vec![];
                };
                rows.iter()
                    .flat_map(|row| row.instructions.iter().map(move |inst| (row, inst)))
                    .enumerate()
                    .skip(range.start)
                    .take(range.len())
                    .map(|(index, (row, (instruction, cycles)))| {
                        let fraction = row.cycles as f32 / peak as f32;
                        let color = if fraction >= 0.75 {
                            p.error
                        } else if fraction >= 0.4 {
                            p.warning
                        } else {
                            p.accent
                        };
                        let full = format!(
                            "{}\n{} · {} weighted cycles\nL{} total · {}",
                            row.code, instruction, cycles, row.line, row.cycles
                        );
                        div()
                            .id(("selection-machine-instruction", index))
                            .test_support()
                            .h(px(46.))
                            .px_3()
                            .flex()
                            .items_center()
                            .gap_2()
                            .border_b_1()
                            .border_color(p.line)
                            .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
                            .child(
                                div()
                                    .w(px(130.))
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        mono(format!("L{} · {}", row.line, row.cycles))
                                            .text_color(color)
                                            .text_size(px(11.)),
                                    )
                                    .child(
                                        div()
                                            .h(px(3.))
                                            .w(relative(fraction))
                                            .rounded_full()
                                            .bg(color),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(mono(instruction.clone()).text_size(px(12.)).truncate())
                                    .child(
                                        mono(row.code.clone())
                                            .text_size(px(10.))
                                            .text_color(p.muted)
                                            .truncate(),
                                    ),
                            )
                            .child(
                                mono(cycles.to_string())
                                    .w(px(32.))
                                    .text_right()
                                    .text_color(color),
                            )
                    })
                    .collect()
            }),
        )
        .size_full();
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .p_3()
                    .flex()
                    .gap_2()
                    .child(metric("Est. serial cycles", total.to_string(), p.accent, p))
                    .child(metric("Instructions", count.to_string(), p.text, p))
                    .child(metric("Source lines", rows.len().to_string(), p.text, p)),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .px_3()
                    .py_1()
                    .gap_2()
                    .border_y_1()
                    .border_color(p.line)
                    .child(hint("Line · Σ cycles", p).w(px(130.)))
                    .child(hint("ARM64 instruction", p).flex_1())
                    .child(hint("cyc", p)),
            )
            .child(div().flex_1().min_h_0().child(list))
            .into_any_element()
    }
}
