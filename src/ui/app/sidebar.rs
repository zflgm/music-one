use gpui::{AnyElement, Context, Div, FontWeight, IntoElement, div, img, prelude::*, px, rgb};

use crate::core::clock;
use crate::ui::{icons, theme};

use super::{MusicApp, NavView};

impl MusicApp {
    pub(super) fn render_sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let brand = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(8.))
            .h(px(44.))
            .child(img(self.logo.clone()).size(px(34.)).flex_none())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(theme::TEXT()))
                            .child("Music One"),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgb(theme::TEXT_MUTED()))
                            .child("轻量桌面音乐客户端"),
                    ),
            );

        let mut library_nav = div().flex().flex_col().gap(px(2.));
        for view in NavView::LIBRARY {
            library_nav = library_nav.child(self.render_nav_item(view, cx));
        }

        let (status_title, line1, line2, dot_color) = if self.tracks_are_demo {
            (
                "界面预览".to_string(),
                format!("{} 首模拟歌曲", self.tracks.len()),
                "Batch 1 预览数据".to_string(),
                theme::ACCENT(),
            )
        } else {
            let sync_line = self
                .library_stats
                .last_sync_at
                .map(|timestamp| format!("上次同步 {}", clock::format_local_timestamp(timestamp)))
                .unwrap_or_else(|| "已缓存到本地".to_string());
            (
                "Navidrome 曲库".to_string(),
                format!("{} 首歌曲", self.tracks.len()),
                sync_line,
                theme::SUCCESS(),
            )
        };

        let status_card = div()
            .mt(px(10.))
            .px(px(12.))
            .py(px(10.))
            .rounded_lg()
            .bg(rgb(theme::SURFACE()))
            .border_1()
            .border_color(rgb(theme::BORDER()))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().size(px(6.)).rounded_full().bg(rgb(dot_color)))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::TEXT_SECONDARY()))
                            .child(status_title),
                    ),
            )
            .child(
                div()
                    .text_size(px(10.5))
                    .line_height(px(15.))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .child(line1),
            )
            .child(
                div()
                    .text_size(px(10.5))
                    .line_height(px(15.))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .truncate()
                    .child(line2),
            );

        div()
            .w(px(212.))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(rgb(theme::SIDEBAR()))
            .border_r_1()
            .border_color(rgb(theme::BORDER()))
            .px(px(12.))
            .pt(px(18.))
            .pb(px(14.))
            .child(brand)
            .child(section_label("音乐库"))
            .child(library_nav)
            .child(section_label("播放"))
            .child(self.render_nav_item(NavView::Queue, cx))
            .child(div().flex_1())
            .child(self.render_nav_item(NavView::Settings, cx))
            .child(status_card)
            .into_any_element()
    }

    fn render_nav_item(&self, view: NavView, cx: &mut Context<Self>) -> AnyElement {
        let active = self.active_view == view;
        let mut item = div()
            .id(view.id())
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(38.))
            .px(px(10.))
            .rounded_lg()
            .cursor_pointer()
            .bg(rgb(if active {
                theme::NAV_ACTIVE()
            } else {
                theme::SIDEBAR()
            }))
            .hover(move |style| {
                style.bg(rgb(if active {
                    theme::NAV_ACTIVE()
                } else {
                    theme::ROW_HOVER()
                }))
            })
            .child(icons::icon(
                view.icon(),
                18.0,
                if active {
                    theme::ACCENT_SOFT()
                } else {
                    theme::TEXT_MUTED()
                },
            ))
            .child(
                div()
                    .flex_1()
                    .text_size(px(13.5))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(rgb(if active {
                        theme::TEXT()
                    } else {
                        theme::TEXT_SECONDARY()
                    }))
                    .child(view.title()),
            );

        if view == NavView::Songs {
            item = item.child(
                div()
                    .h(px(18.))
                    .px(px(7.))
                    .rounded_full()
                    .bg(rgb(theme::ACCENT_DIM()))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(10.5))
                    .text_color(rgb(theme::ACCENT_SOFT()))
                    .child(self.tracks.len().to_string()),
            );
        }

        item.on_click(cx.listener(move |this, _event, _window, cx| this.set_view(view, cx)))
            .into_any_element()
    }
}

fn section_label(text: &'static str) -> Div {
    div()
        .px(px(10.))
        .pt(px(18.))
        .pb(px(6.))
        .text_size(px(11.))
        .text_color(rgb(theme::TEXT_MUTED()))
        .child(text)
}
