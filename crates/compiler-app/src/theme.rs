//! Shared workbench colors for the application chrome, editors, and terminal.
use gpui_kit::App;
use gpui_kit::component::{Theme, ThemeConfig, ThemeMode};
use serde_json::json;
use std::rc::Rc;

#[derive(Clone, Copy)]
pub struct Colors {
    pub background: u32,
    pub panel: u32,
    pub canvas: u32,
    pub line: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub success: u32,
    pub warning: u32,
    pub error: u32,
    pub secondary: u32,
}

impl Colors {
    pub const fn new(dark: bool) -> Self {
        if dark {
            Self {
                background: 0x101010,
                panel: 0x161616,
                canvas: 0x080808,
                line: 0x333333,
                text: 0xf5f5f5,
                muted: 0xa3a3a3,
                accent: 0xff646d,
                success: 0xe2e2e2,
                warning: 0xd5a0a2,
                error: 0xff9299,
                secondary: 0xbdbdbd,
            }
        } else {
            Self {
                background: 0xf2f2f2,
                panel: 0xffffff,
                canvas: 0xf8f8f8,
                line: 0xd4d4d4,
                text: 0x171717,
                muted: 0x626262,
                accent: 0xb92130,
                success: 0x414141,
                warning: 0x965156,
                error: 0xa31929,
                secondary: 0x6b6b6b,
            }
        }
    }
}

fn hex(color: u32) -> String {
    format!("#{color:06x}")
}

fn config(dark: bool) -> Rc<ThemeConfig> {
    let p = Colors::new(dark);
    let surface = hex(p.panel);
    let text = hex(p.text);
    let muted = hex(p.muted);
    let accent = hex(p.accent);
    let success = hex(p.success);
    let warning = hex(p.warning);
    let error = hex(p.error);
    let secondary = hex(p.secondary);
    let selection = if dark { "#65262c" } else { "#f4cbd0" };
    let active_line = if dark { "#202020" } else { "#ededed" };
    let control = if dark { "#c62636" } else { "#b92130" };
    let colors: std::collections::BTreeMap<_, _> = [
        ("background", hex(p.background)),
        ("foreground", text.to_owned()),
        ("border", hex(p.line)),
        ("muted.foreground", muted.to_owned()),
        ("popover.background", surface.to_owned()),
        ("popover.foreground", text.to_owned()),
        ("caret", accent.to_owned()),
        ("ring", accent.to_owned()),
        ("selection.background", selection.to_owned()),
        ("drag_border", accent.to_owned()),
        ("drop_target.background", format!("{accent}26")),
        ("list.active.background", selection.to_owned()),
        ("list.active.border", accent.to_owned()),
        ("table.active.background", selection.to_owned()),
        ("table.active.border", accent.to_owned()),
        ("link.foreground", accent.to_owned()),
        ("link.active.foreground", accent.to_owned()),
        ("link.hover.foreground", error.to_owned()),
        ("primary.background", control.to_owned()),
        ("primary.foreground", "#ffffff".to_owned()),
        ("primary.hover.background", "#a81e2d".to_owned()),
        ("primary.active.background", "#951a27".to_owned()),
        ("progress_bar.background", accent.to_owned()),
        ("slider.bar.background", accent.to_owned()),
        ("danger.background", control.to_owned()),
        ("danger.foreground", "#ffffff".to_owned()),
        ("success.background", success.to_owned()),
        ("success.foreground", surface.to_owned()),
        ("info.background", secondary.to_owned()),
        ("info.foreground", surface.to_owned()),
        ("warning.background", warning.to_owned()),
        ("warning.foreground", surface.to_owned()),
        ("base.red", error.to_owned()),
        ("base.green", success.to_owned()),
        ("base.blue", accent.to_owned()),
        ("base.yellow", warning.to_owned()),
        ("base.magenta", secondary.to_owned()),
        ("base.cyan", secondary.to_owned()),
        ("chart.1", accent.to_owned()),
        ("chart.2", secondary.to_owned()),
        ("chart.3", muted.to_owned()),
        ("chart.4", warning.to_owned()),
        ("chart.5", text.to_owned()),
        ("chart.bullish", success.to_owned()),
        ("chart.bearish", error.to_owned()),
    ]
    .into_iter()
    .collect();
    let syntax = json!({
                "keyword": {"color": accent, "font_weight": 600},
                "comment": {"color": muted, "font_style": "italic"},
                "comment.doc": {"color": muted, "font_style": "italic"},
                "string": {"color": secondary},
                "string.escape": {"color": warning},
                "number": {"color": secondary},
                "boolean": {"color": secondary},
                "constant": {"color": secondary},
                "type": {"color": text},
                "function": {"color": text},
                "constructor": {"color": text},
                "attribute": {"color": muted},
                "tag": {"color": accent},
                "link_text": {"color": accent},
                "link_uri": {"color": muted},
                "title": {"color": accent, "font_weight": 600},
                "emphasis": {"font_style": "italic"},
                "emphasis.strong": {"font_weight": 700},
                "text.literal": {"color": secondary},
                "text.code.span": {"color": secondary}
    });
    let highlight = json!({
            "editor.foreground": text,
            "editor.background": hex(p.canvas),
            "editor.gutter.background": surface,
            "editor.active_line.background": active_line,
            "editor.line_number": muted,
            "editor.active_line_number": text,
            "editor.invisible": muted,
            "error": error,
            "warning": warning,
            "success": success,
            "info": accent,
            "hint": secondary,
            "created": success,
            "modified": warning,
            "deleted": error,
            "syntax": syntax,
    });
    Rc::new(
        serde_json::from_value(json!({
            "name": if dark { "Reonix Black" } else { "Reonix Light" },
            "mode": if dark { "dark" } else { "light" },
            "colors": colors,
            "highlight": highlight,
        }))
        .expect("valid Reonix theme"),
    )
}

pub fn install(cx: &mut App) {
    let theme = Theme::global_mut(cx);
    theme.dark_theme = config(true);
    theme.light_theme = config(false);
    Theme::change(ThemeMode::Dark, None, cx);
}
