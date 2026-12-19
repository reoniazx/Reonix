use super::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Reserve gutter space for four-digit line numbers (up to 9,999 lines) so the
/// editor code column stays put as a file grows across digit boundaries.
const LINE_NUMBER_COLUMN_DIGITS: usize = 4;
const MIN_LINE_NUMBER_DIGITS: usize = 3;
const MAX_LINE_NUMBER_DIGITS: usize = 7;

fn line_number_digits(lines: usize) -> usize {
    (lines.max(1).ilog10() as usize + 1).clamp(MIN_LINE_NUMBER_DIGITS, MAX_LINE_NUMBER_DIGITS)
}

fn gutter_padding_chars(lines: usize) -> usize {
    LINE_NUMBER_COLUMN_DIGITS.saturating_sub(line_number_digits(lines))
}

/// Which appearance the workbench follows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreference {
    /// Follow the macOS appearance and keep following it while the app runs.
    #[default]
    System,
    Light,
    Dark,
}

/// How the window paints the area behind the workbench surfaces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundPreference {
    #[default]
    Opaque,
    Transparent,
    Blurred,
}

impl From<BackgroundPreference> for WindowBackgroundAppearance {
    fn from(value: BackgroundPreference) -> Self {
        match value {
            BackgroundPreference::Opaque => Self::Opaque,
            BackgroundPreference::Transparent => Self::Transparent,
            BackgroundPreference::Blurred => Self::Blurred,
        }
    }
}

/// User preferences, persisted as JSON between launches.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub theme: ThemePreference,
    pub background: BackgroundPreference,
    pub background_opacity: u8,
    pub editor_font_size: u8,
    pub line_numbers: bool,
    pub indent_width: usize,
    pub indent_with_tabs: bool,
    pub word_wrap: bool,
    pub auto_inspect: bool,
    pub replay_speed: usize,
    pub show_project_on_startup: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: ThemePreference::System,
            background: BackgroundPreference::Opaque,
            background_opacity: 80,
            editor_font_size: 13,
            line_numbers: true,
            indent_width: 4,
            indent_with_tabs: false,
            word_wrap: true,
            auto_inspect: true,
            replay_speed: 4,
            show_project_on_startup: true,
        }
    }
}

impl AppSettings {
    pub const SPEEDS: [usize; 4] = [1, 2, 4, 8];
    pub const INDENT_WIDTHS: [usize; 3] = [2, 4, 8];
    pub const MIN_OPACITY: u8 = 50;
    pub const MAX_OPACITY: u8 = 100;
    pub const MIN_FONT_SIZE: u8 = 10;
    pub const MAX_FONT_SIZE: u8 = 24;

    /// Opacity of an individual workbench surface, not of its text or controls.
    pub fn surface_alpha(&self) -> f32 {
        match self.background {
            BackgroundPreference::Opaque => 1.,
            BackgroundPreference::Transparent | BackgroundPreference::Blurred => {
                f32::from(self.background_opacity) / 100.
            }
        }
    }

    pub fn indentation(&self) -> TabSize {
        TabSize {
            tab_size: self.indent_width,
            hard_tabs: self.indent_with_tabs,
        }
    }

    pub fn default_path() -> Option<PathBuf> {
        if let Some(path) = std::env::var_os("REONIX_SETTINGS_PATH").filter(|path| !path.is_empty())
        {
            return Some(PathBuf::from(path));
        }
        let home = std::env::var_os("HOME")?;
        Some(PathBuf::from(home).join("Library/Application Support/Reonix/settings.json"))
    }

    pub fn load() -> Self {
        Self::default_path()
            .as_deref()
            .and_then(Self::load_from)
            .unwrap_or_default()
    }

    /// Reads a settings file. A missing, unreadable, or malformed file yields
    /// `None` so the caller keeps working defaults.
    pub fn load_from(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        let mut settings: Self = serde_json::from_str(&text).ok()?;
        settings.normalize();
        Some(settings)
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("{}: {error}", parent.display()))?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|error| error.to_string())?;
        crate::project::write_file(path, &text)
            .map_err(|error| format!("{}: {error}", path.display()))
    }

    fn normalize(&mut self) {
        self.background_opacity = self
            .background_opacity
            .clamp(Self::MIN_OPACITY, Self::MAX_OPACITY);
        self.editor_font_size = self
            .editor_font_size
            .clamp(Self::MIN_FONT_SIZE, Self::MAX_FONT_SIZE);
        if !Self::INDENT_WIDTHS.contains(&self.indent_width) {
            self.indent_width = Self::default().indent_width;
        }
        if !Self::SPEEDS.contains(&self.replay_speed) {
            self.replay_speed = Self::default().replay_speed;
        }
    }
}

