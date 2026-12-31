//! Batch 4 曲库浏览页面：专辑、艺术家、歌单、收藏、队列与搜索结果。

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{
    AnyElement, Context, Div, FontWeight, IntoElement, Stateful, div, prelude::*, px, rgb,
    uniform_list,
};

use crate::core::clock;
use crate::ui::{icons, theme};

use super::{DetailView, MusicApp, NavView};

const TRACK_ROW_HEIGHT: f32 = 44.0;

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

impl MusicApp {
    // ---------- 通用组件 ----------

    fn track_header() -> AnyElement {
        div()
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
        let count = indices.len();
        let indices = Arc::new(indices);
        let list = uniform_list(
            id,
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                let entity = cx.entity();
                let current = this.engine.state().current_index;
                let mut rows = Vec::with_capacity(range.len());
                for local_index in range {
                    let global_index = indices[local_index];
                    let Some(track) = this.tracks.get(global_index) else {
                        continue;
                    };
                    let is_current = current == Some(global_index);
                    let is_favorite = this.favorites.contains(&track.id);
                    let row_entity = entity.clone();
                    let indices_for_click = indices.clone();
                    let heart_entity = entity.clone();

                    let index_cell = if is_current {
                        icons::icon(icons::SONGS, 13.0, theme::ACCENT_SOFT()).into_any_element()
                    } else {
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(theme::TEXT_MUTED()))
                            .child(format!("{:02}", local_index + 1))
                            .into_any_element()
                    };

                    rows.push(
                        div()
                            .id(("track-row", local_index))
                            .w_full()
                            .h(px(TRACK_ROW_HEIGHT))
                            .px(px(12.))
                            .rounded_md()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .cursor_pointer()
                            .bg(rgb(if is_current {
                                theme::ROW_ACTIVE()
                            } else {
                                theme::BG()
                            }))
                            .hover(move |style| {
                                style.bg(rgb(if is_current {
                                    theme::ROW_ACTIVE()
                                } else {
                                    theme::ROW_HOVER()
                                }))
                            })
                            .on_click(move |_event, _window, cx| {
                                let indices = (*indices_for_click).clone();
                                row_entity.update(cx, |this, cx| {
                                    this.play_in_context(indices, global_index, cx);
                                });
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
                                                theme::ACCENT_SOFT(),
                                            )),
                                    )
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
                                    .id(("track-heart", local_index))
                                    .w(px(26.))
                                    .h(px(26.))
                                    .flex_none()
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::SURFACE_2())))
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
                            ),
                    );
                }
                rows
            }),
        )
        .flex_1()
        .min_h(px(0.));
        list.into_any_element()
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
            .hover(|style| style.bg(rgb(theme::ROW_HOVER())))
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
        if self.playlists.is_empty() {
            return self.render_empty_state(
                icons::PLAYLIST,
                "还没有歌单",
                "在设置页重新同步一次 Navidrome，即可拉取账号下的歌单。",
            );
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
        self.list_shell(list.into_any_element())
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
        let lookup: HashMap<&str, usize> = self
            .tracks
            .iter()
            .enumerate()
            .map(|(index, track)| (track.id.as_str(), index))
            .collect();
        let indices: Vec<usize> = playlist
            .track_ids
            .iter()
            .filter_map(|track_id| lookup.get(track_id.as_str()).copied())
            .collect();
        let header = self.render_detail_header(
            None,
            playlist.name.clone(),
            format!("{} 首歌曲 · 来自 Navidrome", indices.len()),
            icons::PLAYLIST,
            None,
            cx,
        );
        let content = if indices.is_empty() {
            self.render_empty_state(
                icons::PLAYLIST,
                "歌单里没有可播放的歌曲",
                "请重新同步曲库或检查歌曲是否已被删除。",
            )
        } else {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .px(px(12.))
                .child(Self::track_header())
                .child(self.render_track_list("playlist-track-list", indices, cx))
                .into_any_element()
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
                        .hover(|style| style.bg(rgb(theme::ROW_HOVER())))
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

                    rows.push(
                        div()
                            .id(("queue-row", local_index))
                            .w_full()
                            .h(px(TRACK_ROW_HEIGHT))
                            .px(px(12.))
                            .rounded_md()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .cursor_pointer()
                            .bg(rgb(if is_current {
                                theme::ROW_ACTIVE()
                            } else {
                                theme::BG()
                            }))
                            .hover(move |style| {
                                style.bg(rgb(if is_current {
                                    theme::ROW_ACTIVE()
                                } else {
                                    theme::ROW_HOVER()
                                }))
                            })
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
                        .hover(|style| style.bg(rgb(theme::ROW_HOVER())))
                        .on_click(move |_event, _window, cx| {
                            let indices = (*indices).clone();
                            row_entity.update(cx, |this, cx| {
                                this.play_in_context(indices, global_index, cx);
                            });
                        })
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
