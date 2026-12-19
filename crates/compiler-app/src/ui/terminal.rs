use super::{Palette, Workbench, hint};
use crate::terminal::{self, Screen, TerminalSize};
use alacritty_terminal::{
    index::Side,
    term::{TermMode, cell::Flags},
    vte::ansi::{Color, CursorShape, NamedColor, Rgb},
};
use gpui_kit::{
    component::{
        ActiveTheme, Sizable,
        button::{Button, ButtonVariants},
    },
    prelude::*,
    *,
};

const FONT_SIZE: f32 = 12.;
const LINE_HEIGHT: f32 = 17.;

fn cell_width(cx: &App) -> Pixels {
    let text_system = cx.text_system();
    text_system
        .advance(text_system.resolve_font(&font("Menlo")), px(FONT_SIZE), 'M')
        .map(|advance| advance.width)
        .unwrap_or(px(7.25))
        .max(px(1.))
}

fn hsla(color: Rgb) -> Hsla {
    rgb((u32::from(color.r) << 16) | (u32::from(color.g) << 8) | u32::from(color.b)).into()
}

impl Workbench {
    pub(super) fn terminal_controls(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap_1()
            .when_some(
                self.terminal
                    .session
                    .as_ref()
                    .and_then(|session| session.exited.as_ref()),
                |el, status| el.child(hint(status.clone(), p)),
            )
            .child(
                Button::new("terminal-restart")
                    .xsmall()
                    .ghost()
                    .label(
                        if self
                            .terminal
                            .session
                            .as_ref()
                            .is_some_and(|session| session.exited.is_none())
                        {
                            "Restart"
                        } else {
                            "New shell"
                        },
                    )
                    .tooltip(self.terminal.session.as_ref().map_or_else(
                        || "Start a shell in the current project directory".into(),
                        |session| {
                            format!(
                                "Start a new shell · current session started in {}",
                                session.directory.display()
                            )
                        },
                    ))
                    .on_click(cx.listener(|this, _, window, cx| this.restart_terminal(window, cx))),
            )
    }

    pub(super) fn terminal_panel(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let width = cell_width(cx);
        let focus = self.terminal.focus.clone();
        let bounds_cell = self.terminal.bounds.clone();
        let owner = cx.weak_entity();
        let current_size = self.terminal.size;
        let mut panel = div()
            .id("integrated-terminal")
            .test_support()
            .track_focus(&focus)
            .key_context("Terminal")
            .size_full()
            .overflow_hidden()
            .px_2()
            .py_1()
            .bg(p.canvas)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.terminal.focus, cx);
                    this.terminal_select(event.position, width, false);
                    cx.notify();
                }),
            )
            .on_mouse_move(
                cx.listener(move |this, event: &MouseMoveEvent, window, cx| {
                    if event.dragging() && this.terminal.focus.is_focused(window) {
                        this.terminal_select(event.position, width, true);
                        cx.notify();
                    }
                }),
            )
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                let dy = f32::from(event.delta.pixel_delta(px(LINE_HEIGHT)).y);
                if let Some(session) = &this.terminal.session
                    && dy != 0.
                {
                    session.scroll(
                        (dy.abs() / LINE_HEIGHT).round().max(1.) as i32 * dy.signum() as i32,
                    );
                    cx.notify();
                }
                cx.stop_propagation();
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let Some(session) = &this.terminal.session else {
                    return;
                };
                let key = &event.keystroke;
                if key.modifiers.platform {
                    match key.key.as_str() {
                        "c" => {
                            if let Some(text) = session.selection() {
                                cx.write_to_clipboard(ClipboardItem::new_string(text));
                            }
                        }
                        "v" => {
                            if let Some(text) =
                                cx.read_from_clipboard().and_then(|item| item.text())
                            {
                                session.paste(&text);
                            }
                        }
                        _ => return,
                    }
                } else if let Some(bytes) = key_bytes(key, session.mode()) {
                    session.input(bytes);
                } else {
                    return;
                }
                cx.stop_propagation();
                cx.notify();
            }));

        if let Some(error) = &self.terminal.error {
            panel = panel.child(div().p_3().text_color(p.error).child(error.clone()));
        } else if let Some(session) = &self.terminal.session {
            let screen = session.screen();
            let running = session.exited.is_none();
            panel = panel.child(
                canvas(
                    move |bounds, _, cx| {
                        bounds_cell.set(bounds);
                        let size = TerminalSize {
                            columns: ((f32::from(bounds.size.width) / f32::from(width)).floor()
                                as u16)
                                .clamp(2, 1000),
                            rows: ((f32::from(bounds.size.height) / LINE_HEIGHT).floor() as u16)
                                .clamp(1, 200),
                            cell_width: f32::from(width).round() as u16,
                            cell_height: LINE_HEIGHT as u16,
                        };
                        if size != current_size {
                            cx.defer(move |cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.terminal.resize(size);
                                    cx.notify();
                                });
                            });
                        }
                    },
                    move |bounds, _, window, cx| {
                        paint_screen(
                            &screen,
                            bounds,
                            width,
                            p,
                            running && focus.is_focused(window),
                            window,
                            cx,
                        );
                    },
                )
                .size_full(),
            );
        }
        panel.into_any_element()
    }

    fn terminal_select(&self, position: Point<Pixels>, width: Pixels, extend: bool) {
        let bounds = self.terminal.bounds.get();
        let column = (f32::from(position.x - bounds.left()) / f32::from(width)).max(0.);
        let row = (f32::from(position.y - bounds.top()) / LINE_HEIGHT).max(0.);
        let side = if column.fract() >= 0.5 {
            Side::Right
        } else {
            Side::Left
        };
        if let Some(session) = &self.terminal.session {
            session.select(row as usize, column as usize, side, extend);
        }
    }
}

