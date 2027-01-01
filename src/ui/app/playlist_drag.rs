//! 歌单自定义排序的整行拖拽：实时换位预览 + 悬浮卡片 + 边缘自动滚动，落位后自动保存。
//!
//! 鼠标移动/松开由窗口级监听接管（见 slider::window_drag_mouse_listeners），
//! 因此指针拖出窗口后仍持续跟手，在窗口外松手也能正常提交。

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Context, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, Point, div,
    prelude::*, px, rgb,
};

use crate::core::models::PlaylistSortMode;
use crate::log;
use crate::ui::theme;

use super::list_views::TRACK_ROW_HEIGHT;
use super::overlays::PlaylistSortDraft;
use super::MusicApp;

const DRAG_THRESHOLD_SQ: f32 = 36.0; // 6px：区分单击播放与拖动排序
const AUTOSCROLL_TICK_MS: u64 = 16;
const AUTOSCROLL_EDGE: f32 = 48.0;
const AUTOSCROLL_MIN_STEP: f32 = 1.5;
const AUTOSCROLL_MAX_STEP: f32 = 9.0;

#[derive(Debug, Clone)]
pub(super) struct PlaylistDragUi {
    pub(super) playlist_id: String,
    pub(super) drag_id: u64,
    pub(super) moved: bool,
    pub(super) current_index: usize,
    title: String,
    artist: String,
    album: String,
    duration: String,
    ghost_left: f32,
    row_width: f32,
    grab_offset_y: f32,
    start_pointer_x: f32,
    start_pointer_y: f32,
    pointer_x: f32,
    pointer_y: f32,
    original_ids: Vec<String>,
}

impl MusicApp {
    pub(super) fn begin_playlist_drag(
        &mut self,
        playlist_id: &str,
        local_index: usize,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        if self.playlist_drag.is_some() || self.playlist_write_busy {
            return;
        }
        if self.playlist_sort_mode(playlist_id) != PlaylistSortMode::Manual {
            return;
        }
        let Some(playlist) = self
            .playlists
            .iter()
            .find(|playlist| playlist.id == playlist_id)
            .cloned()
        else {
            return;
        };
        if playlist.track_ids.len() < 2 {
            return;
        }
        if self.playlist_sort_draft.as_ref().is_some_and(|draft| {
            draft.playlist_id != playlist_id
        }) {
            return;
        }
        let ids = self
            .playlist_sort_draft
            .as_ref()
            .filter(|draft| draft.playlist_id == playlist_id)
            .map(|draft| draft.ids.clone())
            .unwrap_or_else(|| playlist.track_ids.clone());
        if local_index >= ids.len() {
            return;
        }
        let (title, artist, album, duration) = ids
            .get(local_index)
            .and_then(|track_id| self.tracks.iter().find(|track| &track.id == track_id))
            .map(|track| {
                (
                    track.title.clone(),
                    track.artist.clone(),
                    track.album.clone(),
                    track.duration_text(),
                )
            })
            .unwrap_or_else(|| {
                (
                    "（曲库中未找到）".to_string(),
                    String::new(),
                    String::new(),
                    String::new(),
                )
            });

        let (list_left, list_top, row_width) = self
            .playlist_sort_list_bounds
            .borrow()
            .as_ref()
            .map(|bounds| {
                (
                    bounds.origin.x.as_f32(),
                    bounds.origin.y.as_f32(),
                    (bounds.size.width.as_f32() - 8.0).max(240.0),
                )
            })
            .unwrap_or((0.0, 0.0, 600.0));
        let scroll_offset = self
            .playlist_sort_scroll
            .0
            .borrow()
            .base_handle
            .offset()
            .y
            .as_f32();
        let pointer_x = event.position.x.as_f32();
        let pointer_y = event.position.y.as_f32();
        let row_top = list_top + scroll_offset + local_index as f32 * TRACK_ROW_HEIGHT;
        let grab_offset_y = (pointer_y - row_top).clamp(0.0, TRACK_ROW_HEIGHT - 1.0);

        self.next_playlist_drag_id = self.next_playlist_drag_id.wrapping_add(1);
        let drag_id = self.next_playlist_drag_id;
        self.suppress_playlist_click_until = None;
        self.playlist_drag = Some(PlaylistDragUi {
            playlist_id: playlist_id.to_string(),
            drag_id,
            moved: false,
            current_index: local_index,
            title,
            artist,
            album,
            duration,
            ghost_left: list_left,
            row_width,
            grab_offset_y,
            start_pointer_x: pointer_x,
            start_pointer_y: pointer_y,
            pointer_x,
            pointer_y,
            original_ids: ids,
        });
        self.spawn_playlist_drag_scroll_loop(drag_id, cx);
        cx.notify();
    }

