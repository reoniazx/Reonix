use super::*;
use crate::lab::{self, Benchmark, Capture, DifferentialFrame, TraceTemplate};
use gpui_kit::component::{menu::PopupMenuItem, tooltip::Tooltip};

fn heading(label: impl Into<SharedString>) -> Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(14.))
        .child(label.into())
}

fn card(p: Palette) -> Div {
    div()
        .p_3()
        .rounded_md()
        .bg(p.panel)
        .border_1()
        .border_color(p.line)
        .flex()
        .flex_col()
        .gap_2()
        .min_w_0()
}

fn metric_value(label: &str, value: f64) -> String {
    if label.ends_with("(s)") && value > 0. && value < 0.0001 {
        format!("{:.3} ns", value * 1e9)
    } else if label.ends_with("(s)") {
        format!("{:.3} ms", value * 1000.)
    } else if label.ends_with("(bytes)") {
        crate::profile::bytes(value.max(0.) as u64)
    } else if label == "IPC" {
        format!("{value:.2}")
    } else {
        format!("{value:.0}")
    }
}

impl Workbench {
    pub(super) fn lab_panel(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let lab = &self.lab;
        let busy = lab.active.is_some() || self.running || self.compiling || self.analysis.running;
        let owner = cx.weak_entity();
        let controls = div()
            .flex_none()
            .p_3()
            .bg(p.panel)
            .border_b_1()
            .border_color(p.line)
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(heading("Performance Lab")))
                    .child(
                        Button::new("lab-save-recipe")
                            .small()
                            .outline()
                            .label("Save workload")
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.lab_save_recipe(cx))),
                    )
                    .child(
                        Button::new("lab-use-project")
                            .small()
                            .outline()
                            .label("Use project / file")
                            .disabled(busy)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.lab_use_project(window, cx)),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .children(
                        [
                            (LabAction::Test, "Run tests"),
                            (LabAction::Benchmark, "Benchmark"),
                            (LabAction::Cpu, "CPU"),
                            (LabAction::Heap, "Heap"),
                            (LabAction::Binary, "Binary size"),
                            (LabAction::Compiler, "Compiler IR"),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(i, (action, label))| {
                            let mut button = Button::new(("lab-action", i))
                                .small()
                                .label(label)
                                .disabled(busy)
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.start_lab(action, cx)),
                                );
                            if i == 1 {
                                button = button.primary();
                            } else {
                                button = button.outline();
                            }
                            button
                        }),
                    )
                    .child(
                        Button::new("lab-trace-template")
                            .small()
                            .outline()
                            .label(lab.trace_template.name())
                            .disabled(busy)
                            .dropdown_menu(move |menu, _, _| {
                                TraceTemplate::ALL.into_iter().fold(menu, |menu, template| {
                                    let owner = owner.clone();
                                    menu.item(PopupMenuItem::new(template.name()).on_click(
                                        move |_, _, cx| {
                                            let _ = owner.update(cx, |this, cx| {
                                                this.lab.trace_template = template;
                                                cx.notify();
                                            });
                                        },
                                    ))
                                })
                            }),
                    )
                    .child(
                        Button::new("lab-record-trace")
                            .small()
                            .outline()
                            .label("Record trace")
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.start_lab(LabAction::Trace(this.lab.trace_template), cx)
                            })),
                    )
                    .when(lab.active.is_some(), |el| {
                        el.child(
                            Button::new("lab-stop")
                                .small()
                                .outline()
                                .label("Stop")
                                .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                        )
                    }),
            )
            .when(!lab.progress.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(if lab.active.is_some() {
                                    p.warning
                                } else {
                                    p.muted
                                })
                                .child(lab.progress.clone()),
                        )
                        .child(
                            Button::new("lab-log")
                                .xsmall()
                                .ghost()
                                .label(if lab.show_log { "Results" } else { "Log" })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.lab.show_log = !this.lab.show_log;
                                    cx.notify();
                                })),
                        ),
                )
            })
            .when_some(lab.error.as_ref(), |el, error| {
                el.child(
                    div()
                        .max_h(px(85.))
                        .id("lab-error")
                        .overflow_y_scroll()
                        .p_2()
                        .rounded_sm()
                        .bg(p.error.alpha(0.08))
                        .text_color(p.error)
                        .child(error.clone()),
                )
            });

        let recipe = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().px_3().pt_3().child(heading("Workload")))
            .child(
                div().flex_1().min_h_0().child(
                    Editor::new(&lab.editor)
                        .size_full()
                        .text_size(px(12.))
                        .font_family("Menlo")
                        .bordered(false)
                        .readonly(lab.active.is_some())
                        .aria_label("Lab workload recipe"),
                ),
            );

        let history = div()
            .flex_none()
            .h(px(166.))
            .border_t_1()
            .border_color(p.line)
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .pt_2()
                    .pb_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(heading("History"))
                    .child(div().flex_1())
                    .child(
                        Button::new("lab-refresh-history")
                            .xsmall()
                            .ghost()
                            .icon(IconName::RefreshCw)
                            .tooltip("Refresh saved Lab runs, including agent experiments")
                            .on_click(cx.listener(|this, _, _, cx| this.lab_refresh_history(cx))),
                    ),
            )
            .child(
                div()
                    .id("lab-history")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_2()
                    .pb_2()
                    .children(lab.history.iter().take(100).enumerate().map(|(i, entry)| {
                        let directory = entry.directory.clone();
                        let active = lab.directory.as_ref() == Some(&directory);
                        div()
                            .id(("lab-history-item", i))
                            .p_2()
                            .rounded_sm()
                            .cursor_pointer()
                            .bg(if active {
                                p.accent.alpha(0.12)
                            } else {
                                p.background
                            })
                            .hover(|style| style.bg(p.accent.alpha(0.08)))
                            .child(div().truncate().child(entry.label()))
                            .child(hint(
                                directory
                                    .file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned(),
                                p,
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.lab_load_result(directory.clone(), cx)
                            }))
                    }))
                    .when(lab.history.is_empty(), |el| {
                        el.child(div().p_2().child(hint("No experiments", p)))
                    }),
            );

        let results = if lab.show_log {
            div()
                .id("lab-output-log")
                .size_full()
                .overflow_y_scroll()
                .p_3()
                .child(mono(lab.log.clone()))
                .into_any_element()
        } else {
            match lab.result.as_ref() {
                Some(LabResult::Tests(report)) => self.lab_tests(report, p, cx),
                Some(LabResult::Benchmark(report)) => self.lab_benchmark(report, p, cx),
                Some(LabResult::Profile(report)) => self.lab_profile(report, p, cx),
                Some(LabResult::Artifacts(report)) => self.lab_artifacts(report, p, cx),
                None => div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .p_6()
                    .gap_3()
                    .justify_center()
                    .child(heading("Start an experiment"))
                    .into_any_element(),
            }
        };
        div()
            .id("performance-lab")
            .test_support()
            .size_full()
            .bg(p.canvas)
            .text_color(p.text)
            .text_size(px(12.))
            .flex()
            .flex_col()
            .child(controls)
            .child(
                div().flex_1().min_h_0().child(
                    h_resizable("lab-columns")
                        .child(
                            resizable_panel()
                                .size(px(340.))
                                .size_range(px(250.)..px(700.))
                                .fixed()
                                .child(
                                    div()
                                        .size_full()
                                        .bg(p.background)
                                        .flex()
                                        .flex_col()
                                        .child(recipe)
                                        .child(history),
                                ),
                        )
                        .child(
                            resizable_panel()
                                .size_range(px(300.)..px(4000.))
                                .child(results),
                        ),
                ),
            )
            .into_any_element()
    }

    fn lab_tests(
        &self,
        report: &lab::TestReport,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let passed = report.runs.iter().filter(|run| run.passed).count();
        div()
            .id("lab-test-results")
            .test_support()
            .size_full()
            .overflow_y_scroll()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.lab_result_header(
                format!(
                    "{} · {}",
                    report.recipe.name,
                    if report.passed() { "Passed" } else { "Failed" }
                ),
                p,
                cx,
            ))
            .child(
                div().flex().gap_3().items_center().child(
                    heading(format!("{passed}/{} workloads passed", report.runs.len()))
                        .text_color(if report.passed() { p.success } else { p.error }),
                ),
            )
            .children(report.runs.iter().enumerate().map(|(i, run)| {
                card(p)
                    .id(("lab-test-run", i))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(heading(run.target.clone())))
                            .child(
                                div()
                                    .text_color(if run.passed { p.success } else { p.error })
                                    .child(if run.passed { "Passed" } else { "Failed" }),
                            ),
                    )
                    .child(hint(format!("{} · {:.3} s", run.status, run.seconds), p))
                    .child(mono(run.args.join(" ")).text_color(p.muted))
                    .when(!run.stdout.is_empty(), |el| {
                        el.child(mono(run.stdout.clone()))
                    })
                    .when(!run.stderr.is_empty(), |el| {
                        el.child(mono(run.stderr.clone()).text_color(if run.passed {
                            p.text
                        } else {
                            p.error
                        }))
                    })
            }))
            .into_any_element()
    }

    fn lab_result_header(&self, title: String, p: Palette, cx: &mut Context<Self>) -> Div {
        let directory = self.lab.directory.clone();
        let pinnable = match &self.lab.result {
            Some(LabResult::Benchmark(_) | LabResult::Profile(_)) => true,
            Some(LabResult::Artifacts(report)) => {
                matches!(report.title.as_str(), "Compiler artifacts" | "Binary size")
            }
            _ => false,
        };
        let pinned = self.lab.baseline_path == directory && directory.is_some();
        div()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(div().flex_1().min_w_0().child(heading(title)))
            .when(
                matches!(self.lab.result, Some(LabResult::Benchmark(_))),
                |el| {
                    el.child(
                        Button::new("lab-copy-summary")
                            .small()
                            .ghost()
                            .label("Copy summary")
                            .tooltip("Copy all input sizes and budgets as Markdown")
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(LabResult::Benchmark(report)) = &this.lab.result {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        report.summary(),
                                    ));
                                    this.status = "Benchmark summary copied".into();
                                    cx.notify();
                                }
                            })),
                    )
                },
            )
            .when(pinnable, |el| {
                el.child(
                    Button::new("lab-pin-baseline")
                        .small()
                        .outline()
                        .label(if pinned {
                            "Baseline pinned"
                        } else {
                            "Pin baseline"
                        })
                        .disabled(pinned)
                        .on_click(cx.listener(|this, _, _, cx| this.lab_pin_baseline(cx))),
                )
            })
            .when(directory.is_some(), |el| {
                el.child(
                    Button::new("lab-load-recipe")
                        .small()
                        .ghost()
                        .label("Load workload")
                        .disabled(self.lab.active.is_some())
                        .on_click(
                            cx.listener(|this, _, window, cx| this.lab_load_recipe(window, cx)),
                        ),
                )
            })
            .when_some(directory, |el, directory| {
                el.child(
                    Button::new("lab-reveal-result")
                        .small()
                        .ghost()
                        .label("Reveal files")
                        .on_click(move |_, _, cx| cx.reveal_path(&directory)),
                )
            })
            .when_some(self.lab.baseline_path.as_ref(), |el, path| {
                el.child(div().w_full().child(hint(
                    format!(
                        "Baseline · {}",
                        path.file_name().unwrap_or_default().to_string_lossy()
                    ),
                    p,
                )))
            })
    }

    fn lab_benchmark(&self, report: &Benchmark, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let index = self
            .lab
            .case_index
            .min(report.cases.len().saturating_sub(1));
        let Some(case) = report.cases.get(index) else {
            return div().child("Empty report").into_any_element();
        };
        let metrics = case.metrics();
        let data = case.insights(&report.recipe.performance);
        let comparison = match self.lab.baseline.as_ref() {
            Some(LabResult::Benchmark(before)) => Some(lab::compare(before, report)),
            _ => None,
        };
        let mut body = div()
            .id("lab-benchmark-results")
            .test_support()
            .size_full()
            .overflow_y_scroll()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.lab_result_header(report.recipe.name.clone(), p, cx))
            .when_some(report.test_selection.as_ref(), |el, selection| {
                el.child(hint(
                    format!("Selected workload · {}", selection.join(" · ")),
                    p,
                ))
            })
            .child(hint(
                format!(
                    "{} measured launches · {} warmups per input · build {:.3} s · {}",
                    report.recipe.runs, report.recipe.warmups, report.build_seconds, report.machine
                ),
                p,
            ))
            .when(report.cases.len() > 1, |el| {
                el.child(div().flex().flex_wrap().gap_1().children(
                    report.cases.iter().enumerate().map(|(i, c)| {
                        let failed = c
                            .insights(&report.recipe.performance)
                            .checks
                            .iter()
                            .any(|v| !v.passed);
                        let mut label = c.size.map_or("Default".into(), |n| format!("n = {n}"));
                        if failed {
                            label.push_str(" · Budget failed");
                        }
                        if let Some(Ok(rows)) = &comparison {
                            let mut relevant = rows.iter().filter(|r| r.size == c.size);
                            if relevant.clone().any(|r| r.regression) {
                                label.push_str(" · Regression");
                            } else if relevant.any(|r| r.verdict == "inconclusive") {
                                label.push_str(" · Inconclusive");
                            }
                        }
                        Button::new(("lab-case", i))
                            .small()
                            .outline()
                            .label(label)
                            .when(index == i, |b| b.text_color(p.accent))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.lab.case_index = i;
                                cx.notify();
                            }))
                    }),
                ))
            })
            .when(!report.recipe.verify_stdout, |el| {
                el.child(
                    div()
                        .text_color(p.warning)
                        .child("Stdout verification disabled"),
                )
            })
            .when(!case.stable_output(), |el| {
                el.child(
                    div()
                        .text_color(p.warning)
                        .child("Stdout varied across runs"),
                )
            });
        if !data.checks.is_empty() {
            let failed = data.checks.iter().filter(|c| !c.passed).count();
            let title = if failed == 0 {
                "Budgets · all passed".into()
            } else {
                format!("Budgets · {failed} failed")
            };
            body = body.child(
                card(p)
                    .id("lab-budgets")
                    .test_support()
                    .child(heading(title))
                    .children(data.checks.iter().map(|c| {
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                mono(if c.passed { "Pass" } else { "Fail" })
                                    .text_color(if c.passed { p.success } else { p.error }),
                            )
                            .child(c.metric)
                            .child(mono(
                                c.value.map_or("Unavailable".into(), |v| format!("{v:.3}")),
                            ))
                            .child(hint(
                                format!("{} {}", if c.minimum { "min" } else { "max" }, c.limit),
                                p,
                            ))
                    })),
            );
        }
        if let Some(stats) = metrics.get("elapsed (s)") {
            let peak = case
                .samples
                .iter()
                .map(|s| s.elapsed_seconds)
                .fold(0.0f64, f64::max)
                .max(f64::EPSILON);
            body = body.child(
                card(p)
                    .child(heading(if report.recipe.performance.microbenchmark {
                        "In-process · candidate per operation"
                    } else {
                        "Process launch elapsed"
                    }))
                    .child(
                        div().flex().flex_wrap().gap_4().children(
                            [
                                ("Median", stats.median),
                                ("Mean", stats.mean),
                                ("P95", stats.p95),
                                ("P99", stats.p99),
                                ("Std. dev.", stats.stddev),
                                ("Min", stats.min),
                                ("Max", stats.max),
                            ]
                            .into_iter()
                            .map(|(label, value)| {
                                div().min_w(px(100.)).child(hint(label, p)).child(
                                    mono(metric_value("elapsed (s)", value)).text_size(px(16.)),
                                )
                            }),
                        ),
                    )
                    .when_some(data.paired_speedup, |el, speed| {
                        el.child(mono(format!(
                            "Baseline {:.3} ns/op · paired speedup {speed:.3}× · {}",
                            data.baseline_ns_per_op.unwrap_or_default(),
                            data.paired_speedup_ci95
                                .map_or("Need 6 pairs for interval".into(), |[a, b]| format!(
                                    "95% interval {a:.3}–{b:.3}×"
                                ))
                        )))
                        .child(hint(
                            "Process counters include both variants and calibration",
                            p,
                        ))
                    })
                    .when_some(
                        data.ops_per_second.zip(data.ns_per_op),
                        |el, (rate, cost)| {
                            el.child(mono(format!("{rate:.2} ops/s · {cost:.3} ns/op")))
                        },
                    )
                    .child(hint(
                        data.median_ci95_ms.map_or(
                            "Median interval requires at least 6 launches".into(),
                            |[a, b]| {
                                if report.recipe.performance.microbenchmark {
                                    format!(
                                        "95% median interval · {:.3}–{:.3} ns",
                                        a * 1e6,
                                        b * 1e6
                                    )
                                } else {
                                    format!("95% median interval · {a:.3}–{b:.3} ms")
                                }
                            },
                        ),
                        p,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_3()
                            .when_some(data.cv_percent, |el, cv| {
                                el.child(hint(format!("CV {cv:.2}%"), p))
                            })
                            .when_some(data.drift_percent, |el, d| {
                                el.child(hint(format!("Second half {d:+.1}%"), p))
                            })
                            .when_some(data.peak_rss_mib, |el, rss| {
                                el.child(hint(format!("Peak RSS {rss:.2} MiB"), p))
                            })
                            .when(!data.outlier_runs.is_empty(), |el| {
                                el.child(div().text_color(p.warning).child(format!(
                                    "{} outliers included",
                                    data.outlier_runs.len()
                                )))
                            }),
                    )
                    .child(div().h(px(90.)).flex().items_end().gap_px().children(
                        case.samples.iter().enumerate().map(|(i, sample)| {
                            let elapsed = sample.elapsed_seconds;
                            let outlier = data.outlier_runs.binary_search(&(i + 1)).is_ok();
                            div()
                                .id(("lab-sample", i))
                                .flex_1()
                                .min_w(px(1.))
                                .h(relative((sample.elapsed_seconds / peak) as f32))
                                .bg(if outlier {
                                    p.warning
                                } else {
                                    p.accent.alpha(0.75)
                                })
                                .tooltip(move |window, cx| {
                                    Tooltip::new(format!(
                                        "Run {} · {}{}",
                                        i + 1,
                                        metric_value("elapsed (s)", elapsed),
                                        if outlier { " · Outlier" } else { "" }
                                    ))
                                    .build(window, cx)
                                })
                        }),
                    )),
            );
        }
        body = body.child(
            card(p).child(heading("Counters · median")).child(
                div().flex().flex_wrap().gap_3().children(
                    metrics
                        .iter()
                        .filter(|(label, _)| label.as_str() != "elapsed (s)")
                        .map(|(label, stats)| {
                            div()
                                .min_w(px(110.))
                                .child(hint(label.clone(), p))
                                .child(mono(metric_value(label, stats.median)))
                        }),
                ),
            ),
        );
        if let Some(comparison) = comparison {
            match comparison {
                Ok(rows) => {
                    let mut result = card(p).child(heading("Baseline comparison"));
                    let mut visible: Vec<_> =
                        rows.iter().filter(|row| row.size == case.size).collect();
                    visible.sort_by_key(|row| {
                        (row.metric != "elapsed (s)", row.threshold_percent.is_none())
                    });
                    for row in visible {
                        let color = match row.verdict {
                            "regression" => p.error,
                            "improved" => p.success,
                            "inconclusive" => p.warning,
                            _ => p.muted,
                        };
                        if let Some(threshold) = row.threshold_percent {
                            let interval = row
                                .change_ci95_percent
                                .map_or("Need at least 7 launches per run".into(), |[a, b]| {
                                    format!("95% interval {a:+.1}% to {b:+.1}%")
                                });
                            result = result.child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(div().text_color(color).child(row.verdict))
                                    .child(hint(
                                        format!(
                                            "{} · limit +{threshold}% · {interval}",
                                            row.metric
                                        ),
                                        p,
                                    )),
                            );
                        }
                        result = result.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .border_b_1()
                                .border_color(p.line)
                                .py_1()
                                .child(div().flex_1().min_w_0().child(row.metric.clone()))
                                .child(hint(metric_value(&row.metric, row.baseline), p))
                                .child(mono(metric_value(&row.metric, row.current)))
                                .child(
                                    mono(format!("{:+.1}%", row.change_percent)).text_color(color),
                                )
                                .when(row.metric == "elapsed (s)" && row.current > 0., |el| {
                                    el.child(hint(format!("{:.2}×", row.baseline / row.current), p))
                                }),
                        );
                    }
                    body = body.child(result.child(hint(
                        "Only metrics with a limit affect the verdict. Other counters are diagnostic.",
                        p,
                    )));
                }
                Err(err) => {
                    body = body.child(
                        card(p)
                            .child(heading("Baseline comparison"))
                            .child(div().text_color(p.warning).child(err.to_string())),
                    )
                }
            }
        }
        let scaling = report.scaling();
        if !scaling.is_empty() {
            body = body.child(card(p).child(heading("Observed input scaling")).children(
                scaling.into_iter().map(|(a, b, exponent)| {
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(mono(format!("{a} → {b}")))
                        .child(div().flex_1())
                        .child(mono(format!("n^{exponent:.2}")))
                }),
            ));
        }
        body.into_any_element()
    }

    fn lab_profile(&self, capture: &Capture, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let report = &capture.report;
        let graph = &report.graph;
        let mode = report.mode;
        let baseline = match self.lab.baseline.as_ref() {
            Some(LabResult::Profile(before)) => Some(before),
            _ => None,
        };
        let mut body =
            div()
                .id("lab-profile-results")
                .test_support()
                .size_full()
                .overflow_y_scroll()
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(self.lab_result_header(format!("{} · {mode:?}", capture.recipe.name), p, cx))
                .when_some(capture.test_selection.as_ref(), |el, selection| {
                    el.child(hint(
                        format!("Selected workload · {}", selection.join(" · ")),
                        p,
                    ))
                })
                .when(
                    graph.frames.first().is_none_or(|frame| frame.weight == 0)
                        || report.note.contains("partial"),
                    |el| el.child(div().text_color(p.warning).child(report.note.clone())),
                )
                .child(
                    card(p)
                        .child(
                            heading("Capture metrics")
                                .id("lab-capture-details")
                                .tooltip({
                                    let detail = report.note.clone();
                                    move |window, cx| Tooltip::new(detail.clone()).build(window, cx)
                                }),
                        )
                        .child(div().flex().flex_wrap().gap_4().children(
                            report.metrics.iter().map(|(label, value)| {
                                div()
                                    .min_w(px(110.))
                                    .child(hint(label.clone(), p))
                                    .child(mono(value.clone()))
                            }),
                        )),
                );
        if !capture.opportunities.is_empty() {
            let covered: f64 = capture.opportunities.iter().map(|o| o.percent).sum();
            let mut list = card(p)
                .child(heading("Optimization opportunities"))
                .child(hint(
                    format!(
                        "{covered:.1}% mapped · nearest project frame · static estimates · top 12"
                    ),
                    p,
                ));
            for (i, row) in capture.opportunities.iter().take(12).enumerate() {
                let mut lines = div().flex().flex_wrap().gap_1();
                for (j, &(line, weight)) in row.lines.iter().take(8).enumerate() {
                    let path = capture.recipe.directory.join(&row.file);
                    let share = weight as f64 / graph.frames[0].weight.max(1) as f64 * 100.;
                    let heat = (weight as f32 / row.weight.max(1) as f32).clamp(0., 1.);
                    lines = lines.child(
                        div()
                            .bg(p.accent.alpha(0.05 + 0.22 * heat))
                            .rounded_sm()
                            .child(
                                Button::new(("opportunity-source", i * 8 + j))
                                    .xsmall()
                                    .ghost()
                                    .label(format!("L{line} · {share:.1}%"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_at(path.clone(), Some(line), window, cx)
                                    })),
                            ),
                    );
                }
                list = list.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .py_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(mono(format!("{:.1}%", row.percent)).text_color(p.accent))
                                .child(div().flex_1().min_w_0().truncate().child(format!(
                                    "{} · {}",
                                    row.function,
                                    row.file.display()
                                )))
                                .child(mono(format!(
                                    "{} · {}",
                                    row.time,
                                    row.space.as_deref().unwrap_or("—")
                                ))),
                        )
                        .child(lines),
                );
            }
            body = body.child(list);
        }
        if mode == crate::profile::Mode::Heap && graph.frames[0].weight > 0 {
            body = body.child(card(p).child(self.allocation_table(
                report,
                Some(&capture.recipe.directory),
                p,
                cx,
            )));
        }
        if !report.heap_history.is_empty() {
            let max = report
                .heap_history
                .iter()
                .map(|point| point.peak)
                .max()
                .unwrap_or(1)
                .max(1) as f64;
            body = body.child(
                card(p)
                    .child(heading("Heap history · allocation/free events"))
                    .child(div().h(px(100.)).flex().items_end().gap_px().children(
                        report.heap_history.iter().enumerate().map(|(i, point)| {
                            let label = format!(
                                "Event {} · live {} · bucket peak {}",
                                point.events,
                                crate::profile::bytes(point.live),
                                crate::profile::bytes(point.peak)
                            );
                            div()
                                .id(("lab-heap-point", i))
                                .flex_1()
                                .min_w(px(1.))
                                .h(relative((point.peak as f64 / max) as f32))
                                .bg(p.success.alpha(0.25))
                                .flex()
                                .items_end()
                                .child(
                                    div()
                                        .w_full()
                                        .h(relative(if point.peak == 0 {
                                            0.
                                        } else {
                                            point.live as f32 / point.peak as f32
                                        }))
                                        .bg(p.success),
                                )
                                .tooltip(move |window, cx| {
                                    Tooltip::new(label.clone()).build(window, cx)
                                })
                        }),
                    )),
            );
        }
        if graph.frames.first().is_some_and(|f| f.weight > 0) {
            let focus = self.lab.profile_focus.min(graph.frames.len() - 1);
            let parent = graph.frames[focus].parent;
            let mut flames = card(p).child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(div().flex_1().child(heading(if self.lab.show_difference {
                        "Differential flame graph"
                    } else {
                        "Flame graph"
                    })))
                    .when(baseline.is_some(), |el| {
                        el.child(
                            Button::new("lab-diff")
                                .xsmall()
                                .outline()
                                .label(if self.lab.show_difference {
                                    "Current"
                                } else {
                                    "Difference"
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.lab.show_difference = !this.lab.show_difference;
                                    this.lab.profile_focus = 0;
                                    cx.notify();
                                })),
                        )
                    })
                    .when(!self.lab.show_difference, |el| {
                        el.child(
                            Button::new("lab-frame-parent")
                                .xsmall()
                                .ghost()
                                .label("Parent")
                                .disabled(focus == 0)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.lab.profile_focus = parent;
                                    cx.notify();
                                })),
                        )
                    }),
            );
            if self.lab.show_difference {
                if let Some(before) = baseline {
                    match lab::differential(before, capture) {
                        Ok(frames) => flames = flames.child(differential_flames(&frames, p, cx)),
                        Err(error) => {
                            flames =
                                flames.child(div().text_color(p.warning).child(error.to_string()))
                        }
                    }
                }
            } else {
                flames = flames
                    .child(hint(graph.frames[focus].name.clone(), p))
                    .child(self.lab_flames(graph, focus, mode, p, cx));
            }
            body = body.child(flames);
            let root = graph.frames[0].weight as f64;
            let rows = capture.hotspots();
            body = body.child(
                card(p)
                    .child(heading("Hotspots · self weight"))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(div().flex_1().child(hint("Symbol", p)))
                            .child(hint("Self", p))
                            .child(hint("Inclusive", p)),
                    )
                    .children(rows.into_iter().take(100).enumerate().map(|(i, row)| {
                        let location = lab::location(&row.label, &capture.recipe.directory);
                        let display = row.label.clone();
                        div()
                            .id(("lab-hotspot", i))
                            .flex()
                            .items_center()
                            .gap_2()
                            .border_b_1()
                            .border_color(p.line)
                            .py_1()
                            .child(
                                div()
                                    .id(("lab-hotspot-label", i))
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(display.clone())
                                    .tooltip(move |window, cx| {
                                        Tooltip::new(display.clone()).build(window, cx)
                                    }),
                            )
                            .child(mono(format!("{:.1}%", row.own as f64 / root * 100.)))
                            .child(mono(format!("{:.1}%", row.inclusive as f64 / root * 100.)))
                            .when_some(location, |el, (path, line)| {
                                el.child(
                                    Button::new(("lab-hotspot-source", i))
                                        .xsmall()
                                        .ghost()
                                        .label("Source")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_at(path.clone(), Some(line), window, cx)
                                        })),
                                )
                            })
                    })),
            );
        }
        body.into_any_element()
    }

    fn lab_flames(
        &self,
        graph: &crate::profile::Graph,
        focus: usize,
        mode: crate::profile::Mode,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let total = graph.frames[focus].weight.max(1) as f64;
        let mut level = vec![(focus, 0u64)];
        let mut rows = Vec::new();
        while !level.is_empty() && rows.len() < 80 {
            let mut row = div().relative().w_full().h(px(23.)).flex_none();
            let mut next = Vec::new();
            for (id, start) in level {
                let frame = &graph.frames[id];
                let width = frame.weight as f64 / total;
                if width < 0.002 {
                    continue;
                }
                let label = format!("{} · {} self", frame.name, graph.own(id));
                row = row.child(
                    div()
                        .id(("lab-flame", id))
                        .absolute()
                        .left(relative((start as f64 / total) as f32))
                        .w(relative(width as f32))
                        .h_full()
                        .rounded_sm()
                        .bg(if mode == crate::profile::Mode::Cpu {
                            p.warning.alpha(0.24)
                        } else {
                            p.success.alpha(0.24)
                        })
                        .border_1()
                        .border_color(p.canvas)
                        .px_1()
                        .overflow_hidden()
                        .cursor_pointer()
                        .child(div().truncate().child(frame.name.clone()))
                        .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.lab.profile_focus = id;
                            cx.notify();
                        })),
                );
                let mut offset = start;
                for &child in &frame.children {
                    next.push((child, offset));
                    offset += graph.frames[child].weight;
                }
            }
            rows.push(row);
            level = next;
        }
        rows.reverse();
        div().flex().flex_col().children(rows)
    }

    fn lab_artifacts(
        &self,
        report: &crate::lab::ArtifactReport,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id("lab-artifact-results")
            .size_full()
            .overflow_y_scroll()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.lab_result_header(report.title.clone(), p, cx))
            .when(report.summary.contains("failed"), |el| el.child(div().text_color(p.warning).child(report.summary.clone())))
            .when_some(report.summary.split_once("Target termination: ").map(|(_,status)| status), |el, status| el.child(hint(format!("Target · {status}"), p)))
            .when(matches!((&self.lab.baseline, &self.lab.directory), (Some(LabResult::Artifacts(before)),Some(directory)) if &before.directory != directory), |el| el.child(Button::new("lab-diff-artifacts").small().outline().label("Compare with baseline")
                .disabled(self.lab.active.is_some()).on_click(cx.listener(|this,_,_,cx| this.lab_diff_artifacts(cx)))))
            .when(!report.trace_tables.is_empty(), |el| {
                el.child(card(p).child(heading("Trace tables"))
                    .children(report.trace_tables.iter().enumerate().map(|(i, schema)| {
                        let schema = schema.clone();
                        div().flex().items_center().gap_2()
                            .child(div().flex_1().min_w_0().child(mono(schema.clone())))
                            .child(Button::new(("lab-export-table", i)).xsmall().outline().label("Export")
                                .disabled(self.lab.active.is_some()).on_click(cx.listener(move |this, _, _, cx| this.lab_export_table(schema.clone(), cx))))
                    })))
            })
            .children(report.files.iter().enumerate().map(|(i, path)| {
                let reveal = path.clone();
                let open = path.clone();
                let trace_file = path.extension().is_some_and(|ext| ext == "trace");
                let trace_url = trace_file.then(|| file_url(path));
                let text_file =
                    path.is_file() && path.metadata().is_ok_and(|m| m.len() <= 2 * 1024 * 1024);
                card(p).child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div().flex_1().min_w_0().child(mono(
                                path.file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned(),
                            )),
                        )
                        .when_some(trace_url, |el, url| el.child(Button::new(("lab-open-trace", i)).small().outline().label("Open in Instruments")
                            .on_click(move |_, _, cx| cx.open_url(&url))))
                        .when(text_file, |el| {
                            el.child(
                                Button::new(("lab-open-file", i))
                                    .small()
                                    .outline()
                                    .label("Open")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_path(open.clone(), window, cx)
                                    })),
                            )
                        })
                        .child(
                            Button::new(("lab-reveal-file", i))
                                .small()
                                .ghost()
                                .label("Reveal")
                                .on_click(move |_, _, cx| cx.reveal_path(&reveal)),
                        ),
                )
            }))
            .into_any_element()
    }
}

