use super::{BottomTab, Message, Workbench};
use crate::diagram::DetailMode;
use compiler_core::{
    CompileOptions, compile,
    trace::{ArtifactId, ItemKind, Phase},
};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, TestAppContext, WindowBounds, WindowOptions,
    point, px, size,
};

fn fixture(cx: &mut TestAppContext, width: f32) -> (AnyWindowHandle, Entity<Workbench>) {
    fixture_size(cx, width, 800.)
}

fn fixture_size(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
) -> (AnyWindowHandle, Entity<Workbench>) {
    cx.update(crate::configure);
    cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: point(px(0.), px(0.)),
                    size: size(px(width), px(height)),
                })),
                ..Default::default()
            },
            cx,
            |window, cx| {
                cx.new(|cx| {
                    let mut view =
                        Workbench::new_inner(window, cx, false, crate::rust::Language::Mini);
                    let report = compile(&view.source, &CompileOptions::default());
                    let cursor = report.trace.last_in(Phase::Parsing).expect("parser trace");
                    view.report = Some(report);
                    view.status = "Test compilation ready".into();
                    view.filter_trace();
                    view.seek(cursor, window, cx);
                    view
                })
            },
        )
        .expect("test window")
    })
}

#[gpui_kit::test]
fn initial_tree_is_readable_and_framed_to_the_actual_viewport(cx: &mut TestAppContext) {
    for (width, height) in [(1280., 800.), (1440., 900.), (1600., 1000.)] {
        let (handle, view) = fixture_size(cx, width, height);
        cx.update_window(handle, |_, window, cx| window.render_frame(cx))
            .expect("measure graph viewport");
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            let this = view.read(cx);
            let graph_size = this.viewport.get();
            assert!((f32::from(graph_size.width) - (width - 590.)).abs() < 8.);
            assert!(this.zoom >= 0.75);
            assert_eq!(this.diagram.nodes.len(), 9);
            for node in &this.diagram.nodes {
                let right = this.pan.0 + (node.x + node.width) * this.zoom;
                let bottom = this.pan.1 + (node.y + node.height) * this.zoom;
                assert!(right <= f32::from(graph_size.width), "{width}: node width");
                assert!(
                    bottom <= f32::from(graph_size.height),
                    "{height}: node height"
                );
            }
            view.update(cx, |this, _| {
                this.fit_overview();
                assert!(this.diagram.height * this.zoom <= f32::from(graph_size.height));
                this.zoom_by(1.2);
                let camera = (this.zoom, this.pan);
                this.viewport.set(size(px(800.), px(600.)));
                this.refit_graph();
                assert_eq!((this.zoom, this.pan), camera, "manual camera is retained");
            });
        })
        .expect("check readable initial tree");
    }
}

#[gpui_kit::test]
fn playback_and_source_selection_are_synchronized(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx, 1440.);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(view.read(cx).cursor > 0);
        window.click("reset", cx);
        assert_eq!(view.read(cx).cursor, 0);
        assert!(view.read(cx).state.items.is_empty());
        window.click("next-step", cx);
        assert_eq!(view.read(cx).cursor, 1);
        view.update(cx, |this, cx| {
            this.jump_phase(Phase::Parsing, window, cx);
            let node = this
                .report
                .as_ref()
                .expect("report")
                .ast
                .nodes
                .iter()
                .find(|n| matches!(n.kind, compiler_core::parser::NodeKind::Int(3)))
                .expect("literal node");
            let id = ArtifactId::Node(node.id);
            let range = node.span.range();
            this.select(id, cx);
            assert_eq!(this.highlight.get_ranges(cx), vec![range]);
            this.jump_phase(Phase::Semantic, window, cx);
            assert!(
                this.diagram
                    .nodes
                    .iter()
                    .any(|n| n.item.kind == ItemKind::Scope)
            );
            this.change_mode(DetailMode::Alternate, cx);
            assert!(
                this.diagram
                    .nodes
                    .iter()
                    .all(|n| n.item.kind == ItemKind::Ast)
            );
        });
    })
    .expect("update window");
}

