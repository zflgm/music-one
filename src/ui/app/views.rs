use gpui::{
    AnyElement, Context, FontWeight, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    Window, div, prelude::*, px, rgb, uniform_list,
};

use crate::ui::{icons, theme};

use super::text_input::{char_index_at_x_plain, register_search_input_canvas, render_search_field_content, search_scroll_offset};
use super::{DetailView, MusicApp, NavView};

impl MusicApp {
    pub(super) fn render_main(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let (title, subtitle) = if self.search_box.is_active() {
            (
                "搜索结果".to_string(),
                format!("关键词：{}", self.search_box.trimmed()),
            )
        } else if let Some((title, subtitle)) = self.detail_title_subtitle() {
            (title, subtitle)
        } else if self.active_view == NavView::Songs {
            let subtitle = if self.tracks_are_demo {
                format!("共 {} 首歌曲 · 预览数据", self.tracks.len())
            } else {
                format!(
                    "共 {} 首歌曲 · 来源：Navidrome{}",
                    self.tracks.len(),
                    self.sync_time_text()
                )
            };
            (self.active_view.title().to_string(), subtitle)
        } else if self.active_view == NavView::Albums {
            (
                self.active_view.title().to_string(),
                format!("共 {} 张专辑 · 按艺术家排序", self.albums.len()),
            )
        } else if self.active_view == NavView::Artists {
            (
                self.active_view.title().to_string(),
                format!("共 {} 位艺术家", self.artists.len()),
            )
        } else if self.active_view == NavView::Playlists {
            (
                self.active_view.title().to_string(),
                format!("共 {} 个歌单", self.playlists.len()),
            )
        } else if self.active_view == NavView::Favorites {
            (
                self.active_view.title().to_string(),
                format!("共 {} 首收藏歌曲", self.favorites.len()),
            )
        } else if self.active_view == NavView::Queue {
            (
                self.active_view.title().to_string(),
                format!("当前队列 {} 首", self.queue.len()),
            )
        } else {
            (
                self.active_view.title().to_string(),
                self.active_view.subtitle().to_string(),
            )
        };

        let search_box = self.render_search_box(cx);
        let mut topbar_right = div().flex().items_center().gap(px(10.));
        if self.config.show_random_all
            && self.active_view == NavView::Songs
            && !self.search_box.is_active()
        {
            topbar_right = topbar_right.child(
                div()
                    .id("random-all-button")
                    .h(px(32.))
                    .px(px(12.))
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(theme::ACCENT()))
                    .bg(rgb(theme::ACCENT_DIM()))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::ROW_HOVER())))
                    .child(icons::icon(icons::SHUFFLE, 14.0, theme::ACCENT_SOFT()))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(theme::ACCENT_SOFT()))
                            .child("随机播放全部"),
                    )
                    .on_click(cx.listener(|this, _event, _window, cx| {
                        this.play_shuffle_all(cx);
                    })),
            );
        }
        topbar_right = topbar_right.child(search_box);
        let playlist_detail_open = !self.search_box.is_active()
            && self.active_view == NavView::Playlists
            && matches!(&self.detail, Some(DetailView::Playlist(_)));
        let topbar_left = if playlist_detail_open {
            div().into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .min_w(px(0.))
                .child(
                    div()
                        .text_size(px(18.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme::text_primary_hsla())
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme::text_muted_hsla())
                        .truncate()
                        .child(subtitle),
                )
                .into_any_element()
        };
        let topbar = div()
            .h(if playlist_detail_open { px(52.) } else { px(64.) })
            .flex_none()
            .px(px(24.))
            .flex()
            .items_center()
            .justify_end()
            .border_b_1()
            .border_color(theme::line_color())
            .when(!playlist_detail_open, |bar| bar.justify_between())
            .child(topbar_left)
            .child(topbar_right);

        let detail = self.detail.clone();
        let content = if self.search_box.is_active() {
            self.render_search_results(cx)
        } else {
            match self.active_view {
                NavView::Songs => self.render_song_list(cx),
                NavView::Albums => match detail {
                    Some(DetailView::Album(id)) => self.render_album_detail(&id, cx),
                    _ => self.render_albums(cx),
                },
                NavView::Artists => match detail {
                    Some(DetailView::Artist(id)) => self.render_artist_detail(&id, cx),
                    _ => self.render_artists(cx),
                },
                NavView::Playlists => match detail {
                    Some(DetailView::Playlist(id)) => self.render_playlist_detail(&id, cx),
                    _ => self.render_playlists(cx),
                },
                NavView::Favorites => self.render_favorites(cx),
                NavView::Queue => self.render_queue(cx),
                NavView::Settings => self.render_settings(cx),
            }
        };

        // 主内容区不再套一整块大玻璃：页面直接铺在环境光背景上，
        // 玻璃只出现在侧栏、播放条、歌词栏以及歌单/设置这类有独立边界的卡片上。
        let wrapped_content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .overflow_hidden()
            .child(content)
            .into_any_element();

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .min_h(px(0.))
            .child(topbar)
            .child(wrapped_content)
            .into_any_element()
    }

    fn render_search_box(&self, cx: &mut Context<Self>) -> AnyElement {
        let focused = self.search_focused;
        let content = render_search_field_content(&self.search_box, focused, self.cursor_blink_visible);
        let input_canvas = register_search_input_canvas(self, cx);
        let has_query = !self.search_box.query.is_empty();

        let trailing = if has_query {
            div()
                .id("search-clear")
                .px(px(6.))
                .h(px(20.))
                .rounded_md()
                .bg(rgb(theme::KEYCAP_BG()))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|style| style.bg(rgb(theme::SURFACE_2())))
                .text_size(px(11.))
                .text_color(rgb(theme::TEXT_SECONDARY()))
                .child("×")
                .on_click(cx.listener(|this, _event, window, cx| {
                    this.clear_search();
                    this.focus_search(window, cx);
                    window.notify_text_input_changed(&this.search_focus);
                    window.notify_text_selection_changed(&this.search_focus);
                    cx.notify();
                    cx.stop_propagation();
                }))
                .into_any_element()
        } else {
            div()
                .px(px(6.))
                .h(px(20.))
                .rounded_md()
                .bg(rgb(theme::KEYCAP_BG()))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(10.))
                .text_color(rgb(theme::TEXT_MUTED()))
                .child("Ctrl K")
                .into_any_element()
        };

        div()
            .id("global-search")
            .w(px(280.))
            .h(px(34.))
            .flex_none()
            .px(px(12.))
            .rounded_full()
            .bg(theme::subtle_surface())
            .border_1()
            .border_color(if focused {
                theme::accent_border()
            } else {
                theme::glass_border()
            })
            .flex()
            .items_center()
            .gap(px(8.))
            .track_focus(&self.search_focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.handle_search_click(event, window, cx);
                }),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.handle_search_key(event, window, cx);
            }))
            .child(icons::icon(
                icons::SEARCH,
                15.0,
                if focused {
                    theme::TEXT_SECONDARY()
                } else {
                    theme::TEXT_MUTED()
                },
            ))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .child(content)
                    .child(input_canvas),
            )
            .child(trailing)
            .into_any_element()
    }

    fn handle_search_click(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_search(window, cx);
        if event.click_count >= 2 {
            self.search_box.select_all();
        } else if let Some(bounds) = self.search_bounds.borrow().clone() {
            let display = &self.search_box.query;
            let scroll = search_scroll_offset(display, self.search_box.edit.cursor);
            let local_x = (event.position.x - bounds.origin.x).as_f32() + scroll;
            let char_index = char_index_at_x_plain(display, local_x);
            self.search_box
                .set_cursor_from_click(char_index, event.modifiers.shift);
        }
        window.notify_text_selection_changed(&self.search_focus);
        cx.notify();
    }

    fn handle_search_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.search_focused {
            return;
        }
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        let control = modifiers.control;
        let alt = modifiers.alt;

        if key == "escape" {
            self.clear_search();
            window.blur(cx);
            self.reset_cursor_blink();
            window.notify_text_input_changed(&self.search_focus);
            window.notify_text_selection_changed(&self.search_focus);
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if key == "enter" {
            if let Some(&first) = self.search_matches.song_indices.first() {
                let indices = self.search_matches.song_indices.clone();
                self.play_in_context(indices, first, cx);
            }
            cx.stop_propagation();
            return;
        }

        let mut text_changed = false;
        let mut selection_changed = false;
        let mut handled = false;
        match key {
            "backspace" => {
                if !alt {
                    text_changed = self.search_box.delete_backward();
                    handled = true;
                }
            }
            "delete" => {
                if !alt {
                    text_changed = self.search_box.delete_forward();
                    handled = true;
                }
            }
            "left" => {
                if !alt {
                    selection_changed = self.search_box.move_left(modifiers.shift, control);
                    handled = true;
                }
            }
            "right" => {
                if !alt {
                    selection_changed = self.search_box.move_right(modifiers.shift, control);
                    handled = true;
                }
            }
            "home" => {
                selection_changed = self.search_box.move_home(modifiers.shift);
                handled = true;
            }
            "end" => {
                selection_changed = self.search_box.move_end(modifiers.shift);
                handled = true;
            }
            _ if control && !alt => match key.to_ascii_lowercase().as_str() {
                "a" => {
                    self.search_box.select_all();
                    selection_changed = true;
                    handled = true;
                }
                "c" => {
                    if let Some(text) = self.search_box.selected_text() {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                    }
                    handled = true;
                }
                "x" => {
                    if let Some(text) = self.search_box.cut_selection() {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                        text_changed = true;
                    }
                    handled = true;
                }
                "v" => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        text_changed = self.search_box.paste_text(&text);
                    }
                    handled = true;
                }
                _ => {}
            },
            _ => {}
        }
        if !handled {
            // 可打印字符与中文输入法交给平台文本输入路由（EntityInputHandler）。
            return;
        }
        self.reset_cursor_blink();
        if text_changed {
            self.refresh_search_results();
            window.notify_text_input_changed(&self.search_focus);
        }
        if text_changed || selection_changed {
            window.notify_text_selection_changed(&self.search_focus);
            cx.notify();
        }
        cx.stop_propagation();
    }

    fn render_song_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let header = div()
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
                    let menu_entity = entity.clone();

                    let index_cell = if is_current {
                        icons::icon(icons::SONGS, 14.0, theme::ACCENT_SOFT()).into_any_element()
                    } else {
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(theme::TEXT_MUTED()))
                            .child(format!("{:02}", index + 1))
                            .into_any_element()
                    };

                    let mut row = div()
                        .id(index)
                        .w_full()
                        .h(px(50.))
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
                        row = row
                            .bg(theme::row_active_background())
                            .border_color(theme::row_active_border());
                    }
                    rows.push(
                        row
                            .on_mouse_down(
                                MouseButton::Right,
                                move |event: &MouseDownEvent, _window, cx| {
                                    let position = event.position;
                                    menu_entity.update(cx, |this, cx| {
                                        let all_indices: Vec<usize> = (0..this.tracks.len()).collect();
                                        this.open_track_context_menu(index, all_indices, None, position, cx);
                                    });
                                    cx.stop_propagation();
                                },
                            )
                            .on_click(move |_event, _window, cx| {
                                row_entity.update(cx, |this, cx| {
                                    let all_indices: Vec<usize> = (0..this.tracks.len()).collect();
                                    this.play_in_context(all_indices, index, cx);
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
                                    .child(this.cover_thumbnail(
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
                                    .w(px(160.))
                                    .flex_none()
                                    .truncate()
                                    .text_size(px(12.5))
                                    .text_color(rgb(theme::TEXT_SECONDARY()))
                                    .child(track.artist.clone()),
                            )
                            .child(
                                div()
                                    .w(px(210.))
                                    .flex_none()
                                    .truncate()
                                    .text_size(px(12.5))
                                    .text_color(rgb(theme::TEXT_MUTED()))
                                    .child(track.album.clone()),
                            )
                            .child(
                                div()
                                    .w(px(52.))
                                    .flex_none()
                                    .flex()
                                    .justify_end()
                                    .text_size(px(12.))
                                    .text_color(rgb(theme::TEXT_MUTED()))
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

}
