use super::*;
use gpui_kit::{
    base::FocusTrapElement,
    component::{scroll::ScrollableElement, switch::Switch},
};

struct StepperSpec {
    id: &'static str,
    label: &'static str,
    value: u8,
    min: u8,
    max: u8,
    step: u8,
    suffix: &'static str,
    enabled: bool,
}

impl Workbench {
    pub(super) fn settings_panel(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        // Keep settings legible even when the workspace behind them is translucent.
        let p = Palette {
            background: p.background.alpha(1.),
            panel: p.panel.alpha(1.),
            canvas: p.canvas.alpha(1.),
            ..p
        };
        div()
            .id("settings-overlay")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgb(0x000000).alpha(if cx.theme().is_dark() { 0.34 } else { 0.20 }))
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.close_settings(window, cx)),
            )
            .child(
                div()
                    .id("settings-dialog")
                    .test_support()
                    .track_focus(&self.settings_focus)
                    .role(Role::Dialog)
                    .aria_label("Settings")
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .w(px(640.))
                    .max_h(px(640.))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded_lg()
                    .bg(p.panel)
                    .border_1()
                    .border_color(p.line)
                    .shadow_lg()
                    .child(self.settings_header(p, cx))
                    .child(
                        div()
                            .id("settings-body")
                            .flex_1()
                            .min_h_0()
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(self.appearance_section(p, cx))
                            .child(self.editor_section(p, cx))
                            .child(self.workspace_section(p, cx))
                            .child(self.agent_section(p, cx))
                            .overflow_y_scrollbar(),
                    )
                    .child(self.settings_footer(p, cx))
                    .focus_trap("settings-dialog", &self.settings_focus),
            )
            .into_any_element()
    }

    fn settings_header(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        div()
            .h(px(46.))
            .flex_none()
            .px_4()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(p.line)
            .child(Icon::new(IconName::Settings).size_4().text_color(p.accent))
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Settings"),
            )
            .child(div().flex_1())
            .child(hint("⌘,", p))
            .child(
                Button::new("settings-close")
                    .xsmall()
                    .ghost()
                    .icon(IconName::Close)
                    .tooltip("Close settings · Esc")
                    .on_click(cx.listener(|this, _, window, cx| this.close_settings(window, cx))),
            )
            .into_any_element()
    }

    fn settings_footer(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        div()
            .h(px(52.))
            .flex_none()
            .px_4()
            .flex()
            .items_center()
            .gap_2()
            .border_t_1()
            .border_color(p.line)
            .when(self.settings_save_error.is_some(), |el| {
                el.child(
                    div()
                        .text_size(px(11.))
                        .text_color(p.error)
                        .child("Could not save settings · see status"),
                )
            })
            .child(div().flex_1())
            .child(
                Button::new("settings-reset")
                    .small()
                    .ghost()
                    .label("Reset to Defaults")
                    .on_click(cx.listener(|this, _, window, cx| this.reset_settings(window, cx))),
            )
            .child(
                Button::new("settings-done")
                    .small()
                    .primary()
                    .label("Done")
                    .on_click(cx.listener(|this, _, window, cx| this.close_settings(window, cx))),
            )
            .into_any_element()
    }

    fn appearance_section(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        self.settings_section(
            "Appearance",
            vec![
                self.settings_row(
                    "Theme",
                    self.segmented(
                        "setting-theme",
                        self.settings.theme,
                        &[
                            (ThemePreference::System, "System"),
                            (ThemePreference::Light, "Light"),
                            (ThemePreference::Dark, "Dark"),
                        ],
                        p,
                        cx,
                        |this, value, window, cx| this.set_theme_preference(value, window, cx),
                    ),
                    false,
                    p,
                ),
                self.settings_row(
                    "Window background",
                    self.segmented(
                        "setting-background",
                        self.settings.background,
                        &[
                            (BackgroundPreference::Opaque, "Opaque"),
                            (BackgroundPreference::Transparent, "Transparent"),
                            (BackgroundPreference::Blurred, "Blurred"),
                        ],
                        p,
                        cx,
                        |this, value, window, cx| this.set_background_preference(value, window, cx),
                    ),
                    false,
                    p,
                ),
                self.settings_row(
                    "Background opacity",
                    self.stepper(
                        StepperSpec {
                            id: "setting-opacity",
                            label: "background opacity",
                            value: self.settings.background_opacity,
                            min: AppSettings::MIN_OPACITY,
                            max: AppSettings::MAX_OPACITY,
                            step: 5,
                            suffix: "%",
                            enabled: self.settings.background != BackgroundPreference::Opaque,
                        },
                        p,
                        cx,
                        |this, value, cx| this.set_background_opacity(value, cx),
                    ),
                    true,
                    p,
                ),
            ],
            p,
        )
    }

    fn editor_section(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        self.settings_section(
            "Editor",
            vec![
                self.settings_row(
                    "Font size",
                    self.stepper(
                        StepperSpec {
                            id: "setting-font-size",
                            label: "editor font size",
                            value: self.settings.editor_font_size,
                            min: AppSettings::MIN_FONT_SIZE,
                            max: AppSettings::MAX_FONT_SIZE,
                            step: 1,
                            suffix: " px",
                            enabled: true,
                        },
                        p,
                        cx,
                        |this, value, cx| this.set_editor_font_size(value, cx),
                    ),
                    false,
                    p,
                ),
                self.settings_row(
                    "Line numbers",
                    self.settings_switch(
                        "setting-line-numbers",
                        "Line numbers",
                        self.settings.line_numbers,
                        p,
                        cx,
                        |this, value, window, cx| this.set_line_numbers(value, window, cx),
                    ),
                    false,
                    p,
                ),
                self.settings_row(
                    "Indent width",
                    self.segmented(
                        "setting-indent-width",
                        self.settings.indent_width,
                        &[(2, "2"), (4, "4"), (8, "8")],
                        p,
                        cx,
                        |this, value, _, cx| this.set_indent_width(value, cx),
                    ),
                    false,
                    p,
                ),
                self.settings_row(
                    "Indent using",
                    self.segmented(
                        "setting-indent-style",
                        self.settings.indent_with_tabs,
                        &[(false, "Spaces"), (true, "Tabs")],
                        p,
                        cx,
                        |this, value, _, cx| this.set_indent_with_tabs(value, cx),
                    ),
                    false,
                    p,
                ),
                self.settings_row(
                    "Word wrap by default",
                    self.settings_switch(
                        "setting-word-wrap",
                        "Word wrap",
                        self.settings.word_wrap,
                        p,
                        cx,
                        |this, value, window, cx| this.set_word_wrap_setting(value, window, cx),
                    ),
                    false,
                    p,
                ),
                self.settings_row(
                    "Inspect selection automatically",
                    self.settings_switch(
                        "setting-auto-inspect",
                        "Inspect selection automatically",
                        self.settings.auto_inspect,
                        p,
                        cx,
                        |this, value, _, cx| this.set_auto_inspect(value, cx),
                    ),
                    true,
                    p,
                ),
            ],
            p,
        )
    }

    fn workspace_section(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        self.settings_section(
            "Workspace",
            vec![
                self.settings_row(
                    "Project sidebar at startup",
                    self.settings_switch(
                        "setting-project-startup",
                        "Project sidebar at startup",
                        self.settings.show_project_on_startup,
                        p,
                        cx,
                        |this, value, _, cx| this.set_show_project_on_startup(value, cx),
                    ),
                    false,
                    p,
                ),
                self.settings_row(
                    "Playback speed",
                    self.segmented(
                        "setting-speed",
                        self.settings.replay_speed,
                        &[(1, "1/s"), (2, "2/s"), (4, "4/s"), (8, "8/s")],
                        p,
                        cx,
                        |this, value, _, cx| this.set_replay_speed(value, cx),
                    ),
                    true,
                    p,
                ),
            ],
            p,
        )
    }

    fn agent_section(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        self.settings_section(
            "AI agents",
            vec![
                self.settings_row(
                    "Local MCP server · saved files and Lab results",
                    Button::new("agent-copy-config")
                        .small()
                        .outline()
                        .icon(IconName::Copy)
                        .label("Copy MCP config")
                        .tooltip("Paste into an MCP-compatible client's configuration")
                        .on_click(cx.listener(|this, _, _, cx| {
                            match crate::agent::mcp_config() {
                                Ok(config) => {
                                    cx.write_to_clipboard(ClipboardItem::new_string(config));
                                    this.status = "MCP configuration copied".into();
                                }
                                Err(error) => this.status = format!("MCP configuration: {error:#}"),
                            }
                            cx.notify();
                        }))
                        .into_any_element(),
                    true,
                    p,
                ),
            ],
            p,
        )
    }

    fn settings_section(
        &self,
        title: &'static str,
        rows: Vec<AnyElement>,
        p: Palette,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div().flex().flex_col().gap_0p5().child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(title),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .rounded_md()
                    .border_1()
                    .border_color(p.line)
                    .bg(p.canvas)
                    .overflow_hidden()
                    .children(rows),
            )
            .into_any_element()
    }

    fn settings_row(
        &self,
        title: &'static str,
        control: AnyElement,
        last: bool,
        p: Palette,
    ) -> AnyElement {
        div()
            .min_h(px(52.))
            .px_3()
            .py_2()
            .flex()
            .items_center()
            .gap_4()
            .when(!last, |el| el.border_b_1().border_color(p.line))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(div().text_size(px(13.)).text_color(p.text).child(title)),
            )
            .child(div().flex_none().flex().items_center().child(control))
            .into_any_element()
    }

    fn segmented<T: Copy + PartialEq + 'static>(
        &self,
        group: &'static str,
        value: T,
        options: &[(T, &'static str)],
        p: Palette,
        cx: &mut Context<Self>,
        on_select: fn(&mut Self, T, &mut Window, &mut Context<Self>),
    ) -> AnyElement {
        let group_label = match group {
            "setting-theme" => "Theme",
            "setting-background" => "Window background",
            "setting-indent-width" => "Indent width",
            "setting-indent-style" => "Indent using",
            "setting-speed" => "Playback speed",
            _ => "Option",
        };
        div()
            .flex()
            .items_center()
            .gap_1()
            .children(options.iter().enumerate().map(|(index, (option, label))| {
                let option = *option;
                let selected = value == option;
                Button::new((group, index))
                    .xsmall()
                    .outline()
                    .label(*label)
                    .accessibility_label(format!("{group_label}: {label}"))
                    .selected(selected)
                    .toggled(selected)
                    .when(selected, |button| button.text_color(p.accent))
                    .on_click(
                        cx.listener(move |this, _, window, cx| on_select(this, option, window, cx)),
                    )
            }))
            .into_any_element()
    }

    fn stepper(
        &self,
        spec: StepperSpec,
        p: Palette,
        cx: &mut Context<Self>,
        on_change: fn(&mut Self, u8, &mut Context<Self>),
    ) -> AnyElement {
        let StepperSpec {
            id,
            label,
            value,
            min,
            max,
            step,
            suffix,
            enabled,
        } = spec;
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                Button::new((id, 0usize))
                    .xsmall()
                    .outline()
                    .icon(IconName::Minus)
                    .accessibility_label(format!("Decrease {label}, current value {value}{suffix}"))
                    .disabled(!enabled || value <= min)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        on_change(this, value.saturating_sub(step), cx)
                    })),
            )
            .child(
                div()
                    .w(px(52.))
                    .text_center()
                    .text_size(px(12.))
                    .text_color(if enabled { p.text } else { p.muted })
                    .child(format!("{value}{suffix}")),
            )
            .child(
                Button::new((id, 1usize))
                    .xsmall()
                    .outline()
                    .icon(IconName::Plus)
                    .accessibility_label(format!("Increase {label}, current value {value}{suffix}"))
                    .disabled(!enabled || value >= max)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        on_change(this, value.saturating_add(step), cx)
                    })),
            )
            .into_any_element()
    }

    fn settings_switch(
        &self,
        id: &'static str,
        label: &'static str,
        checked: bool,
        p: Palette,
        cx: &mut Context<Self>,
        on_change: fn(&mut Self, bool, &mut Window, &mut Context<Self>),
    ) -> AnyElement {
        let owner = cx.weak_entity();
        Switch::new(id)
            .checked(checked)
            .color(p.accent)
            .accessibility_label(label)
            .on_change(move |value, window, cx| {
                let _ = owner.update(cx, |this, cx| on_change(this, *value, window, cx));
            })
            .into_any_element()
    }
}
