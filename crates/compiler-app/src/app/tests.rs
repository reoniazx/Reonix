use super::{
    AppSettings, BackgroundPreference, BottomTab, Message, Section, ThemePreference, Workbench,
};
use crate::diagram::DetailMode;
use compiler_core::{
    CompileOptions, compile,
    trace::{ArtifactId, ItemKind, Phase},
};
use gpui_kit::component::ActiveTheme;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, ScrollDelta, TestAppContext, WindowBounds,
    WindowOptions, point, px, size,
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
                    let mut view = Workbench::new_inner(
                        window,
                        cx,
                        crate::rust::Language::Mini,
                        Some(compiler_core::EXAMPLES[1].1),
                    );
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
fn startup_is_empty_and_can_import_and_analyze_a_project(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("project fixture");
    let path = dir.path().join("demo.py");
    std::fs::write(&path, "def double(value):\n    return value * 2\n").expect("source");
    cx.update(crate::configure);
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: point(px(0.), px(0.)),
                    size: size(px(1000.), px(680.)),
                })),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| Workbench::new(window, cx)),
        )
        .expect("startup window")
    });
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let this = view.read(cx);
        assert!(!this.document_open);
        assert!(this.source.is_empty());
        assert!(this.editor.read(cx).value().is_empty());
        assert!(this.project.is_none());
        assert!(!this.dirty());
        assert!(!this.compiling);
        assert!(this.report.is_none() && this.rust_report.is_none());
        assert!(this.native.is_none());
        assert!(window.find("project-explorer").visible());
        assert!(window.find("empty-editor").visible());
        window.press("cmd-b", cx);
        window.press("cmd-r", cx);
        window.press("cmd-s", cx);
        assert_eq!(view.read(cx).generation, 0);
        assert!(!view.read(cx).running);
        view.update(cx, |this, cx| this.open_project(window, cx));
    })
    .expect("empty editor");
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files);
        Some(vec![dir.path().into()])
    });
    cx.run_until_parked();
    wait_for_file_work(handle, &view, cx, |this| {
        this.project.as_ref().is_some_and(|p| p.rows.len() == 2)
            && this
                .project
                .as_ref()
                .is_some_and(|p| matches!(p.rows[1].kind, crate::project::RowKind::File))
    });
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(!view.read(cx).document_open);
        assert!(window.find("empty-editor").visible());
        assert!(!view.read(cx).analysis.running);
        assert!(view.read(cx).analysis.report.is_none());
        assert!(
            window
                .within("title-bar")
                .find("toolbar-analyze-codebase")
                .visible()
        );
        assert!(
            window
                .within("activity-rail")
                .find("analyze-codebase")
                .visible()
        );
        window.click("toolbar-analyze-codebase", cx);
        window.render_frame(cx);
        assert!(
            window
                .within("title-bar")
                .find("analysis-progress")
                .visible()
        );
        window.click("section-editor", cx);
        window.render_frame(cx);
        assert!(
            window
                .within("title-bar")
                .find("analysis-progress")
                .visible()
        );
        assert!(window.find("inspector-toggle").bounds().right() <= window.viewport_size().width);
        window.click("analyze-codebase", cx);
    })
    .expect("analyze from empty editor");
    wait_for_file_work(handle, &view, cx, |this| this.analysis.report.is_some());
    cx.update_window(handle, |_, window, cx| {
        assert!(view.read(cx).analysis.visible);
        assert!(!view.read(cx).document_open);
        window.render_frame(cx);
        assert!(window.try_find("analysis-progress").is_none());
        assert!(window.within("title-bar").find("rescan").visible());
        window.click(("project-entry", 1usize), cx);
    })
    .expect("open source from project");
    wait_for_file_work(handle, &view, cx, |this| this.path.as_ref() == Some(&path));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let this = view.read(cx);
        assert!(this.document_open);
        assert_eq!(this.source, "def double(value):\n    return value * 2\n");
        assert!(!this.analysis.visible);
        assert!(!this.pipeline_visible);
        assert!(window.find("source-editor-panel").visible());
        assert!(window.find("source-editor-panel").bounds().size.width >= px(700.));
        assert!(window.find("find-in-file").visible());
        assert!(window.find("replace-in-file").visible());
    })
    .expect("source workspace");
    wait_for_file_work(handle, &view, cx, |this| !this.source_colors.is_empty());
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("find-in-file", cx);
        assert!(view.read(cx).editor.read(cx).search_session().open);
        window.render_frame(cx);
        window.click("replace-in-file", cx);
        assert!(view.read(cx).editor.read(cx).search_session().replace_mode);
    })
    .expect("live highlighting and editor search controls");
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
            // Source (330px) + Inspector (260px) + Activity rail (58px) = 648px.
            assert!((f32::from(graph_size.width) - (width - 648.)).abs() < 8.);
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
        view.update(cx, |this, cx| this.jump_phase(Phase::Codegen, window, cx));
        window.render_frame(cx);
        assert!(window.find(("source-cost", 1usize)).visible());
        window.click(("rust-view", 0usize), cx);
        assert!(!view.read(cx).cycles_view);
        window.click("cycles", cx);
        assert!(view.read(cx).cycles_view);
        view.update(cx, |this, cx| this.jump_phase(Phase::Ir, window, cx));
        window.render_frame(cx);
        assert!(view.read(cx).rust_output.read(cx).value().is_empty());
        window.click(("rust-view", 1usize), cx);
        window.click("rust-alternate-output", cx);
        assert_eq!(view.read(cx).rust_output.read(cx).value().as_ref(), llvm);
        view.update(cx, |this, cx| {
            assert!(this.rust_report.as_ref().unwrap().trace.events.is_empty());
            this.console.reserve(4096);
            this.stdout.reserve(65536);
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
            assert!(this.rust_output.read(cx).value().is_empty());
            assert_eq!(this.console.capacity(), 0);
            assert_eq!(this.stdout.capacity(), 0);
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

fn show_project(this: &mut Workbench, root: &std::path::Path) {
    let mut project = crate::project::Project::new(root.into());
    project.loaded(
        root.into(),
        Ok(crate::project::read_directory(root).expect("project listing")),
    );
    this.project = Some(project);
    this.explorer_visible = true;
    this.explorer_cursor = Some(root.into());
}

fn wait_for_file_work(
    handle: AnyWindowHandle,
    view: &Entity<Workbench>,
    cx: &mut TestAppContext,
    ready: impl Fn(&Workbench) -> bool,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        let done = cx
            .update_window(handle, |_, window, cx| {
                view.update(cx, |this, cx| {
                    this.tick(window, cx);
                    ready(this)
                })
            })
            .expect("file work");
        if done {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "file work timed out");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[gpui_kit::test]
fn project_tree_opens_and_saves_text_and_supports_keyboard_navigation(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("project fixture");
    std::fs::create_dir(dir.path().join("src")).expect("source folder");
    let manifest = dir.path().join("Cargo.toml");
    std::fs::write(&manifest, "[package]\nname = 'demo'\n").expect("manifest");
    let (handle, view) = fixture(cx, 1440.);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, _| show_project(this, dir.path()));
        window.render_frame(cx);
        window.click(("project-entry", 1usize), cx);
        assert!(matches!(
            view.read(cx).project.as_ref().expect("project").rows[1].kind,
            crate::project::RowKind::Directory { expanded: true }
        ));
        window.press("left", cx);
        assert!(matches!(
            view.read(cx).project.as_ref().expect("project").rows[1].kind,
            crate::project::RowKind::Directory { expanded: false }
        ));
        window.press("down", cx);
        assert_eq!(view.read(cx).explorer_cursor.as_ref(), Some(&manifest));
        window.press("enter", cx);
    })
    .expect("browse project");
    wait_for_file_work(handle, &view, cx, |this| {
        this.path.as_ref() == Some(&manifest)
    });
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            assert_eq!(this.language, crate::rust::Language::Text);
            assert_eq!(this.editor.read(cx).language_name().as_ref(), "toml");
            assert!(this.report.is_none());
            this.start_compile(cx);
            assert!(!this.compiling, "text must never use the Mini compiler");
            this.source = "[package]\nname = 'edited'\n".into();
            this.invalidate(cx);
            this.save_file(super::SaveMode::Current, window, cx);
        });
    })
    .expect("save manifest");
    wait_for_file_work(handle, &view, cx, |this| !this.dirty());
    assert_eq!(
        std::fs::read_to_string(&manifest).expect("saved manifest"),
        "[package]\nname = 'edited'\n"
    );
}