impl Workbench {
    /// Creates the workbench with persisted preferences, wiring them to the
    /// window and to the settings file they came from.
    pub fn with_settings(
        window: &mut Window,
        cx: &mut Context<Self>,
        mut settings: AppSettings,
    ) -> Self {
        settings.normalize();
        let mut this = Self::new(window, cx);
        this.settings = settings;
        this.explorer_visible = this.settings.show_project_on_startup;
        this.settings_path = AppSettings::default_path();
        this.apply_settings(window, cx);
        if !this.explorer_visible {
            window.focus(&this.focus, cx);
        }
        this
    }

    fn apply_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_theme_preference(window, cx);
        window.set_background_appearance(self.settings.background.into());
        let wrap = self.settings.word_wrap;
        self.apply_word_wrap(wrap, window, cx);
        self.apply_line_numbers(window, cx);
        self.apply_indentation(cx);
        self.speed = self.settings.replay_speed;
        cx.notify();
    }

    fn apply_word_wrap(&mut self, wrap: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.word_wrap = wrap;
        self.editor
            .update(cx, |state, cx| state.set_soft_wrap(wrap, window, cx));
        for tab in &mut self.tabs {
            tab.word_wrap = wrap;
            tab.editor
                .update(cx, |state, cx| state.set_soft_wrap(wrap, window, cx));
        }
    }

    fn apply_line_numbers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let visible = self.settings.line_numbers;
        self.editor
            .update(cx, |state, cx| state.set_line_number(visible, window, cx));
        self.rust_output
            .update(cx, |state, cx| state.set_line_number(visible, window, cx));
        for tab in &self.tabs {
            tab.editor
                .update(cx, |state, cx| state.set_line_number(visible, window, cx));
        }
        self.install_gutters(cx);
    }

    /// Pad the gutter with an otherwise empty gutter-decoration strip so every
    /// editor reserves the same number of digit columns regardless of line count.
    pub(super) fn install_gutters(&mut self, cx: &mut Context<Self>) {
        let visible = self.settings.line_numbers;
        Self::set_gutter_enabled(&self.editor, &mut self.document_gutter, visible, cx);
        Self::set_gutter_enabled(&self.rust_output, &mut self.rust_output_gutter, visible, cx);
        for tab in &mut self.tabs {
            Self::set_gutter_enabled(&tab.editor, &mut tab.gutter, visible, cx);
        }
        if visible {
            self.refresh_all_gutters(cx);
        }
    }

    fn set_gutter_enabled(
        editor: &Entity<EditorState>,
        gutter: &mut Option<GutterDecorationCollection>,
        visible: bool,
        cx: &mut Context<Self>,
    ) {
        if visible {
            if gutter.is_none() {
                *gutter = Some(editor.update(cx, |state, cx| {
                    state.create_gutter_decorations_collection(vec![], cx)
                }));
            }
        } else if let Some(gutter) = gutter.take() {
            gutter.dispose(cx);
        }
    }

    fn gutter_padding_width(&self, editor: &Entity<EditorState>, cx: &mut Context<Self>) -> Pixels {
        let missing = gutter_padding_chars(editor.read(cx).text().lines_len());
        if missing == 0 {
            return px(0.);
        }
        let text_system = cx.text_system();
        let font = font("Menlo");
        let font_size = px(f32::from(self.settings.editor_font_size));
        let advance = text_system.layout_width(text_system.resolve_font(&font), font_size, '+');
        advance * missing
    }

    fn sync_gutter_width(&self, editor: &Entity<EditorState>, cx: &mut Context<Self>) {
        let width = self.gutter_padding_width(editor, cx);
        editor.update(cx, |state, cx| {
            state.set_gutter_decorations_width(width, cx);
        });
    }

    pub(super) fn refresh_document_gutter(&self, cx: &mut Context<Self>) {
        if self.document_gutter.is_some() {
            self.sync_gutter_width(&self.editor, cx);
        }
    }

    pub(super) fn refresh_rust_output_gutter(&self, cx: &mut Context<Self>) {
        if self.rust_output_gutter.is_some() {
            self.sync_gutter_width(&self.rust_output, cx);
        }
    }

    pub(super) fn refresh_all_gutters(&self, cx: &mut Context<Self>) {
        self.refresh_document_gutter(cx);
        self.refresh_rust_output_gutter(cx);
        for tab in &self.tabs {
            if tab.gutter.is_some() {
                self.sync_gutter_width(&tab.editor, cx);
            }
        }
    }

    fn apply_indentation(&mut self, cx: &mut Context<Self>) {
        let indentation = self.settings.indentation();
        self.editor
            .update(cx, |state, cx| state.set_tab_size(indentation, cx));
        for tab in &self.tabs {
            tab.editor
                .update(cx, |state, cx| state.set_tab_size(indentation, cx));
        }
    }

    pub(super) fn apply_theme_preference(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.restore_editor_surfaces(cx);
        match self.settings.theme {
            ThemePreference::System => Theme::sync_system_appearance(Some(window), cx),
            ThemePreference::Light => Theme::change(ThemeMode::Light, Some(window), cx),
            ThemePreference::Dark => Theme::change(ThemeMode::Dark, Some(window), cx),
        }
        self.apply_editor_surfaces(cx);
        self.color_source(cx);
        let span = self.selected_item().and_then(|item| item.span);
        self.highlight_span(span, cx);
    }

    fn restore_editor_surfaces(&mut self, cx: &mut Context<Self>) {
        if let Some((gutter, active_line)) = self.editor_surface_defaults.take() {
            let style = &mut Arc::make_mut(&mut Theme::global_mut(cx).highlight_theme).style;
            style.editor_gutter_background = gutter;
            style.editor_active_line = active_line;
        }
    }

    fn apply_editor_surfaces(&mut self, cx: &mut Context<Self>) {
        if self.settings.background == BackgroundPreference::Opaque {
            self.restore_editor_surfaces(cx);
            return;
        }
        let gutter = rgb(if cx.theme().is_dark() {
            0x1b222c
        } else {
            0xffffff
        })
        .alpha(self.settings.surface_alpha());
        let style = &mut Arc::make_mut(&mut Theme::global_mut(cx).highlight_theme).style;
        self.editor_surface_defaults
            .get_or_insert((style.editor_gutter_background, style.editor_active_line));
        style.editor_gutter_background = Some(gutter.into());
        style.editor_active_line = style.editor_active_line.map(|color| color.alpha(0.15));
    }

    fn persist_settings(&mut self) {
        let Some(path) = &self.settings_path else {
            let error = "Could not locate a settings file".to_owned();
            self.status.clone_from(&error);
            self.settings_save_error = Some(error);
            return;
        };
        match self.settings.save_to(path) {
            Ok(()) => {
                if self.settings_save_error.take().is_some() {
                    self.status = "Settings saved".into();
                }
            }
            Err(error) => {
                self.status = format!("Could not save settings: {error}");
                self.settings_save_error = Some(error);
            }
        }
    }

    pub fn toggle_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open = !self.settings_open;
        if self.settings_open {
            self.selection_inspection.dismiss();
            self.settings_previous_focus = window.focused(cx);
            window.focus(&self.settings_focus, cx);
        } else {
            self.restore_workspace_focus(window, cx);
        }
        cx.notify();
    }

    pub fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            self.settings_open = false;
            self.restore_workspace_focus(window, cx);
            cx.notify();
        }
    }

    fn restore_workspace_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(previous) = self.settings_previous_focus.take() {
            window.focus(&previous, cx);
        } else {
            self.focus_workspace(window, cx);
        }
    }

    pub fn set_theme_preference(
        &mut self,
        theme: ThemePreference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.theme == theme {
            return;
        }
        self.settings.theme = theme;
        self.apply_theme_preference(window, cx);
        self.persist_settings();
        cx.notify();
    }

    pub fn set_background_preference(
        &mut self,
        background: BackgroundPreference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.background == background {
            return;
        }
        self.settings.background = background;
        window.set_background_appearance(background.into());
        self.apply_editor_surfaces(cx);
        self.persist_settings();
        cx.notify();
    }

    pub fn set_background_opacity(&mut self, opacity: u8, cx: &mut Context<Self>) {
        let opacity = opacity.clamp(AppSettings::MIN_OPACITY, AppSettings::MAX_OPACITY);
        if self.settings.background_opacity != opacity {
            self.settings.background_opacity = opacity;
            self.apply_editor_surfaces(cx);
            self.persist_settings();
            cx.notify();
        }
    }

    pub fn set_editor_font_size(&mut self, size: u8, cx: &mut Context<Self>) {
        let size = size.clamp(AppSettings::MIN_FONT_SIZE, AppSettings::MAX_FONT_SIZE);
        if self.settings.editor_font_size != size {
            self.settings.editor_font_size = size;
            self.refresh_all_gutters(cx);
            self.persist_settings();
            cx.notify();
        }
    }

    pub fn set_line_numbers(&mut self, visible: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.line_numbers = visible;
        self.apply_line_numbers(window, cx);
        self.persist_settings();
        cx.notify();
    }

    pub fn set_indent_width(&mut self, width: usize, cx: &mut Context<Self>) {
        if AppSettings::INDENT_WIDTHS.contains(&width) && self.settings.indent_width != width {
            self.settings.indent_width = width;
            self.apply_indentation(cx);
            self.persist_settings();
            cx.notify();
        }
    }

    pub fn set_indent_with_tabs(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.settings.indent_with_tabs = enabled;
        self.apply_indentation(cx);
        self.persist_settings();
        cx.notify();
    }

    pub fn set_show_project_on_startup(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.settings.show_project_on_startup = enabled;
        self.persist_settings();
        cx.notify();
    }

    pub fn set_word_wrap_setting(
        &mut self,
        wrap: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.word_wrap = wrap;
        self.apply_word_wrap(wrap, window, cx);
        self.persist_settings();
        cx.notify();
    }

    pub fn set_auto_inspect(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.settings.auto_inspect = enabled;
        self.persist_settings();
        cx.notify();
    }

    pub fn set_replay_speed(&mut self, speed: usize, cx: &mut Context<Self>) {
        if !AppSettings::SPEEDS.contains(&speed) {
            return;
        }
        self.settings.replay_speed = speed;
        self.speed = speed;
        self.persist_settings();
        cx.notify();
    }

    pub fn reset_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings = AppSettings::default();
        self.apply_settings(window, cx);
        self.persist_settings();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AppSettings, BackgroundPreference, ThemePreference, gutter_padding_chars,
        line_number_digits,
    };
    use gpui_kit::WindowBackgroundAppearance;

    #[test]
    fn editor_gutter_width_is_stable_across_line_count_digits() {
        assert_eq!(line_number_digits(1), 3);
        assert_eq!(line_number_digits(501), 3);
        assert_eq!(line_number_digits(999), 3);
        assert_eq!(line_number_digits(1000), 4);
        assert_eq!(line_number_digits(9999), 4);
        assert_eq!(gutter_padding_chars(1), 1);
        assert_eq!(gutter_padding_chars(501), 1);
        assert_eq!(gutter_padding_chars(1000), 0);
        assert_eq!(gutter_padding_chars(9999), 0);
    }

    #[test]
    fn settings_round_trip_and_fall_back_to_defaults() {
        let dir = tempfile::tempdir().expect("settings fixture");
        let path = dir.path().join("settings.json");
        let settings = AppSettings {
            theme: ThemePreference::Dark,
            background: BackgroundPreference::Blurred,
            background_opacity: 65,
            editor_font_size: 18,
            line_numbers: false,
            indent_width: 2,
            indent_with_tabs: true,
            word_wrap: false,
            auto_inspect: false,
            replay_speed: 8,
            show_project_on_startup: false,
        };
        settings.save_to(&path).expect("save");
        assert_eq!(AppSettings::load_from(&path), Some(settings));

        std::fs::write(&path, "not json").expect("write");
        assert_eq!(AppSettings::load_from(&path), None);

        std::fs::write(&path, r#"{"replay_speed": 3}"#).expect("write");
        let loaded = AppSettings::load_from(&path).expect("partial settings");
        assert_eq!(loaded.replay_speed, 4);
        assert_eq!(loaded.theme, ThemePreference::System);
        assert_eq!(loaded.background, BackgroundPreference::Opaque);
        assert!(loaded.word_wrap && loaded.auto_inspect);

        std::fs::write(
            &path,
            r#"{"background_opacity": 1, "editor_font_size": 99, "indent_width": 3}"#,
        )
        .expect("write out-of-range settings");
        let loaded = AppSettings::load_from(&path).expect("normalized settings");
        assert_eq!(loaded.background_opacity, AppSettings::MIN_OPACITY);
        assert_eq!(loaded.editor_font_size, AppSettings::MAX_FONT_SIZE);
        assert_eq!(loaded.indent_width, 4);
    }

    #[test]
    fn background_preferences_map_to_window_appearances() {
        assert_eq!(
            WindowBackgroundAppearance::from(BackgroundPreference::Opaque),
            WindowBackgroundAppearance::Opaque
        );
        assert_eq!(
            WindowBackgroundAppearance::from(BackgroundPreference::Transparent),
            WindowBackgroundAppearance::Transparent
        );
        assert_eq!(
            WindowBackgroundAppearance::from(BackgroundPreference::Blurred),
            WindowBackgroundAppearance::Blurred
        );
        let settings = AppSettings {
            background: BackgroundPreference::Blurred,
            background_opacity: 65,
            ..AppSettings::default()
        };
        assert_eq!(settings.surface_alpha(), 0.65);
    }
}
