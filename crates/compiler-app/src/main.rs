mod agent;
mod analysis;
mod app;
mod diagram;
mod dialect;
mod external;
mod lab;
mod native;
mod profile;
mod project;
mod rust;
mod rust_pipeline;
mod terminal;
mod theme;
mod ui;

use gpui_kit::assets::AllAssets;
use gpui_kit::component::{Theme, ThemeMode, TitleBar};
use gpui_kit::{
    App, AppContext, Bounds, KeyBinding, Menu, MenuItem, Styled, TitlebarOptions, WindowBounds,
    WindowOptions, point, px, size, transparent_black,
};

use app::{AppSettings, ThemePreference, Workbench};

fn main() {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    if arguments.first().is_some_and(|a| a == "advanced") {
        let result = std::process::Command::new("python3")
            .args(["-I", "-c", include_str!("../../../scripts/advanced.py")])
            .args(&arguments[1..])
            .status();
        match result {
            Ok(status) => std::process::exit(status.code().unwrap_or(1)),
            Err(e) => {
                eprintln!("Cannot start python3: {e}");
                std::process::exit(1);
            }
        }
    }
    let headless = match arguments.first().map(String::as_str) {
        Some("--mcp") => Some(agent::serve_mcp()),
        None => None,
        Some(arg) if arg.starts_with("--window-size=") || arg.starts_with("-psn_") => None,
        Some(_) => Some(agent::dispatch(arguments)),
    };
    if let Some(result) = headless {
        if let Err(error) = result {
            eprintln!("Reonix agent: {error:#}");
            std::process::exit(1);
        }
        return;
    }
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
    let settings = AppSettings::load();
    gpui_kit::application()
        .with_assets(AllAssets)
        .run(move |cx| {
            configure(cx);
            cx.activate(true);
            let bounds = Bounds::centered(None, startup_size, cx);
            let mut workbench = None;
            let handle = cx
                .open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        window_min_size: Some(size(px(1000.), px(680.))),
                        titlebar: Some(TitlebarOptions {
                            title: Some("Reonix".into()),
                            // Center the native window controls in the 52px toolbar.
                            traffic_light_position: Some(point(px(12.), px(18.))),
                            ..TitleBar::title_bar_options()
                        }),
                        window_background: settings.background.into(),
                        ..TitleBar::window_options()
                    },
                    |window, cx| {
                        match settings.theme {
                            ThemePreference::System => {
                                Theme::sync_system_appearance(Some(window), cx)
                            }
                            ThemePreference::Light => {
                                Theme::change(ThemeMode::Light, Some(window), cx)
                            }
                            ThemePreference::Dark => {
                                Theme::change(ThemeMode::Dark, Some(window), cx)
                            }
                        }
                        let view =
                            cx.new(|cx| Workbench::with_settings(window, cx, settings.clone()));
                        workbench = Some(view.clone());
                        // The component root otherwise paints an opaque theme background
                        // underneath the workbench, hiding transparent window surfaces.
                        cx.new(|cx| {
                            gpui_kit::base::Root::new(view, window, cx).bg(transparent_black())
                        })
                    },
                )
                .expect("opening Reonix window");
            let view = workbench.expect("window created its workbench").downgrade();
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
    theme::install(cx);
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
        KeyBinding::new("cmd-b", app::Compile, Some("Reonix")),
        KeyBinding::new("cmd-r", app::Run, Some("Reonix")),
        KeyBinding::new("cmd-.", app::Stop, Some("Reonix")),
        KeyBinding::new("f10", app::NextStep, Some("Reonix && !Terminal")),
        KeyBinding::new("shift-f10", app::PreviousStep, Some("Reonix && !Terminal")),
        KeyBinding::new("f5", app::TogglePlayback, Some("Reonix && !Terminal")),
        KeyBinding::new("alt-right", app::NextPhase, Some("CompilerGraph")),
        KeyBinding::new("alt-left", app::PreviousPhase, Some("CompilerGraph")),
        KeyBinding::new("space", app::TogglePlayback, Some("CompilerGraph")),
        KeyBinding::new("cmd-o", app::Open, Some("Reonix")),
        KeyBinding::new("cmd-shift-o", app::OpenProject, Some("Reonix")),
        KeyBinding::new("cmd-shift-e", app::ToggleExplorer, Some("Reonix")),
        KeyBinding::new("up", app::ExplorerPrevious, Some("ProjectExplorer")),
        KeyBinding::new("down", app::ExplorerNext, Some("ProjectExplorer")),
        KeyBinding::new("left", app::ExplorerCollapse, Some("ProjectExplorer")),
        KeyBinding::new("right", app::ExplorerExpand, Some("ProjectExplorer")),
        KeyBinding::new("enter", app::ExplorerOpen, Some("ProjectExplorer")),
        KeyBinding::new("space", app::ExplorerOpen, Some("ProjectExplorer")),
        KeyBinding::new("cmd-n", app::NewFile, Some("Reonix")),
        KeyBinding::new("cmd-w", app::CloseTab, Some("Reonix")),
        KeyBinding::new("ctrl-tab", app::NextTab, Some("Reonix && !Terminal")),
        KeyBinding::new(
            "ctrl-shift-tab",
            app::PreviousTab,
            Some("Reonix && !Terminal"),
        ),
        KeyBinding::new("cmd-shift-b", app::TogglePipeline, Some("Reonix")),
        KeyBinding::new("cmd-shift-l", app::ShowLab, Some("Reonix")),
        KeyBinding::new("cmd-j", app::ToggleOutput, Some("Reonix")),
        KeyBinding::new("ctrl-`", app::ToggleTerminal, Some("Reonix")),
        KeyBinding::new("cmd-shift-f", app::Format, Some("Reonix")),
        KeyBinding::new("cmd-shift-f", app::Format, Some("Input && mode == editor")),
        KeyBinding::new("cmd-s", app::Save, Some("Reonix")),
        KeyBinding::new("cmd-shift-s", app::SaveAs, Some("Reonix")),
        KeyBinding::new("cmd-i", app::ToggleInspector, Some("Reonix")),
        KeyBinding::new("cmd-,", app::OpenSettings, Some("Reonix")),
        KeyBinding::new("cmd-shift-i", app::InspectSelection, Some("Reonix")),
        KeyBinding::new("cmd-q", app::Quit, None),
        KeyBinding::new("up", app::SelectPrevious, Some("CompilerGraph")),
        KeyBinding::new("down", app::SelectNext, Some("CompilerGraph")),
        KeyBinding::new("enter", app::FocusSelection, Some("CompilerGraph")),
    ]);
    cx.set_menus([
        Menu::new("Reonix").items([
            MenuItem::action("Settings…", app::OpenSettings),
            MenuItem::separator(),
            MenuItem::action("Quit Reonix", app::Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("New File", app::NewFile),
            MenuItem::action("New Rust file", app::NewRust),
            MenuItem::action("Open…", app::Open),
            MenuItem::action("Open Project…", app::OpenProject),
            MenuItem::action("Save", app::Save),
            MenuItem::action("Save As…", app::SaveAs),
            MenuItem::action("Close Tab", app::CloseTab),
        ]),
        Menu::new("Compiler").items([
            MenuItem::action("Inspect selected code", app::InspectSelection),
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
            MenuItem::action("Editor", app::ShowEditor),
            MenuItem::action("Compiler", app::ShowCompiler),
            MenuItem::action("Codebase Analysis", app::ShowAnalysis),
            MenuItem::action("Runtime Profiler", app::ShowProfiler),
            MenuItem::action("Performance Lab", app::ShowLab),
            MenuItem::separator(),
            MenuItem::action("Toggle Project Explorer", app::ToggleExplorer),
            MenuItem::action("Refresh Project Files", app::RefreshProject),
            MenuItem::action("Toggle Output Panel", app::ToggleOutput),
            MenuItem::action("Toggle Terminal", app::ToggleTerminal),
            MenuItem::action("Toggle Inspector", app::ToggleInspector),
            MenuItem::separator(),
            MenuItem::action("Next Tab", app::NextTab),
            MenuItem::action("Previous Tab", app::PreviousTab),
            MenuItem::action("Switch Appearance", app::ToggleTheme),
        ]),
    ]);
}
