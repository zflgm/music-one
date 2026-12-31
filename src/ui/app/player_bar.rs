use gpui::{AnyElement, Context, FontWeight, IntoElement, div, img, prelude::*, px, relative, rgb};

use crate::core::models::format_position;
use crate::player::PlayerState;
use crate::ui::{icons, theme};

use super::MusicApp;

impl MusicApp {
    pub(super) fn render_player_bar(
        &self,
        cx: &mut Context<Self>,
        state: &PlayerState,
    ) -> AnyElement {
        let current_track = state.current_index.and_then(|index| self.tracks.get(index));
        let (title, subtitle) = match current_track {
            Some(track) => (track.title.clone(), format!("{} · {}", track.artist, track.album)),
            None => (
                "未在播放".to_string(),
                "点击列表中的歌曲开始播放".to_string(),
            ),
        };

        let progress = state.progress();
        let volume_progress = (state.volume / 100.0).clamp(0.0, 1.0) as f32;
        let play_icon = if state.playing {
            icons::PAUSE
        } else {
            icons::PLAY
        };

        let left = div()
            .w(px(280.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(img(self.logo.clone()).size(px(54.)).flex_none())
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
                            .text_color(rgb(theme::TEXT))
                            .child(title),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(rgb(theme::TEXT_MUTED))
                            .child(subtitle),
                    ),
            );

        let prev_button = div()
            .id("player-prev")
            .size(px(30.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|style| style.bg(rgb(theme::SURFACE_2)))
            .child(icons::icon(icons::PREV, 16.0, theme::TEXT_SECONDARY))
            .on_click(cx.listener(|this, _event, _window, cx| this.play_relative(-1, cx)));

        let play_button = div()
            .id("player-toggle")
            .size(px(38.))
            .rounded_full()
            .bg(rgb(theme::ACCENT))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|style| style.bg(rgb(theme::ACCENT_HOVER)))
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
            .hover(|style| style.bg(rgb(theme::SURFACE_2)))
            .child(icons::icon(icons::NEXT, 16.0, theme::TEXT_SECONDARY))
            .on_click(cx.listener(|this, _event, _window, cx| this.play_relative(1, cx)));

        let controls = div()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(18.))
            .child(prev_button)
            .child(play_button)
            .child(next_button);

        let progress_bar = div()
            .flex_1()
            .h(px(4.))
            .rounded_full()
            .bg(rgb(theme::PROGRESS_TRACK))
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .w(relative(progress))
                    .rounded_full()
                    .bg(rgb(theme::ACCENT)),
            );

        let duration_text = if state.duration_secs > 0.0 {
            format_position(state.duration_secs)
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
                    .w(px(38.))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .text_size(px(11.))
                    .text_color(rgb(theme::TEXT_MUTED))
                    .child(format_position(state.position_secs)),
            )
            .child(progress_bar)
            .child(
                div()
                    .w(px(38.))
                    .flex_none()
                    .text_size(px(11.))
                    .text_color(rgb(theme::TEXT_MUTED))
                    .child(duration_text),
            );

        let center = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .gap(px(9.))
            .child(controls)
            .child(progress_row);

        let right = div()
            .w(px(220.))
            .flex_none()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(10.))
            .child(icons::icon(icons::VOLUME, 16.0, theme::TEXT_MUTED))
            .child(
                div()
                    .w(px(88.))
                    .h(px(4.))
                    .rounded_full()
                    .bg(rgb(theme::PROGRESS_TRACK))
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(relative(volume_progress))
                            .rounded_full()
                            .bg(rgb(theme::TEXT_SECONDARY)),
                    ),
            )
            .child(
                div()
                    .w(px(34.))
                    .text_size(px(11.))
                    .text_color(rgb(theme::TEXT_MUTED))
                    .child(format!("{:.0}%", state.volume)),
            );

        div()
            .h(px(92.))
            .w_full()
            .flex_none()
            .bg(rgb(theme::PLAYER_BAR))
            .border_t_1()
            .border_color(rgb(theme::BORDER))
            .px(px(24.))
            .flex()
            .items_center()
            .gap(px(20.))
            .child(left)
            .child(center)
            .child(right)
            .into_any_element()
    }
}
