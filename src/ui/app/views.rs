use gpui::{
    AnyElement, Context, Div, FontWeight, IntoElement, div, prelude::*, px, rgb, uniform_list,
};

use crate::core::clock;
use crate::player::PlaybackEngine;
use crate::ui::{icons, theme};

use super::{MusicApp, NavView};

impl MusicApp {
    pub(super) fn render_main(&self, cx: &mut Context<Self>) -> AnyElement {
        let subtitle = if self.active_view == NavView::Songs {
            if self.tracks_are_demo {
                format!("共 {} 首歌曲 · 预览数据", self.tracks.len())
            } else {
                let sync_text = self
                    .library_stats
                    .last_sync_at
                    .map(|timestamp| {
                        format!(" · 上次同步 {}", clock::format_local_timestamp(timestamp))
                    })
                    .unwrap_or_default();
                format!(
                    "共 {} 首歌曲 · 来源：Navidrome{}",
                    self.tracks.len(),
                    sync_text
                )
            }
        } else {
            self.active_view.subtitle().to_string()
        };

        let topbar = div()
            .h(px(72.))
            .flex_none()
            .px(px(28.))
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(rgb(theme::BORDER_SOFT))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_size(px(21.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::TEXT))
                            .child(self.active_view.title()),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(theme::TEXT_MUTED))
                            .truncate()
                            .child(subtitle),
                    ),
            )
            .child(self.render_search_box());

        let content = match self.active_view {
            NavView::Songs => self.render_song_list(cx),
            NavView::Settings => self.render_settings(cx),
            view => self.render_placeholder(view),
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .min_h(px(0.))
            .bg(rgb(theme::BG))
            .child(topbar)
            .child(content)
            .into_any_element()
    }

    fn render_search_box(&self) -> Div {
        div()
            .w(px(300.))
            .h(px(36.))
            .flex_none()
            .px(px(12.))
            .rounded_full()
            .bg(rgb(theme::SURFACE))
            .border_1()
            .border_color(rgb(theme::BORDER))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(icons::icon(icons::SEARCH, 15.0, theme::TEXT_MUTED))
            .child(
                div()
                    .flex_1()
                    .text_size(px(12.5))
                    .text_color(rgb(theme::TEXT_MUTED))
                    .child("搜索歌曲、艺术家、专辑"),
            )
            .child(
                div()
                    .px(px(6.))
                    .h(px(20.))
                    .rounded_md()
                    .bg(rgb(theme::KEYCAP_BG))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(10.))
                    .text_color(rgb(theme::TEXT_MUTED))
                    .child("Ctrl K"),
            )
    }

    fn render_song_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let header = div()
            .h(px(36.))
            .flex_none()
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(12.))
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .text_size(px(11.5))
            .text_color(rgb(theme::TEXT_MUTED))
            .child(div().w(px(30.)).child("#"))
            .child(div().flex_1().child("歌曲"))
            .child(div().w(px(160.)).child("艺术家"))
            .child(div().w(px(210.)).child("专辑"))
            .child(div().w(px(52.)).flex().justify_end().child("时长"));

        let list = uniform_list(
            "song-list",
            self.tracks.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                let entity = cx.entity();
                let current = this.engine.state().current_index;
                let mut rows = Vec::with_capacity(range.len());

                for index in range {
                    let track = &this.tracks[index];
                    let is_current = current == Some(index);
                    let row_entity = entity.clone();

                    let index_cell = if is_current {
                        icons::icon(icons::SONGS, 14.0, theme::ACCENT_SOFT).into_any_element()
                    } else {
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(theme::TEXT_MUTED))
                            .child(format!("{:02}", index + 1))
                            .into_any_element()
                    };

                    rows.push(
                        div()
                            .id(index)
                            .w_full()
                            .h(px(46.))
                            .px(px(12.))
                            .rounded_md()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .cursor_pointer()
                            .bg(rgb(if is_current {
                                theme::ROW_ACTIVE
                            } else {
                                theme::BG
                            }))
                            .hover(move |style| {
                                style.bg(rgb(if is_current {
                                    theme::ROW_ACTIVE
                                } else {
                                    theme::ROW_HOVER
                                }))
                            })
                            .on_click(move |_event, _window, cx| {
                                row_entity.update(cx, |this, cx| {
                                    this.load_index(index, cx);
                                });
                            })
                            .child(
                                div()
                                    .w(px(30.))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .child(index_cell),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .flex()
                                    .items_center()
                                    .gap(px(10.))
                                    .child(
                                        div()
                                            .size(px(28.))
                                            .flex_none()
                                            .rounded_lg()
                                            .bg(rgb(theme::COVER_BG))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(icons::icon(
                                                icons::SONGS,
                                                14.0,
                                                theme::ACCENT_SOFT,
                                            )),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.))
                                            .truncate()
                                            .text_size(px(13.5))
                                            .text_color(rgb(if is_current {
                                                theme::ACCENT_SOFT
                                            } else {
                                                theme::TEXT
                                            }))
                                            .child(track.title.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .w(px(160.))
                                    .flex_none()
                                    .truncate()
                                    .text_size(px(12.5))
                                    .text_color(rgb(theme::TEXT_SECONDARY))
                                    .child(track.artist.clone()),
                            )
                            .child(
                                div()
                                    .w(px(210.))
                                    .flex_none()
                                    .truncate()
                                    .text_size(px(12.5))
                                    .text_color(rgb(theme::TEXT_MUTED))
                                    .child(track.album.clone()),
                            )
                            .child(
                                div()
                                    .w(px(52.))
                                    .flex_none()
                                    .flex()
                                    .justify_end()
                                    .text_size(px(12.))
                                    .text_color(rgb(theme::TEXT_MUTED))
                                    .child(track.duration_text()),
                            ),
                    );
                }

                rows
            }),
        )
        .flex_1()
        .min_h(px(0.));

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .px(px(12.))
            .pt(px(10.))
            .child(header)
            .child(list)
            .into_any_element()
    }

    fn render_placeholder(&self, view: NavView) -> AnyElement {
        div()
            .flex()
            .flex_1()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(460.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.))
                    .pb(px(40.))
                    .child(
                        div()
                            .size(px(68.))
                            .rounded_xl()
                            .bg(rgb(theme::SURFACE))
                            .border_1()
                            .border_color(rgb(theme::BORDER))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icons::icon(view.icon(), 28.0, theme::TEXT_MUTED)),
                    )
                    .child(
                        div()
                            .mt(px(4.))
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::TEXT))
                            .child(view.empty_title()),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(19.))
                            .text_color(rgb(theme::TEXT_MUTED))
                            .text_center()
                            .child(view.empty_desc()),
                    )
                    .child(
                        div()
                            .mt(px(4.))
                            .px(px(12.))
                            .py(px(5.))
                            .rounded_full()
                            .bg(rgb(theme::SURFACE))
                            .border_1()
                            .border_color(rgb(theme::BORDER))
                            .text_size(px(11.))
                            .text_color(rgb(theme::TEXT_SECONDARY))
                            .child("计划在后续批次接入"),
                    ),
            )
            .into_any_element()
    }
}