#[gpui_kit::test]
fn switching_files_preserves_unsaved_edits_on_read_failure(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("project fixture");
    let missing = dir.path().join("missing.rs");
    let (handle, view) = fixture(cx, 1280.);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            this.source.push_str("// keep this edit");
            this.invalidate(cx);
            this.open_path(missing.clone(), window, cx);
        });
    })
    .expect("request file switch");
    assert!(!cx.has_pending_prompt());
    wait_for_file_work(handle, &view, cx, |this| {
        this.status.starts_with("Could not open file:")
    });
    cx.update_window(handle, |_, _, cx| {
        let this = view.read(cx);
        assert!(this.dirty(), "failed open must preserve the unsaved state");
        assert!(this.source.ends_with("// keep this edit"));
        assert!(this.path.is_none());
    })
    .expect("read failure retains document");
}

#[gpui_kit::test]
fn editor_tabs_keep_independent_edits_undo_and_background_saves(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new.py");
    let (handle, view) = fixture(cx, 1280.);
    let first = cx.read(|cx| view.read(cx).document_id);
    let original = cx.read(|cx| view.read(cx).source.clone());
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            this.editor
                .update(cx, |state, cx| state.insert("// edited\n", window, cx));
        });
    })
    .unwrap();
    let edited = cx.read(|cx| view.read(cx).source.clone());
    assert_ne!(edited, original);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("cmd-n", cx);
        assert!(!view.read(cx).pipeline_visible);
        assert!(view.read(cx).source.is_empty());
        assert_eq!(view.read(cx).tab_infos().len(), 2);
        view.update(cx, |this, cx| {
            this.editor.update(cx, |state, cx| {
                state.insert("def value():\n    return 42\n", window, cx)
            });
        });
    })
    .unwrap();
    let second = cx.read(|cx| view.read(cx).document_id);
    let second_editor = cx.read(|cx| view.read(cx).editor.clone());
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("cmd-s", cx);
    })
    .unwrap();
    cx.simulate_new_path_selection(|_| Some(path.clone()));
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| this.select_tab(first, window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    wait_for_file_work(handle, &view, cx, |this| {
        this.tab_for_path(&path) == Some(second)
    });
    cx.update_window(handle, |_, window, cx| {
        assert_eq!(view.read(cx).source, edited);
        assert!(view.read(cx).dirty());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "def value():\n    return 42\n"
        );
        window.render_frame(cx);
        window.click(("document-tab", second), cx);
        assert_eq!(view.read(cx).editor, second_editor);
        assert_eq!(view.read(cx).language.name(), "Python");
        assert!(!view.read(cx).dirty());
        window.render_frame(cx);
        assert!(window.find("find-in-file").visible());
        assert!(window.find("word-wrap").visible());
        view.update(cx, |this, cx| this.open_path(path.clone(), window, cx));
        assert_eq!(view.read(cx).tab_infos().len(), 2);
        window.press("cmd-z", cx);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        assert!(
            view.read(cx).source.is_empty(),
            "undo history survives a tab switch and Save As"
        );
        assert!(view.read(cx).dirty());
        window.render_frame(cx);
        window.press("cmd-w", cx);
    })
    .unwrap();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        assert_eq!(view.read(cx).tab_infos().len(), 2);
        window.press("cmd-w", cx);
    })
    .unwrap();
    cx.simulate_prompt_answer("Discard edits");
    cx.run_until_parked();
    cx.update_window(handle, |_, _, cx| {
        assert_eq!(view.read(cx).tab_infos().len(), 1);
        assert_eq!(view.read(cx).source, edited);
        assert!(view.read(cx).dirty());
    })
    .unwrap();
}