#[gpui_kit::test]
fn space_edits_in_editor_and_replays_in_graph(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx, 1440.);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let before = view.read(cx).source.clone();
        window.press("space", cx);
        assert!(!view.read(cx).playing);
        // Editor changes reach application subscribers after the update finishes.
        assert_eq!(
            view.read(cx).editor.read(cx).value().len(),
            before.len() + 1
        );
    })
    .expect("type into editor");
    cx.update_window(handle, |_, window, cx| {
        let before = compiler_core::EXAMPLES[1].1;
        assert_eq!(view.read(cx).source.len(), before.len() + 1);
        assert!(view.read(cx).report.is_none());
        assert!(!view.read(cx).playing);
        view.update(cx, |this, cx| {
            let report = compile(&this.source, &CompileOptions::default());
            let cursor = report.trace.last_in(Phase::Parsing).expect("parser");
            this.report = Some(report);
            this.seek(cursor, window, cx);
        });
        window.render_frame(cx);
        let focus = view.read(cx).focus.clone();
        window.focus(&focus, cx);
        window.render_frame(cx);
        let source = view.read(cx).source.clone();
        window.press("space", cx);
        assert_eq!(view.read(cx).source, source);
        assert!(view.read(cx).playing);
    })
    .expect("window");
}

#[gpui_kit::test]
fn stale_reports_and_saves_cannot_replace_another_document(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx, 1280.);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            let old_generation = this.generation;
            let report = compile(&this.source, &CompileOptions::default());
            this.source.push(' ');
            this.invalidate(cx);
            this.sender
                .send(Message::Compiled(old_generation, Box::new(report)))
                .expect("send");
            this.tick(window, cx);
            assert!(this.report.is_none());
            assert!(this.native.is_none());
            let document = this.document_id;
            let saved = this.source.clone();
            this.source.push(' ');
            this.sender
                .send(Message::Saved(
                    document,
                    saved.clone(),
                    "/tmp/test.mini".into(),
                    Ok(()),
                ))
                .expect("send");
            this.tick(window, cx);
            assert_eq!(this.saved_source, saved);
            assert!(this.dirty());
            this.replace_source("print(7);".into(), None, window, cx);
            this.sender
                .send(Message::Saved(
                    document,
                    "old document".into(),
                    "/tmp/old.mini".into(),
                    Ok(()),
                ))
                .expect("send");
            this.tick(window, cx);
            assert!(this.path.is_none());
            assert_eq!(this.source, "print(7);");
            assert!(!this.dirty());
        });
    })
    .expect("window");
}

#[gpui_kit::test]
fn narrow_workspace_has_real_inspector_tabs(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx, 1000.);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("narrow-inspector").visible());
        window.click("narrow-inspector", cx);
        assert!(view.read(cx).narrow_inspector);
        window.click("narrow-diagram", cx);
        assert!(!view.read(cx).narrow_inspector);
        let compile = window.find("compile");
        let run = window.find("run");
        assert!(compile.visible());
        assert!(run.visible());
        assert!(compile.bounds().right() <= window.viewport_size().width);
        assert!(run.bounds().right() <= window.viewport_size().width);
    })
    .expect("window");
}

#[gpui_kit::test]
fn console_preserves_chunks_and_stream_order(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx, 1600.);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, _| {
            this.append_console(crate::native::Stream::Stdout, "12");
            this.append_console(crate::native::Stream::Stdout, "0\n14\n");
            this.append_console(crate::native::Stream::Stderr, "error\n");
            assert_eq!(
                this.console
                    .iter()
                    .map(|l| l.text.as_str())
                    .collect::<Vec<_>>(),
                ["120", "14", "error"]
            );
            this.bottom = BottomTab::Output;
        });
        window.render_frame(cx);
    })
    .expect("window");
}