fn paint_screen(
    screen: &Screen,
    bounds: Bounds<Pixels>,
    width: Pixels,
    p: Palette,
    focused: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let dark = cx.theme().is_dark();
    let height = px(LINE_HEIGHT);
    let background = hsla(terminal::default_background(&screen.colors, dark));
    let cursor_color = hsla(terminal::color(
        &screen.colors,
        Color::Named(NamedColor::Cursor),
        dark,
    ));
    window.paint_quad(fill(bounds, background));
    let cursor_row = screen.cursor.point.line.0 + screen.offset as i32;
    let mut foregrounds = Vec::new();
    for entry in &screen.cells {
        let cell = &entry.cell;
        let origin = bounds.origin + point(width * entry.column as f32, height * entry.row as f32);
        if origin.x >= bounds.right() || origin.y >= bounds.bottom() {
            continue;
        }
        let mut fg = hsla(terminal::color(&screen.colors, cell.fg, dark));
        let mut bg = hsla(terminal::color(&screen.colors, cell.bg, dark));
        if cell.flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if cell.flags.contains(Flags::DIM) {
            fg = fg.opacity(0.6);
        }
        if entry.selected {
            bg = p.accent.opacity(0.35);
        }
        let has_cursor = focused
            && cursor_row == entry.row as i32
            && screen.cursor.point.column.0 == entry.column;
        if has_cursor && screen.cursor.shape == CursorShape::Block {
            bg = cursor_color;
            fg = background;
        }
        if bg != background {
            window.paint_quad(fill(Bounds::new(origin, size(width, height)), bg));
        }
        foregrounds.push((cell, origin, fg, has_cursor));
    }
    // Paint backgrounds first so a wide glyph can occupy both of its cells.
    for (cell, origin, fg, has_cursor) in foregrounds {
        if !cell
            .flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::HIDDEN)
            && (cell.c != ' '
                || cell
                    .flags
                    .intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT))
        {
            let mut text = cell.c.to_string();
            if let Some(extra) = cell.zerowidth() {
                text.extend(extra);
            }
            let mut font = font("Menlo");
            if cell.flags.contains(Flags::BOLD) {
                font.weight = FontWeight::BOLD;
            }
            if cell.flags.contains(Flags::ITALIC) {
                font.style = FontStyle::Italic;
            }
            let run = TextRun {
                len: text.len(),
                font,
                color: fg,
                background_color: None,
                underline: cell
                    .flags
                    .intersects(Flags::ALL_UNDERLINES)
                    .then_some(UnderlineStyle {
                        thickness: px(1.),
                        color: Some(fg),
                        wavy: cell.flags.contains(Flags::UNDERCURL),
                    }),
                strikethrough: cell.flags.contains(Flags::STRIKEOUT).then_some(
                    StrikethroughStyle {
                        thickness: px(1.),
                        color: Some(fg),
                    },
                ),
            };
            let line = window
                .text_system()
                .shape_line(text.into(), px(FONT_SIZE), &[run], None);
            let _ = line.paint(origin, height, TextAlign::Left, None, window, cx);
        }
        if has_cursor {
            match screen.cursor.shape {
                CursorShape::Beam => window.paint_quad(fill(
                    Bounds::new(origin, size(px(2.), height)),
                    cursor_color,
                )),
                CursorShape::Underline => window.paint_quad(fill(
                    Bounds::new(origin + point(px(0.), height - px(2.)), size(width, px(2.))),
                    cursor_color,
                )),
                CursorShape::HollowBlock => {
                    for (offset, dimensions) in [
                        (point(px(0.), px(0.)), size(width, px(1.))),
                        (point(px(0.), height - px(1.)), size(width, px(1.))),
                        (point(px(0.), px(0.)), size(px(1.), height)),
                        (point(width - px(1.), px(0.)), size(px(1.), height)),
                    ] {
                        window.paint_quad(fill(
                            Bounds::new(origin + offset, dimensions),
                            cursor_color,
                        ));
                    }
                }
                _ => {}
            }
        }
    }
}

