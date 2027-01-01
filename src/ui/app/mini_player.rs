//! 迷你模式（Batch 5）：约 420×150 的紧凑播放条，隐藏侧栏/列表/歌词，窗口置顶。
//! 支持封面、歌曲信息、收藏、上一首/播放暂停/下一首、进度跳转与退出迷你模式。

use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px, rgb};

use super::slider::{self, SliderKind};
use super::{MusicApp, theme};
use crate::{player::PlayerState, ui::icons};

impl MusicApp {
    pub(super) fn render_mini_player(
        &self,
        cx: &mut Context<Self>,
        state: &PlayerState,
    ) -> AnyElement {
        let current = state
            .current_index
            .and_then(|index| self.tracks.get(index));

        let cover = self.cover_thumbnail(
            current.and_then(|track| track.cover_art_id.as_deref()),
            52.0,
            icons::ALBUM,
        );
        let title = current
            .map(|track| track.title.clone())
            .unwrap_or_else(|| "未在播放".to_string());
        let subtitle = current
            .map(|track| format!("{} · {}", track.artist, track.album))
            .unwrap_or_else(|| "点击播放按钮开始".to_string());
        let is_current_favorite = current
            .map(|track| self.favorites.contains(&track.id))
            .unwrap_or(false);

        let favorite = mini_button(
            "mini-player-favorite",
            icons::icon(icons::HEART, 16.0, if is_current_favorite {
                theme::ACCENT()
            } else {
                theme::TEXT_SECONDARY()
            })
            .into_any_element(),
        )
        .on_click(cx.listener(|this, _event, _window, cx| {
            this.toggle_current_favorite(cx);
        }));

        let prev = mini_button(
            "mini-player-prev",
            icons::icon(icons::PREV, 17.0, theme::TEXT()).into_any_element(),
        )
        .on_click(cx.listener(|this, _event, _window, cx| {
            this.play_relative(-1, cx);
        }));

        let play = div()
            .id("mini-player-play")
            .size(px(32.))
            .rounded_full()
            .bg(rgb(theme::ACCENT()))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|style| style.bg(rgb(theme::ACCENT_HOVER())))
            .child(icons::icon(
                if state.playing { icons::PAUSE } else { icons::PLAY },
                16.0,
                0xFFFFFF,
            ))
            .on_click(cx.listener(|this, _event, _window, cx| {
                this.toggle_play(cx);
            }));

        let next = mini_button(
            "mini-player-next",
            icons::icon(icons::NEXT, 17.0, theme::TEXT()).into_any_element(),
        )
        .on_click(cx.listener(|this, _event, _window, cx| {
            this.play_relative(1, cx);
        }));

        let exit = div()
            .id("mini-player-exit")
            .px(px(7.))
            .py(px(4.))
            .rounded(px(6.))
            .text_size(px(11.))
            .text_color(rgb(theme::TEXT_SECONDARY()))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(theme::ROW_HOVER())).text_color(rgb(theme::TEXT())))
            .child("退出")
            .on_click(cx.listener(|this, _event, window, cx| {
                this.toggle_mini_mode(window, cx);
            }));

        let top = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .pt(px(10.))
            .child(cover)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(3.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::TEXT()))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(theme::TEXT_SECONDARY()))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(subtitle),
                    ),
            )
            .child(favorite)
            .child(prev)
            .child(play)
            .child(next)
            .child(exit);

        let progress_row = self.render_mini_progress(state, cx);

        div()
            .id("mini-player-root")
            .relative()
            .flex()
            .flex_col()
            .justify_center()
            .size_full()
            .bg(rgb(theme::BG()))
            .text_color(rgb(theme::TEXT()))
            .font_family("Microsoft YaHei")
            .child(top)
            .child(progress_row)
            .child(slider::window_drag_mouse_listeners(cx))
            .into_any_element()
    }

    fn render_mini_progress(
        &self,
        state: &PlayerState,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (ratio, position, duration) = self.displayed_progress(state);
        let dragging = self
            .slider_drag
            .is_some_and(|drag| drag.kind == SliderKind::MiniProgress);
        let time = |secs: f64| -> String {
            let total = secs.max(0.0).round() as u64;
            format!("{:02}:{:02}", total / 60, total % 60)
        };
        let progress_slider = slider::slider_surface(
            "mini-progress",
            "mini-progress-slider",
            SliderKind::MiniProgress,
            ratio,
            dragging,
            theme::ACCENT(),
            theme::ACCENT(),
            self.mini_progress_bounds.clone(),
            cx,
        )
        .flex_1()
        .min_w(px(0.));

        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .pt(px(8.))
            .pb(px(10.))
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .child(time(position)),
            )
            .child(progress_slider)
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .child(time(duration)),
            )
            .child(
                div()
                    .id("mini-lyrics-open")
                    .px(px(6.))
                    .py(px(2.))
                    .rounded(px(5.))
                    .text_size(px(11.))
                    .text_color(rgb(if self.lyrics_visible {
                        theme::ACCENT_SOFT()
                    } else {
                        theme::TEXT_SECONDARY()
                    }))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::ROW_HOVER())))
                    .child("歌词")
                    .on_click(cx.listener(|this, _event, window, cx| {
                        if !this.mini_mode {
                            this.toggle_lyrics(cx);
                        } else {
                            // 迷你模式下点击歌词：退出迷你并显示歌词面板。
                            this.lyrics_visible = true;
                            this.toggle_mini_mode(window, cx);
                            cx.notify();
                        }
                    })),
            )
            .into_any_element()
    }
}

fn mini_button(id: &'static str, content: AnyElement) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .size(px(28.))
        .rounded(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|style| style.bg(rgb(theme::ROW_HOVER())))
        .child(content)
}