    pub(super) fn handle_playlist_drag_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        if self.playlist_drag.is_none() {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            self.finish_playlist_drag(cx);
            return;
        }
        let pointer_x = event.position.x.as_f32();
        let pointer_y = event.position.y.as_f32();
        let mut just_moved = false;
        if let Some(drag) = self.playlist_drag.as_mut() {
            drag.pointer_x = pointer_x;
            drag.pointer_y = pointer_y;
            if !drag.moved {
                let dx = pointer_x - drag.start_pointer_x;
                let dy = pointer_y - drag.start_pointer_y;
                if dx * dx + dy * dy >= DRAG_THRESHOLD_SQ {
                    drag.moved = true;
                    just_moved = true;
                }
            }
        }
        if just_moved {
            let Some((playlist_id, original_ids)) = self
                .playlist_drag
                .as_ref()
                .map(|drag| (drag.playlist_id.clone(), drag.original_ids.clone()))
            else {
                return;
            };
            if self
                .playlist_sort_draft
                .as_ref()
                .map_or(true, |draft| draft.playlist_id != playlist_id)
            {
                self.playlist_sort_draft =
                    Some(PlaylistSortDraft::new(playlist_id, original_ids));
                log::info("开始在自定义排序中拖动歌曲");
            }
        }
        let dragged_playlist = self
            .playlist_drag
            .as_ref()
            .filter(|drag| drag.moved)
            .map(|drag| drag.playlist_id.clone());
        if let Some(playlist_id) = dragged_playlist {
            let draft_matches = self
                .playlist_sort_draft
                .as_ref()
                .is_some_and(|draft| draft.playlist_id == playlist_id);
            if !draft_matches {
                self.finish_playlist_drag(cx);
                return;
            }
            self.update_playlist_drag_target(cx);
        }
        cx.notify();
    }

    /// 鼠标松开（含窗口外松开）：保留当前预览顺序并触发自动保存。
    pub(super) fn finish_playlist_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.playlist_drag.take() else {
            return;
        };
        if drag.moved {
            self.suppress_playlist_click_until =
                Some(Instant::now() + Duration::from_millis(250));
            let changed = self.playlist_sort_draft.as_ref().is_some_and(|draft| {
                draft.playlist_id == drag.playlist_id && draft.ids != drag.original_ids
            });
            if changed {
                self.mark_playlist_sort_changed(cx);
            } else {
                let clean = self.playlist_sort_draft.as_ref().is_some_and(|draft| {
                    draft.playlist_id == drag.playlist_id
                        && draft.ids == draft.confirmed_ids
                        && draft.inflight_rev.is_none()
                });
                if clean {
                    self.playlist_sort_draft = None;
                }
            }
        }
        cx.notify();
    }

    /// `Esc` / 窗口失焦取消正在进行的拖拽：恢复开始拖拽前的歌单顺序快照。
    pub(super) fn cancel_playlist_drag_restore(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.playlist_drag.take() else {
            return;
        };
        if drag.moved {
            self.suppress_playlist_click_until =
                Some(Instant::now() + Duration::from_millis(250));
        }
        let mut clear_draft = false;
        if let Some(draft) = self.playlist_sort_draft.as_mut() {
            if draft.playlist_id == drag.playlist_id && draft.ids.len() == drag.original_ids.len() {
                draft.ids = drag.original_ids;
            }
            if draft.ids == draft.confirmed_ids && draft.inflight_rev.is_none() {
                draft.sync = super::overlays::PlaylistSortSyncState::Synced;
                clear_draft = true;
            }
        }
        if clear_draft {
            self.playlist_sort_draft = None;
        }
        cx.notify();
    }

    /// 拖拽松手后紧跟的 click 用于防误触播放；只消费一次。
    pub(super) fn consume_playlist_drag_click_suppression(&mut self) -> bool {
        let Some(until) = self.suppress_playlist_click_until.take() else {
            return false;
        };
        Instant::now() <= until
    }

    fn spawn_playlist_drag_scroll_loop(&mut self, drag_id: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(AUTOSCROLL_TICK_MS))
                    .await;
                let keep = this
                    .update(cx, |app, cx| {
                        if !app
                            .playlist_drag
                            .as_ref()
                            .is_some_and(|drag| drag.drag_id == drag_id)
                        {
                            return false;
                        }
                        app.playlist_drag_autoscroll_tick(cx);
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach();
    }

    fn playlist_drag_autoscroll_tick(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.playlist_drag.as_ref() else {
            return;
        };
        if !drag.moved {
            return;
        }
        let pointer_y = drag.pointer_y;
        let Some(bounds) = self.playlist_sort_list_bounds.borrow().clone() else {
            return;
        };
        let top = bounds.origin.y.as_f32();
        let bottom = top + bounds.size.height.as_f32();
        let (direction, proximity) = if pointer_y < top + AUTOSCROLL_EDGE {
            (
                -1.0_f32,
                ((top + AUTOSCROLL_EDGE - pointer_y) / AUTOSCROLL_EDGE).clamp(0.0, 1.0),
            )
        } else if pointer_y > bottom - AUTOSCROLL_EDGE {
            (
                1.0_f32,
                ((pointer_y - (bottom - AUTOSCROLL_EDGE)) / AUTOSCROLL_EDGE).clamp(0.0, 1.0),
            )
        } else {
            return;
        };

        let scroll = self.playlist_sort_scroll.0.clone();
        let (max_y, offset_x, offset_y) = {
            let state = scroll.borrow();
            (
                state.base_handle.max_offset().y.as_f32(),
                state.base_handle.offset().x,
                state.base_handle.offset().y.as_f32(),
            )
        };
        if max_y <= 0.5 {
            return;
        }
        let step = AUTOSCROLL_MIN_STEP + proximity * (AUTOSCROLL_MAX_STEP - AUTOSCROLL_MIN_STEP);
        let new_y = (offset_y - direction * step).clamp(-max_y, 0.0);
        if (new_y - offset_y).abs() < 0.05 {
            return;
        }
        {
            let state = scroll.borrow();
            state.base_handle.set_offset(Point {
                x: offset_x,
                y: px(new_y),
            });
        }
        self.update_playlist_drag_target(cx);
        cx.notify();
    }

    fn update_playlist_drag_target(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.playlist_drag.as_ref() else {
            return;
        };
        let pointer_y = drag.pointer_y;
        let grab_offset_y = drag.grab_offset_y;
        let current_index = drag.current_index;
        let Some(bounds) = self.playlist_sort_list_bounds.borrow().clone() else {
            return;
        };
        let top = bounds.origin.y.as_f32();
        let scroll_offset = self
            .playlist_sort_scroll
            .0
            .borrow()
            .base_handle
            .offset()
            .y
            .as_f32();
        let count = self
            .playlist_sort_draft
            .as_ref()
            .map(|draft| draft.ids.len())
            .unwrap_or(0);
        if count == 0 || current_index >= count {
            return;
        }
        // 用被拖行的中心（而不是指针尖）判断目标行，避免抓在手柄不同高度导致落点偏移。
        let target = preview_target_index(pointer_y, grab_offset_y, top, scroll_offset, count);
        if target == current_index {
            return;
        }
        let Some(draft) = self.playlist_sort_draft.as_mut() else {
            return;
        };
        if draft.ids.len() != count {
            return;
        }
        let item = draft.ids.remove(current_index);
        let insert_at = target.min(draft.ids.len());
        draft.ids.insert(insert_at, item);
        if let Some(drag) = self.playlist_drag.as_mut() {
            drag.current_index = insert_at;
        }
        cx.notify();
    }

    /// 拖拽时绘制在根节点最上层的悬浮卡片（位置直接由最近一次鼠标事件决定，不做动画/延迟）。
    pub(super) fn render_playlist_drag_overlay(&self) -> Option<AnyElement> {
        let drag = self.playlist_drag.as_ref()?;
        if !drag.moved {
            return None;
        }
        let top = (drag.pointer_y - drag.grab_offset_y).max(0.0);
        Some(
            div()
                .absolute()
                .left(px(drag.ghost_left.max(0.0)))
                .top(px(top))
                .w(px(drag.row_width))
                .h(px(TRACK_ROW_HEIGHT))
                .px(px(12.))
                .rounded_md()
                .bg(rgb(theme::SURFACE_2()))
                .border_1()
                .border_color(rgb(theme::ACCENT()))
                .shadow_lg()
                .flex()
                .items_center()
                .gap(px(12.))
                .text_color(rgb(theme::TEXT()))
                .child(
                    div()
                        .w(px(28.))
                        .flex_none()
                        .text_size(px(11.5))
                        .text_color(rgb(theme::TEXT_MUTED()))
                        .child(format!("{:02}", drag.current_index + 1)),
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
                                .bg(rgb(theme::ACCENT_DIM()))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(14.))
                                .text_color(rgb(theme::ACCENT_SOFT()))
                                .child("⋮⋮"),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(px(13.5))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(drag.title.clone()),
                        ),
                )
                .child(
                    div()
                        .w(px(150.))
                        .flex_none()
                        .truncate()
                        .text_size(px(12.5))
                        .text_color(rgb(theme::TEXT_SECONDARY()))
                        .child(drag.artist.clone()),
                )
                .child(
                    div()
                        .w(px(190.))
                        .flex_none()
                        .truncate()
                        .text_size(px(12.5))
                        .text_color(rgb(theme::TEXT_MUTED()))
                        .child(drag.album.clone()),
                )
                .child(
                    div()
                        .w(px(44.))
                        .flex_none()
                        .flex()
                        .justify_end()
                        .text_size(px(11.5))
                        .text_color(rgb(theme::TEXT_MUTED()))
                        .child(drag.duration.clone()),
                )
                .child(div().w(px(26.)).h(px(26.)).flex_none())
                .child(div().w(px(26.)).h(px(26.)).flex_none())
                .into_any_element(),
        )
    }
}