#[gpui_kit::test]
fn dragging_code_opens_a_nonmodal_inspection_popup(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx, 1100.);
    let source =
        "def pairs(xs):\n    for a in xs:\n        for b in xs:\n            consume(a, b)\n";
    let start = source.find("for b").unwrap();
    let end = source.trim_end().len();
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            this.open_document(
                source.into(),
                None,
                crate::rust::Language::Other(crate::dialect::Dialect::Python),
                window,
                cx,
            );
            this.pipeline_visible = false;
            this.output_visible = false;
            cx.notify();
        });
        window.render_frame(cx);
        let (from, to) = {
            let editor = view.read(cx).editor.read(cx);
            (
                editor.range_to_bounds(&(start..start)).unwrap().center(),
                editor.range_to_bounds(&(end..end)).unwrap().center(),
            )
        };
        view.update(cx, |this, cx| {
            this.select_line(2, window, cx);
            this.tick(window, cx);
        });
        std::thread::sleep(std::time::Duration::from_millis(380));
        view.update(cx, |this, cx| this.tick(window, cx));
        assert!(!view.read(cx).selection_inspection.visible);
        window.drag(from, to, cx);
        let selected = view.read(cx).editor.read(cx).selected_range();
        assert_eq!(selected, start..end);
        assert!(!view.read(cx).selection_inspection.visible);
    })
    .unwrap();
    wait_for_file_work(handle, &view, cx, |this| {
        this.selection_inspection.report.is_some()
    });
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let popup = window.find("selection-popup");
        assert!(popup.visible());
        assert!(popup.bounds().right() <= window.viewport_size().width);
        assert!(popup.bounds().bottom() <= window.viewport_size().height);
        assert!(window.find(("selection-finding", 0usize)).visible());
        let this = view.read(cx);
        let report = this.selection_inspection.report.as_ref().unwrap();
        assert_eq!(report.summary.as_ref().unwrap().complexity(), "O(n)");
        assert_eq!(report.function.as_ref().unwrap().complexity(), "O(n²)");
        assert_eq!(this.editor.read(cx).selected_range(), start..end);
        assert!(!this.dirty());
        let before = popup.bounds().origin;
        let handle = window.find("selection-drag-handle").bounds().center();
        let delta = point(
            if before.x > px(100.) {
                px(-70.)
            } else {
                px(70.)
            },
            px(0.),
        );
        window.drag(handle, handle + delta, cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("selection-popup").bounds().origin,
            before + delta
        );
        assert!(view.read(cx).selection_inspection.drag_offset.is_none());
        assert_eq!(view.read(cx).editor.read(cx).selected_range(), start..end);
        window.click("selection-function-tab", cx);
        assert!(view.read(cx).selection_inspection.view == super::SelectionView::Function);
        window.render_frame(cx);
        window.click("selection-machine-tab", cx);
        assert!(view.read(cx).selection_inspection.view == super::SelectionView::Machine);
        window.render_frame(cx);
        assert!(window.find("selection-machine-message").visible());
        window.click("close-selection-popup", cx);
        assert!(!view.read(cx).selection_inspection.visible);
        assert_eq!(view.read(cx).editor.read(cx).selected_range(), start..end);
        window.render_frame(cx);
        window.press("cmd-shift-i", cx);
        assert!(view.read(cx).selection_inspection.visible);
    })
    .unwrap();
    wait_for_file_work(handle, &view, cx, |this| {
        this.selection_inspection.report.is_some()
    });
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("escape", cx);
        assert!(!view.read(cx).selection_inspection.visible);
        view.update(cx, |this, cx| {
            this.editor.update(cx, |state, cx| {
                state.set_selected_range(start..end, cx);
                state.focus(window, cx);
            });
            this.inspect_selected_code(cx);
            this.new_file(window, cx);
        });
        assert!(!view.read(cx).selection_inspection.visible);
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| this.tick(window, cx));
        assert!(view.read(cx).selection_inspection.report.is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn stale_file_and_directory_results_cannot_replace_newer_work(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx, 1280.);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            let request = this.open_request;
            this.source.push_str("// newer edit");
            this.invalidate(cx);
            this.sender.send(Message::Opened(request, "/tmp/old.rs".into(), Ok("stale file".into()))).expect("file result");
            this.project_generation = 2;
            this.project = Some(crate::project::Project::new("/new-project".into()));
            this.sender.send(Message::DirectoryLoaded(1, "/old-project".into(), Ok(vec![]))).expect("directory result");
            this.tick(window, cx);
            assert!(this.source.ends_with("// newer edit"));
            assert!(this.path.is_none());
            let current_path = std::path::PathBuf::from("/tmp/current.mini");
            this.path = Some(current_path.clone());
            let pending_request = this.open_request;
            this.open_path(current_path.clone(), window, cx);
            this.sender.send(Message::Opened(pending_request, "/tmp/other.rs".into(), Ok("stale switch".into()))).expect("pending file switch");
            this.tick(window, cx);
            assert_eq!(this.path.as_ref(), Some(&current_path));
            assert!(this.source.ends_with("// newer edit"));
            let project = this.project.as_ref().expect("project");
            assert_eq!(project.root, std::path::Path::new("/new-project"));
            assert!(matches!(&project.rows[1].kind, crate::project::RowKind::Notice(text) if text == "Loading…"));
        });
    }).expect("stale results");
}

#[gpui_kit::test]
fn project_picker_uses_folders_and_preserves_current_document(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("project fixture");
    let (handle, view) = fixture(cx, 1280.);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            this.source.push_str("// unsaved");
            this.open_project(window, cx);
        });
    })
    .expect("project picker");
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories);
        assert!(!options.files);
        assert!(!options.multiple);
        Some(vec![dir.path().into()])
    });
    cx.run_until_parked();
    cx.update_window(handle, |_, _, cx| {
        let this = view.read(cx);
        assert_eq!(this.project.as_ref().expect("project").root, dir.path());
        assert!(this.explorer_visible);
        assert!(this.source.ends_with("// unsaved"));
        assert!(this.dirty());
    })
    .expect("opened project");
    assert!(
        !cx.has_pending_prompt(),
        "opening a folder retains the current file"
    );
}

