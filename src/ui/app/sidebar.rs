use gpui::{
    AnyElement, BoxShadow, Context, Div, FontWeight, Hsla, IntoElement, div, prelude::*, px, rgb,
};

use crate::core::{clock, models::format_duration};
use crate::ui::{icons, theme};

use super::{DetailView, MusicApp, NavView};

impl MusicApp {
    pub(super) fn render_sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut library_nav = div().flex().flex_col().gap(px(3.));
        for view in NavView::LIBRARY {
            library_nav = library_nav.child(self.render_nav_item(view, cx));
        }

        let active_playlist = match &self.detail {
            Some(DetailView::Playlist(id)) => Some(id.as_str()),
            _ => None,
        };
        let mut playlist_cards = div()
            .id("sidebar-playlist-scroll")
            .flex()
            .flex_col()
            .gap(px(4.))
            .max_h(px(238.))
            .flex_none()
            .overflow_y_scroll();
        if self.playlists.is_empty() {
            playlist_cards = playlist_cards.child(
                div()
                    .px(px(10.))
                    .py(px(8.))
                    .text_size(px(10.5))
                    .text_color(theme::text_muted_hsla())
                    .child("还没有歌单"),
            );
        } else {
            for (index, playlist) in self.playlists.iter().enumerate() {
                playlist_cards = playlist_cards
                    .child(self.render_sidebar_playlist(index, playlist, active_playlist, cx));
            }
        }

        let new_playlist = div()
            .id("sidebar-new-playlist")
            .mt(px(5.))
            .h(px(34.))
            .px(px(11.))
            .rounded(px(12.))
            .flex()
            .items_center()
            .gap(px(8.))
            .cursor_pointer()
            .text_size(px(11.5))
            .text_color(theme::text_muted_hsla())
            .hover(|style| style.bg(theme::hover_bg()).text_color(theme::text_secondary_hsla()))
            .child(
                div()
                    .w(px(12.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(15.))
                    .text_color(theme::text_muted_hsla())
                    .child("+"),
            )
            .child("新建歌单")
            .on_click(cx.listener(|this, _event, window, cx| {
                this.open_new_playlist_prompt(window, cx);
            }));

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
                .map(|timestamp| format!("同步 {}", clock::format_local_timestamp(timestamp)))
                .unwrap_or_else(|| "已缓存到本地".to_string());
            (
                "Navidrome 曲库".to_string(),
                format!("{} 首 · 在线", self.tracks.len()),
                sync_line,
                theme::SUCCESS(),
            )
        };

