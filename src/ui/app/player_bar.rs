use gpui::{
    AnyElement, AnyView, Context, FontWeight, IntoElement, Render, Window, div, img, prelude::*,
    px, rgb,
};

use crate::core::{config, log, models::format_position};
use crate::player::{PlayerState, RepeatMode};
use crate::ui::{icons, theme};

use super::slider::{self, SliderKind};
use super::MusicApp;

struct TooltipLabel {
    text: &'static str,
}

impl Render for TooltipLabel {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(6.))
            .bg(rgb(theme::SURFACE_2()))
            .border_1()
            .border_color(rgb(theme::BORDER()))
            .text_size(px(11.))
            .text_color(rgb(theme::TEXT()))
            .child(self.text)
    }
}

impl MusicApp {
    pub(super) fn render_player_bar(
        &self,
        cx: &mut Context<Self>,
        state: &PlayerState,
    ) -> AnyElement {
        let current_track = state.current_index.and_then(|index| self.tracks.get(index));
        let error_text = self
            .playback_error
            .clone()
            .filter(|text| !text.is_empty())
            .or_else(|| state.error.clone());
        let (title, subtitle, subtitle_color) = match (current_track, error_text) {
            (Some(track), Some(error)) => (track.title.clone(), error, theme::DANGER()),
            (Some(track), None) => (
                track.title.clone(),
                format!("{} · {}", track.artist, track.album),
                theme::TEXT_MUTED(),
            ),
            (None, Some(error)) => ("未在播放".to_string(), error, theme::DANGER()),
            (None, None) => (
                "未在播放".to_string(),
                "点击列表中的歌曲开始播放".to_string(),
                theme::TEXT_MUTED(),
            ),
        };

        let (progress, position_secs, duration_secs) = self.displayed_progress(state);
        let volume_percent = self.displayed_volume_percent(state);
        let volume_progress = (volume_percent / 100.0).clamp(0.0, 1.0);
        let dragging_progress = self
            .slider_drag
            .is_some_and(|drag| drag.kind == SliderKind::Progress);
        let dragging_volume = self
            .slider_drag
            .is_some_and(|drag| drag.kind == SliderKind::Volume);
        let play_icon = if state.playing {
            icons::PAUSE
        } else {
            icons::PLAY
        };

        let is_favorite = current_track
            .map(|track| self.favorites.contains(&track.id))
            .unwrap_or(false);
        let favorite_button = div()
            .id("player-favorite")
            .size(px(30.))
            .flex_none()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|style| style.bg(rgb(theme::SURFACE_2())))
            .child(icons::icon(
                icons::HEART,
                16.0,
                if is_favorite {
                    theme::ACCENT()
                } else if current_track.is_some() {
                    theme::TEXT_MUTED()
                } else {
                    theme::BORDER()
                },
            ))
            .on_click(cx.listener(|this, _event, _window, cx| {
                this.toggle_current_favorite(cx);
            }));

        let left = div()
            .w(px(300.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(match current_track.and_then(|track| track.cover_art_id.as_deref()) {
                Some(_) => self.cover_thumbnail(
                    current_track.and_then(|track| track.cover_art_id.as_deref()),
                    54.0,
                    icons::ALBUM,
                ),
                None => img(self.logo.clone()).size(px(54.)).flex_none().into_any_element(),
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .flex_1()
                    .min_w(px(0.))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::TEXT()))
                            .child(title),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(rgb(subtitle_color))
                            .child(subtitle),
                    ),
            )
            .child(favorite_button);

        let prev_button = div()
            .id("player-prev")
            .size(px(30.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|style| style.bg(rgb(theme::SURFACE_2())))
            .child(icons::icon(icons::PREV, 16.0, theme::TEXT_SECONDARY()))
            .on_click(cx.listener(|this, _event, _window, cx| this.play_relative(-1, cx)));

        let play_button = div()
            .id("player-toggle")
            .size(px(38.))
            .rounded_full()
            .bg(rgb(theme::ACCENT()))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|style| style.bg(rgb(theme::ACCENT_HOVER())))
            .child(icons::icon(play_icon, 16.0, 0xFFFFFF))
            .on_click(cx.listener(|this, _event, _window, cx| this.toggle_play(cx)));