#[gpui_kit::test]
fn explorer_layout_keeps_commands_visible_at_supported_window_sizes(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("project fixture");
    std::fs::write(dir.path().join("main.rs"), "fn main() {}").expect("source");
    for (width, height) in [(1000., 680.), (1280., 800.), (1440., 900.)] {
        let (handle, view) = fixture_size(cx, width, height);
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |this, _| show_project(this, dir.path()));
            window.render_frame(cx);
            let explorer = window.find("project-explorer");
            assert!(explorer.visible());
            assert!(explorer.bounds().size.width >= px(180.));
            for id in [
                "compile",
                "run",
                "inspector-toggle",
                "profile",
                "toggle-terminal",
                "open-project",
                "refresh-project",
            ] {
                let control = window.find(id);
                assert!(control.visible(), "{width}: {id}");
                assert!(
                    control.bounds().right() <= window.viewport_size().width,
                    "{width}: {id} offscreen"
                );
            }
            if width < 1420. {
                assert!(window.find("narrow-inspector").visible());
            }
            window.click("explorer-toggle", cx);
            assert!(!view.read(cx).explorer_visible);
            window.click("explorer-toggle", cx);
            assert!(view.read(cx).explorer_visible);
        })
        .expect("explorer layout");
    }
}

#[gpui_kit::test]
fn cycles_link_instructions_and_switch_views(cx: &mut TestAppContext) {
    for width in [1000., 1440.] {
        let (handle, view) = fixture(cx, width);
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |this, cx| this.jump_phase(Phase::Codegen, window, cx));
            window.render_frame(cx);
            assert!(window.find("cycle-scroll").visible());
            let (index, span) = view
                .read(cx)
                .state
                .items
                .values()
                .filter_map(|item| {
                    let ArtifactId::Assembly(index) = item.id else {
                        return None;
                    };
                    Some((index, item.span?))
                })
                .min_by_key(|(_, span)| span.start)
                .expect("mapped Mini instruction");
            window.click(("cost-inst", index), cx);
            assert_eq!(view.read(cx).selected, Some(ArtifactId::Assembly(index)));
            assert_eq!(view.read(cx).highlight.get_ranges(cx), vec![span.range()]);
            window.click("cost-order", cx);
            assert!(view.read(cx).cost_order);
            window.click("detail-main", cx);
            assert!(!view.read(cx).cycles_view);
            window.click("cycles", cx);
            assert!(view.read(cx).cycles_view);
        })
        .expect("cycles panel");
    }
}

#[gpui_kit::test]
fn project_analysis_navigates_to_saved_binding_and_rescans(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("demo.mini");
    std::fs::write(&path, "// test\nlet x = 1;\nprint(x);").unwrap();
    let (handle, view) = fixture(cx, 1000.);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, _| show_project(this, dir.path()));
        window.render_frame(cx);
        window.click("analyze-codebase", cx);
    })
    .unwrap();
    wait_for_file_work(handle, &view, cx, |this| this.analysis.report.is_some());
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(("scope-order", 0usize), cx);
        assert!(view.read(cx).analysis.by_bindings);
        assert!(!view.read(cx).analysis.sort_ascending);
        window.render_frame(cx);
        window.click(("scope-order", 0usize), cx);
        assert!(view.read(cx).analysis.sort_ascending);
        window.render_frame(cx);
        window.click(("finding", 0usize), cx);
    })
    .unwrap();
    wait_for_file_work(handle, &view, cx, |this| this.path.as_ref() == Some(&path));
    cx.update_window(handle, |_, window, cx| {
        assert!(!view.read(cx).analysis.visible);
        assert_eq!(view.read(cx).editor.read(cx).cursor(), 18);
        window.render_frame(cx);
        window.click("analyze-codebase", cx);
        std::fs::write(dir.path().join("extra.rs"), "fn extra() {}").unwrap();
        window.click("rescan", cx);
    })
    .unwrap();
    wait_for_file_work(handle, &view, cx, |this| {
        this.analysis.report.as_ref().is_some_and(|r| r.files == 2)
    });
    cx.update_window(handle, |_, _, cx| {
        assert!(view.read(cx).analysis.by_bindings);
        assert!(view.read(cx).analysis.sort_ascending);
    })
    .unwrap();
}

#[gpui_kit::test]
fn cargo_run_uses_saved_project_and_streams_output(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname='runner_fixture'\nversion='0.1.0'\nedition='2024'",
    )
    .unwrap();
    std::fs::write(root.join("sample.txt"), "from project").unwrap();
    std::fs::write(
        root.join("src/helper.rs"),
        "pub fn read() -> String { std::fs::read_to_string(\"sample.txt\").unwrap() }",
    )
    .unwrap();
    let path = root.join("src/main.rs");
    let source = r#"mod helper;
fn main() {
    assert_eq!(env!("CARGO_PKG_NAME"), "runner_fixture");
    println!("{}", helper::read());
}"#;
    std::fs::write(&path, source).unwrap();
    let (handle, view) = fixture(cx, 1280.);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            this.language = crate::rust::Language::Rust;
            this.set_project(root.into(), cx);
            show_project(this, root);
            assert_eq!(this.cargo_root(), Some(root));
            this.replace_source(source.into(), Some(path), window, cx);
            this.source.push(' ');
            this.run_program(cx);
            assert!(!this.running);
            assert!(this.status.contains("Save"));
            this.source.pop();
            let helper = root.join("src/helper.rs");
            this.replace_source(
                std::fs::read_to_string(&helper).unwrap(),
                Some(helper),
                window,
                cx,
            );
        });
        window.render_frame(cx);
        window.click("compile", cx);
        assert!(view.read(cx).compiling);
    })
    .unwrap();
    wait_for_file_work(handle, &view, cx, |this| !this.compiling);
    cx.update_window(handle, |_, window, cx| {
        let this = view.read(cx);
        assert!(
            this.report
                .as_ref()
                .is_some_and(|report| report.succeeded()),
            "{}",
            this.build_log
        );
        assert!(this.status.starts_with("Cargo build ready"));
        window.render_frame(cx);
        window.click("run", cx);
        assert!(view.read(cx).running);
    })
    .unwrap();
    wait_for_file_work(handle, &view, cx, |this| !this.running);
    cx.update_window(handle, |_, _, cx| {
        let this = view.read(cx);
        assert_eq!(this.stdout.trim(), "from project", "{}", this.stderr);
        assert_eq!(this.status, "Program exited with status 0");
    })
    .unwrap();
}

