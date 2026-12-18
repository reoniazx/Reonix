use super::*;
use gpui_kit::component::tooltip::Tooltip;
use std::collections::BTreeMap;

// Educational serial model. Each emitted instruction contributes once.
// These are explicit weights, independent of the host's scheduling model.
fn weight(instruction: &str) -> u32 {
    match instruction.split_whitespace().next().unwrap_or_default() {
        "sdiv" | "udiv" | "fdiv" | "fsqrt" => 12,
        "mul" | "madd" | "msub" | "smull" | "umulh" | "smulh" | "fmul" | "fadd" | "fsub"
        | "fmadd" => 3,
        op if op.starts_with("ld") => 4,
        op if op.starts_with("st") => 2,
        _ => 1,
    }
}

#[derive(Default)]
struct Group<'a> {
    instructions: Vec<(&'a VisualItem, u32)>,
    total: u32,
}

fn groups<'a>(
    source: &str,
    items: impl Iterator<Item = &'a VisualItem>,
) -> BTreeMap<usize, Group<'a>> {
    let starts: Vec<_> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let mut rows = BTreeMap::new();
    for item in items.filter(|item| matches!(item.id, ArtifactId::Assembly(_))) {
        let line = item
            .span
            .filter(|s| s.start < source.len() && s.end <= source.len())
            .map_or(0, |s| starts.partition_point(|&start| start <= s.start));
        let row: &mut Group<'_> = rows.entry(line).or_default();
        let cycles = weight(&item.label);
        row.total += cycles;
        row.instructions.push((item, cycles));
    }
    rows
}

const ROW: f32 = 24.;

fn ribbon(color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let x = bounds.left();
            let right = bounds.right();
            let mid = x + bounds.size.width * 0.5;
            let center = bounds.top() + bounds.size.height * 0.5;
            let top = center - px(ROW / 2.);
            let bottom = center + px(ROW / 2.);
            let mut path = PathBuilder::fill();
            path.move_to(point(x, top));
            path.cubic_bezier_to(
                point(right, bounds.top()),
                point(mid, top),
                point(mid, bounds.top()),
            );
            path.line_to(point(right, bounds.bottom()));
            path.cubic_bezier_to(
                point(x, bottom),
                point(mid, bounds.bottom()),
                point(mid, bottom),
            );
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
    .w(px(36.))
    .h_full()
    .flex_none()
}

impl Workbench {
    pub(super) fn cycles_button(&self, p: Palette, cx: &mut Context<Self>) -> Button {
        Button::new("cycles")
            .xsmall()
            .ghost()
            .label("Cycles")
            .when(self.cycles_view, |b| b.text_color(p.blue))
            .tooltip("Compare estimated ARM64 cycles by source line")
            .on_click(cx.listener(|this, _, _, cx| {
                this.cycles_view = true;
                cx.notify();
            }))
    }