        let status_card = div()
            .mt(px(5.))
            .h(px(54.))
            .px(px(12.))
            .rounded(px(16.))
            .bg(theme::card_bg())
            .border_1()
            .border_color(theme::glass_border())
            .flex()
            .items_center()
            .gap(px(9.))
            .child(
                div()
                    .size(px(7.))
                    .flex_none()
                    .rounded_full()
                    .bg(rgb(dot_color))
                    .shadow(vec![
                        BoxShadow::new(px(0.), px(0.), rgb(dot_color).opacity(0.55).into())
                            .blur_radius(px(8.)),
                    ]),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .min_w(px(0.))
                    .flex_1()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text_secondary_hsla())
                            .child(status_title),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(10.))
                            .text_color(theme::text_muted_hsla())
                            .child(line1),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(9.5))
                            .text_color(theme::text_faint_hsla())
                            .child(line2),
                    ),
            );

        div()
            .w(px(236.))
            .flex_none()
            .h_full()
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
            .px(px(12.))
            .pt(px(14.))
            .pb(px(14.))
            .child(section_label("音乐库"))
            .child(library_nav)
            .child(section_label("我的歌单"))
            .child(playlist_cards)
            .child(new_playlist)
            .child(div().flex_1().min_h(px(0.)))
            .child(self.render_nav_item(NavView::Queue, cx))
            .child(self.render_nav_item(NavView::Settings, cx))
            .child(status_card)
            .into_any_element()
    }

    fn render_sidebar_playlist(
        &self,
        index: usize,
        playlist: &crate::core::models::Playlist,
        active_playlist: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = active_playlist == Some(playlist.id.as_str());
        let count = if playlist.track_ids.is_empty() {
            playlist.song_count as usize
        } else {
            playlist.track_ids.len()
        };
        let total_secs: u32 = playlist
            .track_ids
            .iter()
            .filter_map(|track_id| self.tracks.iter().find(|track| &track.id == track_id))
            .map(|track| track.duration_secs)
            .sum();
        let sub = if total_secs > 0 {
            format!("{count} 首 · {}", format_duration(total_secs))
        } else {
            format!("{count} 首歌曲")
        };
        let glyph = playlist
            .name
            .chars()
            .next()
            .map(|ch| ch.to_uppercase().collect::<String>())
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| "♫".to_string());
        let playlist_id = playlist.id.clone();

        let mut card = div()
            .id(("sidebar-playlist", index))
            .w_full()
            .h(px(54.))
            .flex_none()
            .px(px(10.))
            .rounded(px(16.))
            .border_1()
            .flex()
            .items_center()
            .gap(px(10.))
            .cursor_pointer()
            .bg(theme::card_bg())
            .border_color(theme::glass_border())
            .hover(|style| style.bg(theme::hover_bg()).border_color(theme::glass_border_strong()));
        if active {
            card = card
                .bg(theme::accent_soft())
                .border_color(theme::accent_border());
        }
        card = card
            .child(
                div()
                    .size(px(32.))
                    .flex_none()
                    .rounded(px(9.))
                    .bg(theme::playlist_thumb_gradient())
                    .border_1()
                    .border_color(Hsla::from(rgb(0xFFFFFF)).opacity(0.22))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(13.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(0xFFFFFF))
                    .child(glyph),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text_primary_hsla())
                            .child(playlist.name.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(9.5))
                            .text_color(theme::text_muted_hsla())
                            .child(sub),
                    ),
            )
            .when(active, |card| {
                card.child(
                    div()
                        .size(px(6.))
                        .flex_none()
                        .rounded_full()
                        .bg(theme::accent_hsla()),
                )
            })
            .on_click(cx.listener(move |this, _event, _window, cx| {
                this.open_detail(
                    DetailView::Playlist(playlist_id.clone()),
                    NavView::Playlists,
                    cx,
                );
            }));
        card.into_any_element()
    }

    fn render_nav_item(&self, view: NavView, cx: &mut Context<Self>) -> AnyElement {
        let active = self.active_view == view;
        let mut item = div()
            .id(view.id())
            .w_full()
            .h(px(38.))
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(10.))
            .rounded(px(12.))
            .border_1()
            .border_color(gpui::transparent_black())
            .cursor_pointer()
            .hover(move |style| {
                if active {
                    style
                } else {
                    style.bg(theme::hover_bg()).text_color(theme::text_primary_hsla())
                }
            });
        if active {
            item = item
                .bg(theme::nav_active_background())
                .border_color(theme::nav_active_border());
        }
        item = item
            .child(icons::icon(
                view.icon(),
                16.0,
                if active {
                    theme::ACCENT()
                } else {
                    theme::TEXT_MUTED()
                },
            ))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_size(px(12.5))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active {
                        theme::text_primary_hsla()
                    } else {
                        theme::text_secondary_hsla()
                    })
                    .child(view.title()),
            );

        if view == NavView::Songs {
            item = item.child(
                div()
                    .h(px(18.))
                    .px(px(6.))
                    .rounded_full()
                    .bg(theme::pill_bg())
                    .border_1()
                    .border_color(theme::pill_border())
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(9.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::text_muted_hsla())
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
        .pt(px(10.))
        .pb(px(5.))
        .text_size(px(10.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::text_faint_hsla())
        .child(text)
}