#[gpui_kit::test]
fn flame_graph_zooms_and_resets_in_narrow_window(cx: &mut TestAppContext) {
    use crate::profile::{Mode, Report, samples};
    let (handle, view) = fixture_size(cx, 1000., 680.);
    cx.update_window(handle,|_,window,cx|{
        window.render_frame(cx);
        window.click("profile",cx);
        assert!(view.read(cx).profiler.visible);
        view.update(cx,|this,cx|{
            this.profiler.result=Some(Ok(Report{
                mode:Mode::Cpu,target:"demo".into(),metrics:vec![("user".into(),"1.23 s".into())],
                graph:samples("Call graph:\n    20 Thread_1\n      20 main\n        15 work\n        5 print\n"),
                note:"Thread samples".into(), heap_history:vec![]
            }));
            cx.notify();
        });
        window.render_frame(cx);
        let large=window.find(("flame",3usize)).bounds().size.width;
        let small=window.find(("flame",4usize)).bounds().size.width;
        assert!((f32::from(large)-3.*f32::from(small)).abs()<3.);
        window.click(("flame",3usize),cx);
        assert_eq!(view.read(cx).profiler.focus,3);
        window.click("profile-parent",cx);
        assert_eq!(view.read(cx).profiler.focus,2);
        window.click("profile-reset",cx);
        assert_eq!(view.read(cx).profiler.focus,0);
        window.click("section-editor",cx);
        assert!(!view.read(cx).profiler.visible);
        assert_eq!(view.read(cx).active_section(), Section::Editor);
    }).unwrap();
}

#[gpui_kit::test]
fn activity_rail_switches_sections_cleanly(cx: &mut TestAppContext) {
    cx.update(crate::configure);
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: point(px(0.), px(0.)),
                    size: size(px(1280.), px(800.)),
                })),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| Workbench::new(window, cx)),
        )
        .expect("window")
    });
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).active_section(), Section::Editor);
        assert!(window.find("empty-editor").visible());

        window.click("section-compiler", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).active_section(), Section::Compiler);
        assert!(window.find("empty-compiler").visible());

        window.click("analyze-codebase", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).active_section(), Section::Analysis);
        assert!(window.find("analysis-empty-state").visible());

        window.click("profile", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).active_section(), Section::Profiler);
        assert!(!view.read(cx).analysis.visible);

        window.click("section-editor", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).active_section(), Section::Editor);
        assert!(!view.read(cx).profiler.visible);
        assert!(window.find("empty-editor").visible());
    })
    .expect("section switching");
}

#[gpui_kit::test]
fn mixed_project_language_filter_and_tree(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Cargo.toml"), "[workspace]").unwrap();
    std::fs::write(
        dir.path().join("a.py"),
        "import sys\ndef greet(n):\n    return n\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("b.ts"), "function f(x: number) {return x;}").unwrap();
    let (handle, view) = fixture(cx, 1000.);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, _| show_project(this, dir.path()));
        window.render_frame(cx);
        window.click("analyze-codebase", cx);
    })
    .unwrap();
    wait_for_file_work(handle, &view, cx, |this| this.analysis.report.is_some());
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("language-overview", cx);
        window.click(("language-row", 0usize), cx);
        assert_eq!(view.read(cx).analysis.language, Some("Python"));
        window.click("scope-links-toggle", cx);
        assert!(view.read(cx).analysis.links);
        window.click("open-scope", cx);
    })
    .unwrap();
    wait_for_file_work(handle, &view, cx, |this| {
        this.path
            .as_ref()
            .is_some_and(|path| path.ends_with("a.py"))
    });
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("compile", cx);
    })
    .unwrap();
    wait_for_file_work(handle, &view, cx, |this| {
        this.inspection.is_some() && !this.compiling
    });
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let this = view.read(cx);
        assert!(this.cargo_root().is_none());
        assert!(
            this.rust_output
                .read(cx)
                .value()
                .contains("function_definition")
        );
        assert!(window.find(("inspect-file", 1usize)).visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn integrated_terminal_runs_in_project_and_retains_session(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().expect("terminal project");
    let (handle, view) = fixture(cx, 1440.);
    let expected = format!(
        "REONIX_{}",
        directory.path().file_name().unwrap().to_string_lossy()
    );
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            show_project(this, directory.path());
            cx.notify();
        });
        window.render_frame(cx);
        window.press("ctrl-`", cx);
        window.render_frame(cx);
        let this = view.read(cx);
        assert_eq!(this.bottom, BottomTab::Terminal);
        assert!(this.output_visible);
        assert!(this.terminal.focus.is_focused(window));
        assert!(window.find("integrated-terminal").visible());
        let session = this.terminal.session.as_ref().expect("shell started");
        assert_eq!(session.directory, directory.path());
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
            "printf 'REONIX_%s\\n' \"${PWD##*/}\"".into(),
        ));
        window.press("cmd-v", cx);
        window.press("enter", cx);
    })
    .expect("open and type in terminal");
    let screen_contains = |this: &Workbench| {
        this.terminal.session.as_ref().is_some_and(|session| {
            session
                .screen()
                .cells
                .iter()
                .map(|entry| entry.cell.c)
                .collect::<String>()
                .contains(&expected)
        })
    };
    wait_for_file_work(handle, &view, cx, screen_contains);
    cx.update_window(handle, |_, window, cx| {
        assert!(view.read(cx).terminal.size.columns > 80);
        window.press("ctrl-`", cx);
        assert!(!view.read(cx).output_visible);
        window.press("ctrl-`", cx);
        assert!(view.read(cx).output_visible);
        assert!(screen_contains(view.read(cx)));
        assert!(view.read(cx).terminal.focus.is_focused(window));
        window.input("sh -c \"printf 'KEY_%s\\n' OK; exec sleep 15\"", cx);
        window.press("enter", cx);
    })
    .expect("toggle terminal without replacing the shell");
    let contains = |this: &Workbench, marker: &str| {
        this.terminal.session.as_ref().is_some_and(|session| {
            session
                .screen()
                .cells
                .iter()
                .map(|entry| entry.cell.c)
                .collect::<String>()
                .contains(marker)
        })
    };
    wait_for_file_work(handle, &view, cx, |this| contains(this, "KEY_OK"));
    cx.update_window(handle, |_, window, cx| {
        window.press("ctrl-c", cx);
        window.input("printf 'STOP_%s\\n' OK", cx);
        window.press("enter", cx);
    })
    .expect("interrupt foreground command and continue typing");
    wait_for_file_work(handle, &view, cx, |this| contains(this, "STOP_OK"));
}