    pub(super) fn cycles_panel(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let source = self.report.as_ref().map_or("", |r| r.source.as_str());
        let lines: Vec<_> = source.lines().collect();
        let mut rows = groups(source, self.state.items.values().map(Arc::as_ref));
        if rows.is_empty() {
            return div()
                .p_4()
                .child(hint(
                    "Compile successfully and advance to an ARM64 instruction to see estimates.",
                    p,
                ))
                .into_any_element();
        }
        let unmapped = rows.remove(&0).unwrap_or_default();
        let peak = rows.values().map(|g| g.total).max().unwrap_or(1);
        let mut rows: Vec<_> = rows.into_iter().collect();
        if self.cost_order {
            rows.sort_by_key(|(_, g)| std::cmp::Reverse(g.total));
        }
        let title = if self.language == Language::Rust {
            "Rust"
        } else {
            "Mini"
        };
        let header = div()
            .flex()
            .items_center()
            .px_2()
            .h(px(36.))
            .flex_none()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .text_size(px(12.))
                    .child("Estimated cycles · ARM64"),
            )
            .child(
                Button::new("cost-order")
                    .xsmall()
                    .ghost()
                    .label(if self.cost_order {
                        "By cost ↓"
                    } else {
                        "By line ↑"
                    })
                    .tooltip("Switch between source order and highest cost first")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.cost_order = !this.cost_order;
                        cx.notify();
                    })),
            );
        let mut body = div()
            .w_full()
            .min_w(px(440.))
            .flex()
            .flex_col()
            .gap_1()
            .pb_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(32.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(div().flex_1().pl_2().child(title))
                    .child(div().w(px(92.)).child("Σ cyc"))
                    .child(div().flex_1().pl_2().child("Machine code"))
                    .child(div().w(px(42.)).child("cyc")),
            );
        for (line, group) in rows {
            let fraction = group.total as f32 / peak as f32;
            let color = if fraction >= 0.75 {
                p.red
            } else if fraction >= 0.4 {
                p.amber
            } else {
                p.blue
            };
            let active = group
                .instructions
                .iter()
                .any(|(i, _)| Some(i.id) == self.selected);
            let fill = color.alpha(if active { 0.24 } else { 0.13 });
            let count = group.instructions.len() as f32;
            let first = group.instructions[0].0.id;
            let code = lines
                .get(line - 1)
                .copied()
                .unwrap_or_default()
                .trim()
                .to_owned();
            let full = code.clone();
            let left = div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .h(px(ROW))
                .bg(fill)
                .id(("source-cost", line))
                .test_support()
                .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
                .cursor_pointer()
                .hover(|s| s.bg(color.alpha(0.3)))
                .on_click(cx.listener(move |this, _, _, cx| this.select(first, cx)))
                .child(mono(format!("{line:>3} ")).text_color(p.muted))
                .child(mono(code).flex_1().min_w_0().truncate());
            let cost = div()
                .w(px(56.))
                .h(px(ROW))
                .bg(fill)
                .flex()
                .flex_col()
                .justify_center()
                .child(
                    mono(group.total.to_string())
                        .text_color(color)
                        .font_weight(FontWeight::BOLD),
                )
                .child(div().h(px(3.)).w(relative(fraction)).bg(color));
            let mut right = div().flex_1().min_w_0().flex().flex_col().bg(fill);
            for (item, cycles) in group.instructions {
                let id = item.id;
                let ArtifactId::Assembly(index) = id else {
                    continue;
                };
                let code = item.label.split_whitespace().collect::<Vec<_>>().join(" ");
                let full = code.clone();
                right = right.child(
                    div()
                        .id(("cost-inst", index))
                        .test_support()
                        .h(px(ROW))
                        .flex()
                        .items_center()
                        .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
                        .cursor_pointer()
                        .hover(|s| s.bg(color.alpha(0.2)))
                        .when(self.selected == Some(id), |s| s.bg(color.alpha(0.28)))
                        .on_click(cx.listener(move |this, _, _, cx| this.select(id, cx)))
                        .child(mono(code).pl_2().min_w_0().flex_1().truncate())
                        .child(mono(cycles.to_string()).w(px(42.)).text_color(color)),
                );
            }
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .flex_none()
                    .h(px(ROW * count))
                    .child(left)
                    .child(cost)
                    .child(ribbon(fill))
                    .child(right),
            );
        }
        if !unmapped.instructions.is_empty() {
            body = body.child(div().p_2().child(hint(
                format!(
                    "{} instructions without a source line · {} est. cycles excluded",
                    unmapped.instructions.len(),
                    unmapped.total
                ),
                p,
            )));
        }
        div().size_full().flex().flex_col().text_size(px(12.)).bg(p.canvas)
            .child(header)
            .child(div().id("cycle-scroll").test_support().min_h_0().flex_1().overflow_scroll().child(body))
            .child(div().flex_none().bg(p.panel).border_t_1().border_color(p.line).p_2()
                .child(hint("Static estimate · Each instruction counted once. Excludes loop repeats, called code and CPU overlap.",p))
                .child(hint("Weights in cycles · divide / sqrt 12, load 4, multiply / FP math 3, store 2, other 1.",p)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{ArtifactId, ItemKind, Phase, Span, VisualItem, groups};

    #[test]
    fn groups_by_utf8_line_and_keeps_unmapped_cost_separate() {
        let source = "// ไทย\nx\ny";
        let x = source.find('x').unwrap();
        let instruction = |index, op: &str, start: Option<usize>| VisualItem {
            id: ArtifactId::Assembly(index),
            phase: Phase::Codegen,
            kind: ItemKind::Assembly,
            label: op.into(),
            detail: String::new(),
            span: start.map(|i| Span::new(i, i + 1)),
            parent: None,
            links: vec![],
            changed: false,
        };
        let items = [
            instruction(1, "ldr\tx0, [sp]", Some(x)),
            instruction(2, "sdiv x0, x1, x2", Some(x + 2)),
            instruction(3, "mul x0, x0, x1", Some(x)),
            instruction(4, "stp x29, x30, [sp]", None),
        ];
        let rows = groups(source, items.iter());
        assert_eq!(rows[&2].total, 7);
        assert_eq!(rows[&3].total, 12);
        assert_eq!(rows[&0].total, 2);
    }
}