fn key_bytes(key: &Keystroke, mode: TermMode) -> Option<Vec<u8>> {
    let modifiers = key.modifiers;
    if modifiers.platform {
        return None;
    }
    let modifier = 1
        + u8::from(modifiers.shift)
        + 2 * u8::from(modifiers.alt)
        + 4 * u8::from(modifiers.control);
    let cursor = |letter| {
        if modifier > 1 {
            format!("\x1b[1;{modifier}{letter}")
        } else if mode.contains(TermMode::APP_CURSOR) {
            format!("\x1bO{letter}")
        } else {
            format!("\x1b[{letter}")
        }
    };
    let tilde = |number| {
        if modifier > 1 {
            format!("\x1b[{number};{modifier}~")
        } else {
            format!("\x1b[{number}~")
        }
    };
    let sequence = match key.key.as_str() {
        "enter" => "\r".into(),
        "backspace" => {
            if modifiers.control {
                "\x08".into()
            } else {
                "\x7f".into()
            }
        }
        "tab" if modifiers.shift => "\x1b[Z".into(),
        "tab" => "\t".into(),
        "escape" => "\x1b".into(),
        "up" => cursor('A'),
        "down" => cursor('B'),
        "right" => cursor('C'),
        "left" => cursor('D'),
        "home" => cursor('H'),
        "end" => cursor('F'),
        "insert" => tilde(2),
        "delete" => tilde(3),
        "pageup" => tilde(5),
        "pagedown" => tilde(6),
        "f1" => "\x1bOP".into(),
        "f2" => "\x1bOQ".into(),
        "f3" => "\x1bOR".into(),
        "f4" => "\x1bOS".into(),
        "f5" => tilde(15),
        "f6" => tilde(17),
        "f7" => tilde(18),
        "f8" => tilde(19),
        "f9" => tilde(20),
        "f10" => tilde(21),
        "f11" => tilde(23),
        "f12" => tilde(24),
        _ if modifiers.control => {
            let value = match key.key.as_bytes() {
                [letter @ b'a'..=b'z'] => letter - b'a' + 1,
                [letter @ b'A'..=b'Z'] => letter - b'A' + 1,
                b"[" => 27,
                b"\\" => 28,
                b"]" => 29,
                b"^" => 30,
                b"_" => 31,
                b"space" | b"@" => 0,
                _ => return None,
            };
            return Some(if modifiers.alt {
                vec![27, value]
            } else {
                vec![value]
            });
        }
        _ => key
            .key_char
            .clone()
            .or_else(|| (key.key == "space").then(|| " ".into()))?,
    };
    Some(sequence.into_bytes())
}
