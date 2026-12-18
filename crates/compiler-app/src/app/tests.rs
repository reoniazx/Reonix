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
        view.update(cx, |this, cx| this.jump_phase(Phase::Codegen, window, cx));
        window.render_frame(cx);
        assert!(window.find(("source-cost", 1usize)).visible());
        window.click(("rust-view", 0usize), cx);
        assert!(!view.read(cx).cycles_view);
        window.click("cycles", cx);
        assert!(view.read(cx).cycles_view);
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
            assert_eq!(this.editor.read(cx).language_name().as_ref(), "text");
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
fn switching_files_preserves_unsaved_edits_on_cancel_or_read_failure(cx: &mut TestAppContext) {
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
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            assert!(this.source.ends_with("// keep this edit"));
            assert!(this.dirty());
            assert!(this.path.is_none());
            this.open_path(missing.clone(), window, cx);
        });
    })
    .expect("retry file switch");
    cx.simulate_prompt_answer("Discard edits");
    cx.run_until_parked();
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
        });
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
                note:"Thread samples".into()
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
        window.click("exit-profile",cx);
        assert!(!view.read(cx).profiler.visible);
    }).unwrap();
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