#[gpui_kit::test]
fn settings_panel_applies_appearance_background_wrap_and_speed(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx, 1440.);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(!view.read(cx).settings_open);
        window.click("settings-open", cx);
        window.render_frame(cx);
        assert!(view.read(cx).settings_open);
        assert!(window.find("settings-dialog").visible());
        assert_eq!(view.read(cx).settings, AppSettings::default());

        assert!(cx.theme().is_dark());
        window.click(("setting-theme", 1usize), cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).settings.theme, ThemePreference::Light);
        assert!(!cx.theme().is_dark());
        assert_eq!(cx.theme().theme_name().as_ref(), "Reonix Light");

        window.click(("setting-theme", 2usize), cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).settings.theme, ThemePreference::Dark);
        assert!(cx.theme().is_dark());
        assert_eq!(cx.theme().theme_name().as_ref(), "Reonix Black");

        window.click(("setting-background", 1usize), cx);
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).settings.background,
            BackgroundPreference::Transparent
        );

        window.scroll(
            ("setting-theme", 0usize),
            ScrollDelta::Pixels(point(px(0.), px(-600.))),
            cx,
        );
        window.render_frame(cx);
        window.click(("setting-speed", 0usize), cx);
        assert_eq!(view.read(cx).settings.replay_speed, 1);
        assert_eq!(view.read(cx).speed, 1);

        window.click("setting-word-wrap", cx);
        assert!(!view.read(cx).settings.word_wrap);
        assert!(!view.read(cx).word_wrap);

        window.press("escape", cx);
        window.render_frame(cx);
        assert!(!view.read(cx).settings_open);
    })
    .expect("settings panel");
}

#[gpui_kit::test]
fn settings_update_open_and_new_tabs_and_reset_them(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("settings fixture");
    let path = dir.path().join("preferences/settings.json");
    let (handle, view) = fixture(cx, 1280.);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            this.settings_path = Some(path.clone());
            this.new_file(window, cx);
            this.new_file(window, cx);
            this.set_word_wrap_setting(false, window, cx);
            this.set_indent_width(2, cx);
            this.set_indent_with_tabs(true, cx);
            this.set_editor_font_size(17, cx);
            this.set_line_numbers(false, window, cx);
        });
        let second = view.read(cx).document_id;
        let first = view.read(cx).tabs.last().expect("first open file").id;
        assert!(view.read(cx).tabs.iter().all(|tab| !tab.word_wrap));
        window.render_frame(cx);
        window.press("tab", cx);
        assert_eq!(view.read(cx).editor.read(cx).value(), "\t");

        view.update(cx, |this, cx| this.select_tab(first, window, cx));
        window.render_frame(cx);
        window.press("tab", cx);
        assert_eq!(view.read(cx).editor.read(cx).value(), "\t");

        let saved = AppSettings::load_from(&path).expect("saved preferences");
        assert_eq!(saved.editor_font_size, 17);
        assert_eq!(saved.indent_width, 2);
        assert!(saved.indent_with_tabs && !saved.line_numbers && !saved.word_wrap);

        view.update(cx, |this, cx| this.reset_settings(window, cx));
        assert_eq!(view.read(cx).settings, AppSettings::default());
        assert!(view.read(cx).word_wrap);
        assert!(view.read(cx).tabs.iter().all(|tab| tab.word_wrap));
        view.update(cx, |this, cx| {
            this.select_tab(second, window, cx);
            this.editor
                .update(cx, |editor, cx| editor.set_value("", window, cx));
        });
        window.render_frame(cx);
        window.press("tab", cx);
        assert_eq!(view.read(cx).editor.read(cx).value(), "    ");
        assert_eq!(AppSettings::load_from(&path), Some(AppSettings::default()));

        view.update(cx, |this, cx| this.new_file(window, cx));
        window.render_frame(cx);
        window.press("tab", cx);
        assert_eq!(view.read(cx).editor.read(cx).value(), "    ");
    })
    .expect("settings across document tabs");
}

#[gpui_kit::test]
fn transparent_editor_surfaces_restore_when_returning_to_opaque(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx, 1280.);
    cx.update_window(handle, |_, window, cx| {
        let original_dark = cx.theme().is_dark();
        let original_gutter = cx.theme().highlight_theme.style.editor_gutter_background;
        let original_line = cx.theme().highlight_theme.style.editor_active_line;
        view.update(cx, |this, cx| {
            this.set_background_preference(BackgroundPreference::Transparent, window, cx);
            this.set_background_opacity(55, cx);
        });
        let gutter = cx
            .theme()
            .highlight_theme
            .style
            .editor_gutter_background
            .expect("translucent gutter");
        assert!((gutter.a - 0.55).abs() < 0.001);
        view.update(cx, |this, cx| {
            this.set_theme_preference(
                if original_dark {
                    ThemePreference::Light
                } else {
                    ThemePreference::Dark
                },
                window,
                cx,
            );
        });
        assert!(
            (cx.theme()
                .highlight_theme
                .style
                .editor_gutter_background
                .expect("gutter after changing theme")
                .a
                - 0.55)
                .abs()
                < 0.001
        );
        view.update(cx, |this, cx| {
            this.set_theme_preference(
                if original_dark {
                    ThemePreference::Dark
                } else {
                    ThemePreference::Light
                },
                window,
                cx,
            );
            this.set_background_preference(BackgroundPreference::Opaque, window, cx);
        });
        assert_eq!(
            cx.theme().highlight_theme.style.editor_gutter_background,
            original_gutter
        );
        assert_eq!(
            cx.theme().highlight_theme.style.editor_active_line,
            original_line
        );
    })
    .expect("editor surface appearance");
}