fn differential_flames(
    frames: &[DifferentialFrame],
    p: Palette,
    _cx: &mut Context<Workbench>,
) -> Div {
    let total = frames[0].width.max(f64::EPSILON);
    let mut level = vec![(0usize, 0.0f64)];
    let mut rows = Vec::new();
    while !level.is_empty() && rows.len() < 80 {
        let mut row = div().relative().w_full().h(px(23.)).flex_none();
        let mut next = Vec::new();
        for (id, start) in level {
            let frame = &frames[id];
            let width = frame.width / total;
            if width < 0.002 {
                continue;
            }
            let delta = (frame.after - frame.before) * 100.;
            let color = if delta > 0.05 {
                p.error
            } else if delta < -0.05 {
                p.success
            } else {
                p.muted
            };
            let label = format!(
                "{} · {:.2}% → {:.2}% ({delta:+.2} pp)",
                frame.label,
                frame.before * 100.,
                frame.after * 100.
            );
            row = row.child(
                div()
                    .id(("lab-diff-frame", id))
                    .absolute()
                    .left(relative((start / total) as f32))
                    .w(relative(width as f32))
                    .h_full()
                    .rounded_sm()
                    .bg(color.alpha(0.65))
                    .border_1()
                    .border_color(p.canvas)
                    .px_1()
                    .overflow_hidden()
                    .child(div().truncate().child(frame.label.clone()))
                    .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx)),
            );
            let mut offset = start;
            for &child in &frame.children {
                next.push((child, offset));
                offset += frames[child].width;
            }
        }
        rows.push(row);
        level = next;
    }
    rows.reverse();
    div().flex().flex_col().children(rows)
}

fn file_url(path: &std::path::Path) -> String {
    use std::fmt::Write;
    use std::os::unix::ffi::OsStrExt;
    let mut url = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~".contains(&byte) {
            url.push(char::from(byte));
        } else {
            let _ = write!(url, "%{byte:02X}");
        }
    }
    url
}
