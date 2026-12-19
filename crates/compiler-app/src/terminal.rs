//! Interactive shell session backed by a real PTY and an ANSI terminal grid.
use alacritty_terminal::{
    event::{Event, EventListener, WindowSize},
    event_loop::{EventLoop, EventLoopSender, Msg},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
    sync::FairMutex,
    term::{Config, Osc52, RenderableCursor, Term, TermMode, cell::Cell, color::Colors},
    tty,
    vte::ansi::{Color, NamedColor, Rgb},
};
use anyhow::{Context, Result};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalSize {
    pub columns: u16,
    pub rows: u16,
    pub cell_width: u16,
    pub cell_height: u16,
}

impl Default for TerminalSize {
    fn default() -> Self {
        Self {
            columns: 80,
            rows: 10,
            cell_width: 7,
            cell_height: 17,
        }
    }
}

impl Dimensions for TerminalSize {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }
    fn screen_lines(&self) -> usize {
        self.rows as usize
    }
    fn columns(&self) -> usize {
        self.columns as usize
    }
}

impl From<TerminalSize> for WindowSize {
    fn from(size: TerminalSize) -> Self {
        Self {
            num_cols: size.columns,
            num_lines: size.rows,
            cell_width: size.cell_width,
            cell_height: size.cell_height,
        }
    }
}

#[derive(Clone)]
struct Listener {
    changed: Arc<AtomicBool>,
    events: mpsc::Sender<Event>,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        match event {
            Event::Wakeup => self.changed.store(true, Ordering::Relaxed),
            Event::PtyWrite(_)
            | Event::ColorRequest(..)
            | Event::TextAreaSizeRequest(_)
            | Event::ChildExit(_)
            | Event::Exit => {
                let _ = self.events.send(event);
            }
            _ => {}
        }
    }
}

pub struct ScreenCell {
    pub row: usize,
    pub column: usize,
    pub cell: Cell,
    pub selected: bool,
}

pub struct Screen {
    pub cells: Vec<ScreenCell>,
    pub cursor: RenderableCursor,
    pub offset: usize,
    pub colors: Colors,
}

pub struct Session {
    term: Arc<FairMutex<Term<Listener>>>,
    sender: EventLoopSender,
    events: mpsc::Receiver<Event>,
    changed: Arc<AtomicBool>,
    size: TerminalSize,
    pub directory: PathBuf,
    pub exited: Option<String>,
}

