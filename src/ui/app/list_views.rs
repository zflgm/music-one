//! Batch 4 曲库浏览页面：专辑、艺术家、歌单、收藏、队列与搜索结果。

use std::sync::Arc;

use gpui::{
    AnyElement, Context, CursorStyle, Div, FontWeight, IntoElement, MouseButton, MouseDownEvent,
    Stateful, canvas, div, prelude::*, px, rgb, uniform_list,
};

use crate::core::clock;
use crate::core::models::PlaylistSortMode;
use crate::ui::{icons, theme};

use super::overlays::PlaylistSortSyncState;
use super::playlist_drag::playlist_sort_placeholder_row;
use super::playlist_sort::build_playlist_display_entries;
use super::{DetailView, MusicApp, NavView};

/// 歌曲列表的一行：`track_index` 为曲库全局下标，`playlist_server_index` 为歌单中的服务端位置。
#[derive(Clone, Copy)]
struct TrackListEntry {
    track_index: Option<usize>,
    playlist_server_index: Option<usize>,
}

pub(super) const TRACK_ROW_HEIGHT: f32 = 50.0;

// ---------- 队列行内操作按钮 ----------

fn queue_action_button(
    id: (&'static str, usize),
    glyph: &'static str,
    enabled: bool,
) -> Stateful<Div> {
    let color = if enabled {
        theme::TEXT_SECONDARY()
    } else {
        theme::BORDER()
    };
    div()
        .id(id)
        .w(px(24.))
        .h(px(24.))
        .rounded(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(14.))
        .text_color(rgb(color))
        .cursor_pointer()
        .hover(move |style| {
            style
                .bg(rgb(theme::SURFACE_2()))
                .text_color(rgb(if enabled {
                    theme::TEXT()
                } else {
                    theme::BORDER()
                }))
        })
        .child(glyph)
}

fn toolbar_button(id: &'static str, label: String, enabled: bool) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(30.))
        .px(px(11.))
        .rounded_lg()
        .bg(rgb(if enabled {
            theme::SURFACE()
        } else {
            theme::SURFACE_2()
        }))
        .border_1()
        .border_color(rgb(theme::BORDER()))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(12.))
        .text_color(rgb(if enabled {
            theme::TEXT_SECONDARY()
        } else {
            theme::TEXT_MUTED()
        }))
        .cursor(if enabled {
            CursorStyle::PointingHand
        } else {
            CursorStyle::Arrow
        })
        .hover(move |style| {
            if enabled {
                style.bg(rgb(theme::SURFACE_2())).text_color(rgb(theme::TEXT()))
            } else {
                style
            }
        })
        .child(label)
}

fn playlist_remove_button(
    entity: gpui::Entity<MusicApp>,
    playlist_id: String,
    position: usize,
    track_title: String,
    local_index: usize,
) -> Stateful<Div> {
    div()
        .id(("playlist-remove", local_index))
        .w(px(26.))
        .h(px(26.))
        .flex_none()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_size(px(14.))
        .text_color(rgb(theme::TEXT_MUTED()))
        .hover(|style| {
            style
                .bg(rgb(theme::SURFACE_2()))
                .text_color(rgb(theme::DANGER()))
        })
        .child("×")
        .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
            cx.stop_propagation();
        })
        .on_click(move |_event, _window, cx| {
            let playlist_id = playlist_id.clone();
            let title = track_title.clone();
            entity.update(cx, |this, cx| {
                this.request_remove_playlist_track(playlist_id, position, title, cx);
            });
            cx.stop_propagation();
        })
}

impl MusicApp {
    // ---------- 通用组件 ----------

