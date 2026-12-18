mod analysis;
mod app;
mod diagram;
mod dialect;
mod external;
mod native;
mod profile;
mod project;
mod rust;
mod rust_pipeline;
mod ui;

use gpui_kit::assets::Assets;
use gpui_kit::component::{Theme, TitleBar};
use gpui_kit::{
    App, AppContext, Bounds, KeyBinding, Menu, MenuItem, TitlebarOptions, WindowBounds,
    WindowOptions, point, px, size,
};

use app::Workbench;

fn main() {
    let startup_size = std::env::args()
        .find_map(|argument| {
            let (width, height) = argument.strip_prefix("--window-size=")?.split_once('x')?;
            let (width, height) = (width.parse::<u32>().ok()?, height.parse::<u32>().ok()?);
            Some(size(
                px(width.clamp(1000, 3840) as f32),
                px(height.clamp(680, 2160) as f32),
            ))
        })
        .unwrap_or_else(|| size(px(1440.), px(900.)));
    gpui_kit::application().with_assets(Assets).run(move |cx| {
        configure(cx);
        cx.activate(true);
        let bounds = Bounds::centered(None, startup_size, cx);
        let (handle, view) = gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(1000.), px(680.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("RustPiler".into()),
                    // Center the native window controls in the 52px toolbar.
                    traffic_light_position: Some(point(px(12.), px(18.))),
                    ..TitleBar::title_bar_options()
                }),
                ..TitleBar::window_options()
            },
            cx,
            |window, cx| {
                Theme::sync_system_appearance(Some(window), cx);
                window
                    .observe_window_appearance(|window, cx| {
                        Theme::sync_system_appearance(Some(window), cx)
                    })
                    .detach();
                cx.new(|cx| Workbench::new(window, cx))
            },
        )
        .expect("opening RustPiler window");
        let view = view.downgrade();
        cx.on_action(move |_: &app::Quit, cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = view.update(cx, |this, cx| this.close(window, cx));
            });
        });
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
    });
}

fn configure(cx: &mut App) {
    gpui_kit::init(cx);
    use gpui_kit::component::input::{
        AutoClosingPair, SyntaxContext, language_config::LanguageConfig, set_language_config,
    };
    set_language_config(
        "rust",
        LanguageConfig::default().auto_closing_pairs(
            [("{", "}"), ("[", "]"), ("(", ")"), ("\"", "\"")]
                .into_iter()
                .map(|(open, close)| {
                    AutoClosingPair::new(open, close)
                        .not_in([SyntaxContext::String, SyntaxContext::Comment])
                }),
        ),
        cx,
    );
    cx.bind_keys([
        KeyBinding::new("cmd-b", app::Compile, Some("RustPiler")),
        KeyBinding::new("cmd-r", app::Run, Some("RustPiler")),
        KeyBinding::new("cmd-.", app::Stop, Some("RustPiler")),
        KeyBinding::new("f10", app::NextStep, Some("RustPiler")),
        KeyBinding::new("shift-f10", app::PreviousStep, Some("RustPiler")),
        KeyBinding::new("f5", app::TogglePlayback, Some("RustPiler")),
        KeyBinding::new("alt-right", app::NextPhase, Some("CompilerGraph")),
        KeyBinding::new("alt-left", app::PreviousPhase, Some("CompilerGraph")),
        KeyBinding::new("space", app::TogglePlayback, Some("CompilerGraph")),
        KeyBinding::new("cmd-o", app::Open, Some("RustPiler")),
        KeyBinding::new("cmd-shift-o", app::OpenProject, Some("RustPiler")),
        KeyBinding::new("cmd-shift-e", app::ToggleExplorer, Some("RustPiler")),
        KeyBinding::new("up", app::ExplorerPrevious, Some("ProjectExplorer")),
        KeyBinding::new("down", app::ExplorerNext, Some("ProjectExplorer")),
        KeyBinding::new("left", app::ExplorerCollapse, Some("ProjectExplorer")),
        KeyBinding::new("right", app::ExplorerExpand, Some("ProjectExplorer")),
        KeyBinding::new("enter", app::ExplorerOpen, Some("ProjectExplorer")),
        KeyBinding::new("space", app::ExplorerOpen, Some("ProjectExplorer")),
        KeyBinding::new("cmd-n", app::NewRust, Some("RustPiler")),
        KeyBinding::new("cmd-shift-f", app::Format, Some("RustPiler")),
        KeyBinding::new("cmd-shift-f", app::Format, Some("Input && mode == editor")),
        KeyBinding::new("cmd-s", app::Save, Some("RustPiler")),
        KeyBinding::new("cmd-shift-s", app::SaveAs, Some("RustPiler")),
        KeyBinding::new("cmd-i", app::ToggleInspector, Some("RustPiler")),
        KeyBinding::new("cmd-q", app::Quit, None),
        KeyBinding::new("up", app::SelectPrevious, Some("CompilerGraph")),
        KeyBinding::new("down", app::SelectNext, Some("CompilerGraph")),
        KeyBinding::new("enter", app::FocusSelection, Some("CompilerGraph")),
    ]);
    cx.set_menus([
        Menu::new("RustPiler").items([MenuItem::action("Quit RustPiler", app::Quit)]),
        Menu::new("File").items([
            MenuItem::action("New Rust file", app::NewRust),
            MenuItem::action("Open…", app::Open),
            MenuItem::action("Open Project…", app::OpenProject),
            MenuItem::action("Save", app::Save),
            MenuItem::action("Save As…", app::SaveAs),
        ]),
        Menu::new("Compiler").items([
            MenuItem::action("Format Rust source", app::Format),
            MenuItem::action("Compile", app::Compile),
            MenuItem::action("Run", app::Run),
            MenuItem::action("Stop", app::Stop),
            MenuItem::separator(),
            MenuItem::action("Replay / Pause", app::TogglePlayback),
            MenuItem::action("Next operation", app::NextStep),
            MenuItem::action("Previous operation", app::PreviousStep),
        ]),
        Menu::new("View").items([
            MenuItem::action("Toggle project explorer", app::ToggleExplorer),
            MenuItem::action("Refresh project files", app::RefreshProject),
            MenuItem::action("Toggle inspector", app::ToggleInspector),
            MenuItem::action("Switch appearance", app::ToggleTheme),
        ]),
    ]);
}
