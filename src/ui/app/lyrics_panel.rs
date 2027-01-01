//! 右侧歌词面板：显示 LRC/纯文本歌词，按播放进度高亮并滚动当前行，点击已同步歌词可跳转。

use gpui::{Context, IntoElement, div, prelude::*, px, rgb, uniform_list};

use super::{MusicApp, theme};
use crate::core::log;

impl MusicApp {
    pub(super) fn render_lyrics_panel(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px(px(16.))
            .py(px(14.))
            .border_b(px(1.))
            .border_color(theme::line_color())
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("歌词"),
            )
            .child(
                div()
                    .id("lyrics-close")
                    .px(px(8.))
                    .py(px(3.))
                    .rounded(px(6.))
                    .text_size(px(12.))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .cursor_pointer()
                    .hover(|style| style.bg(theme::hover_bg()).text_color(theme::text_primary_hsla()))
                    .child("收起")
                    .on_click(cx.listener(|this, _event, _window, cx| {
                        this.toggle_lyrics(cx);
                    })),
            );

        let body: gpui::AnyElement = if self.engine.state().current_index.is_none() {
            empty_hint("播放歌曲后在这里显示歌词", "同步歌词会自动滚动，点击歌词行可跳转")
        } else if self.lyrics_loading {
            empty_hint("正在加载歌词…", "先从本地缓存读取，没有时向 Navidrome 请求")
        } else if let Some(lyrics) = self.lyrics.as_ref() {
            if lyrics.is_empty() {
                empty_hint("暂无歌词", "服务器没有返回歌词，本地也没有缓存")
            } else {
                let lines = lyrics.lines.clone();
                let synced = lyrics.synced;
                let count = lines.len();
                let current_line = self.lyrics_current_line;
                let list = uniform_list(
                    "lyrics-lines",
                    count,
                    cx.processor(move |_this, range: std::ops::Range<usize>, _window, cx| {
                        let entity = cx.entity();
                        let mut rows = Vec::with_capacity(range.len());
                        for index in range {
                            let line = &lines[index];
                            let is_current = current_line == Some(index);
                            let start_ms = line.start_ms;
                            let text = line.text.clone();
                            rows.push(
                                div()
                                    .id(("lyric-line", index))
                                    .w_full()
                                    .h(px(36.))
                                    .px(px(8.))
                                    .rounded(px(6.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(if is_current { 14. } else { 13. }))
                                    .font_weight(if is_current {
                                        gpui::FontWeight::SEMIBOLD
                                    } else {
                                        gpui::FontWeight::NORMAL
                                    })
                                    .text_color(rgb(if is_current {
                                        theme::ACCENT_SOFT()
                                    } else if synced {
                                        theme::TEXT_SECONDARY()
                                    } else {
                                        theme::TEXT_SECONDARY()
                                    }))
                                    .child(div().w_full().child(text))
                                    .when(start_ms.is_some(), |row| {
                                        let row_entity = entity.clone();
                                        row.cursor_pointer().hover(|style| {
                                            style.bg(rgb(theme::ROW_HOVER()))
                                        })
                                        .on_click(move |_event, _window, cx| {
                                            if let Some(ms) = start_ms {
                                                let target = ms as f64 / 1000.0;
                                                let _ = row_entity.update(cx, |this, cx| {
                                                    this.engine.seek_to(target);
                                                    log::info(format!(
                                                        "歌词跳转播放进度：{target:.1} 秒"
                                                    ));
                                                    cx.notify();
                                                });
                                            }
                                        })
                                    }),
                            );
                        }
                        rows
                    }),
                )
                .track_scroll(&self.lyrics_scroll)
                .flex_1()
                .py(px(12.))
                .px(px(8.))
                .into_any_element();
                let hint = if synced {
                    "点击歌词行可跳转播放进度"
                } else {
                    "纯文本歌词（无时间轴）"
                };
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.))
                    .child(list)
                    .child(
                        div()
                            .px(px(12.))
                            .py(px(8.))
                            .text_size(px(11.))
                            .text_color(rgb(theme::TEXT_MUTED()))
                            .border_t(px(1.))
                            .border_color(theme::line_color())
                            .child(hint),
                    )
                    .into_any_element()
            }
        } else if self.lyrics_track_id.is_some() {
            empty_hint("暂无歌词", "服务器没有返回歌词，本地也没有缓存")
        } else {
            empty_hint("播放歌曲后在这里显示歌词", "同步歌词会自动滚动，点击歌词行可跳转")
        };

        div()
            .w(px(300.))
            .h_full()
            .flex_none()
            .relative()
            .flex()
            .flex_col()
            .rounded(px(theme::PANEL_RADIUS))
            .overflow_hidden()
            .bg(theme::panel_background())
            .border_1()
            .border_color(theme::glass_border())
            .shadow(theme::panel_shadow())
            .child(theme::reflection(theme::PANEL_RADIUS))
            .child(header)
            .child(body)
            .into_any_element()
    }
}

fn empty_hint(title: &'static str, detail: &'static str) -> gpui::AnyElement {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .px(px(24.))
        .text_align(gpui::TextAlign::Center)
        .child(
            div()
                .text_size(px(14.))
                .text_color(rgb(theme::TEXT_SECONDARY()))
                .child(title),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(rgb(theme::TEXT_MUTED()))
                .child(detail),
        )
        .into_any_element()
}