impl Session {
    pub fn start(directory: PathBuf, size: TerminalSize) -> Result<Self> {
        let (sender, events) = mpsc::channel();
        let changed = Arc::new(AtomicBool::new(true));
        let listener = Listener {
            changed: changed.clone(),
            events: sender,
        };
        let config = Config {
            osc52: Osc52::Disabled,
            ..Config::default()
        };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, listener.clone())));
        // Use the configured login shell so the user's normal PATH and shell settings apply.
        let shell = std::env::var("SHELL")
            .ok()
            .filter(|path| !path.is_empty())
            .unwrap_or_else(|| "/bin/zsh".into());
        let options = tty::Options {
            shell: Some(tty::Shell::new(shell, vec!["-l".into(), "-i".into()])),
            working_directory: Some(directory.clone()),
            drain_on_exit: true,
            env: [
                ("TERM".into(), "xterm-256color".into()),
                ("COLORTERM".into(), "truecolor".into()),
            ]
            .into(),
        };
        let pty = tty::new(&options, size.into(), 0).context("opening terminal shell")?;
        let event_loop = EventLoop::new(term.clone(), listener.clone(), pty, true, false)
            .context("starting terminal I/O")?;
        let sender = event_loop.channel();
        let worker = event_loop.spawn();
        // Drop the PTY on a worker even when the I/O loop terminates unexpectedly.
        thread::spawn(move || {
            let _ = worker.join();
            listener.send_event(Event::Exit);
        });
        Ok(Self {
            term,
            sender,
            events,
            changed,
            size,
            directory,
            exited: None,
        })
    }

    pub fn poll(&mut self, dark: bool) -> bool {
        let mut changed = self.changed.swap(false, Ordering::Relaxed);
        for _ in 0..256 {
            let Ok(event) = self.events.try_recv() else {
                break;
            };
            match event {
                Event::PtyWrite(text) => self.write(text.into_bytes()),
                Event::TextAreaSizeRequest(format) => {
                    self.write(format(self.size.into()).into_bytes())
                }
                Event::ColorRequest(index, format) => {
                    let color = self.term.lock().colors()[index]
                        .unwrap_or_else(|| indexed_color(index, dark));
                    self.write(format(color).into_bytes());
                }
                Event::ChildExit(status) => {
                    self.exited = Some(format!("Shell exited ({status})"));
                    changed = true;
                }
                Event::Exit => {
                    if self.exited.is_none() {
                        self.exited = Some("Shell exited".into());
                    }
                    changed = true;
                }
                _ => {}
            }
        }
        changed
    }

    fn write(&self, bytes: Vec<u8>) {
        if self.exited.is_none() && !bytes.is_empty() {
            let _ = self.sender.send(Msg::Input(bytes.into()));
        }
    }

    pub fn input(&self, bytes: Vec<u8>) {
        if self.exited.is_some() {
            return;
        }
        let mut term = self.term.lock();
        term.scroll_display(Scroll::Bottom);
        term.selection = None;
        drop(term);
        self.write(bytes);
    }

    pub fn paste(&self, text: &str) {
        let bracketed = self.mode().contains(TermMode::BRACKETED_PASTE);
        let text = text.replace('\u{1b}', "");
        let bytes = if bracketed {
            format!("\u{1b}[200~{text}\u{1b}[201~").into_bytes()
        } else {
            text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
        };
        self.input(bytes);
    }

    pub fn mode(&self) -> TermMode {
        *self.term.lock().mode()
    }

    pub fn resize(&mut self, size: TerminalSize) {
        if size == self.size {
            return;
        }
        self.size = size;
        self.term.lock().resize(size);
        if self.exited.is_none() {
            let _ = self.sender.send(Msg::Resize(size.into()));
        }
    }

    pub fn scroll(&self, delta: i32) {
        let mode = self.mode();
        if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            let key = if delta > 0 { b"\x1bOA" } else { b"\x1bOB" };
            self.input(key.repeat(delta.unsigned_abs().min(64) as usize));
        } else {
            self.term.lock().scroll_display(Scroll::Delta(delta));
        }
    }

    pub fn select(&self, row: usize, column: usize, side: Side, extend: bool) {
        let mut term = self.term.lock();
        let row = row.min(term.screen_lines() - 1) as i32;
        let point = Point::new(
            Line(row - term.grid().display_offset() as i32),
            Column(column.min(term.columns() - 1)),
        );
        if extend {
            if let Some(selection) = &mut term.selection {
                selection.update(point, side);
            }
        } else {
            term.selection = Some(Selection::new(SelectionType::Simple, point, side));
        }
    }

    pub fn selection(&self) -> Option<String> {
        self.term.lock().selection_to_string()
    }

    pub fn screen(&self) -> Screen {
        let term = self.term.lock();
        let content = term.renderable_content();
        let offset = content.display_offset;
        let selection = content.selection;
        let cells = content
            .display_iter
            .map(|entry| ScreenCell {
                row: (entry.point.line.0 + offset as i32) as usize,
                column: entry.point.column.0,
                selected: selection.is_some_and(|selection| selection.contains(entry.point)),
                cell: entry.cell.clone(),
            })
            .collect();
        Screen {
            cells,
            cursor: content.cursor,
            offset,
            colors: *content.colors,
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.sender.send(Msg::Shutdown);
    }
}

// Named/default terminal colors follow the workbench's light and dark palettes.
pub fn indexed_color(index: usize, dark: bool) -> Rgb {
    const DARK: [u32; 16] = [
        0x343f4e, 0xff939b, 0x83d7ba, 0xedc583, 0x86b2ff, 0xc8adf1, 0x80cdda, 0xe3e9f2, 0x758598,
        0xffb4ba, 0xa6f2d4, 0xffda9e, 0xabcbff, 0xe0c9ff, 0xa8e6ee, 0xffffff,
    ];
    const LIGHT: [u32; 16] = [
        0x242b35, 0xb42335, 0x14735b, 0x90620a, 0x235bb3, 0x7141ac, 0x147484, 0x6a7686, 0x586675,
        0xa51e32, 0x0c6a4c, 0x825500, 0x184c9d, 0x603797, 0x126777, 0x303844,
    ];
    let palette = if dark { DARK } else { LIGHT };
    let value = match index {
        0..=15 => palette[index],
        16..=231 => {
            let component = |n: usize| if n == 0 { 0 } else { 55 + 40 * n as u32 };
            let i = index - 16;
            (component(i / 36) << 16) | (component(i / 6 % 6) << 8) | component(i % 6)
        }
        232..=255 => (8 + 10 * (index - 232) as u32) * 0x010101,
        257 => {
            if dark {
                0x10151c
            } else {
                0xf8fafc
            }
        }
        268 => {
            if dark {
                0xa0aebe
            } else {
                0x5c6b7f
            }
        }
        259..=266 => palette[index - 259],
        _ => {
            if dark {
                0xe3e9f2
            } else {
                0x202d3f
            }
        }
    };
    Rgb {
        r: (value >> 16) as u8,
        g: (value >> 8) as u8,
        b: value as u8,
    }
}

pub fn color(colors: &Colors, color: Color, dark: bool) -> Rgb {
    let index = match color {
        Color::Spec(rgb) => return rgb,
        Color::Named(name) => name as usize,
        Color::Indexed(index) => index as usize,
    };
    colors[index].unwrap_or_else(|| indexed_color(index, dark))
}

pub fn default_background(colors: &Colors, dark: bool) -> Rgb {
    color(colors, Color::Named(NamedColor::Background), dark)
}