#[gpui_kit::test]
fn settings_shortcut_traps_focus_and_restores_editor(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx, 1280.);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let previous_focus = window.focused(cx);
        window.press("cmd-,", cx);
        window.render_frame(cx);
        assert!(view.read(cx).settings_open);
        window.press("tab", cx);
        window.render_frame(cx);
        assert!(view.read(cx).settings_focus.contains_focused(window, cx));
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(!view.read(cx).settings_open);
        assert_eq!(window.focused(cx), previous_focus);
    })
    .expect("settings keyboard focus");
}

#[gpui_kit::test]
fn settings_remain_usable_at_minimum_window_size(cx: &mut TestAppContext) {
    let (handle, view) = fixture_size(cx, 1000., 680.);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("cmd-,", cx);
        window.render_frame(cx);
        let dialog = window.find("settings-dialog");
        assert!(dialog.visible());
        assert!(dialog.bounds().right() <= window.viewport_size().width);
        assert!(dialog.bounds().bottom() <= window.viewport_size().height);
        assert!(window.find(("setting-theme", 0usize)).visible());
        assert!(window.find("settings-done").visible());
        window.scroll(
            ("setting-theme", 0usize),
            ScrollDelta::Pixels(point(px(0.), px(-900.))),
            cx,
        );
        assert!(window.find(("setting-speed", 3usize)).visible());
        window.click(("setting-speed", 3usize), cx);
        assert_eq!(view.read(cx).settings.replay_speed, 8);
        window.click("settings-done", cx);
        assert!(!view.read(cx).settings_open);
    })
    .expect("settings at minimum window size");
}

#[gpui_kit::test]
fn saved_settings_apply_to_startup_and_new_documents(cx: &mut TestAppContext) {
    let settings = AppSettings {
        theme: ThemePreference::Dark,
        word_wrap: false,
        indent_width: 2,
        replay_speed: 8,
        show_project_on_startup: false,
        ..AppSettings::default()
    };
    cx.update(crate::configure);
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| Workbench::with_settings(window, cx, settings.clone()))
        })
        .expect("startup window")
    });
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).settings, settings);
        assert!(!view.read(cx).explorer_visible);
        assert!(!view.read(cx).word_wrap);
        assert_eq!(view.read(cx).speed, 8);
        assert!(cx.theme().is_dark());
        window.press("cmd-n", cx);
        window.render_frame(cx);
        assert!(view.read(cx).document_open);
        assert!(!view.read(cx).word_wrap);
        window.press("tab", cx);
        assert_eq!(view.read(cx).editor.read(cx).value(), "  ");
    })
    .expect("preferences at startup");
}

#[gpui_kit::test]
fn settings_report_save_errors_and_recover(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("settings fixture");
    let blocker = dir.path().join("not-a-directory");
    std::fs::write(&blocker, "file").expect("save failure fixture");
    let destination = dir.path().join("settings.json");
    let (handle, view) = fixture(cx, 1280.);
    cx.update_window(handle, |_, _, cx| {
        view.update(cx, |this, cx| {
            this.settings_path = Some(blocker.join("settings.json"));
            this.set_editor_font_size(15, cx);
        });
        assert!(view.read(cx).settings_save_error.is_some());
        assert!(view.read(cx).status.contains("Could not save settings"));
        view.update(cx, |this, cx| {
            this.settings_path = Some(destination.clone());
            this.set_editor_font_size(16, cx);
        });
        assert!(view.read(cx).settings_save_error.is_none());
        assert_eq!(
            AppSettings::load_from(&destination)
                .expect("saved after recovery")
                .editor_font_size,
            16
        );
    })
    .expect("report and recover from save failure");
}

#[gpui_kit::test]
fn lab_runs_and_reopens_persistent_benchmark_at_compact_width(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("lab storage");
    let mut recipe = crate::lab::Recipe {
        directory: dir.path().to_owned(),
        command: vec!["/bin/echo".into(), "42".into()],
        expected_stdout: Some("42\n".into()),
        runs: 3,
        warmups: 1,
        ..Default::default()
    };
    recipe.performance.max_median_ms = Some(1000.);
    recipe.performance.operations_per_launch = Some(10);
    let (handle, view) = fixture_size(cx, 1000., 680.);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, _| {
            this.lab.root_override = Some(dir.path().join("history"))
        });
        window.render_frame(cx);
        window.click("performance-lab-section", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).active_section(), Section::Lab);
        assert!(window.find("performance-lab").visible());
        view.update(cx, |this, cx| {
            this.lab.editor.update(cx, |editor, cx| {
                editor.set_value(serde_json::to_string_pretty(&recipe).unwrap(), window, cx)
            });
            this.start_lab(super::LabAction::Benchmark, cx);
        });
    })
    .unwrap();
    wait_for_file_work(handle, &view, cx, |this| this.lab.active.is_none());
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            assert!(this.lab.error.is_none(), "{:?}", this.lab.error);
            assert!(matches!(
                this.lab.result,
                Some(super::LabResult::Benchmark(_))
            ));
            assert_eq!(this.lab.history.len(), 1);
            this.lab_pin_baseline(cx);
            let directory = this.lab.directory.clone().unwrap();
            this.lab_load_result(directory, cx);
            assert!(this.lab.baseline.is_some());
        });
        window.render_frame(cx);
        assert!(window.find("lab-benchmark-results").visible());
        assert!(window.find("lab-budgets").visible());
        assert!(window.find("lab-benchmark-results").bounds().size.height > px(200.));
        assert!(window.find("lab-benchmark-results").bounds().size.width > px(250.));
        window.click("section-editor", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).active_section(), Section::Editor);
    })
    .unwrap();
}

