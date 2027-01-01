//! 自绘标题栏：应用标识、深/浅主题快切与窗口控制按钮。
//!
//! Windows 平台通过 `window_control_area` 把按钮交给系统做命中测试，
//! 因此最小化、最大化/还原、关闭以及拖动、双击最大化都保持原生行为。

use gpui::{Context, FontWeight, IntoElement, WindowControlArea, div, prelude::*, px};

use crate::{
    core::config::ThemePreference,
    ui::{icons, theme},
};

use super::MusicApp;

impl MusicApp {
    pub(super) fn render_titlebar(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let light = theme::is_light();

        let brand = div()
            .id("titlebar-drag")
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .flex()
            .items_center()
            .gap(px(9.))
            .window_control_area(WindowControlArea::Drag)
            .child(
                div()
                    .size(px(26.))
                    .flex_none()
                    .rounded(px(8.))
                    .bg(theme::logo_gradient())
                    .border_1()
                    .border_color(gpui::Hsla::from(gpui::rgb(0xFFFFFF)).opacity(0.24))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icons::icon(icons::SONGS, 14.0, 0xFFFFFF)),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::text_primary_hsla())
                    .child("Music One"),
            );

        let theme_switch = div()
            .h(px(32.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(3.))
            .rounded(px(12.))
            .bg(theme::window_bg())
            .border_1()
            .border_color(theme::glass_border())
            .child(theme_option("title-theme-dark", "深色", !light, cx))
            .child(theme_option("title-theme-light", "浅色", light, cx));

        let min_button = window_button("win-button-min", WindowControlArea::Min)
            .hover(|style| style.bg(theme::hover_bg_strong()))
            .child(div().w(px(10.)).h(px(1.5)).rounded_full().bg(theme::text_secondary_hsla()));
        let max_button = window_button("win-button-max", WindowControlArea::Max)
            .hover(|style| style.bg(theme::hover_bg_strong()))
            .child(
                div()
                    .size(px(9.5))
                    .rounded(px(2.))
                    .border_1()
                    .border_color(theme::text_secondary_hsla()),
            );
        let close_button = window_button("win-button-close", WindowControlArea::Close)
            .hover(|style| style.bg(gpui::rgb(0xE5484D)))
            .child(
                div()
                    .text_size(px(15.))
                    .line_height(px(15.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::text_secondary_hsla())
                    .child("×"),
            );

        let window_controls = div()
            .h(px(32.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(3.))
            .rounded(px(12.))
            .bg(theme::window_bg())
            .border_1()
            .border_color(theme::glass_border())
            .child(min_button)
            .child(max_button)
            .child(close_button);

        div()
            .h(px(48.))
            .flex_none()
            .w_full()
            .px(px(20.))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(brand)
            .child(theme_switch)
            .child(window_controls)
            .into_any_element()
    }
}

fn theme_option(
    id: &'static str,
    label: &'static str,
    active: bool,
    cx: &mut Context<MusicApp>,
) -> gpui::Stateful<gpui::Div> {
    let preference = if label == "浅色" {
        ThemePreference::Light
    } else {
        ThemePreference::Dark
    };
    let mut button = div()
        .id(id)
        .h(px(24.))
        .px(px(10.))
        .rounded(px(8.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .when(active, |button| {
            button
                .bg(theme::accent_soft())
                .text_color(theme::accent_text_hsla())
                .border_1()
                .border_color(theme::accent_border())
        })
        .when(!active, |button| {
            button
                .text_color(theme::text_muted_hsla())
                .hover(|style| style.text_color(theme::text_secondary_hsla()))
        })
        .child(label);
    button = button.on_click(cx.listener(move |this, _event, _window, cx| {
        this.set_theme_preference(preference, cx);
    }));
    button
}

fn window_button(
    id: &'static str,
    area: WindowControlArea,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .w(px(32.))
        .h(px(24.))
        .flex_none()
        .rounded(px(8.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .window_control_area(area)
}