#[gpui_kit::test]
fn rust_workspace_build_artifacts_and_stale_results(cx: &mut TestAppContext) {
    use crate::rust::{self, Language};
    use compiler_core::trace::Cancellation;
    let report =
        rust::build(rust::EXAMPLES[0].1, false, &Cancellation::default()).expect("Rust build");
    let llvm = report.llvm.clone();
    let (handle, view) = fixture(cx, 1000.);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            this.new_rust(window, cx);
            assert_eq!(this.language, Language::Rust);
            assert!(
                this.dirty(),
                "new template must be protected from losing unsaved work"
            );
            assert_eq!(this.editor.read(cx).language_name().as_ref(), "rust");
            assert!(this.editor.read(cx).lsp().completion_provider.is_some());
            this.compiling = true;
            this.cancellation = Cancellation::default();
            this.run_program(cx);
            assert!(
                this.run_after_build,
                "Run queues execution while Rust builds"
            );
            this.run_after_build = false;
            this.sender
                .send(Message::RustCompiled(this.generation, Ok(Box::new(report))))
                .expect("build result");
            this.tick(window, cx);
            for phase in Phase::ALL {
                assert!(this.phase_available(phase), "real artifact for {phase:?}");
            }
            assert!(this.native.is_some());
            assert!(!this.compiling);
        });
        window.render_frame(cx);
        assert!(window.find("format-rust").visible());
        window.press("cmd-shift-f", cx);
        assert!(
            view.read(cx).formatting,
            "format shortcut must override the editor's find/replace binding"
        );
        assert!(window.find("run").bounds().right() <= window.viewport_size().width);
        assert!(window.find("compile").bounds().right() <= window.viewport_size().width);
        view.update(cx, |this, cx| this.jump_phase(Phase::Ir, window, cx));
        window.render_frame(cx);
        window.click(("rust-view", 1usize), cx);
        window.click("rust-alternate-output", cx);
        assert_eq!(view.read(cx).rust_output.read(cx).value().as_ref(), llvm);
        view.update(cx, |this, cx| {
            let stale = this.generation;
            this.source.push_str("// edited\n");
            this.invalidate(cx);
            this.sender
                .send(Message::RustCompiled(stale, Ok(Box::default())))
                .expect("stale build");
            this.sender
                .send(Message::Formatted(stale, Ok("stale source".into())))
                .expect("stale format");
            this.tick(window, cx);
            assert!(this.native.is_none());
            assert!(this.rust_report.is_none());
            assert!(!this.source.contains("stale source"));
        });
    })
    .expect("Rust workspace");
}

#[gpui_kit::test]
fn opening_rust_and_mini_updates_editor_and_diagnostic_navigation(cx: &mut TestAppContext) {
    use crate::rust::{self, Language};
    use compiler_core::trace::Span;
    let (handle, view) = fixture(cx, 1440.);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            this.replace_source(
                "fn main() { let x: i32 = true; }".into(),
                Some("/tmp/test.rs".into()),
                window,
                cx,
            );
            assert_eq!(this.language, Language::Rust);
            let start = this.source.find("true").expect("error span");
            this.rust_report = Some(rust::Compilation {
                diagnostics: vec![rust::Diagnostic {
                    span: Some(Span {
                        start,
                        end: start + 4,
                    }),
                    warning: false,
                    message: "expected i32, found bool".into(),
                    rendered: "mismatched types".into(),
                }],
                ..Default::default()
            });
            this.bottom = BottomTab::Diagnostics;
        });
        window.render_frame(cx);
        window.click(("rust-diagnostic", 0usize), cx);
        assert_eq!(
            view.read(cx).editor.read(cx).selected_value().as_ref(),
            "true"
        );
        view.update(cx, |this, cx| {
            this.replace_source(
                "print(1);".into(),
                Some("/tmp/test.mini".into()),
                window,
                cx,
            );
            assert_eq!(this.language, Language::Mini);
            assert_eq!(this.editor.read(cx).language_name().as_ref(), "mini");
            assert!(this.editor.read(cx).lsp().completion_provider.is_none());
        });
    })
    .expect("language switching");
}