#[gpui_kit::test]
fn editor_scoped_tests_open_lab_and_restore_test_report(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("work.rs");
    let source = "#[test] fn chosen() {}\n#[test] fn chosen_other() { panic!(\"unselected\"); }\n";
    std::fs::write(&file, source).unwrap();
    let (handle, view) = fixture_size(cx, 1000., 680.);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            this.lab.root_override = Some(dir.path().join("history"));
            this.open_document(
                source.into(),
                Some(file.clone()),
                crate::rust::Language::Rust,
                window,
                cx,
            );
            this.show_section(Section::Editor, window, cx);
            let start = source.find("chosen()").unwrap();
            this.editor.update(cx, |editor, cx| {
                editor.set_selected_range(start..start + 6, cx)
            });
        });
        window.render_frame(cx);
        assert!(window.find("test-scope").visible());
        view.update(cx, |this, cx| {
            this.lab_use_scope(crate::lab::SourceScope::Selection, window, cx);
            assert_eq!(this.active_section(), Section::Lab);
            let recipe = crate::lab::Recipe::parse(&this.lab.editor.read(cx).value()).unwrap();
            assert_eq!(
                recipe.rust_tests.unwrap().functions.unwrap(),
                vec!["chosen"]
            );
            this.start_lab(super::LabAction::Test, cx);
        });
    })
    .unwrap();
    wait_for_file_work(handle, &view, cx, |this| this.lab.active.is_none());
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            assert!(this.lab.error.is_none(), "{:?}", this.lab.error);
            let Some(super::LabResult::Tests(report)) = &this.lab.result else {
                panic!("missing test report")
            };
            assert!(report.passed());
            assert!(report.runs[0].stdout.contains("test chosen ... ok"));
            assert_eq!(this.lab.history.len(), 1);
            this.lab_load_result(this.lab.directory.clone().unwrap(), cx);
        });
        window.render_frame(cx);
        assert!(window.find("lab-test-results").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn file_graph_navigates_both_directions_and_opens_editor(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.rs"), "mod helpers;").unwrap();
    std::fs::write(dir.path().join("helpers.rs"), "pub fn work(){}").unwrap();
    let (handle, view) = fixture(cx, 1100.);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, _| show_project(this, dir.path()));
        window.render_frame(cx);
        window.click("section-graph", cx);
        window.render_frame(cx);
        assert!(!view.read(cx).analysis.running);
        view.update(cx, |this, cx| {
            this.set_project(dir.path().into(), cx);
            assert!(!this.analysis.running);
            this.refresh_project(cx);
            assert!(!this.analysis.running);
            assert!(this.analysis.report.is_none());
        });
        window.render_frame(cx);
        window.click("rescan", cx);
    })
    .unwrap();
    wait_for_file_work(handle, &view, cx, |this| this.analysis.report.is_some());
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).analysis.percent, 100);
        assert_eq!(view.read(cx).active_section(), Section::Graph);
        window.click(("graph-file", 1usize), cx);
        window.render_frame(cx);
        window.click(("Uses", 0usize), cx);
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).analysis.graph_focus.as_deref(),
            Some(std::path::Path::new("helpers.rs"))
        );
        window.click(("Used by", 0usize), cx);
        window.render_frame(cx);
        window.click("graph-open", cx);
    })
    .unwrap();
    wait_for_file_work(handle, &view, cx, |this| {
        this.path == Some(dir.path().join("main.rs"))
    });
    cx.update_window(handle, |_, _, cx| {
        assert_eq!(view.read(cx).active_section(), Section::Editor)
    })
    .unwrap();
}

#[gpui_kit::test]
fn allocation_paths_expand_in_narrow_profiler(cx: &mut TestAppContext) {
    use crate::profile::{Mode, Report, samples};
    let (handle, view) = fixture_size(cx, 1000., 680.);
    cx.update_window(handle, |_,window,cx|{
        window.render_frame(cx);
        window.click("profile",cx);
        view.update(cx,|this,cx|{
            this.profiler.result=Some(Ok(Report{
                mode:Mode::Heap,target:"demo".into(),metrics:vec![("V8 sampled heap".into(),"20 B".into())],
                graph:samples("Call graph:\n    20 Thread_1\n      20 main\n        15 work\n        5 print\n"),
                note:"V8".into(), heap_history:vec![]
            }));
            cx.notify();
        });
        window.render_frame(cx);
        window.click(("allocation-site",3usize),cx);
        assert_eq!(view.read(cx).profiler.allocations.selected,Some(3));
        window.render_frame(cx);
        window.click(("allocation-site",3usize),cx);
        assert_eq!(view.read(cx).profiler.allocations.selected,None);
    }).unwrap();
}

#[gpui_kit::test]
fn file_graph_aligns_incoming_cards_with_different_name_lengths(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a.rs", "longer_module_name.rs"] {
        std::fs::write(dir.path().join(name), "fn run() { work(); }").unwrap();
    }
    std::fs::write(dir.path().join("helpers.rs"), "pub fn work(){}").unwrap();
    let (handle, view) = fixture(cx, 1400.);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, _| show_project(this, dir.path()));
        window.render_frame(cx);
        window.click("section-graph", cx);
        window.render_frame(cx);
        window.click("rescan", cx);
    })
    .unwrap();
    wait_for_file_work(handle, &view, cx, |this| this.analysis.report.is_some());
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let short = window.find(("Used by", 0usize)).bounds();
        let long = window.find(("Used by", 1usize)).bounds();
        assert_eq!(short.right(), long.right());
    })
    .unwrap();
}

#[gpui_kit::test]
fn toolbar_project_scripts_respect_saved_state_and_compiler_view(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("app.js");
    let manifest = root.join("package.json");
    std::fs::write(&path, "").unwrap();
    std::fs::write(
        &manifest,
        r#"{"scripts":{"build":"echo built","dev":"echo ready","test":"echo ok"}}"#,
    )
    .unwrap();
    let (handle, view) = fixture(cx, 1280.);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            this.set_project(root.into(), cx);
            this.replace_source(String::new(), Some(path), window, cx);
            this.show_section(Section::Editor, window, cx);
            let actions = this.toolbar_tasks();
            assert_eq!(actions.run.unwrap().label, "npm Dev");
            assert_eq!(actions.test.unwrap().label, "npm Test");
            this.source.push(' ');
            this.start_compile(cx);
            assert!(!this.running && this.status.contains("Save"));
            this.source.pop();
            this.show_section(Section::Compiler, window, cx);
            assert!(this.toolbar_tasks().build.is_none());
            assert!(this.toolbar_tasks().run.is_none());
            this.show_section(Section::Editor, window, cx);
            std::fs::write(&manifest, "{}").unwrap();
            this.refresh_project(cx);
            assert!(this.toolbar_tasks().build.is_none());
        });
        window.render_frame(cx);
    })
    .unwrap();
}