    fn track_header() -> AnyElement {
        div()
            .h(px(32.))
            .flex_none()
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(12.))
            .border_b_1()
            .border_color(theme::line_color())
            .text_size(px(10.5))
            .text_color(theme::text_muted_hsla())
            .child(div().w(px(28.)).child("#"))
            .child(div().flex_1().child("歌曲"))
            .child(div().w(px(150.)).child("艺术家"))
            .child(div().w(px(190.)).child("专辑"))
            .child(div().w(px(44.)).flex().justify_end().child("时长"))
            .child(div().w(px(26.)).flex().justify_center().child("♥"))
            .into_any_element()
    }

    /// 以一个曲库下标集合作为播放上下文渲染歌曲列表。
    fn render_track_list(
        &self,
        id: &'static str,
        indices: Vec<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entries = indices
            .into_iter()
            .map(|index| TrackListEntry {
                track_index: Some(index),
                playlist_server_index: None,
            })
            .collect();
        self.render_track_list_with_playlist(id, entries, None, cx)
    }

    /// 渲染歌曲列表；`entries` 与显示行一一对应，`track_index = None` 表示歌单里存在但当前曲库未缓存的曲目。
    fn render_track_list_with_playlist(
        &self,
        id: &'static str,
        entries: Vec<TrackListEntry>,
        playlist_id: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = entries.len();
        let entries = Arc::new(entries);
        let playable_indices: Arc<Vec<usize>> = Arc::new(
            entries
                .iter()
                .filter_map(|entry| entry.track_index)
                .collect(),
        );
        let is_playlist_detail = playlist_id.is_some();
        let drag_enabled = playlist_id
            .as_ref()
            .is_some_and(|pid| self.playlist_sort_mode(pid) == PlaylistSortMode::Manual);
        let playlist_id = playlist_id.map(Arc::new);
        let list = uniform_list(
            id,
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                let entity = cx.entity();
                let current = this.engine.state().current_index;
                let drag_placeholder_index = this
                    .playlist_drag
                    .as_ref()
                    .filter(|drag| drag.moved)
                    .filter(|drag| {
                        playlist_id
                            .as_deref()
                            .is_some_and(|pid| pid == &drag.playlist_id)
                    })
                    .map(|drag| drag.current_index);
                let mut rows = Vec::with_capacity(range.len());
                for local_index in range {
                    if drag_placeholder_index == Some(local_index) {
                        rows.push(playlist_sort_placeholder_row(local_index));
                        continue;
                    }
                    let entry = entries[local_index];
                    let Some(global_index) = entry.track_index else {
                        let server_index = entry.playlist_server_index.unwrap_or(local_index);
                        let mut row = div()
                            .id(("track-row-missing", local_index))
                            .w_full()
                            .h(px(TRACK_ROW_HEIGHT))
                            .px(px(12.))
                            .rounded(px(12.))
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .cursor(if drag_enabled {
                                CursorStyle::OpenHand
                            } else {
                                CursorStyle::PointingHand
                            })
                            .hover(|style| style.bg(theme::hover_bg()))
                            .child(
                                div()
                                    .w(px(28.))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(rgb(theme::TEXT_MUTED()))
                                            .child(format!("{:02}", local_index + 1)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .flex()
                                    .items_center()
                                    .gap(px(9.))
                                    .child(
                                        div()
                                            .size(px(26.))
                                            .flex_none()
                                            .rounded_lg()
                                            .bg(rgb(theme::COVER_BG()))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(icons::icon(
                                                icons::SONGS,
                                                13.0,
                                                theme::TEXT_MUTED(),
                                            )),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.))
                                            .truncate()
                                            .text_size(px(13.5))
                                            .text_color(rgb(theme::TEXT_MUTED()))
                                            .child("（曲库中未找到）"),
                                    ),
                            )
                            .child(div().w(px(150.)).flex_none())
                            .child(div().w(px(190.)).flex_none())
                            .child(div().w(px(44.)).flex_none())
                            .child(div().w(px(26.)).h(px(26.)).flex_none());
                        if drag_enabled {
                            if let Some(pid) = playlist_id.as_ref() {
                                let drag_entity = entity.clone();
                                let drag_pid = (**pid).clone();
                                row = row.on_mouse_down(
                                    MouseButton::Left,
                                    move |event: &MouseDownEvent, _window, cx| {
                                        drag_entity.update(cx, |this, cx| {
                                            this.begin_playlist_drag(
                                                &drag_pid,
                                                local_index,
                                                event,
                                                cx,
                                            );
                                        });
                                    },
                                );
                            }
                        }
                        if let Some(pid) = playlist_id.as_ref() {
                            row = row.child(playlist_remove_button(
                                entity.clone(),
                                (**pid).clone(),
                                server_index,
                                "（曲库中未找到）".into(),
                                local_index,
                            ));
                        }
                        rows.push(row.into_any_element());
                        continue;
                    };
                    let Some(track) = this.tracks.get(global_index) else {
                        continue;
                    };
                    let is_current = current == Some(global_index);
                    let is_favorite = this.favorites.contains(&track.id);
                    let row_entity = entity.clone();
                    let indices_for_click = playable_indices.clone();
                    let indices_for_menu = playable_indices.clone();
                    let heart_entity = entity.clone();
                    let menu_entity = entity.clone();
                    let remove_entity = entity.clone();
                    let drag_entity = entity.clone();
                    let drag_pid = playlist_id.as_ref().map(|pid| (**pid).clone());
                    let playlist_remove: Option<(String, usize)> = playlist_id
                        .as_ref()
                        .zip(entry.playlist_server_index)
                        .map(|(pid, server_index)| ((**pid).clone(), server_index));
                    let playlist_remove_for_menu = playlist_remove.clone();
                    let track_title_for_remove = track.title.clone();

                    let index_cell = if is_current {
                        icons::icon(icons::SONGS, 13.0, theme::ACCENT_SOFT()).into_any_element()
                    } else {
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(theme::TEXT_MUTED()))
                            .child(format!("{:02}", local_index + 1))
                            .into_any_element()
                    };

                    let mut row = div()
                        .id(("track-row", local_index))
                        .w_full()
                        .h(px(TRACK_ROW_HEIGHT))
                        .px(px(12.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(gpui::transparent_black())
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .cursor(if drag_enabled {
                            CursorStyle::OpenHand
                        } else {
                            CursorStyle::PointingHand
                        })
                        .hover(move |style| {
                            if is_current {
                                style
                            } else {
                                style.bg(theme::hover_bg())
                            }
                        });
                    if is_current {
                        row = row
                            .bg(theme::row_active_background())
                            .border_color(theme::row_active_border());
                    }
                    let mut row = row
                        .on_mouse_down(
                            MouseButton::Right,
                            move |event: &MouseDownEvent, _window, cx| {
                                let position = event.position;
                                let all_indices = (*indices_for_menu).clone();
                                let remove = playlist_remove_for_menu.clone();
                                menu_entity.update(cx, |this, cx| {
                                    this.open_track_context_menu(
                                        global_index,
                                        all_indices,
                                        remove,
                                        position,
                                        cx,
                                    );
                                });
                                cx.stop_propagation();
                            },
                        )
                        .on_click(move |_event, _window, cx| {
                            let indices = (*indices_for_click).clone();
                            row_entity.update(cx, |this, cx| {
                                if this.consume_playlist_drag_click_suppression() {
                                    return;
                                }
                                this.play_in_context(indices, global_index, cx);
                            });
                        })
                        .when(drag_enabled, move |el| {
                            let pid = drag_pid.clone();
                            let drag_entity = drag_entity.clone();
                            el.on_mouse_down(
                                MouseButton::Left,
                                move |event: &MouseDownEvent, _window, cx| {
                                    let Some(pid) = pid.clone() else {
                                        return;
                                    };
                                    drag_entity.update(cx, |this, cx| {
                                        this.begin_playlist_drag(
                                            &pid,
                                            local_index,
                                            event,
                                            cx,
                                        );
                                    });
                                },
                            )
                        })
                        .child(
                            div()
                                .w(px(28.))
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
                                .gap(px(9.))
                                .child(
                                    div()
                                        .size(px(32.))
                                        .flex_none()
                                        .rounded(px(9.))
                                        .bg(rgb(theme::COVER_BG()))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(icons::icon(
                                            icons::SONGS,
                                            14.0,
                                            theme::ACCENT_SOFT(),
                                        )),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .truncate()
                                        .text_size(px(13.))
                                        .text_color(if is_current {
                                            theme::accent_text_hsla()
                                        } else {
                                            theme::text_primary_hsla()
                                        })
                                        .child(track.title.clone()),
                                ),
                        )
                        .child(
                            div()
                                .w(px(150.))
                                .flex_none()
                                .truncate()
                                .text_size(px(12.5))
                                .text_color(rgb(theme::TEXT_SECONDARY()))
                                .child(track.artist.clone()),
                        )
                        .child(
                            div()
                                .w(px(190.))
                                .flex_none()
                                .truncate()
                                .text_size(px(12.5))
                                .text_color(rgb(theme::TEXT_MUTED()))
                                .child(track.album.clone()),
                        )
                        .child(
                            div()
                                .w(px(44.))
                                .flex_none()
                                .flex()
                                .justify_end()
                                .text_size(px(11.5))
                                .text_color(rgb(theme::TEXT_MUTED()))
                                .child(track.duration_text()),
                        )
                        .child(
                            div()
                                .id(("track-heart", local_index))
                                .w(px(26.))
                                .h(px(26.))
                                .flex_none()
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|style| style.bg(theme::hover_bg_strong()))
                                .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                                    cx.stop_propagation();
                                })
                                .on_click(move |_event, _window, cx| {
                                    heart_entity.update(cx, |this, cx| {
                                        this.toggle_favorite_at(global_index, cx);
                                    });
                                    cx.stop_propagation();
                                })
                                .child(icons::icon(
                                    icons::HEART,
                                    14.0,
                                    if is_favorite {
                                        theme::ACCENT()
                                    } else {
                                        theme::TEXT_MUTED()
                                    },
                                )),
                        );
                    if let Some((playlist_id, position)) = playlist_remove {
                        row = row.child(playlist_remove_button(
                            remove_entity,
                            playlist_id,
                            position,
                            track_title_for_remove,
                            local_index,
                        ));
                    }
                    rows.push(row.into_any_element());
                }
                rows
            }),
        )
        .flex_1()
        .min_h(px(0.));
        let list = if is_playlist_detail {
            list.track_scroll(&self.playlist_sort_scroll)
        } else {
            list
        };
        if is_playlist_detail {
            let bounds_cell = self.playlist_sort_list_bounds.clone();
            let bounds_canvas = canvas(
                |_, _, _| {},
                move |bounds, _, _, _| {
                    *bounds_cell.borrow_mut() = Some(bounds);
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full();
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .child(bounds_canvas)
                .child(list)
                .into_any_element()
        } else {
            list.into_any_element()
        }
    }

    fn render_empty_state(&self, icon: &'static [u8], title: &str, desc: &str) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .pb(px(40.))
            .child(
                div()
                    .size(px(64.))
                    .rounded_xl()
                    .bg(rgb(theme::SURFACE()))
                    .border_1()
                    .border_color(rgb(theme::BORDER()))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icons::icon(icon, 26.0, theme::TEXT_MUTED())),
            )
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::TEXT()))
                    .child(title.to_string()),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(px(19.))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .text_center()
                    .child(desc.to_string()),
            )
            .into_any_element()
    }

    fn render_detail_header(
        &self,
        cover_id: Option<&str>,
        title: String,
        subtitle: String,
        icon: &'static [u8],
        extra: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(16.))
            .px(px(24.))
            .pt(px(18.))
            .pb(px(14.))
            .child(
                div()
                    .id("detail-back")
                    .px(px(11.))
                    .py(px(6.))
                    .rounded_lg()
                    .bg(rgb(theme::SURFACE()))
                    .border_1()
                    .border_color(rgb(theme::BORDER()))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::SURFACE_2())))
                    .text_size(px(12.))
                    .text_color(rgb(theme::TEXT_SECONDARY()))
                    .child("← 返回")
                    .on_click(cx.listener(|this, _event, _window, cx| this.close_detail(cx))),
            )
            .child(self.cover_thumbnail(cover_id, 64.0, icon))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .min_w(px(0.))
                    .flex_1()
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::TEXT()))
                            .truncate()
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(theme::TEXT_MUTED()))
                            .truncate()
                            .child(subtitle),
                    ),
            );
        if let Some(extra) = extra {
            header = header.child(extra);
        }
        header.into_any_element()
    }

    fn info_row(
        &self,
        id_kind: &'static str,
        index: usize,
        cover_id: Option<&str>,
        icon: &'static [u8],
        title: String,
        subtitle: String,
        trailing: String,
    ) -> Stateful<Div> {
        div()
            .id((id_kind, index))
            .w_full()
            .h(px(54.))
            .px(px(12.))
            .rounded_md()
            .flex()
            .items_center()
            .gap(px(12.))
            .cursor_pointer()
            .hover(|style| style.bg(theme::hover_bg()))
            .child(self.cover_thumbnail(cover_id, 36.0, icon))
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
                            .text_size(px(13.5))
                            .text_color(rgb(theme::TEXT()))
                            .child(title),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(rgb(theme::TEXT_MUTED()))
                            .child(subtitle),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(11.5))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .child(trailing),
            )
    }

    fn list_shell(&self, list: AnyElement) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .px(px(12.))
            .pt(px(10.))
            .child(list)
            .into_any_element()
    }

    // ---------- 专辑 ----------

    pub(super) fn render_albums(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.albums.is_empty() {
            return self.render_empty_state(
                icons::ALBUM,
                "还没有专辑数据",
                "在设置页连接并同步 Navidrome 后，专辑会显示在这里。",
            );
        }
        let list = uniform_list(
            "album-list",
            self.albums.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                let entity = cx.entity();
                let mut rows = Vec::with_capacity(range.len());
                for index in range {
                    let Some(album) = this.albums.get(index).cloned() else {
                        continue;
                    };
                    let row_entity = entity.clone();
                    let mut subtitle = album.artist.clone();
                    if let Some(year) = album.year {
                        subtitle = format!("{subtitle} · {year}");
                    }
                    rows.push(
                        this.info_row(
                            "album-row",
                            index,
                            album.cover_art_id.as_deref(),
                            icons::ALBUM,
                            album.name.clone(),
                            subtitle,
                            format!("{} 首", album.song_count),
                        )
                        .on_click(move |_event, _window, cx| {
                            let album_id = album.id.clone();
                            row_entity.update(cx, |this, cx| {
                                this.open_detail(
                                    DetailView::Album(album_id),
                                    NavView::Albums,
                                    cx,
                                );
                            });
                        }),
                    );
                }
                rows
            }),
        )
        .flex_1()
        .min_h(px(0.));
        self.list_shell(list.into_any_element())
    }

    pub(super) fn render_album_detail(&self, album_id: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(album) = self.albums.iter().find(|album| album.id == album_id).cloned() else {
            return self.render_empty_state(icons::ALBUM, "专辑不存在", "请返回列表重新选择。");
        };
        let mut indices = Vec::new();
        for (index, track) in self.tracks.iter().enumerate() {
            let same_id = track.album_id.as_deref() == Some(album.id.as_str());
            let same_name = track.album_id.is_none() && track.album == album.name;
            if same_id || same_name {
                indices.push(index);
            }
        }
        let mut subtitle = album.artist.clone();
        if let Some(year) = album.year {
            subtitle = format!("{subtitle} · {year}");
        }
        subtitle = format!("{subtitle} · {} 首", indices.len());
        let header = self.render_detail_header(
            album.cover_art_id.as_deref(),
            album.name.clone(),
            subtitle,
            icons::ALBUM,
            None,
            cx,
        );
        let content = if indices.is_empty() {
            self.render_empty_state(icons::SONGS, "专辑里没有歌曲", "请重新同步曲库后再试。")
        } else {
            self.list_shell(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.))
                    .child(Self::track_header())
                    .child(self.render_track_list("album-track-list", indices, cx))
                    .into_any_element(),
            )
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .child(header)
            .child(content)
            .into_any_element()
    }

    // ---------- 艺术家 ----------

    pub(super) fn render_artists(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.artists.is_empty() {
            return self.render_empty_state(
                icons::ARTIST,
                "还没有艺术家数据",
                "在设置页连接并同步 Navidrome 后，艺术家会显示在这里。",
            );
        }
        let list = uniform_list(
            "artist-list",
            self.artists.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                let entity = cx.entity();
                let mut rows = Vec::with_capacity(range.len());
                for index in range {
                    let Some(artist) = this.artists.get(index).cloned() else {
                        continue;
                    };
                    let row_entity = entity.clone();
                    rows.push(
                        this.info_row(
                            "artist-row",
                            index,
                            None,
                            icons::ARTIST,
                            artist.name.clone(),
                            format!("{} 张专辑", artist.album_count),
                            String::new(),
                        )
                        .on_click(move |_event, _window, cx| {
                            let artist_id = artist.id.clone();
                            row_entity.update(cx, |this, cx| {
                                this.open_detail(
                                    DetailView::Artist(artist_id),
                                    NavView::Artists,
                                    cx,
                                );
                            });
                        }),
                    );
                }
                rows
            }),
        )
        .flex_1()
        .min_h(px(0.));
        self.list_shell(list.into_any_element())
    }

    pub(super) fn render_artist_detail(&self, artist_id: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(artist) = self.artists.iter().find(|artist| artist.id == artist_id).cloned() else {
            return self.render_empty_state(icons::ARTIST, "艺术家不存在", "请返回列表重新选择。");
        };
        let album_indices: Vec<usize> = self
            .albums
            .iter()
            .enumerate()
            .filter(|(_, album)| {
                album.artist_id.as_deref() == Some(artist.id.as_str())
                    || (album.artist_id.is_none() && album.artist == artist.name)
            })
            .map(|(index, _)| index)
            .collect();
        let mut tracks = Vec::new();
        for (index, track) in self.tracks.iter().enumerate() {
            if track.artist_id.as_deref() == Some(artist.id.as_str()) || track.artist == artist.name
            {
                tracks.push(index);
            }
        }
        let mut album_chips = div().flex().flex_wrap().gap(px(8.));
        for index in album_indices.iter().take(14) {
            let Some(album) = self.albums.get(*index).cloned() else {
                continue;
            };
            album_chips = album_chips.child(
                div()
                    .id(("artist-album-chip", *index))
                    .px(px(10.))
                    .py(px(5.))
                    .rounded_full()
                    .bg(rgb(theme::SURFACE()))
                    .border_1()
                    .border_color(rgb(theme::BORDER()))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::SURFACE_2())))
                    .text_size(px(11.5))
                    .text_color(rgb(theme::TEXT_SECONDARY()))
                    .child(album.name.clone())
                    .on_click(cx.listener(move |this, _event, _window, cx| {
                        this.open_detail(
                            DetailView::Album(album.id.clone()),
                            NavView::Albums,
                            cx,
                        );
                    })),
            );
        }
        if album_indices.len() > 14 {
            album_chips = album_chips.child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .child(format!("+{} 张专辑", album_indices.len() - 14)),
            );
        }

        let header = self.render_detail_header(
            None,
            artist.name.clone(),
            format!("{} 张专辑 · {} 首歌曲", album_indices.len(), tracks.len()),
            icons::ARTIST,
            None,
            cx,
        );
        let mut body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .child(
                div()
                    .px(px(24.))
                    .pb(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(theme::TEXT_MUTED()))
                            .child("专辑"),
                    )
                    .child(album_chips),
            );
        if tracks.is_empty() {
            body = body.child(self.render_empty_state(
                icons::SONGS,
                "没有找到这位艺术家的歌曲",
                "可能是专辑艺术家与歌曲艺术家字段不同。",
            ));
        } else {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.))
                    .px(px(12.))
                    .child(Self::track_header())
                    .child(self.render_track_list("artist-track-list", tracks, cx)),
            );
        }
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .child(header)
            .child(body)
            .into_any_element()
    }

    // ---------- 歌单 ----------

    pub(super) fn render_playlists(&self, cx: &mut Context<Self>) -> AnyElement {
        let write_busy = self.playlist_write_busy;
        let refresh_busy = self.list_refresh_busy;
        let toolbar = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .px(px(24.))
            .pt(px(16.))
            .pb(px(10.))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .child(format!("共 {} 个歌单 · 与 Navidrome 服务端同步", self.playlists.len())),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        toolbar_button("playlist-refresh-all", if refresh_busy { "刷新中…".into() } else { "刷新".into() }, !refresh_busy)
                            .on_click(cx.listener(|this, _event, _window, cx| {
                                this.manual_refresh_playlists(cx);
                            })),
                    )
                    .child(
                        toolbar_button("playlist-new", "＋ 新建歌单".into(), !write_busy)
                            .on_click(cx.listener(|this, _event, window, cx| {
                                this.open_new_playlist_prompt(window, cx);
                            })),
                    ),
            );
        if self.playlists.is_empty() {
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .child(toolbar)
                .child(self.render_empty_state(
                    icons::PLAYLIST,
                    "还没有歌单",
                    "点右上角「新建歌单」创建第一个歌单，或在歌曲列表右键「加入歌单…」。",
                ))
                .into_any_element();
        }
        let list = uniform_list(
            "playlist-list",
            self.playlists.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                let entity = cx.entity();
                let mut rows = Vec::with_capacity(range.len());
                for index in range {
                    let Some(playlist) = this.playlists.get(index).cloned() else {
                        continue;
                    };
                    let row_entity = entity.clone();
                    let menu_entity = entity.clone();
                    let menu_playlist_id = playlist.id.clone();
                    rows.push(
                        this.info_row(
                            "playlist-row",
                            index,
                            None,
                            icons::PLAYLIST,
                            playlist.name.clone(),
                            format!("{} 首歌曲", playlist.song_count),
                            String::new(),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            move |event: &MouseDownEvent, _window, cx| {
                                menu_entity.update(cx, |this, cx| {
                                    this.open_playlist_context_menu(
                                        &menu_playlist_id,
                                        event.position,
                                        cx,
                                    );
                                });
                                cx.stop_propagation();
                            },
                        )
                        .on_click(move |_event, _window, cx| {
                            let playlist_id = playlist.id.clone();
                            row_entity.update(cx, |this, cx| {
                                this.open_detail(
                                    DetailView::Playlist(playlist_id),
                                    NavView::Playlists,
                                    cx,
                                );
                            });
                        }),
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
            .child(toolbar)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.))
                    .child(list),
            )
            .into_any_element()
    }

    pub(super) fn render_playlist_detail(
        &self,
        playlist_id: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(playlist) = self
            .playlists
            .iter()
            .find(|playlist| playlist.id == playlist_id)
            .cloned()
        else {
            return self.render_empty_state(icons::PLAYLIST, "歌单不存在", "请返回列表重新选择。");
        };
        let write_busy = self.playlist_write_busy;
        let refreshing = self.detail_refresh_inflight.as_deref() == Some(playlist.id.as_str());
        let sort_draft = self
            .playlist_sort_draft
            .as_ref()
            .filter(|draft| draft.playlist_id == playlist.id)
            .cloned();
        let sort_mode = self.playlist_sort_mode(&playlist.id);
        let sort_locked = write_busy || sort_draft.is_some();
        let can_sort = !sort_locked && playlist.track_ids.len() >= 2;
        let sort_label = if sort_mode == PlaylistSortMode::Manual {
            "排序 ▾".to_string()
        } else {
            format!("排序：{} ▾", sort_mode.short_label())
        };
        let refresh_enabled = !refreshing && !sort_locked;
        let header_extra = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                toolbar_button("playlist-add-songs", "添加歌曲".into(), !sort_locked).when(
                    !sort_locked,
                    |el| {
                        let pid = playlist_id.to_string();
                        el.on_click(cx.listener(move |this, _event, window, cx| {
                            this.open_pick_songs_modal(&pid, window, cx);
                        }))
                    },
                ),
            )
            .child(
                toolbar_button("playlist-sort", sort_label, can_sort).when(can_sort, |el| {
                    let pid = playlist_id.to_string();
                    el.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                            this.open_playlist_sort_menu(&pid, event.position, cx);
                            cx.stop_propagation();
                        }),
                    )
                }),
            )
            .child(
                toolbar_button(
                    "playlist-refresh-one",
                    if refreshing { "刷新中…".into() } else { "刷新".into() },
                    refresh_enabled,
                )
                .when(refresh_enabled, |el| {
                    let pid = playlist_id.to_string();
                    el.on_click(cx.listener(move |this, _event, _window, cx| {
                        this.manual_refresh_playlist(&pid, cx);
                    }))
                }),
            )
            .child(
                toolbar_button("playlist-rename", "重命名".into(), !sort_locked).when(
                    !sort_locked,
                    |el| {
                        let pid = playlist_id.to_string();
                        el.on_click(cx.listener(move |this, _event, window, cx| {
                            this.open_rename_playlist_prompt(&pid, window, cx);
                        }))
                    },
                ),
            )
            .child(
                toolbar_button("playlist-delete", "删除歌单".into(), !sort_locked).when(
                    !sort_locked,
                    |el| {
                        let pid = playlist_id.to_string();
                        el.on_click(cx.listener(move |this, _event, _window, cx| {
                            this.open_delete_playlist_confirm(&pid, cx);
                        }))
                    },
                ),
            )
            .into_any_element();

        let view_playlist = if sort_mode == PlaylistSortMode::Manual {
            if let Some(draft) = &sort_draft {
                let mut ordered = playlist.clone();
                ordered.track_ids = draft.ids.clone();
                ordered
            } else {
                playlist.clone()
            }
        } else {
            playlist.clone()
        };
        // 曲库未缓存的歌单曲目也保留占位行，方便用户看到歌单真实曲目数并移除。
        let entries: Vec<TrackListEntry> =
            build_playlist_display_entries(&self.tracks, &view_playlist, sort_mode)
                .into_iter()
                .map(|entry| TrackListEntry {
                    track_index: entry.track_index,
                    playlist_server_index: Some(entry.server_index),
                })
                .collect();
        let total_secs: u32 = entries
            .iter()
            .filter_map(|entry| entry.track_index)
            .filter_map(|index| self.tracks.get(index))
            .map(|track| track.duration_secs)
            .sum();
        let mut subtitle = if total_secs > 0 {
            format!(
                "{} 首歌曲 · {}",
                playlist.track_ids.len(),
                crate::core::models::format_duration(total_secs)
            )
        } else {
            format!("{} 首歌曲", playlist.track_ids.len())
        };
        if sort_mode == PlaylistSortMode::Manual {
            subtitle.push_str(" · 自定义排序");
        } else {
            subtitle.push_str(" · ");
            subtitle.push_str(sort_mode.label());
        }
        if let Some(draft) = &sort_draft {
            match draft.sync {
                PlaylistSortSyncState::Synced => {}
                PlaylistSortSyncState::Pending | PlaylistSortSyncState::Saving => {
                    subtitle.push_str(" · 保存中…");
                }
                PlaylistSortSyncState::Failed(_) => subtitle.push_str(" · 尚未同步"),
            }
        }

        let playable_indices: Vec<usize> = entries
            .iter()
            .filter_map(|entry| entry.track_index)
            .collect();
        let mut play_all_button = div()
            .id("playlist-play-all")
            .h(px(38.))
            .px(px(18.))
            .rounded_full()
            .bg(theme::accent_gradient())
            .border_1()
            .border_color(gpui::Hsla::from(rgb(0xFFFFFF)).opacity(0.24))
            .shadow(theme::accent_glow())
            .flex()
            .items_center()
            .gap(px(8.))
            .cursor_pointer()
            .text_size(px(12.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(0xFFFFFF))
            .hover(|style| style.opacity(0.92))
            .child(icons::icon(icons::PLAY, 14.0, 0xFFFFFF))
            .child("播放全部");
        if !playable_indices.is_empty() {
            let indices = playable_indices.clone();
            play_all_button = play_all_button.on_click(cx.listener(move |this, _event, _window, cx| {
                let indices = indices.clone();
                if let Some(&first) = indices.first() {
                    this.play_in_context(indices, first, cx);
                }
            }));
        }

        let glyph = playlist
            .name
            .chars()
            .next()
            .map(|ch| ch.to_uppercase().collect::<String>())
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| "♫".to_string());
        let name_len = playlist.name.chars().count();
        let watermark_text = if name_len <= 4 {
            playlist.name.clone()
        } else if name_len <= 8 {
            playlist.name.clone()
        } else {
            let mut text: String = playlist.name.chars().take(2).collect();
            text.push('…');
            text
        };
        let watermark_size = if name_len <= 4 {
            128.0
        } else if name_len <= 8 {
            92.0
        } else {
            64.0
        };
        let hero = div()
            .flex_none()
            .h(px(206.))
            .w_full()
            .overflow_hidden()
            .px(px(8.))
            .pt(px(6.))
            .flex()
            .items_center()
            .gap(px(24.))
            .child(
                div()
                    .size(px(176.))
                    .flex_none()
                    .rounded(px(26.))
                    .bg(theme::hero_cover_gradient())
                    .border_1()
                    .border_color(gpui::Hsla::from(rgb(0xFFFFFF)).opacity(0.24))
                    .shadow(vec![
                        gpui::BoxShadow::new(px(0.), px(18.), gpui::Hsla::from(rgb(0x000000)).opacity(0.28))
                            .blur_radius(px(38.)),
                    ])
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .bg(theme::cover_sheen()),
                    )
                    .child(
                        div()
                            .text_size(px(78.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0xFFFFFF))
                            .child(glyph),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .pr(px(170.))
                    .gap(px(7.))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(42.))
                            .line_height(px(48.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme::text_primary_hsla())
                            .child(playlist.name.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(theme::text_secondary_hsla())
                            .child(subtitle),
                    )
                    .child(
                        div()
                            .mt(px(6.))
                            .flex()
                            .items_center()
                            .child(play_all_button),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .top(px(-14.))
                    .right(px(8.))
                    .text_size(px(watermark_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::watermark_color())
                    .child(watermark_text),
            );
        let banner = sort_draft.as_ref().and_then(|draft| {
            if !matches!(draft.sync, PlaylistSortSyncState::Failed(_)) {
                return None;
            }
            Some(
                div()
                    .mx(px(12.))
                    .mb(px(8.))
                    .px(px(12.))
                    .py(px(8.))
                    .rounded_lg()
                    .bg(rgb(theme::SURFACE_2()))
                    .border_1()
                    .border_color(rgb(theme::DANGER()))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_size(px(12.5))
                            .text_color(rgb(theme::TEXT_SECONDARY()))
                            .child("排序尚未保存到服务器，可重试保存或还原为上次同步的顺序。"),
                    )
                    .child(
                        toolbar_button("playlist-sort-retry", "重试保存".into(), true).on_click(
                            cx.listener(|this, _event, _window, cx| {
                                this.retry_playlist_sort_save(cx);
                            }),
                        ),
                    )
                    .child(
                        toolbar_button("playlist-sort-rollback", "还原".into(), true).on_click(
                            cx.listener(|this, _event, _window, cx| {
                                this.rollback_playlist_sort(cx);
                            }),
                        ),
                    ),
            )
        });
        let content = if playlist.track_ids.is_empty() {
            self.render_empty_state(
                icons::PLAYLIST,
                "歌单里还没有歌曲",
                "点击上方「添加歌曲」，或在歌曲列表右键「加入歌单…」。",
            )
        } else {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .px(px(12.))
                .pb(px(10.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(div().flex_1().child(Self::track_header()))
                        .child(
                            div()
                                .w(px(38.))
                                .flex_none()
                                .flex()
                                .justify_center()
                                .text_size(px(10.5))
                                .text_color(theme::text_muted_hsla())
                                .child("操作"),
                        ),
                )
                .child(self.render_track_list_with_playlist(
                    "playlist-track-list",
                    entries,
                    Some(playlist.id.clone()),
                    cx,
                ))
                .into_any_element()
        };
        let tracks_head = div()
            .h(px(56.))
            .flex_none()
            .px(px(24.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text_primary_hsla())
                            .child("曲目"),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(theme::text_muted_hsla())
                            .child(format!("{} 首", playlist.track_ids.len())),
                    ),
            )
            .child(header_extra);

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .gap(px(10.))
            .child(hero)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.))
                    .rounded(px(theme::PANEL_RADIUS))
                    .bg(theme::panel_background())
                    .border_1()
                    .border_color(theme::glass_border())
                    .shadow(theme::panel_shadow())
                    .overflow_hidden()
                    .child(tracks_head)
                    .children(banner)
                    .child(content),
            )
            .into_any_element()
    }

    // ---------- 收藏 ----------

    pub(super) fn render_favorites(&self, cx: &mut Context<Self>) -> AnyElement {
        let indices: Vec<usize> = self
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, track)| self.favorites.contains(&track.id))
            .map(|(index, _)| index)
            .collect();
        if indices.is_empty() {
            return self.render_empty_state(
                icons::HEART,
                "还没有收藏歌曲",
                "点击播放条上的爱心，或在歌曲列表里点亮爱心即可收藏。",
            );
        }
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .px(px(12.))
            .pt(px(10.))
            .child(Self::track_header())
            .child(self.render_track_list("favorites-track-list", indices, cx))
            .into_any_element()
    }

    // ---------- 队列 ----------

    pub(super) fn render_queue(&self, cx: &mut Context<Self>) -> AnyElement {
        let items = self.queue.items().to_vec();
        if items.is_empty() {
            return self.render_empty_state(
                icons::QUEUE,
                "播放队列为空",
                "在歌曲列表、专辑或歌单中点击歌曲后，队列会显示在这里。",
            );
        }
        let current_position = self.queue.position();
        let repeat = self.queue.repeat_mode();
        let shuffle = self.queue.shuffle();

        // 顶部信息条：队列统计 + 循环/随机状态 + 清空（二次确认）。
        let mut right = div().flex().items_center().gap(px(8.));
        if self.queue_clear_confirm {
            right = right
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(theme::DANGER()))
                        .child("确定清空整个队列？"),
                )
                .child(
                    div()
                        .id("queue-clear-confirm")
                        .px(px(8.))
                        .py(px(3.))
                        .rounded(px(6.))
                        .bg(rgb(theme::DANGER()))
                        .text_size(px(11.))
                        .text_color(rgb(0xFFFFFF))
                        .cursor_pointer()
                        .hover(|style| style.opacity(0.88))
                        .child("确认清空")
                        .on_click(cx.listener(|this, _event, _window, cx| {
                            this.confirm_clear_queue(cx);
                        })),
                )
                .child(
                    div()
                        .id("queue-clear-cancel")
                        .px(px(8.))
                        .py(px(3.))
                        .rounded(px(6.))
                        .bg(rgb(theme::SURFACE_2()))
                        .text_size(px(11.))
                        .text_color(rgb(theme::TEXT_SECONDARY()))
                        .cursor_pointer()
                        .hover(|style| style.bg(theme::hover_bg()))
                        .child("取消")
                        .on_click(cx.listener(|this, _event, _window, cx| {
                            this.cancel_clear_queue(cx);
                        })),
                );
        } else {
            right = right
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(theme::TEXT_MUTED()))
                        .child(match current_position {
                            Some(position) => format!("正在播放第 {} 首", position + 1),
                            None => "尚未开始播放".to_string(),
                        }),
                )
                .child(
                    div()
                        .id("queue-save-playlist")
                        .px(px(8.))
                        .py(px(3.))
                        .rounded(px(6.))
                        .text_size(px(11.))
                        .text_color(rgb(theme::TEXT_SECONDARY()))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::SURFACE_2())).text_color(rgb(theme::TEXT())))
                        .child("另存为歌单")
                        .on_click(cx.listener(|this, _event, window, cx| {
                            this.open_save_queue_prompt(window, cx);
                        })),
                )
                .child(
                    div()
                        .id("queue-clear")
                        .px(px(8.))
                        .py(px(3.))
                        .rounded(px(6.))
                        .text_size(px(11.))
                        .text_color(rgb(theme::TEXT_SECONDARY()))
                        .cursor_pointer()
                        .hover(|style| {
                            style
                                .bg(rgb(theme::SURFACE_2()))
                                .text_color(rgb(theme::DANGER()))
                        })
                        .child("清空队列")
                        .on_click(cx.listener(|this, _event, _window, cx| {
                            this.request_clear_queue(cx);
                        })),
                );
        }

        let header = div()
            .h(px(36.))
            .flex_none()
            .px(px(12.))
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(rgb(theme::BORDER()))
            .text_size(px(11.5))
            .text_color(rgb(theme::TEXT_MUTED()))
            .child(format!(
                "队列共 {} 首 · {} · {}",
                items.len(),
                repeat.label(),
                if shuffle { "随机开启" } else { "随机关闭" }
            ))
            .child(right);

        let columns = div()
            .h(px(34.))
            .flex_none()
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(12.))
            .border_b_1()
            .border_color(rgb(theme::BORDER()))
            .text_size(px(11.5))
            .text_color(rgb(theme::TEXT_MUTED()))
            .child(div().w(px(28.)).child("#"))
            .child(div().flex_1().child("歌曲"))
            .child(div().w(px(150.)).child("艺术家"))
            .child(div().w(px(190.)).child("专辑"))
            .child(div().w(px(44.)).flex().justify_end().child("时长"))
            .child(div().w(px(84.)).flex().justify_end().child("操作"));

        let count = items.len();
        let queue_items = Arc::new(items);
        let list = uniform_list(
            "queue-track-list",
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                let entity = cx.entity();
                let current = this.queue.position();
                let mut rows = Vec::with_capacity(range.len());
                for local_index in range {
                    let global_index = queue_items[local_index];
                    let Some(track) = this.tracks.get(global_index) else {
                        continue;
                    };
                    let is_current = current == Some(local_index);
                    let can_move_up = local_index > 0;
                    let can_move_down = local_index + 1 < count;

                    let row_entity = entity.clone();
                    let up_entity = entity.clone();
                    let down_entity = entity.clone();
                    let remove_entity = entity.clone();

                    let up_button = queue_action_button(
                        ("queue-up", local_index),
                        "↑",
                        can_move_up,
                    )
                    .on_click(move |_event, _window, cx| {
                        up_entity.update(cx, |this, cx| {
                            this.move_queue_item(local_index, -1, cx);
                        });
                        cx.stop_propagation();
                    });
                    let down_button = queue_action_button(
                        ("queue-down", local_index),
                        "↓",
                        can_move_down,
                    )
                    .on_click(move |_event, _window, cx| {
                        down_entity.update(cx, |this, cx| {
                            this.move_queue_item(local_index, 1, cx);
                        });
                        cx.stop_propagation();
                    });
                    let remove_button = queue_action_button(
                        ("queue-remove", local_index),
                        "×",
                        true,
                    )
                    .on_click(move |_event, _window, cx| {
                        remove_entity.update(cx, |this, cx| {
                            this.remove_queue_item(local_index, cx);
                        });
                        cx.stop_propagation();
                    });

                    let mut queue_row = div()
                        .id(("queue-row", local_index))
                        .w_full()
                        .h(px(TRACK_ROW_HEIGHT))
                        .px(px(12.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(gpui::transparent_black())
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .cursor_pointer()
                        .hover(move |style| {
                            if is_current {
                                style
                            } else {
                                style.bg(theme::hover_bg())
                            }
                        });
                    if is_current {
                        queue_row = queue_row
                            .bg(theme::row_active_background())
                            .border_color(theme::row_active_border());
                    }
                    rows.push(
                        queue_row
                            .on_click(move |_event, _window, cx| {
                                row_entity.update(cx, |this, cx| {
                                    this.play_queue_position(local_index, cx);
                                });
                            })
                            .child(
                                div()
                                    .w(px(28.))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .text_size(px(12.))
                                    .text_color(rgb(theme::TEXT_MUTED()))
                                    .child(if is_current {
                                        icons::icon(icons::SONGS, 14.0, theme::ACCENT_SOFT())
                                            .into_any_element()
                                    } else {
                                        div().child(format!("{:02}", local_index + 1)).into_any_element()
                                    }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .flex()
                                    .items_center()
                                    .gap(px(10.))
                                    .child(this.cover_thumbnail(
                                        track.cover_art_id.as_deref(),
                                        28.0,
                                        icons::ALBUM,
                                    ))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.))
                                            .truncate()
                                            .text_size(px(13.5))
                                            .text_color(rgb(if is_current {
                                                theme::ACCENT_SOFT()
                                            } else {
                                                theme::TEXT()
                                            }))
                                            .child(track.title.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .w(px(150.))
                                    .flex_none()
                                    .truncate()
                                    .text_size(px(12.5))
                                    .text_color(rgb(theme::TEXT_SECONDARY()))
                                    .child(track.artist.clone()),
                            )
                            .child(
                                div()
                                    .w(px(190.))
                                    .flex_none()
                                    .truncate()
                                    .text_size(px(12.5))
                                    .text_color(rgb(theme::TEXT_MUTED()))
                                    .child(track.album.clone()),
                            )
                            .child(
                                div()
                                    .w(px(44.))
                                    .flex_none()
                                    .flex()
                                    .justify_end()
                                    .text_size(px(11.5))
                                    .text_color(rgb(theme::TEXT_MUTED()))
                                    .child(track.duration_text()),
                            )
                            .child(
                                div()
                                    .w(px(84.))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .gap(px(4.))
                                    .child(up_button)
                                    .child(down_button)
                                    .child(remove_button),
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
            .child(columns)
            .child(list)
            .into_any_element()
    }

    // ---------- 搜索结果 ----------

    pub(super) fn render_search_results(&self, cx: &mut Context<Self>) -> AnyElement {
        let query = self.search_box.trimmed().to_string();
        let entity = cx.entity();
        let song_count = self.search_matches.song_indices.len();
        let album_count = self.search_matches.album_indices.len();
        let artist_count = self.search_matches.artist_indices.len();

        let mut container = div()
            .id("search-results-scroll")
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .px(px(28.))
            .py(px(16.))
            .gap(px(4.))
            .child(
                div()
                    .pb(px(8.))
                    .text_size(px(12.5))
                    .text_color(rgb(theme::TEXT_SECONDARY()))
                    .child(format!(
                        "搜索「{query}」：歌曲 {song_count} · 专辑 {album_count} · 艺术家 {artist_count}"
                    )),
            );

        if song_count == 0 && album_count == 0 && artist_count == 0 {
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .child(
                    div()
                        .px(px(28.))
                        .pt(px(16.))
                        .text_size(px(12.5))
                        .text_color(rgb(theme::TEXT_MUTED()))
                        .child(format!("没有找到与「{query}」匹配的歌曲、专辑或艺术家")),
                )
                .into_any_element();
        }

        // 歌曲结果：显示前 30 首，点击后以全部匹配歌曲作为播放队列。
        if song_count > 0 {
            container = container.child(
                div()
                    .pt(px(6.))
                    .pb(px(2.))
                    .text_size(px(11.5))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .child(if song_count > 30 {
                        format!("歌曲 · 共 {song_count} 首（显示前 30 首）")
                    } else {
                        format!("歌曲 · {song_count} 首")
                    }),
            );
            let all_song_indices = Arc::new(self.search_matches.song_indices.clone());
            for (rank, &global_index) in self.search_matches.song_indices.iter().take(30).enumerate() {
                let Some(track) = self.tracks.get(global_index).cloned() else {
                    continue;
                };
                let row_entity = entity.clone();
                let indices = all_song_indices.clone();
                let menu_entity = entity.clone();
                let menu_indices = all_song_indices.clone();
                container = container.child(
                    div()
                        .id(("search-song-row", rank))
                        .w_full()
                        .h(px(44.))
                        .px(px(10.))
                        .rounded_md()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .cursor_pointer()
                        .hover(|style| style.bg(theme::hover_bg()))
                        .on_click(move |_event, _window, cx| {
                            let indices = (*indices).clone();
                            row_entity.update(cx, |this, cx| {
                                this.play_in_context(indices, global_index, cx);
                            });
                        })
                        .on_mouse_down(
                            MouseButton::Right,
                            move |event: &MouseDownEvent, _window, cx| {
                                let position = event.position;
                                let all = (*menu_indices).clone();
                                menu_entity.update(cx, |this, cx| {
                                    this.open_track_context_menu(
                                        global_index,
                                        all,
                                        None,
                                        position,
                                        cx,
                                    );
                                });
                                cx.stop_propagation();
                            },
                        )
                        .child(self.cover_thumbnail(
                            track.cover_art_id.as_deref(),
                            28.0,
                            icons::SONGS,
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(px(13.))
                                .text_color(rgb(theme::TEXT()))
                                .child(track.title.clone()),                        )
                        .child(
                            div()
                                .w(px(160.))
                                .flex_none()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(rgb(theme::TEXT_SECONDARY()))
                                .child(track.artist.clone()),
                        )
                        .child(
                            div()
                                .w(px(200.))
                                .flex_none()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(rgb(theme::TEXT_MUTED()))
                                .child(track.album.clone()),
                        )
                        .child(
                            div()
                                .w(px(44.))
                                .flex_none()
                                .text_size(px(11.5))
                                .text_color(rgb(theme::TEXT_MUTED()))
                                .child(track.duration_text()),
                        ),
                );
            }
        }

        if album_count > 0 {
            container = container.child(
                div()
                    .pt(px(10.))
                    .pb(px(2.))
                    .text_size(px(11.5))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .child(format!("专辑 · {album_count} 张")),
            );
            for (rank, &album_index) in self.search_matches.album_indices.iter().take(12).enumerate() {
                let Some(album) = self.albums.get(album_index).cloned() else {
                    continue;
                };
                let row_entity = entity.clone();
                container = container.child(
                    self.info_row(
                        "search-album-row",
                        rank,
                        album.cover_art_id.as_deref(),
                        icons::ALBUM,
                        album.name.clone(),
                        album.artist.clone(),
                        format!("{} 首", album.song_count),
                    )
                    .on_click(move |_event, _window, cx| {
                        let album_id = album.id.clone();
                        row_entity.update(cx, |this, cx| {
                            this.open_detail(DetailView::Album(album_id), NavView::Albums, cx);
                        });
                    }),
                );
            }
            if album_count > 12 {
                container = container.child(
                    div()
                        .pb(px(4.))
                        .text_size(px(11.5))
                        .text_color(rgb(theme::TEXT_MUTED()))
                        .child(format!("还有 {} 张专辑，输入更精确的关键词查看", album_count - 12)),
                );
            }
        }

        if artist_count > 0 {
            container = container.child(
                div()
                    .pt(px(10.))
                    .pb(px(2.))
                    .text_size(px(11.5))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .child(format!("艺术家 · {artist_count} 位")),
            );
            for (rank, artist_index) in self.artists_matching_ranked().into_iter().take(12).enumerate() {
                let Some(artist) = self.artists.get(artist_index).cloned() else {
                    continue;
                };
                let row_entity = entity.clone();
                container = container.child(
                    self.info_row(
                        "search-artist-row",
                        rank,
                        None,
                        icons::ARTIST,
                        artist.name.clone(),
                        format!("{} 张专辑", artist.album_count),
                        String::new(),
                    )
                    .on_click(move |_event, _window, cx| {
                        let artist_id = artist.id.clone();
                        row_entity.update(cx, |this, cx| {
                            this.open_detail(DetailView::Artist(artist_id), NavView::Artists, cx);
                        });
                    }),
                );
            }
            if artist_count > 12 {
                container = container.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(theme::TEXT_MUTED()))
                        .child(format!("还有 {} 位艺术家，输入更精确的关键词查看", artist_count - 12)),
                );
            }
        }

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .child(container)
            .into_any_element()
    }

    fn artists_matching_ranked(&self) -> Vec<usize> {
        self.search_matches.artist_indices.clone()
    }

    pub(super) fn detail_title_subtitle(&self) -> Option<(String, String)> {
        let detail = self.detail.as_ref()?;
        match detail {
            DetailView::Album(id) => self.albums.iter().find(|album| &album.id == id).map(|album| {
                let subtitle = match album.year {
                    Some(year) => format!("{} · {} · {} 首", album.artist, year, album.song_count),
                    None => format!("{} · {} 首", album.artist, album.song_count),
                };
                (album.name.clone(), subtitle)
            }),
            DetailView::Artist(id) => self.artists.iter().find(|artist| &artist.id == id).map(|artist| {
                (
                    artist.name.clone(),
                    format!("{} 张专辑", artist.album_count),
                )
            }),
            DetailView::Playlist(id) => self.playlists.iter().find(|playlist| &playlist.id == id).map(|playlist| {
                (playlist.name.clone(), format!("{} 首歌曲 · 来自 Navidrome", playlist.song_count))
            }),
        }
    }

    pub(super) fn sync_time_text(&self) -> String {
        self.library_stats
            .last_sync_at
            .map(|timestamp| format!(" · 上次同步 {}", clock::format_local_timestamp(timestamp)))
            .unwrap_or_default()
    }
}