/// 原位置留下的占位行：明确告诉用户拖拽落点，同时保持行高不塌陷。
pub(super) fn playlist_sort_placeholder_row(local_index: usize) -> AnyElement {
    div()
        .id(("playlist-sort-placeholder", local_index))
        .w_full()
        .h(px(TRACK_ROW_HEIGHT))
        .px(px(12.))
        .rounded_md()
        .bg(rgb(theme::ACCENT_DIM()))
        .border_1()
        .border_color(rgb(theme::ACCENT_SOFT()))
        .flex()
        .items_center()
        .gap(px(12.))
        .child(div().w(px(28.)).flex_none())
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
                        .bg(rgb(theme::ACCENT_DIM()))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(13.))
                        .text_color(rgb(theme::ACCENT_SOFT()))
                        .child("⋮⋮"),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(theme::ACCENT_SOFT()))
                        .child("正在调整到这里…"),
                ),
        )
        .into_any_element()
}

/// 纯函数：根据被拖行中心在内容坐标中的位置计算目标下标（用于单元测试与行为约定）。
pub(super) fn preview_target_index(
    pointer_y: f32,
    grab_offset_y: f32,
    list_top: f32,
    scroll_offset_y: f32,
    count: usize,
) -> usize {
    if count == 0 {
        return 0;
    }
    let content_center =
        pointer_y - grab_offset_y + TRACK_ROW_HEIGHT * 0.5 - list_top - scroll_offset_y;
    (content_center / TRACK_ROW_HEIGHT)
        .floor()
        .clamp(0.0, (count - 1) as f32) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_index_follows_row_center_with_scroll() {
        // 视口从 y=200 开始，列表向下滚动 1 行（offset=-44）；抓在行内 16px 处。
        let top = 200.0;
        let scroll = -TRACK_ROW_HEIGHT;
        let grab = 16.0;
        // 第二行原位置：y = 200 + (-44) + 44 + 16 = 216 -> 目标仍是第 1 行（0-based）。
        assert_eq!(preview_target_index(216.0, grab, top, scroll, 10), 1);
        // 向上跨过一行中心：放到第 0 行。
        assert_eq!(preview_target_index(180.0, grab, top, scroll, 10), 0);
        // 向下两行：放到第 3 行。
        assert_eq!(preview_target_index(216.0 + 88.0, grab, top, scroll, 10), 3);
    }

    #[test]
    fn target_index_clamps_at_edges() {
        let top = 100.0;
        let grab = 10.0;
        assert_eq!(preview_target_index(-500.0, grab, top, 0.0, 5), 0);
        assert_eq!(preview_target_index(5000.0, grab, top, 0.0, 5), 4);
        assert_eq!(preview_target_index(5000.0, grab, top, 0.0, 0), 0);
    }
}