        let next_button = div()
            .id("player-next")
            .size(px(30.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|style| style.bg(rgb(theme::SURFACE_2())))
            .child(icons::icon(icons::NEXT, 16.0, theme::TEXT_SECONDARY()))
            .on_click(cx.listener(|this, _event, _window, cx| this.play_relative(1, cx)));

        let shuffle_on = self.queue.shuffle();
        let shuffle_button = div()
            .id("player-shuffle")
            .size(px(30.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|style| style.bg(rgb(theme::SURFACE_2())))
            .child(icons::icon(
                icons::SHUFFLE,
                15.0,
                if shuffle_on {
                    theme::ACCENT()
                } else {
                    theme::TEXT_MUTED()
                },
            ))
            .tooltip(move |_window, cx| {
                AnyView::from(cx.new(|_cx| TooltipLabel {
                    text: if shuffle_on {
                        "随机播放：已开启（点击关闭并恢复原队列顺序）"
                    } else {
                        "随机播放：已关闭（点击开启）"
                    },
                }))
            })
            .on_click(cx.listener(|this, _event, _window, cx| this.toggle_shuffle(cx)));

        let repeat = self.queue.repeat_mode();
        let repeat_color = if repeat == RepeatMode::Off {
            theme::TEXT_MUTED()
        } else {
            theme::ACCENT()
        };
        let repeat_inner = if repeat == RepeatMode::One {
            div()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .child(icons::icon(icons::REPEAT, 15.0, repeat_color))
                .child(
                    div()
                        .absolute()
                        .bottom(px(-2.))
                        .right(px(-4.))
                        .px(px(2.))
                        .rounded(px(3.))
                        .bg(rgb(theme::BG()))
                        .text_size(px(8.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(theme::ACCENT()))
                        .child("1"),
                )
                .into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .justify_center()
                .child(icons::icon(icons::REPEAT, 15.0, repeat_color))
                .into_any_element()
        };
        let repeat_tip = match repeat {
            RepeatMode::Off => "循环：关闭（点击切换为列表循环）",
            RepeatMode::All => "循环：列表循环（点击切换为单曲循环）",
            RepeatMode::One => "循环：单曲循环（点击切换为关闭）",
        };
        let repeat_button = div()
            .id("player-repeat")
            .size(px(30.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|style| style.bg(rgb(theme::SURFACE_2())))
            .child(repeat_inner)
            .tooltip(move |_window, cx| {
                AnyView::from(cx.new(|_cx| TooltipLabel { text: repeat_tip }))
            })
            .on_click(cx.listener(|this, _event, _window, cx| this.toggle_repeat(cx)));

        let controls = div()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .child(shuffle_button)
            .child(prev_button)
            .child(play_button)
            .child(next_button)
            .child(repeat_button);

        let progress_bar = slider::slider_surface(
            "player-progress",
            "player-progress-slider",
            SliderKind::Progress,
            progress,
            dragging_progress,
            theme::ACCENT(),
            theme::ACCENT(),
            self.progress_bounds.clone(),
            cx,
        )
        .flex_1()
        .min_w(px(0.));

        let duration_text = if duration_secs > 0.0 {
            format_position(duration_secs)
        } else {
            "00:00".to_string()
        };

        let progress_row = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .w(px(42.))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .text_size(px(11.))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .child(format_position(position_secs)),
            )
            .child(progress_bar)
            .child(
                div()
                    .w(px(42.))
                    .flex_none()
                    .text_size(px(11.))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .child(duration_text),
            );

        let center = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .gap(px(3.))
            .child(controls)
            .child(progress_row);

        let volume_bar = slider::slider_surface(
            "player-volume",
            "player-volume-slider",
            SliderKind::Volume,
            volume_progress,
            dragging_volume,
            theme::TEXT_SECONDARY(),
            theme::TEXT(),
            self.volume_bounds.clone(),
            cx,
        )
        .w(px(88.));

        let muted = self.muted_volume.is_some();
        let mute_button = div()
            .id("player-mute")
            .size(px(26.))
            .flex_none()
            .rounded(px(6.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|style| style.bg(rgb(theme::SURFACE_2())))
            .child(icons::icon(
                icons::VOLUME,
                16.0,
                if muted {
                    theme::ACCENT()
                } else {
                    theme::TEXT_MUTED()
                },
            ))
            .on_click(cx.listener(|this, _event, _window, cx| {
                this.toggle_mute(cx);
            }));

        let lyrics_button = div()
            .id("player-lyrics")
            .px(px(7.))
            .py(px(4.))
            .rounded(px(6.))
            .text_size(px(11.))
            .cursor_pointer()
            .text_color(rgb(if self.lyrics_visible {
                theme::ACCENT_SOFT()
            } else {
                theme::TEXT_SECONDARY()
            }))
            .hover(|style| style.bg(rgb(theme::SURFACE_2())).text_color(rgb(theme::TEXT())))
            .child("歌词")
            .on_click(cx.listener(|this, _event, _window, cx| {
                this.toggle_lyrics(cx);
            }));

        let mini_button = div()
            .id("player-mini")
            .px(px(7.))
            .py(px(4.))
            .rounded(px(6.))
            .text_size(px(11.))
            .text_color(rgb(theme::TEXT_SECONDARY()))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(theme::SURFACE_2())).text_color(rgb(theme::TEXT())))
            .child("迷你")
            .on_click(cx.listener(|this, _event, window, cx| {
                this.toggle_mini_mode(window, cx);
            }));

        let right = div()
            .w(px(300.))
            .flex_none()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(6.))
            .child(mute_button)
            .child(volume_bar)
            .child(
                div()
                    .w(px(32.))
                    .text_size(px(11.))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .child(format!("{:.0}%", volume_percent)),
            )
            .child(lyrics_button)
            .child(mini_button);

        div()
            .h(px(92.))
            .w_full()
            .flex_none()
            .bg(rgb(theme::PLAYER_BAR()))
            .border_t_1()
            .border_color(rgb(theme::BORDER()))
            .px(px(24.))
            .flex()
            .items_center()
            .gap(px(20.))
            .child(left)
            .child(center)
            .child(right)
            .into_any_element()
    }

    pub(super) fn set_volume(&mut self, percent: f64, cx: &mut Context<Self>) {
        self.engine.set_volume(percent);
        let volume = self.engine.state().volume;
        self.config.volume = volume;
        if let Err(error) = self.config.save_to(&config::config_path()) {
            log::warn(format!("保存音量配置失败：{error:#}"));
        }
        log::info(format!("音量调整为 {volume:.0}%"));
        cx.notify();
    }
}
