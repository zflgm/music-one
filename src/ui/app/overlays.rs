//! F2 / F3 全局浮层与交互：右键菜单、全局轻提示、弹窗（输入 / 确认 / 查看信息 /
//! 加入歌单 / 挑歌）、单曲下载、歌单服务端读写与刷新、歌单排序编辑态。

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Context, CursorStyle, FontWeight, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, Pixels, Point, Window, anchored, div, prelude::*, px, rgb, rgba,
    uniform_list,
};

use crate::core::{
    config,
    download::{download_track, DownloadError},
    library::LibraryCache,
    log,
    models::{Playlist, PlaylistSortMode, SourceKind, Track},
    navidrome::{NavidromeClient, PlaylistDetail, PlaylistSummary},
};
use crate::player::PlayQueue;
use crate::ui::theme;

use super::playlist_sort::build_playlist_display_entries;
use super::text_input::{
    char_index_at_x_plain, modal_scroll_offset, register_modal_input_canvas,
    render_modal_field_content,
};
use super::{DetailView, MusicApp, NavView, NoticeKind, SearchBox, WorkerEvent};

#[derive(Debug, Clone)]
pub(super) struct GlobalNotice {
    pub kind: NoticeKind,
    pub text: String,
    pub expires_at: Instant,
}

#[derive(Debug, Clone)]
pub(super) struct ContextMenuState {
    pub track_index: usize,
    pub position: Point<Pixels>,
    pub indices: Vec<usize>,
    /// 歌单详情右键时附带：歌单 ID 与该行在服务端歌单中的位置下标（从 0 开始）。
    pub playlist_remove: Option<(String, usize)>,
}

#[derive(Debug, Clone)]
pub(super) struct PlaylistContextMenuState {
    pub playlist_id: String,
    pub position: Point<Pixels>,
}

#[derive(Debug, Clone)]
pub(super) struct PlaylistSortMenuState {
    pub playlist_id: String,
    pub position: Point<Pixels>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PlaylistSortSyncState {
    Synced,
    Pending,
    Saving,
    Failed(String),
}

impl PlaylistSortSyncState {
    pub(super) fn status_text(&self) -> &'static str {
        match self {
            PlaylistSortSyncState::Synced => "已同步",
            PlaylistSortSyncState::Pending => "保存中…",
            PlaylistSortSyncState::Saving => "保存中…",
            PlaylistSortSyncState::Failed(_) => "同步失败",
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct PlaylistSortDraft {
    pub playlist_id: String,
    pub ids: Vec<String>,
    pub confirmed_ids: Vec<String>,
    pub rev: u64,
    pub confirmed_rev: u64,
    pub inflight_rev: Option<u64>,
    pub sync: PlaylistSortSyncState,
    pub schedule_seq: u64,
    pub retry_left: u8,
    pub exit_after_sync: bool,
}

impl PlaylistSortDraft {
    fn new(playlist_id: String, ids: Vec<String>) -> Self {
        Self {
            playlist_id,
            ids: ids.clone(),
            confirmed_ids: ids,
            rev: 0,
            confirmed_rev: 0,
            inflight_rev: None,
            sync: PlaylistSortSyncState::Synced,
            schedule_seq: 0,
            retry_left: 0,
            exit_after_sync: false,
        }
    }

    /// 是否还有未落到服务端的排序改动（用于关窗前提示）。
    fn has_unsynced_changes(&self) -> bool {
        self.ids != self.confirmed_ids
            || self.inflight_rev.is_some()
            || self.sync != PlaylistSortSyncState::Synced
    }

    /// 记录一次本地拖动落位，返回新的防抖调度序号。
    fn mark_changed(&mut self, ids: Vec<String>) -> u64 {
        self.ids = ids;
        self.rev = self.rev.wrapping_add(1);
        self.sync = PlaylistSortSyncState::Pending;
        self.retry_left = 1;
        self.exit_after_sync = false;
        self.schedule_seq = self.schedule_seq.wrapping_add(1);
        self.schedule_seq
    }

    /// 一版保存成功：返回是否还需要继续保存本地更新的顺序。
    fn record_save_success(&mut self, server_ids: Vec<String>, saved_rev: u64) -> bool {
        self.confirmed_ids = server_ids;
        self.confirmed_rev = saved_rev;
        self.inflight_rev = None;
        self.retry_left = 1;
        if self.rev > saved_rev {
            self.sync = PlaylistSortSyncState::Pending;
            true
        } else {
            self.ids = self.confirmed_ids.clone();
            self.sync = PlaylistSortSyncState::Synced;
            false
        }
    }

    /// 一版保存失败：返回是否还应自动重试一次。
    fn record_save_failure(&mut self, message: String) -> bool {
        self.inflight_rev = None;
        if self.retry_left > 0 {
            self.retry_left -= 1;
            self.sync = PlaylistSortSyncState::Pending;
            self.schedule_seq = self.schedule_seq.wrapping_add(1);
            true
        } else {
            self.sync = PlaylistSortSyncState::Failed(message);
            self.exit_after_sync = false;
            false
        }
    }

    /// 还原到上次已同步顺序，并返回还原后的顺序。
    fn rollback_to_confirmed(&mut self) -> Vec<String> {
        self.ids = self.confirmed_ids.clone();
        self.rev = self.confirmed_rev;
        self.sync = PlaylistSortSyncState::Synced;
        self.exit_after_sync = false;
        self.schedule_seq = self.schedule_seq.wrapping_add(1);
        self.ids.clone()
    }
}

#[derive(Debug, Clone)]
pub(super) enum PromptPurpose {
    NewPlaylist,
    RenamePlaylist {
        playlist_id: String,
        original: String,
    },
    SaveQueueAsPlaylist {
        track_ids: Vec<String>,
    },
    NewPlaylistAndAdd {
        track_id: String,
    },
    DownloadDir,
}

#[derive(Debug, Clone)]
pub(super) struct PromptModal {
    pub purpose: PromptPurpose,
    pub title: String,
    pub placeholder: String,
    pub input: SearchBox,
    pub error: Option<String>,
    pub busy: bool,
}

#[derive(Debug, Clone)]
pub(super) struct AddToPlaylistModal {
    pub track_id: String,
    pub track_title: String,
    pub search: SearchBox,
    pub busy: bool,
}

#[derive(Debug, Clone)]
pub(super) struct PickSongsModal {
    pub playlist_id: String,
    pub playlist_name: String,
    pub search: SearchBox,
    pub selected: Vec<String>,
    pub busy: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ChoiceStyle {
    Primary,
    Danger,
    Secondary,
}

#[derive(Debug, Clone)]
pub(super) enum ChoiceAction {
    Close,
    ForceQuit,
    DeletePlaylist {
        playlist_id: String,
        name: String,
    },
    AddTrackAnyway {
        playlist_id: String,
        track_id: String,
        track_title: String,
        playlist_name: String,
    },
    AddPicked {
        playlist_id: String,
        playlist_name: String,
        track_ids: Vec<String>,
    },
    PromptSaveQueue {
        track_ids: Vec<String>,
    },
    RetryPlaylistSortAndFinish,
    RollbackPlaylistSortAndFinish,
}

#[derive(Debug, Clone)]
pub(super) struct ChoiceItem {
    pub label: String,
    pub style: ChoiceStyle,
    pub action: ChoiceAction,
}

#[derive(Debug, Clone)]
pub(super) struct ChoiceModal {
    pub title: String,
    pub message: String,
    pub choices: Vec<ChoiceItem>,
    pub busy: bool,
}

#[derive(Debug, Clone)]
pub(super) struct TrackInfoModal {
    pub track: Track,
}

#[derive(Debug, Clone)]
pub(super) enum ModalState {
    Prompt(PromptModal),
    AddToPlaylist(AddToPlaylistModal),
    PickSongs(PickSongsModal),
    Choice(ChoiceModal),
    TrackInfo(TrackInfoModal),
}

#[derive(Debug, Clone)]
pub(crate) enum PlaylistOp {
    Create {
        name: String,
        song_ids: Vec<String>,
        open_detail: bool,
        success_text: String,
    },
    Rename {
        playlist_id: String,
        name: String,
    },
    Delete {
        playlist_id: String,
        name: String,
    },
    AddSongs {
        playlist_id: String,
        playlist_name: String,
        song_ids: Vec<String>,
        success_text: String,
    },
    RemoveAt {
        playlist_id: String,
        playlist_name: String,
        position: usize,
        track_title: String,
    },
    Reorder {
        playlist_id: String,
        playlist_name: String,
        song_ids: Vec<String>,
        rev: u64,
    },
    RefreshList {
        manual: bool,
    },
    RefreshPlaylist {
        playlist_id: String,
        manual: bool,
    },
}

impl PlaylistOp {
    /// 会修改指定歌单内容的操作返回其歌单 ID（用于避开排序草稿的写竞态）。
    fn sort_draft_conflict_playlist_id(&self) -> Option<&str> {
        match self {
            PlaylistOp::Rename { playlist_id, .. }
            | PlaylistOp::Delete { playlist_id, .. }
            | PlaylistOp::AddSongs { playlist_id, .. }
            | PlaylistOp::RemoveAt { playlist_id, .. } => Some(playlist_id),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) enum PlaylistOpResult {
    Created(PlaylistDetail),
    Updated(PlaylistDetail),
    Deleted {
        playlist_id: String,
        name: String,
    },
    PlaylistList(Vec<PlaylistSummary>),
    PlaylistDetail(PlaylistDetail),
}

#[derive(Clone)]
enum ContextAction {
    PlayNow,
    PlayNext,
    AddToQueue,
    ShuffleList,
    ToggleFavorite,
    AddToPlaylist,
    ViewAlbum,
    ViewArtist,
    Download,
    ShowInfo,
    RemoveFromPlaylist(String, usize),
}

struct ContextItem {
    label: String,
    action: ContextAction,
    enabled: bool,
    danger: bool,
}

#[derive(Clone)]
enum PlaylistContextAction {
    Open,
    PlayAll,
    AddToQueue,
    Rename,
    AddSongs,
    Refresh,
    Delete,
}

struct PlaylistContextItem {
    label: String,
    action: PlaylistContextAction,
    enabled: bool,
    danger: bool,
}

#[derive(Clone)]
enum PlaylistSortAction {
    Manual,
    Drag,
    Title,
    Artist,
    Album,
}

impl PlaylistSortAction {
    fn mode(&self) -> Option<PlaylistSortMode> {
        match self {
            PlaylistSortAction::Title => Some(PlaylistSortMode::Title),
            PlaylistSortAction::Artist => Some(PlaylistSortMode::Artist),
            PlaylistSortAction::Album => Some(PlaylistSortMode::Album),
            PlaylistSortAction::Manual | PlaylistSortAction::Drag => None,
        }
    }
}

struct PlaylistSortMenuItem {
    label: String,
    action: PlaylistSortAction,
    active: bool,
    enabled: bool,
}

impl MusicApp {
    // ---------- 全局轻提示 ----------

    pub(super) fn show_toast(
        &mut self,
        kind: NoticeKind,
        text: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        let text = text.into();
        if text.trim().is_empty() {
            return;
        }
        let duration = if kind == NoticeKind::Error {
            Duration::from_millis(4000)
        } else {
            Duration::from_millis(2000)
        };
        self.toast = Some(GlobalNotice {
            kind,
            text,
            expires_at: Instant::now() + duration,
        });
        cx.notify();
    }

    pub(super) fn dismiss_toast(&mut self, cx: &mut Context<Self>) {
        if self.toast.take().is_some() {
            cx.notify();
        }
    }

    // ---------- 弹层输入焦点与路由 ----------

    pub(super) fn active_modal_input(&self) -> Option<&SearchBox> {
        match self.modal.as_ref()? {
            ModalState::Prompt(prompt) => Some(&prompt.input),
            ModalState::AddToPlaylist(modal) => Some(&modal.search),
            ModalState::PickSongs(modal) => Some(&modal.search),
            ModalState::Choice(_) | ModalState::TrackInfo(_) => None,
        }
    }

    pub(super) fn active_modal_input_mut(&mut self) -> Option<&mut SearchBox> {
        match self.modal.as_mut()? {
            ModalState::Prompt(prompt) => Some(&mut prompt.input),
            ModalState::AddToPlaylist(modal) => Some(&mut modal.search),
            ModalState::PickSongs(modal) => Some(&mut modal.search),
            ModalState::Choice(_) | ModalState::TrackInfo(_) => None,
        }
    }

    pub(super) fn focus_modal_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_box.blur();
        self.search_focused = false;
        self.settings_form.blur();
        let has_input = self.active_modal_input().is_some();
        self.modal_input_focused = has_input;
        if has_input {
            self.modal_input_focus.focus(window, cx);
            if let Some(input) = self.active_modal_input_mut() {
                input.unmark();
            }
            self.reset_cursor_blink();
            window.notify_text_input_changed(&self.modal_input_focus);
            window.notify_text_selection_changed(&self.modal_input_focus);
        }
        cx.notify();
    }

    pub(super) fn close_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal.take().is_some() {
            self.modal_input_focused = false;
            window.blur(cx);
            self.reset_cursor_blink();
            cx.notify();
        }
    }

    fn handle_modal_input_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.modal_input_focused {
            return;
        }
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        let control = modifiers.control;
        let alt = modifiers.alt;

        let busy = matches!(
            self.modal.as_ref(),
            Some(ModalState::Prompt(PromptModal { busy: true, .. }))
                | Some(ModalState::AddToPlaylist(AddToPlaylistModal { busy: true, .. }))
                | Some(ModalState::PickSongs(PickSongsModal { busy: true, .. }))
        );
        if key == "escape" {
            if !busy {
                self.close_modal(window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if key == "enter" {
            if matches!(self.modal, Some(ModalState::Prompt(_))) && !busy {
                self.confirm_prompt(window, cx);
            }
            cx.stop_propagation();
            return;
        }

        let mut text_changed = false;
        let mut selection_changed = false;
        let mut handled = false;
        if let Some(input) = self.active_modal_input_mut() {
            match key {
                "backspace" => {
                    if !alt {
                        text_changed = input.delete_backward();
                        handled = true;
                    }
                }
                "delete" => {
                    if !alt {
                        text_changed = input.delete_forward();
                        handled = true;
                    }
                }
                "left" => {
                    if !alt {
                        selection_changed = input.move_left(modifiers.shift, control);
                        handled = true;
                    }
                }
                "right" => {
                    if !alt {
                        selection_changed = input.move_right(modifiers.shift, control);
                        handled = true;
                    }
                }
                "home" => {
                    selection_changed = input.move_home(modifiers.shift);
                    handled = true;
                }
                "end" => {
                    selection_changed = input.move_end(modifiers.shift);
                    handled = true;
                }
                _ if control && !alt => match key.to_ascii_lowercase().as_str() {
                    "a" => {
                        input.select_all();
                        selection_changed = true;
                        handled = true;
                    }
                    "c" => {
                        if let Some(text) = input.selected_text() {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                        }
                        handled = true;
                    }
                    "x" => {
                        if let Some(text) = input.cut_selection() {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                            text_changed = true;
                        }
                        handled = true;
                    }
                    "v" => {
                        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                            text_changed = input.paste_text(&text);
                        }
                        handled = true;
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        if text_changed {
            if let Some(ModalState::Prompt(prompt)) = self.modal.as_mut() {
                prompt.error = None;
            }
            self.reset_cursor_blink();
            window.notify_text_input_changed(&self.modal_input_focus);
        }
        if selection_changed {
            self.reset_cursor_blink();
            window.notify_text_selection_changed(&self.modal_input_focus);
        }
        if handled {
            cx.stop_propagation();
        }
        if text_changed || selection_changed {
            cx.notify();
        }
    }

    fn handle_modal_input_click(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_modal_input(window, cx);
        let saved_bounds = self.modal_input_bounds.borrow().clone();
        if let Some(input) = self.active_modal_input_mut() {
            if event.click_count >= 2 {
                input.select_all();
            } else if let Some(bounds) = saved_bounds {
                let scroll = modal_scroll_offset(&input.query, input.edit.cursor);
                let local_x = (event.position.x - bounds.origin.x).as_f32() + scroll;
                let char_index = char_index_at_x_plain(&input.query, local_x);
                input.set_cursor_from_click(char_index, event.modifiers.shift);
            }
        }
        window.notify_text_selection_changed(&self.modal_input_focus);
        cx.notify();
        cx.stop_propagation();
    }

    // ---------- 右键菜单 ----------

    pub(super) fn open_track_context_menu(
        &mut self,
        track_index: usize,
        indices: Vec<usize>,
        playlist_remove: Option<(String, usize)>,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self.tracks.get(track_index).is_none() {
            return;
        }
        self.context_menu = Some(ContextMenuState {
            track_index,
            position,
            indices,
            playlist_remove,
        });
        self.playlist_context_menu = None;
        self.playlist_sort_menu = None;
        cx.notify();
    }

    pub(super) fn open_playlist_context_menu(
        &mut self,
        playlist_id: &str,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if !self.playlists.iter().any(|playlist| playlist.id == playlist_id) {
            return;
        }
        self.playlist_context_menu = Some(PlaylistContextMenuState {
            playlist_id: playlist_id.to_string(),
            position,
        });
        self.context_menu = None;
        self.playlist_sort_menu = None;
        cx.notify();
    }

    pub(super) fn close_context_menu(&mut self, cx: &mut Context<Self>) {
        let changed = self.context_menu.take().is_some()
            || self.playlist_context_menu.take().is_some()
            || self.playlist_sort_menu.take().is_some();
        if changed {
            cx.notify();
        }
    }

    pub(super) fn close_context_menu_on_root_click(&mut self, cx: &mut Context<Self>) {
        self.close_context_menu(cx);
    }

    // ---------- 歌单排序方式（仅本地展示） ----------

    pub(super) fn playlist_sort_mode(&self, playlist_id: &str) -> PlaylistSortMode {
        self.config
            .playlist_sort_modes
            .get(playlist_id)
            .copied()
            .unwrap_or_default()
    }

    fn set_playlist_sort_mode(
        &mut self,
        playlist_id: &str,
        mode: PlaylistSortMode,
        cx: &mut Context<Self>,
    ) {
        let previous = self.playlist_sort_mode(playlist_id);
        if previous == mode {
            return;
        }
        if mode == PlaylistSortMode::Manual {
            self.config.playlist_sort_modes.remove(playlist_id);
        } else {
            self.config
                .playlist_sort_modes
                .insert(playlist_id.to_string(), mode);
        }
        if let Err(error) = self.config.save_to(&config::config_path()) {
            log::warn(format!("保存歌单排序方式失败：{error:#}"));
        }
        let name = self
            .playlists
            .iter()
            .find(|playlist| playlist.id == playlist_id)
            .map(|playlist| playlist.name.clone())
            .unwrap_or_else(|| playlist_id.to_string());
        log::info(format!("歌单展示排序：《{name}》→ {}", mode.label()));
        cx.notify();
    }

    pub(super) fn open_playlist_sort_menu(
        &mut self,
        playlist_id: &str,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(playlist) = self
            .playlists
            .iter()
            .find(|playlist| playlist.id == playlist_id)
        else {
            return;
        };
        if playlist.track_ids.len() < 2 {
            return;
        }
        if self.playlist_write_busy {
            self.show_toast(NoticeKind::Info, "歌单正在写入，请稍候再操作", cx);
            return;
        }
        if self.playlist_sort_draft.is_some() {
            self.show_toast(NoticeKind::Info, "歌单正在同步排序，请稍候再操作", cx);
            return;
        }
        self.playlist_sort_menu = Some(PlaylistSortMenuState {
            playlist_id: playlist_id.to_string(),
            position,
        });
        self.context_menu = None;
        self.playlist_context_menu = None;
        cx.notify();
    }

    fn handle_playlist_sort_menu_action(
        &mut self,
        action: PlaylistSortAction,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.playlist_sort_menu.take() else {
            return;
        };
        let playlist_id = state.playlist_id;
        let current_mode = self.playlist_sort_mode(&playlist_id);
        match action {
            PlaylistSortAction::Manual => {
                if current_mode != PlaylistSortMode::Manual {
                    self.set_playlist_sort_mode(&playlist_id, PlaylistSortMode::Manual, cx);
                    self.show_toast(
                        NoticeKind::Info,
                        "已恢复手动排序（自定义顺序未修改）",
                        cx,
                    );
                }
            }
            PlaylistSortAction::Drag => {
                if self.playlist_write_busy {
                    self.show_toast(NoticeKind::Info, "歌单正在写入，请稍候再操作", cx);
                    cx.notify();
                    return;
                }
                if self.playlist_sort_draft.is_some() {
                    self.show_toast(NoticeKind::Info, "歌单正在同步排序，请稍候再操作", cx);
                    cx.notify();
                    return;
                }
                if current_mode != PlaylistSortMode::Manual {
                    self.set_playlist_sort_mode(&playlist_id, PlaylistSortMode::Manual, cx);
                }
                self.enter_playlist_sort_mode(&playlist_id, cx);
            }
            action => {
                let Some(mode) = action.mode() else {
                    cx.notify();
                    return;
                };
                if current_mode != mode {
                    self.set_playlist_sort_mode(&playlist_id, mode, cx);
                    self.show_toast(
                        NoticeKind::Info,
                        format!("{}，自定义顺序未修改", mode.label()),
                        cx,
                    );
                }
            }
        }
        cx.notify();
    }

    fn playlist_context_items(&self, playlist_id: &str) -> Vec<PlaylistContextItem> {
        let Some(playlist) = self
            .playlists
            .iter()
            .find(|playlist| playlist.id == playlist_id)
        else {
            return Vec::new();
        };
        let mode = self.playlist_sort_mode(&playlist.id);
        let can_play = build_playlist_display_entries(&self.tracks, playlist, mode)
            .iter()
            .any(|entry| entry.track_index.is_some());
        let sort_active = self.has_active_sort_draft_for(&playlist.id);
        let write_blocked = self.playlist_write_busy || sort_active;
        let refresh_blocked = self.tracks_are_demo
            || self.navidrome_credentials().is_none()
            || self.detail_refresh_inflight.as_deref() == Some(playlist.id.as_str())
            || sort_active;
        vec![
            PlaylistContextItem {
                label: "打开歌单".into(),
                action: PlaylistContextAction::Open,
                enabled: true,
                danger: false,
            },
            PlaylistContextItem {
                label: "播放全部".into(),
                action: PlaylistContextAction::PlayAll,
                enabled: can_play,
                danger: false,
            },
            PlaylistContextItem {
                label: "加入队列".into(),
                action: PlaylistContextAction::AddToQueue,
                enabled: can_play,
                danger: false,
            },
            PlaylistContextItem {
                label: "重命名".into(),
                action: PlaylistContextAction::Rename,
                enabled: !write_blocked,
                danger: false,
            },
            PlaylistContextItem {
                label: "添加歌曲…".into(),
                action: PlaylistContextAction::AddSongs,
                enabled: !write_blocked,
                danger: false,
            },
            PlaylistContextItem {
                label: "刷新".into(),
                action: PlaylistContextAction::Refresh,
                enabled: !refresh_blocked,
                danger: false,
            },
            PlaylistContextItem {
                label: "删除歌单".into(),
                action: PlaylistContextAction::Delete,
                enabled: !write_blocked,
                danger: true,
            },
        ]
    }

    fn handle_playlist_context_action(
        &mut self,
        action: PlaylistContextAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.playlist_context_menu.take() else {
            return;
        };
        let playlist_id = state.playlist_id;
        let Some(playlist) = self
            .playlists
            .iter()
            .find(|playlist| playlist.id == playlist_id)
            .cloned()
        else {
            cx.notify();
            return;
        };
        match action {
            PlaylistContextAction::Open => {
                self.open_detail(DetailView::Playlist(playlist.id), NavView::Playlists, cx);
            }
            PlaylistContextAction::PlayAll => {
                let mode = self.playlist_sort_mode(&playlist.id);
                let indices: Vec<usize> =
                    build_playlist_display_entries(&self.tracks, &playlist, mode)
                        .into_iter()
                        .filter_map(|entry| entry.track_index)
                        .collect();
                if indices.is_empty() {
                    self.show_toast(NoticeKind::Info, "歌单里没有可播放的歌曲", cx);
                } else {
                    log::info(format!("播放歌单：《{}》（{} 首）", playlist.name, indices.len()));
                    let first = indices[0];
                    self.play_in_context(indices, first, cx);
                }
            }
            PlaylistContextAction::AddToQueue => {
                let mode = self.playlist_sort_mode(&playlist.id);
                let indices: Vec<usize> =
                    build_playlist_display_entries(&self.tracks, &playlist, mode)
                        .into_iter()
                        .filter_map(|entry| entry.track_index)
                        .collect();
                if indices.is_empty() {
                    self.show_toast(NoticeKind::Info, "歌单里没有可播放的歌曲", cx);
                } else {
                    let count = indices.len();
                    for index in indices {
                        self.queue.append(index);
                    }
                    self.save_queue();
                    log::info(format!(
                        "歌单加入队列：《{}》（{} 首，队列共 {} 首）",
                        playlist.name,
                        count,
                        self.queue.len()
                    ));
                    self.show_toast(
                        NoticeKind::Info,
                        format!("已加入队列：{} 首（队列共 {} 首）", count, self.queue.len()),
                        cx,
                    );
                }
            }
            PlaylistContextAction::Rename => {
                self.open_rename_playlist_prompt(&playlist.id, window, cx);
            }
            PlaylistContextAction::AddSongs => {
                self.open_pick_songs_modal(&playlist.id, window, cx);
            }
            PlaylistContextAction::Refresh => {
                self.manual_refresh_playlist(&playlist.id, cx);
            }
            PlaylistContextAction::Delete => {
                self.open_delete_playlist_confirm(&playlist.id, cx);
            }
        }
        cx.notify();
    }

    fn playlist_sort_menu_items(&self, playlist_id: &str) -> Vec<PlaylistSortMenuItem> {
        let Some(playlist) = self
            .playlists
            .iter()
            .find(|playlist| playlist.id == playlist_id)
        else {
            return Vec::new();
        };
        let mode = self.playlist_sort_mode(playlist_id);
        let can_drag = playlist.track_ids.len() >= 2
            && !self.playlist_write_busy
            && self.playlist_sort_draft.is_none();
        vec![
            PlaylistSortMenuItem {
                label: "手动排序".into(),
                action: PlaylistSortAction::Manual,
                active: mode == PlaylistSortMode::Manual,
                enabled: true,
            },
            PlaylistSortMenuItem {
                label: "拖动排序…".into(),
                action: PlaylistSortAction::Drag,
                active: false,
                enabled: can_drag,
            },
            PlaylistSortMenuItem {
                label: "按歌名排序".into(),
                action: PlaylistSortAction::Title,
                active: mode == PlaylistSortMode::Title,
                enabled: true,
            },
            PlaylistSortMenuItem {
                label: "按歌手排序".into(),
                action: PlaylistSortAction::Artist,
                active: mode == PlaylistSortMode::Artist,
                enabled: true,
            },
            PlaylistSortMenuItem {
                label: "按专辑排序".into(),
                action: PlaylistSortAction::Album,
                active: mode == PlaylistSortMode::Album,
                enabled: true,
            },
        ]
    }

    fn find_album_for_track(&self, track: &Track) -> Option<String> {
        if let Some(album_id) = track.album_id.as_deref() {
            if let Some(album) = self.albums.iter().find(|album| album.id == album_id) {
                return Some(album.id.clone());
            }
        }
        if !track.album.trim().is_empty() {
            if let Some(album) = self
                .albums
                .iter()
                .find(|album| album.name.eq_ignore_ascii_case(track.album.trim()))
            {
                return Some(album.id.clone());
            }
        }
        None
    }

    fn find_artist_for_track(&self, track: &Track) -> Option<String> {
        if let Some(artist_id) = track.artist_id.as_deref() {
            if let Some(artist) = self.artists.iter().find(|artist| artist.id == artist_id) {
                return Some(artist.id.clone());
            }
        }
        let name = track.artist.trim();
        if name.is_empty() {
            return None;
        }
        if let Some(artist) = self
            .artists
            .iter()
            .find(|artist| artist.name.eq_ignore_ascii_case(name))
        {
            return Some(artist.id.clone());
        }
        self.artists
            .iter()
            .find(|artist| artist.name.eq_ignore_ascii_case(&format!("name:{name}")))
            .map(|artist| artist.id.clone())
    }

    fn context_menu_items(&self, state: &ContextMenuState) -> Vec<ContextItem> {
        let Some(track) = self.tracks.get(state.track_index) else {
            return Vec::new();
        };
        let is_fav = self.favorites.contains(&track.id);
        let has_credentials = self.navidrome_credentials().is_some();
        let is_navidrome = track.source == SourceKind::Navidrome && !self.tracks_are_demo;
        let has_album = self.find_album_for_track(track).is_some();
        let has_artist = self.find_artist_for_track(track).is_some();
        let mut items = vec![
            ContextItem {
                label: "立即播放".into(),
                action: ContextAction::PlayNow,
                enabled: true,
                danger: false,
            },
            ContextItem {
                label: "下一首播放".into(),
                action: ContextAction::PlayNext,
                enabled: true,
                danger: false,
            },
            ContextItem {
                label: "加入队列".into(),
                action: ContextAction::AddToQueue,
                enabled: true,
                danger: false,
            },
            ContextItem {
                label: "随机播放当前列表".into(),
                action: ContextAction::ShuffleList,
                enabled: !state.indices.is_empty(),
                danger: false,
            },
        ];
        if let Some((_, _)) = &state.playlist_remove {
            items.push(ContextItem {
                label: "从歌单移除".into(),
                action: ContextAction::RemoveFromPlaylist(
                    state.playlist_remove.as_ref().unwrap().0.clone(),
                    state.playlist_remove.as_ref().unwrap().1,
                ),
                enabled: is_navidrome && has_credentials,
                danger: true,
            });
        }
        items.push(ContextItem {
            label: if is_fav {
                "取消收藏".into()
            } else {
                "收藏".into()
            },
            action: ContextAction::ToggleFavorite,
            enabled: is_navidrome,
            danger: false,
        });
        items.push(ContextItem {
            label: "加入歌单…".into(),
            action: ContextAction::AddToPlaylist,
            enabled: is_navidrome && has_credentials,
            danger: false,
        });
        if has_album {
            items.push(ContextItem {
                label: "查看专辑".into(),
                action: ContextAction::ViewAlbum,
                enabled: true,
                danger: false,
            });
        }
        if has_artist {
            items.push(ContextItem {
                label: "查看艺术家".into(),
                action: ContextAction::ViewArtist,
                enabled: true,
                danger: false,
            });
        }
        items.push(ContextItem {
            label: "下载".into(),
            action: ContextAction::Download,
            enabled: is_navidrome && has_credentials,
            danger: false,
        });
        items.push(ContextItem {
            label: "查看信息".into(),
            action: ContextAction::ShowInfo,
            enabled: true,
            danger: false,
        });
        items
    }

    fn handle_context_action(
        &mut self,
        action: ContextAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.context_menu.take() else {
            return;
        };
        match action {
            ContextAction::PlayNow => {
                self.play_in_context(state.indices, state.track_index, cx);
            }
            ContextAction::PlayNext => {
                self.play_next_at(state.track_index, cx);
            }
            ContextAction::AddToQueue => {
                self.add_to_queue_at(state.track_index, cx);
            }
            ContextAction::ShuffleList => {
                self.shuffle_play_context(state.indices, state.track_index, cx);
            }
            ContextAction::ToggleFavorite => {
                self.toggle_favorite_at(state.track_index, cx);
            }
            ContextAction::AddToPlaylist => {
                if let Some(track) = self.tracks.get(state.track_index).cloned() {
                    self.open_add_to_playlist(track, window, cx);
                }
            }
            ContextAction::ViewAlbum => {
                if let Some(track) = self.tracks.get(state.track_index).cloned() {
                    if let Some(album_id) = self.find_album_for_track(&track) {
                        self.open_detail(DetailView::Album(album_id), NavView::Albums, cx);
                    }
                }
            }
            ContextAction::ViewArtist => {
                if let Some(track) = self.tracks.get(state.track_index).cloned() {
                    if let Some(artist_id) = self.find_artist_for_track(&track) {
                        self.open_detail(DetailView::Artist(artist_id), NavView::Artists, cx);
                    }
                }
            }
            ContextAction::Download => {
                self.start_download_at(state.track_index, cx);
            }
            ContextAction::ShowInfo => {
                if let Some(track) = self.tracks.get(state.track_index).cloned() {
                    self.modal = Some(ModalState::TrackInfo(TrackInfoModal { track }));
                    self.modal_input_focused = false;
                }
            }
            ContextAction::RemoveFromPlaylist(playlist_id, position) => {
                if let Some(track) = self.tracks.get(state.track_index).cloned() {
                    self.request_remove_playlist_track(
                        playlist_id,
                        position,
                        track.title.clone(),
                        cx,
                    );
                }
            }
        }
        cx.notify();
    }

    // ---------- 队列快捷操作 ----------

    pub(super) fn play_next_at(&mut self, track_index: usize, cx: &mut Context<Self>) {
        let Some(track) = self.tracks.get(track_index).cloned() else {
            return;
        };
        if self.queue.position().is_some() && self.queue.current().is_some() {
            let insert_at = self.queue.insert_next(track_index);
            self.save_queue();
            log::info(format!(
                "设为下一首播放：{} - {}（队列第 {} 首）",
                track.artist,
                track.title,
                insert_at + 1
            ));
            self.show_toast(
                NoticeKind::Info,
                format!("已设为下一首播放：{}", track.title),
                cx,
            );
        } else {
            self.play_in_context(vec![track_index], track_index, cx);
            self.show_toast(
                NoticeKind::Info,
                format!("已设为下一首播放并开始播放：{}", track.title),
                cx,
            );
        }
        cx.notify();
    }

    pub(super) fn add_to_queue_at(&mut self, track_index: usize, cx: &mut Context<Self>) {
        let Some(track) = self.tracks.get(track_index).cloned() else {
            return;
        };
        let position = self.queue.append(track_index);
        self.save_queue();
        log::info(format!(
            "加入队列：{} - {}（位置 {}，共 {} 首）",
            track.artist,
            track.title,
            position + 1,
            self.queue.len()
        ));
        self.show_toast(
            NoticeKind::Info,
            format!("已加入队列：{}（队列共 {} 首）", track.title, self.queue.len()),
            cx,
        );
        cx.notify();
    }

    fn shuffle_play_context(&mut self, indices: Vec<usize>, target: usize, cx: &mut Context<Self>) {
        if indices.is_empty() || !indices.contains(&target) {
            return;
        }
        let repeat = self.queue.repeat_mode();
        self.queue = PlayQueue::from_list_clicked(indices.clone(), target, true, repeat);
        self.queue_clear_confirm = false;
        log::info(format!("随机播放当前列表：共 {} 首", indices.len()));
        self.play_queue_position(0, cx);
        self.show_toast(
            NoticeKind::Info,
            format!("随机播放当前列表：共 {} 首", indices.len()),
            cx,
        );
    }

    // ---------- 单曲下载 ----------

    pub(super) fn start_download_at(&mut self, track_index: usize, cx: &mut Context<Self>) {
        let Some(track) = self.tracks.get(track_index).cloned() else {
            return;
        };
        if track.source != SourceKind::Navidrome || self.tracks_are_demo {
            self.show_toast(NoticeKind::Info, "只能下载 Navidrome 曲库中的歌曲", cx);
            return;
        }
        let Some((server_url, username, password)) = self.navidrome_credentials() else {
            self.show_toast(NoticeKind::Error, "下载失败：缺少 Navidrome 连接信息或密码", cx);
            return;
        };
        if self.downloading_tracks.contains(&track.id) {
            self.show_toast(
                NoticeKind::Info,
                format!("正在下载中：《{}》", track.title),
                cx,
            );
            return;
        }
        let dir = config::resolve_download_dir(&self.config);
        self.downloading_tracks.insert(track.id.clone());
        log::info(format!(
            "开始下载：{} - {} → {}",
            track.artist,
            track.title,
            dir.display()
        ));
        self.show_toast(
            NoticeKind::Info,
            format!("开始下载：{}", track.title),
            cx,
        );
        let tx = self.worker_tx.clone();
        let track_id = track.id.clone();
        let title = track.title.clone();
        let artist = track.artist.clone();
        let spawn = std::thread::Builder::new()
            .name("music-download".into())
            .spawn(move || {
                let result = match NavidromeClient::new(&server_url, &username, &password) {
                    Ok(client) => download_track(&client, &track_id, &title, &artist, &dir),
                    Err(error) => Err(DownloadError::Failed(format!("下载失败：{}", error.message))),
                };
                let _ = tx.send(WorkerEvent::DownloadFinished {
                    track_id,
                    title,
                    result,
                });
            });
        if let Err(error) = spawn {
            self.downloading_tracks.remove(&track.id);
            log::warn(format!("启动下载线程失败：{error}"));
            self.show_toast(
                NoticeKind::Error,
                format!("下载失败：启动下载线程失败：{error}"),
                cx,
            );
        }
        cx.notify();
    }

    pub(super) fn handle_download_finished(
        &mut self,
        track_id: String,
        title: String,
        result: Result<std::path::PathBuf, DownloadError>,
        cx: &mut Context<Self>,
    ) {
        self.downloading_tracks.remove(&track_id);
        match result {
            Ok(path) => {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.display().to_string());
                log::info(format!("下载完成：{} → {}", title, path.display()));
                self.show_toast(NoticeKind::Success, format!("已下载：{title}（{name}）"), cx);
            }
            Err(DownloadError::AlreadyExists(name)) => {
                log::info(format!("下载跳过：文件已存在 {name}"));
                self.show_toast(NoticeKind::Info, format!("文件已存在，未覆盖：{name}"), cx);
            }
            Err(DownloadError::Failed(message)) => {
                log::warn(format!("下载失败（{}）：{}", title, message));
                self.show_toast(NoticeKind::Error, message, cx);
            }
        }
        cx.notify();
    }

    // ---------- 弹层打开 ----------

    pub(super) fn open_new_playlist_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.modal = Some(ModalState::Prompt(PromptModal {
            purpose: PromptPurpose::NewPlaylist,
            title: "新建歌单".into(),
            placeholder: "歌单名称".into(),
            input: SearchBox::new(),
            error: None,
            busy: false,
        }));
        self.context_menu = None;
        self.focus_modal_input(window, cx);
    }

    pub(super) fn open_rename_playlist_prompt(
        &mut self,
        playlist_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(playlist) = self
            .playlists
            .iter()
            .find(|playlist| playlist.id == playlist_id)
            .cloned()
        else {
            return;
        };
        if self.playlist_write_busy {
            return;
        }
        if self.block_if_playlist_sort_active(&playlist.id, cx) {
            return;
        }
        let mut input = SearchBox::new();
        input.set_query(playlist.name.clone());
        input.select_all();
        self.modal = Some(ModalState::Prompt(PromptModal {
            purpose: PromptPurpose::RenamePlaylist {
                playlist_id: playlist.id.clone(),
                original: playlist.name.clone(),
            },
            title: "重命名歌单".into(),
            placeholder: "歌单名称".into(),
            input,
            error: None,
            busy: false,
        }));
        self.context_menu = None;
        self.focus_modal_input(window, cx);
    }

    pub(super) fn open_delete_playlist_confirm(&mut self, playlist_id: &str, cx: &mut Context<Self>) {
        let Some(playlist) = self
            .playlists
            .iter()
            .find(|playlist| playlist.id == playlist_id)
            .cloned()
        else {
            return;
        };
        if self.playlist_write_busy {
            return;
        }
        if self.block_if_playlist_sort_active(&playlist.id, cx) {
            return;
        }
        self.modal = Some(ModalState::Choice(ChoiceModal {
            title: "删除歌单".into(),
            message: format!(
                "确定删除歌单《{}》？只删除歌单，不会删除曲库里的歌曲。",
                playlist.name
            ),
            choices: vec![
                ChoiceItem {
                    label: "取消".into(),
                    style: ChoiceStyle::Secondary,
                    action: ChoiceAction::Close,
                },
                ChoiceItem {
                    label: "删除歌单".into(),
                    style: ChoiceStyle::Danger,
                    action: ChoiceAction::DeletePlaylist {
                        playlist_id: playlist.id,
                        name: playlist.name,
                    },
                },
            ],
            busy: false,
        }));
        self.context_menu = None;
        self.modal_input_focused = false;
        cx.notify();
    }

    pub(super) fn open_save_queue_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.playlist_write_busy {
            return;
        }
        if self.queue.is_empty() {
            self.show_toast(NoticeKind::Info, "队列为空，无法另存为歌单", cx);
            return;
        }
        if self.tracks_are_demo {
            self.show_toast(NoticeKind::Info, "预览歌曲不支持保存为歌单", cx);
            return;
        }
        let mut ids = Vec::new();
        for &index in self.queue.items() {
            let Some(track) = self.tracks.get(index) else {
                continue;
            };
            if track.source != SourceKind::Navidrome {
                self.show_toast(NoticeKind::Info, "队列里含有非 Navidrome 曲目，无法保存", cx);
                return;
            }
            ids.push(track.id.clone());
        }
        if ids.is_empty() {
            self.show_toast(NoticeKind::Info, "队列里没有可保存的歌曲", cx);
            return;
        }
        let unique: Vec<String> = {
            let mut seen = HashSet::new();
            ids.iter()
                .filter(|id| seen.insert((*id).clone()))
                .cloned()
                .collect()
        };
        if unique.len() != ids.len() {
            let duplicate_count = ids.len() - unique.len();
            self.modal = Some(ModalState::Choice(ChoiceModal {
                title: "队列中含重复曲目".into(),
                message: format!(
                    "当前队列有 {} 首歌曲，其中 {} 首与其他曲目重复。要如何在歌单中保存？",
                    ids.len(),
                    duplicate_count
                ),
                choices: vec![
                    ChoiceItem {
                        label: "取消".into(),
                        style: ChoiceStyle::Secondary,
                        action: ChoiceAction::Close,
                    },
                    ChoiceItem {
                        label: "去重保存".into(),
                        style: ChoiceStyle::Secondary,
                        action: ChoiceAction::PromptSaveQueue {
                            track_ids: unique.clone(),
                        },
                    },
                    ChoiceItem {
                        label: "保留重复".into(),
                        style: ChoiceStyle::Primary,
                        action: ChoiceAction::PromptSaveQueue { track_ids: ids },
                    },
                ],
                busy: false,
            }));
            self.context_menu = None;
            self.modal_input_focused = false;
            cx.notify();
            return;
        }
        self.open_save_queue_name_prompt(ids, cx);
        self.focus_modal_input(window, cx);
    }

    fn open_save_queue_name_prompt(&mut self, track_ids: Vec<String>, cx: &mut Context<Self>) {
        self.modal = Some(ModalState::Prompt(PromptModal {
            purpose: PromptPurpose::SaveQueueAsPlaylist { track_ids },
            title: "队列另存为歌单".into(),
            placeholder: "新歌单名称".into(),
            input: SearchBox::new(),
            error: None,
            busy: false,
        }));
        self.context_menu = None;
        self.modal_input_focused = false;
        cx.notify();
        // 由调用方在窗口可用时调用 focus_modal_input；这里尝试使用当前窗口上下文不可用，
        // 因此实际焦点在 render 前通过快捷键/点击输入框即可获得。
    }

    pub(super) fn open_download_dir_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = config::resolve_download_dir(&self.config);
        let mut input = SearchBox::new();
        input.set_query(current.display().to_string());
        input.select_all();
        self.modal = Some(ModalState::Prompt(PromptModal {
            purpose: PromptPurpose::DownloadDir,
            title: "修改下载目录".into(),
            placeholder: "下载目录".into(),
            input,
            error: None,
            busy: false,
        }));
        self.context_menu = None;
        self.focus_modal_input(window, cx);
    }

    fn open_add_to_playlist(&mut self, track: Track, window: &mut Window, cx: &mut Context<Self>) {
        self.modal = Some(ModalState::AddToPlaylist(AddToPlaylistModal {
            track_id: track.id,
            track_title: track.title,
            search: SearchBox::new(),
            busy: false,
        }));
        self.context_menu = None;
        self.focus_modal_input(window, cx);
    }

    pub(super) fn open_pick_songs_modal(
        &mut self,
        playlist_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(playlist) = self
            .playlists
            .iter()
            .find(|playlist| playlist.id == playlist_id)
            .cloned()
        else {
            return;
        };
        if self.playlist_write_busy {
            return;
        }
        if self.block_if_playlist_sort_active(&playlist.id, cx) {
            return;
        }
        self.modal = Some(ModalState::PickSongs(PickSongsModal {
            playlist_id: playlist.id,
            playlist_name: playlist.name,
            search: SearchBox::new(),
            selected: Vec::new(),
            busy: false,
        }));
        self.context_menu = None;
        self.focus_modal_input(window, cx);
    }

    fn open_choice_modal(&mut self, modal: ChoiceModal, cx: &mut Context<Self>) {
        self.modal = Some(ModalState::Choice(modal));
        self.context_menu = None;
        self.modal_input_focused = false;
        cx.notify();
    }

    // ---------- 弹层提交动作 ----------

    fn confirm_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ModalState::Prompt(prompt)) = self.modal.as_ref() else {
            return;
        };
        if prompt.busy {
            return;
        }
        let purpose = prompt.purpose.clone();
        let text = prompt.input.query.trim().to_string();
        match &purpose {
            PromptPurpose::DownloadDir => {
                if text.is_empty() || !std::path::Path::new(&text).is_absolute() {
                    if let Some(ModalState::Prompt(prompt)) = self.modal.as_mut() {
                        prompt.error =
                            Some("请输入绝对路径，例如 D:\\Music\\Music One".into());
                    }
                    cx.notify();
                    return;
                }
                let default_dir = config::default_download_dir();
                let normalized = if std::path::Path::new(&text) == default_dir {
                    None
                } else {
                    Some(text.clone())
                };
                self.config.download_dir = normalized;
                if let Err(error) = self.config.save_to(&config::config_path()) {
                    log::warn(format!("保存下载目录配置失败：{error:#}"));
                    if let Some(ModalState::Prompt(prompt)) = self.modal.as_mut() {
                        prompt.error = Some(format!("保存配置失败：{error:#}"));
                    }
                    self.show_toast(NoticeKind::Error, "保存下载目录失败", cx);
                    cx.notify();
                    return;
                }
                log::info(format!(
                    "下载目录已更新：{}",
                    config::resolve_download_dir(&self.config).display()
                ));
                self.modal = None;
                self.modal_input_focused = false;
                window.blur(cx);
                self.show_toast(NoticeKind::Success, "下载目录已更新", cx);
                cx.notify();
                return;
            }
            _ => {}
        }

        if text.is_empty() {
            if let Some(ModalState::Prompt(prompt)) = self.modal.as_mut() {
                prompt.error = Some("歌单名称不能为空".into());
            }
            cx.notify();
            return;
        }
        if text.chars().count() > 60 {
            if let Some(ModalState::Prompt(prompt)) = self.modal.as_mut() {
                prompt.error = Some("歌单名称最多 60 个字".into());
            }
            cx.notify();
            return;
        }
        if let PromptPurpose::RenamePlaylist { original, .. } = &purpose {
            if text == *original {
                self.modal = None;
                self.modal_input_focused = false;
                window.blur(cx);
                cx.notify();
                return;
            }
        }

        let op = match purpose {
            PromptPurpose::NewPlaylist => PlaylistOp::Create {
                name: text.clone(),
                song_ids: Vec::new(),
                open_detail: true,
                success_text: format!("歌单已创建：《{text}》"),
            },
            PromptPurpose::RenamePlaylist { playlist_id, .. } => PlaylistOp::Rename {
                playlist_id,
                name: text.clone(),
            },
            PromptPurpose::SaveQueueAsPlaylist { track_ids } => {
                let count = track_ids.len();
                PlaylistOp::Create {
                    name: text.clone(),
                    song_ids: track_ids,
                    open_detail: false,
                    success_text: format!("已保存为歌单：《{text}》（{count} 首）"),
                }
            }
            PromptPurpose::NewPlaylistAndAdd { track_id } => PlaylistOp::Create {
                name: text.clone(),
                song_ids: vec![track_id],
                open_detail: false,
                success_text: format!("已创建歌单并加入：《{text}》"),
            },
            PromptPurpose::DownloadDir => unreachable!(),
        };
        if self.playlist_write_busy {
            return;
        }
        if let PlaylistOp::Rename { playlist_id, .. } = &op {
            let playlist_id = playlist_id.clone();
            if self.block_if_playlist_sort_active(&playlist_id, cx) {
                return;
            }
        }
        if let Some(ModalState::Prompt(prompt)) = self.modal.as_mut() {
            prompt.busy = true;
            prompt.error = None;
        }
        if self.spawn_playlist_op(op, cx) {
            self.playlist_write_busy = true;
        } else if let Some(ModalState::Prompt(prompt)) = self.modal.as_mut() {
            prompt.busy = false;
            prompt.error = Some("无法启动请求，请检查连接信息".into());
        }
        cx.notify();
    }

    fn handle_choice(&mut self, choice: ChoiceItem, window: &mut Window, cx: &mut Context<Self>) {
        match choice.action {
            ChoiceAction::Close => {
                self.close_modal(window, cx);
            }
            ChoiceAction::ForceQuit => {
                self.modal = None;
                self.modal_input_focused = false;
                self.playlist_sort_draft = None;
                self.playlist_drag = None;
                log::info("用户确认放弃未同步的歌单排序并退出");
                self.save_queue();
                cx.quit();
            }
            ChoiceAction::DeletePlaylist { playlist_id, name } => {
                if self.playlist_write_busy {
                    return;
                }
                let op = PlaylistOp::Delete {
                    playlist_id,
                    name: name.clone(),
                };
                self.modal = None;
                self.modal_input_focused = false;
                if self.spawn_playlist_op(op, cx) {
                    self.playlist_write_busy = true;
                }
                cx.notify();
            }
            ChoiceAction::AddTrackAnyway {
                playlist_id,
                track_id,
                track_title,
                playlist_name,
            } => {
                if self.playlist_write_busy {
                    return;
                }
                let op = PlaylistOp::AddSongs {
                    playlist_id,
                    playlist_name: playlist_name.clone(),
                    song_ids: vec![track_id],
                    success_text: format!("已加入歌单：《{playlist_name}》"),
                };
                let _ = track_title;
                self.modal = None;
                self.modal_input_focused = false;
                if self.spawn_playlist_op(op, cx) {
                    self.playlist_write_busy = true;
                }
                cx.notify();
            }
            ChoiceAction::AddPicked {
                playlist_id,
                playlist_name,
                track_ids,
            } => {
                if self.playlist_write_busy {
                    return;
                }
                if track_ids.is_empty() {
                    self.close_modal(window, cx);
                    self.show_toast(NoticeKind::Info, "所选歌曲均已在歌单中", cx);
                    return;
                }
                let count = track_ids.len();
                let op = PlaylistOp::AddSongs {
                    playlist_id,
                    playlist_name: playlist_name.clone(),
                    song_ids: track_ids,
                    success_text: format!("已添加 {count} 首歌曲到歌单：《{playlist_name}》"),
                };
                self.modal = None;
                self.modal_input_focused = false;
                if self.spawn_playlist_op(op, cx) {
                    self.playlist_write_busy = true;
                }
                cx.notify();
            }
            ChoiceAction::PromptSaveQueue { track_ids } => {
                self.open_save_queue_name_prompt(track_ids, cx);
                // 窗口已存在，直接聚焦输入框。
                self.focus_modal_input(window, cx);
            }
            ChoiceAction::RetryPlaylistSortAndFinish => {
                self.close_modal(window, cx);
                if let Some(draft) = self.playlist_sort_draft.as_mut() {
                    draft.exit_after_sync = true;
                }
                self.retry_playlist_sort_save(cx);
            }
            ChoiceAction::RollbackPlaylistSortAndFinish => {
                self.close_modal(window, cx);
                let can_rollback = self
                    .playlist_sort_draft
                    .as_ref()
                    .is_some_and(|draft| draft.inflight_rev.is_none());
                if can_rollback {
                    self.rollback_playlist_sort(cx);
                    self.finish_playlist_sort_mode(cx);
                    self.show_toast(
                        NoticeKind::Info,
                        "已放弃本次排序修改，恢复为上次同步的顺序",
                        cx,
                    );
                }
            }
        }
    }

    fn add_track_to_playlist_click(
        &mut self,
        playlist_id: &str,
        track_id: &str,
        track_title: &str,
        cx: &mut Context<Self>,
    ) {
        if self.playlist_write_busy {
            return;
        }
        if self.block_if_playlist_sort_active(playlist_id, cx) {
            return;
        }
        let Some(playlist) = self
            .playlists
            .iter()
            .find(|playlist| playlist.id == playlist_id)
            .cloned()
        else {
            self.show_toast(NoticeKind::Error, "歌单不存在，可能已在其他设备删除", cx);
            return;
        };
        if playlist.track_ids.iter().any(|id| id == track_id) {
            self.open_choice_modal(
                ChoiceModal {
                    title: "重复曲目".into(),
                    message: format!(
                        "《{}》里已有《{}》，仍要重复添加吗？",
                        playlist.name, track_title
                    ),
                    choices: vec![
                        ChoiceItem {
                            label: "取消".into(),
                            style: ChoiceStyle::Secondary,
                            action: ChoiceAction::Close,
                        },
                        ChoiceItem {
                            label: "仍要添加".into(),
                            style: ChoiceStyle::Primary,
                            action: ChoiceAction::AddTrackAnyway {
                                playlist_id: playlist.id.clone(),
                                track_id: track_id.to_string(),
                                track_title: track_title.to_string(),
                                playlist_name: playlist.name.clone(),
                            },
                        },
                    ],
                    busy: false,
                },
                cx,
            );
            return;
        }
        if let Some(ModalState::AddToPlaylist(modal)) = self.modal.as_mut() {
            modal.busy = true;
        }
        let op = PlaylistOp::AddSongs {
            playlist_id: playlist.id.clone(),
            playlist_name: playlist.name.clone(),
            song_ids: vec![track_id.to_string()],
            success_text: format!("已加入歌单：《{}》", playlist.name),
        };
        if self.spawn_playlist_op(op, cx) {
            self.playlist_write_busy = true;
        } else if let Some(ModalState::AddToPlaylist(modal)) = self.modal.as_mut() {
            modal.busy = false;
        }
        cx.notify();
    }

    fn submit_picked_songs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ModalState::PickSongs(modal)) = self.modal.as_ref() else {
            return;
        };
        if modal.busy || modal.selected.is_empty() {
            return;
        }
        let playlist_id = modal.playlist_id.clone();
        let selected = modal.selected.clone();
        if self.block_if_playlist_sort_active(&playlist_id, cx) {
            return;
        }
        let Some(playlist) = self
            .playlists
            .iter()
            .find(|playlist| playlist.id == playlist_id)
            .cloned()
        else {
            self.show_toast(NoticeKind::Error, "歌单不存在，可能已在其他设备删除", cx);
            return;
        };
        let duplicates = selected
            .iter()
            .filter(|id| playlist.track_ids.iter().any(|existing| existing == *id))
            .count();
        if duplicates > 0 {
            let unique: Vec<String> = selected
                .iter()
                .filter(|id| !playlist.track_ids.iter().any(|existing| existing == *id))
                .cloned()
                .collect();
            self.modal = None;
            self.modal_input_focused = false;
            window.blur(cx);
            self.open_choice_modal(
                ChoiceModal {
                    title: "部分歌曲已在歌单中".into(),
                    message: format!(
                        "所选 {} 首歌曲中有 {} 首已在《{}》中，是否仍要添加？",
                        selected.len(),
                        duplicates,
                        playlist.name
                    ),
                    choices: vec![
                        ChoiceItem {
                            label: "取消".into(),
                            style: ChoiceStyle::Secondary,
                            action: ChoiceAction::Close,
                        },
                        ChoiceItem {
                            label: "仅添加未重复的".into(),
                            style: ChoiceStyle::Secondary,
                            action: ChoiceAction::AddPicked {
                                playlist_id: playlist.id.clone(),
                                playlist_name: playlist.name.clone(),
                                track_ids: unique,
                            },
                        },
                        ChoiceItem {
                            label: "全部添加".into(),
                            style: ChoiceStyle::Primary,
                            action: ChoiceAction::AddPicked {
                                playlist_id: playlist.id.clone(),
                                playlist_name: playlist.name.clone(),
                                track_ids: selected,
                            },
                        },
                    ],
                    busy: false,
                },
                cx,
            );
            return;
        }
        if let Some(ModalState::PickSongs(modal)) = self.modal.as_mut() {
            modal.busy = true;
        }
        let count = selected.len();
        let op = PlaylistOp::AddSongs {
            playlist_id: playlist.id.clone(),
            playlist_name: playlist.name.clone(),
            song_ids: selected,
            success_text: format!("已添加 {count} 首歌曲到歌单：《{}》", playlist.name),
        };
        if self.spawn_playlist_op(op, cx) {
            self.playlist_write_busy = true;
        } else if let Some(ModalState::PickSongs(modal)) = self.modal.as_mut() {
            modal.busy = false;
        }
        cx.notify();
    }

    // ---------- 歌单写操作与后台任务 ----------

    pub(super) fn spawn_playlist_op(&mut self, op: PlaylistOp, cx: &mut Context<Self>) -> bool {
        if let Some(playlist_id) = op.sort_draft_conflict_playlist_id().map(str::to_string) {
            if self.block_if_playlist_sort_active(&playlist_id, cx) {
                return false;
            }
        }
        let Some((server_url, username, password)) = self.navidrome_credentials() else {
            self.show_toast(
                NoticeKind::Error,
                "操作失败：缺少 Navidrome 连接信息或密码",
                cx,
            );
            return false;
        };
        let tx = self.worker_tx.clone();
        let thread_op = op.clone();
        let spawn = std::thread::Builder::new()
            .name("navidrome-playlist".into())
            .spawn(move || {
                let result = (|| -> Result<PlaylistOpResult, String> {
                    let client = NavidromeClient::new(&server_url, &username, &password)
                        .map_err(|error| error.to_string())?;
                    match &thread_op {
                        PlaylistOp::Create { name, song_ids, .. } => client
                            .create_playlist(name, song_ids)
                            .map(PlaylistOpResult::Created)
                            .map_err(|error| error.to_string()),
                        PlaylistOp::Rename { playlist_id, name } => client
                            .rename_playlist(playlist_id, name)
                            .map(PlaylistOpResult::Updated)
                            .map_err(|error| error.to_string()),
                        PlaylistOp::Delete { playlist_id, name } => client
                            .delete_playlist(playlist_id)
                            .map(|_| PlaylistOpResult::Deleted {
                                playlist_id: playlist_id.clone(),
                                name: name.clone(),
                            })
                            .map_err(|error| error.to_string()),
                        PlaylistOp::AddSongs {
                            playlist_id,
                            song_ids,
                            ..
                        } => client
                            .add_songs_to_playlist(playlist_id, song_ids)
                            .map(PlaylistOpResult::Updated)
                            .map_err(|error| error.to_string()),
                        PlaylistOp::RemoveAt {
                            playlist_id,
                            position,
                            ..
                        } => client
                            .remove_song_at(playlist_id, *position)
                            .map(PlaylistOpResult::Updated)
                            .map_err(|error| error.to_string()),
                        PlaylistOp::Reorder {
                            playlist_id,
                            song_ids,
                            ..
                        } => client
                            .replace_playlist_tracks(playlist_id, song_ids)
                            .map(PlaylistOpResult::Updated)
                            .map_err(|error| error.to_string()),
                        PlaylistOp::RefreshList { .. } => client
                            .get_playlists()
                            .map(PlaylistOpResult::PlaylistList)
                            .map_err(|error| error.to_string()),
                        PlaylistOp::RefreshPlaylist { playlist_id, .. } => client
                            .get_playlist_detail(playlist_id)
                            .map(PlaylistOpResult::PlaylistDetail)
                            .map_err(|error| error.to_string()),
                    }
                })();
                let _ = tx.send(WorkerEvent::PlaylistOpFinished { op, result });
            });
        if let Err(error) = spawn {
            log::warn(format!("启动歌单后台任务失败：{error}"));
            self.show_toast(
                NoticeKind::Error,
                format!("操作失败：启动后台任务失败：{error}"),
                cx,
            );
            return false;
        }
        true
    }

    pub(super) fn request_remove_playlist_track(
        &mut self,
        playlist_id: String,
        position: usize,
        track_title: String,
        cx: &mut Context<Self>,
    ) {
        if self.playlist_write_busy {
            return;
        }
        if self.block_if_playlist_sort_active(&playlist_id, cx) {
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
        if position >= playlist.track_ids.len() {
            return;
        }
        let op = PlaylistOp::RemoveAt {
            playlist_id: playlist.id.clone(),
            playlist_name: playlist.name.clone(),
            position,
            track_title: track_title.clone(),
        };
        if self.spawn_playlist_op(op, cx) {
            self.playlist_write_busy = true;
            log::info(format!(
                "从歌单《{}》移除第 {} 首：{}",
                playlist.name,
                position + 1,
                track_title
            ));
        }
        cx.notify();
    }

    // ---------- 歌单排序编辑态 ----------

    pub(super) fn is_playlist_detail_open(&self, playlist_id: &str) -> bool {
        self.active_view == NavView::Playlists
            && matches!(&self.detail, Some(DetailView::Playlist(id)) if id == playlist_id)
    }

    pub(super) fn has_active_sort_draft_for(&self, playlist_id: &str) -> bool {
        self.playlist_sort_draft
            .as_ref()
            .is_some_and(|draft| draft.playlist_id == playlist_id)
    }

    /// 排序草稿仍在同步/重试时，阻止对同一歌单做其它写操作，避免旧快照覆盖新改动。
    fn block_if_playlist_sort_active(&mut self, playlist_id: &str, cx: &mut Context<Self>) -> bool {
        if self.has_active_sort_draft_for(playlist_id) {
            self.show_toast(
                NoticeKind::Info,
                "该歌单正在同步排序，请稍候再操作",
                cx,
            );
            return true;
        }
        false
    }

    /// 存在尚未同步的排序改动时，返回对应歌单名称；否则返回 None。
    pub(super) fn unsynced_sort_playlist_name(&self) -> Option<String> {
        let draft = self.playlist_sort_draft.as_ref()?;
        if !draft.has_unsynced_changes() {
            return None;
        }
        Some(
            self.playlists
                .iter()
                .find(|playlist| playlist.id == draft.playlist_id)
                .map(|playlist| playlist.name.clone())
                .unwrap_or_else(|| "当前歌单".into()),
        )
    }

    /// 关闭窗口/退出时检测到未同步排序，弹确认框避免静默丢失。
    pub(super) fn open_unsynced_sort_close_confirm(
        &mut self,
        playlist_name: String,
        cx: &mut Context<Self>,
    ) {
        self.modal = Some(ModalState::Choice(ChoiceModal {
            title: "排序尚未同步".into(),
            message: format!(
                "歌单《{playlist_name}》的排序还没有同步到服务器。现在退出将放弃本次排序修改。"
            ),
            choices: vec![
                ChoiceItem {
                    label: "返回".into(),
                    style: ChoiceStyle::Secondary,
                    action: ChoiceAction::Close,
                },
                ChoiceItem {
                    label: "放弃修改并退出".into(),
                    style: ChoiceStyle::Danger,
                    action: ChoiceAction::ForceQuit,
                },
            ],
            busy: false,
        }));
        self.modal_input_focused = false;
        cx.notify();
    }

    pub(super) fn enter_playlist_sort_mode(&mut self, playlist_id: &str, cx: &mut Context<Self>) {
        if self.playlist_write_busy {
            return;
        }
        if let Some(existing) = &self.playlist_sort_draft {
            if existing.playlist_id != playlist_id {
                self.show_toast(NoticeKind::Info, "上一个歌单正在同步排序，请稍候", cx);
            }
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
            self.show_toast(NoticeKind::Info, "歌单至少要有 2 首歌才能排序", cx);
            return;
        }
        self.playlist_sort_draft = Some(PlaylistSortDraft::new(playlist.id, playlist.track_ids));
        self.playlist_drag = None;
        self.context_menu = None;
        log::info("进入歌单排序编辑态");
        cx.notify();
    }

    /// 拖动落位后调用：本地顺序立即生效，稍后自动同步到后端。
    pub(super) fn mark_playlist_sort_changed(&mut self, cx: &mut Context<Self>) {
        let Some((playlist_id, ids, seq)) = ({
            let Some(draft) = self.playlist_sort_draft.as_mut() else {
                return;
            };
            let ids = draft.ids.clone();
            let seq = draft.mark_changed(ids);
            Some((draft.playlist_id.clone(), draft.ids.clone(), seq))
        }) else {
            return;
        };
        if let Some(playlist) = self.playlists.iter_mut().find(|p| p.id == playlist_id) {
            playlist.track_ids = ids;
        }
        log::info("歌单排序已调整，准备自动同步");
        self.schedule_playlist_sort_flush(playlist_id, seq, 350, cx);
        cx.notify();
    }

    fn schedule_playlist_sort_flush(
        &mut self,
        playlist_id: String,
        seq: u64,
        delay_ms: u64,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(delay_ms))
                .await;
            let _ = this.update(cx, |app, cx| {
                let should_flush = app.playlist_sort_draft.as_ref().is_some_and(|draft| {
                    draft.playlist_id == playlist_id
                        && draft.schedule_seq == seq
                        && draft.inflight_rev.is_none()
                        && draft.sync == PlaylistSortSyncState::Pending
                });
                if should_flush {
                    app.start_playlist_sort_save(cx);
                }
            });
        })
        .detach();
    }

    fn start_playlist_sort_save(&mut self, cx: &mut Context<Self>) {
        let Some((playlist_id, rev, ids, needs_sync)) = self.playlist_sort_draft.as_ref().map(|draft| {
            (
                draft.playlist_id.clone(),
                draft.rev,
                draft.ids.clone(),
                draft.ids != draft.confirmed_ids,
            )
        }) else {
            return;
        };
        if self
            .playlist_sort_draft
            .as_ref()
            .is_some_and(|draft| draft.inflight_rev.is_some())
        {
            return;
        }
        if !needs_sync {
            if let Some(draft) = self.playlist_sort_draft.as_mut() {
                draft.confirmed_rev = draft.rev;
                draft.ids = draft.confirmed_ids.clone();
                draft.sync = PlaylistSortSyncState::Synced;
            }
            self.maybe_finish_playlist_sort_after_sync(cx);
            cx.notify();
            return;
        }
        let Some(playlist) = self
            .playlists
            .iter()
            .find(|playlist| playlist.id == playlist_id)
            .cloned()
        else {
            self.playlist_sort_draft = None;
            cx.notify();
            return;
        };
        if self.playlist_write_busy {
            let seq = if let Some(draft) = self.playlist_sort_draft.as_mut() {
                draft.schedule_seq = draft.schedule_seq.wrapping_add(1);
                draft.schedule_seq
            } else {
                return;
            };
            self.schedule_playlist_sort_flush(playlist_id, seq, 160, cx);
            return;
        }
        let op = PlaylistOp::Reorder {
            playlist_id: playlist_id.clone(),
            playlist_name: playlist.name.clone(),
            song_ids: ids,
            rev,
        };
        if let Some(draft) = self.playlist_sort_draft.as_mut() {
            draft.sync = PlaylistSortSyncState::Saving;
            draft.inflight_rev = Some(rev);
        }
        if self.spawn_playlist_op(op, cx) {
            self.playlist_write_busy = true;
            log::info(format!("自动保存歌单排序：《{}》", playlist.name));
        } else if let Some(draft) = self.playlist_sort_draft.as_mut() {
            draft.inflight_rev = None;
            draft.sync = PlaylistSortSyncState::Failed("无法启动保存任务".into());
            draft.exit_after_sync = false;
        }
        cx.notify();
    }

    pub(super) fn retry_playlist_sort_save(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.playlist_sort_draft.as_mut() else {
            return;
        };
        if draft.inflight_rev.is_some() {
            return;
        }
        draft.sync = PlaylistSortSyncState::Pending;
        draft.retry_left = 1;
        draft.schedule_seq = draft.schedule_seq.wrapping_add(1);
        self.start_playlist_sort_save(cx);
    }

    pub(super) fn rollback_playlist_sort(&mut self, cx: &mut Context<Self>) {
        let Some((playlist_id, ids)) = ({
            let Some(draft) = self.playlist_sort_draft.as_mut() else {
                return;
            };
            if draft.inflight_rev.is_some() {
                return;
            }
            let ids = draft.rollback_to_confirmed();
            Some((draft.playlist_id.clone(), ids))
        }) else {
            return;
        };
        if let Some(playlist) = self.playlists.iter_mut().find(|p| p.id == playlist_id) {
            playlist.track_ids = ids;
        }
        log::info("歌单排序同步失败，已还原到上次同步顺序");
        cx.notify();
    }

    /// 点击「完成」或按 Esc：已同步时直接退出；仍有保存任务时等同步完成再退出；
    /// 已失败时打开确认弹窗，由用户选择重试保存或放弃修改还原，不再暗中重试。
    pub(super) fn finish_playlist_sort_mode(&mut self, cx: &mut Context<Self>) {
        if self.playlist_drag.is_some() {
            self.cancel_playlist_drag_restore(cx);
        }
        let Some((state, inflight, playlist_id)) = self
            .playlist_sort_draft
            .as_ref()
            .map(|draft| {
                (
                    draft.sync.clone(),
                    draft.inflight_rev.is_some(),
                    draft.playlist_id.clone(),
                )
            })
        else {
            return;
        };
        match state {
            PlaylistSortSyncState::Synced => {
                self.playlist_sort_draft = None;
                self.playlist_drag = None;
                log::info("完成歌单排序");
                cx.notify();
            }
            PlaylistSortSyncState::Pending | PlaylistSortSyncState::Saving => {
                if let Some(draft) = self.playlist_sort_draft.as_mut() {
                    draft.exit_after_sync = true;
                }
                if !inflight {
                    self.start_playlist_sort_save(cx);
                }
                log::info("完成歌单排序：等待自动同步完成");
                cx.notify();
            }
            PlaylistSortSyncState::Failed(_) => {
                self.open_playlist_sort_unsaved_modal(&playlist_id, cx);
            }
        }
    }

    fn open_playlist_sort_unsaved_modal(&mut self, playlist_id: &str, cx: &mut Context<Self>) {
        let name = self
            .playlists
            .iter()
            .find(|playlist| playlist.id == playlist_id)
            .map(|playlist| playlist.name.clone())
            .unwrap_or_else(|| "当前歌单".to_string());
        self.open_choice_modal(
            ChoiceModal {
                title: "排序尚未保存".into(),
                message: format!(
                    "歌单《{name}》的排序还没有同步到服务器。可以重试保存，或放弃本次修改并还原到上次已同步的顺序。"
                ),
                choices: vec![
                    ChoiceItem {
                        label: "继续编辑".into(),
                        style: ChoiceStyle::Secondary,
                        action: ChoiceAction::Close,
                    },
                    ChoiceItem {
                        label: "还原并退出".into(),
                        style: ChoiceStyle::Danger,
                        action: ChoiceAction::RollbackPlaylistSortAndFinish,
                    },
                    ChoiceItem {
                        label: "重试保存".into(),
                        style: ChoiceStyle::Primary,
                        action: ChoiceAction::RetryPlaylistSortAndFinish,
                    },
                ],
                busy: false,
            },
            cx,
        );
    }

    /// 切换页面或离开歌单详情时调用：不丢失尚未同步的顺序，转入后台同步并在完成后清理草稿。
    pub(super) fn leave_playlist_sort_on_navigation(&mut self, cx: &mut Context<Self>) {
        if self.playlist_sort_draft.is_none() {
            return;
        }
        if self.playlist_drag.is_some() {
            self.cancel_playlist_drag_restore(cx);
        }
        let Some((clean, inflight)) = self.playlist_sort_draft.as_ref().map(|draft| {
            (
                draft.sync == PlaylistSortSyncState::Synced
                    || draft.ids == draft.confirmed_ids,
                draft.inflight_rev.is_some(),
            )
        }) else {
            return;
        };
        if clean && !inflight {
            self.playlist_sort_draft = None;
            return;
        }
        if let Some(draft) = self.playlist_sort_draft.as_mut() {
            draft.exit_after_sync = true;
            if !inflight {
                draft.sync = PlaylistSortSyncState::Pending;
                draft.retry_left = 1;
                draft.schedule_seq = draft.schedule_seq.wrapping_add(1);
            }
        }
        if !inflight {
            self.start_playlist_sort_save(cx);
        }
    }

    fn maybe_finish_playlist_sort_after_sync(&mut self, cx: &mut Context<Self>) {
        let should_clear = self.playlist_sort_draft.as_ref().is_some_and(|draft| {
            draft.sync == PlaylistSortSyncState::Synced
                && (draft.exit_after_sync || !self.is_playlist_detail_open(&draft.playlist_id))
        });
        if should_clear {
            self.playlist_sort_draft = None;
            self.playlist_drag = None;
            log::info("歌单排序已同步，退出排序编辑态");
            cx.notify();
        }
    }

    fn handle_playlist_sort_finished(
        &mut self,
        playlist_id: String,
        playlist_name: String,
        rev: u64,
        result: Result<PlaylistOpResult, String>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(PlaylistOpResult::Updated(detail)) if detail.id == playlist_id => {
                let server_ids = detail.track_ids.clone();
                let optimistic_ids = self
                    .playlist_sort_draft
                    .as_ref()
                    .filter(|draft| draft.playlist_id == playlist_id && draft.rev > rev)
                    .map(|draft| draft.ids.clone());
                self.apply_playlist_detail(detail, cx);
                if let Some(ids) = optimistic_ids {
                    if let Some(playlist) = self.playlists.iter_mut().find(|p| p.id == playlist_id) {
                        playlist.track_ids = ids;
                    }
                }
                if !self
                    .playlist_sort_draft
                    .as_ref()
                    .is_some_and(|draft| draft.playlist_id == playlist_id)
                {
                    log::info(format!("歌单排序已自动同步：《{}》", playlist_name));
                    return;
                }
                let needs_more = self
                    .playlist_sort_draft
                    .as_mut()
                    .map(|draft| draft.record_save_success(server_ids, rev))
                    .unwrap_or(false);
                if needs_more {
                    log::info(format!(
                        "歌单排序已同步一版，继续保存最新顺序：《{}》",
                        playlist_name
                    ));
                    self.start_playlist_sort_save(cx);
                } else {
                    log::info(format!("歌单排序已自动同步：《{}》", playlist_name));
                    self.maybe_finish_playlist_sort_after_sync(cx);
                }
            }
            Ok(_) => self.handle_playlist_sort_failure(
                playlist_id,
                playlist_name,
                "服务器返回了意外的结果".into(),
                cx,
            ),
            Err(message) => {
                self.handle_playlist_sort_failure(playlist_id, playlist_name, message, cx)
            }
        }
    }

    fn handle_playlist_sort_failure(
        &mut self,
        playlist_id: String,
        playlist_name: String,
        message: String,
        cx: &mut Context<Self>,
    ) {
        if !self
            .playlist_sort_draft
            .as_ref()
            .is_some_and(|draft| draft.playlist_id == playlist_id)
        {
            log::warn(format!("歌单排序同步失败：《{}》：{}", playlist_name, message));
            self.show_toast(NoticeKind::Error, format!("歌单排序同步失败：{message}"), cx);
            return;
        }
        let is_current = self.is_playlist_detail_open(&playlist_id);
        let retry = self
            .playlist_sort_draft
            .as_mut()
            .map(|draft| draft.record_save_failure(message.clone()))
            .unwrap_or(false);
        if retry {
            let seq = self
                .playlist_sort_draft
                .as_ref()
                .map(|draft| draft.schedule_seq)
                .unwrap_or(0);
            log::warn(format!(
                "歌单排序自动保存失败，将重试一次：《{}》：{}",
                playlist_name, message
            ));
            self.schedule_playlist_sort_flush(playlist_id, seq, 1000, cx);
        } else {
            log::warn(format!(
                "歌单排序自动保存失败：《{}》：{}",
                playlist_name, message
            ));
            if is_current {
                self.show_toast(NoticeKind::Error, format!("歌单排序同步失败：{message}"), cx);
            } else {
                let confirmed = self
                    .playlist_sort_draft
                    .as_ref()
                    .filter(|draft| draft.playlist_id == playlist_id)
                    .map(|draft| draft.confirmed_ids.clone());
                if let Some(ids) = confirmed {
                    if let Some(playlist) = self.playlists.iter_mut().find(|p| p.id == playlist_id) {
                        playlist.track_ids = ids.clone();
                    }
                    if let Ok(cache) = LibraryCache::open(&config::library_db_path()) {
                        let playlist = Playlist {
                            id: playlist_id.clone(),
                            name: playlist_name.clone(),
                            song_count: ids.len() as u32,
                            source: SourceKind::Navidrome,
                            track_ids: ids,
                        };
                        if let Err(error) = cache.save_playlist(&playlist) {
                            log::warn(format!("回滚歌单缓存失败：{error:#}"));
                        }
                    }
                }
                self.playlist_sort_draft = None;
                self.playlist_drag = None;
                self.show_toast(
                    NoticeKind::Error,
                    format!("歌单排序同步失败，已还原：{message}"),
                    cx,
                );
            }
        }
        cx.notify();
    }

    // ---------- 歌单刷新 ----------

    pub(super) fn refresh_playlists_for_current_page(&mut self, cx: &mut Context<Self>) {
        if self.active_view != NavView::Playlists {
            return;
        }
        match self.detail.clone() {
            Some(DetailView::Playlist(id)) => self.auto_refresh_playlist(&id, cx),
            _ => self.auto_refresh_playlists(cx),
        }
    }

    pub(super) fn auto_refresh_playlists(&mut self, cx: &mut Context<Self>) {
        self.refresh_playlist_list(false, cx);
    }

    pub(super) fn manual_refresh_playlists(&mut self, cx: &mut Context<Self>) {
        self.refresh_playlist_list(true, cx);
    }

    fn refresh_playlist_list(&mut self, manual: bool, cx: &mut Context<Self>) {
        if self.list_refresh_busy || self.tracks_are_demo || self.navidrome_credentials().is_none() {
            return;
        }
        if self.spawn_playlist_op(PlaylistOp::RefreshList { manual }, cx) {
            self.list_refresh_busy = true;
            cx.notify();
        }
    }

    pub(super) fn auto_refresh_playlist(&mut self, playlist_id: &str, cx: &mut Context<Self>) {
        self.refresh_single_playlist(playlist_id, false, cx);
    }

    pub(super) fn manual_refresh_playlist(&mut self, playlist_id: &str, cx: &mut Context<Self>) {
        self.refresh_single_playlist(playlist_id, true, cx);
    }

    fn refresh_single_playlist(&mut self, playlist_id: &str, manual: bool, cx: &mut Context<Self>) {
        if self.tracks_are_demo || self.navidrome_credentials().is_none() {
            return;
        }
        if self
            .playlist_sort_draft
            .as_ref()
            .is_some_and(|draft| draft.playlist_id == playlist_id)
        {
            return;
        }
        if self.detail_refresh_inflight.as_deref() == Some(playlist_id) {
            return;
        }
        let op = PlaylistOp::RefreshPlaylist {
            playlist_id: playlist_id.to_string(),
            manual,
        };
        if self.spawn_playlist_op(op, cx) {
            self.detail_refresh_inflight = Some(playlist_id.to_string());
            cx.notify();
        }
    }

    // ---------- 服务端结果应用 ----------

    fn apply_playlist_detail(&mut self, detail: PlaylistDetail, cx: &mut Context<Self>) -> Playlist {
        let song_count = detail.track_ids.len() as u32;
        let playlist = Playlist {
            id: detail.id,
            name: detail.name,
            song_count,
            source: SourceKind::Navidrome,
            track_ids: detail.track_ids,
        };
        if let Ok(cache) = LibraryCache::open(&config::library_db_path()) {
            if let Err(error) = cache.save_playlist(&playlist) {
                log::warn(format!("写入歌单缓存失败：{error:#}"));
            }
        }
        if let Some(existing) = self
            .playlists
            .iter_mut()
            .find(|existing| existing.id == playlist.id)
        {
            *existing = playlist.clone();
        } else {
            self.playlists.push(playlist.clone());
        }
        self.playlists.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.id.cmp(&b.id))
        });
        cx.notify();
        playlist
    }

    fn apply_playlist_list(&mut self, summaries: Vec<PlaylistSummary>, cx: &mut Context<Self>) {
        let mut next = Vec::with_capacity(summaries.len());
        for summary in summaries {
            let existing_tracks = self
                .playlists
                .iter()
                .find(|playlist| playlist.id == summary.id)
                .map(|playlist| playlist.track_ids.clone())
                .unwrap_or_default();
            let playlist = Playlist {
                id: summary.id,
                name: summary.name,
                song_count: summary.song_count,
                source: SourceKind::Navidrome,
                track_ids: existing_tracks,
            };
            if let Ok(cache) = LibraryCache::open(&config::library_db_path()) {
                if let Err(error) = cache.save_playlist_summary(&playlist) {
                    log::warn(format!("更新歌单摘要缓存失败：{error:#}"));
                }
            }
            next.push(playlist);
        }
        next.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.id.cmp(&b.id))
        });
        self.playlists = next;
        if let Some(DetailView::Playlist(id)) = &self.detail {
            if !self.playlists.iter().any(|playlist| &playlist.id == id) {
                self.detail = None;
                self.playlist_sort_draft = None;
            }
        }
        cx.notify();
    }

    pub(super) fn handle_playlist_op_finished(
        &mut self,
        op: PlaylistOp,
        result: Result<PlaylistOpResult, String>,
        cx: &mut Context<Self>,
    ) {
        let mut task_failed: Option<String> = None;
        match op {
            PlaylistOp::Create {
                open_detail,
                success_text,
                ..
            } => {
                self.playlist_write_busy = false;
                match result {
                    Ok(PlaylistOpResult::Created(detail)) => {
                        let playlist = self.apply_playlist_detail(detail, cx);
                        self.modal = None;
                        self.modal_input_focused = false;
                        if open_detail {
                            self.open_detail(
                                DetailView::Playlist(playlist.id),
                                NavView::Playlists,
                                cx,
                            );
                        }
                        log::info(format!("歌单创建成功：《{}》", playlist.name));
                        self.show_toast(NoticeKind::Success, success_text, cx);
                    }
                    Ok(_) => task_failed = Some("服务器返回了意外的结果".into()),
                    Err(message) => task_failed = Some(message),
                }
            }
            PlaylistOp::Rename { name, .. } => {
                self.playlist_write_busy = false;
                match result {
                    Ok(PlaylistOpResult::Updated(detail)) => {
                        let playlist = self.apply_playlist_detail(detail, cx);
                        self.modal = None;
                        self.modal_input_focused = false;
                        log::info(format!("歌单重命名成功：《{}》", playlist.name));
                        self.show_toast(
                            NoticeKind::Success,
                            format!("歌单已重命名为：《{}》", playlist.name),
                            cx,
                        );
                    }
                    Ok(_) => task_failed = Some("服务器返回了意外的结果".into()),
                    Err(message) => task_failed = Some(message),
                }
                let _ = name;
            }
            PlaylistOp::Delete {
                playlist_id, name, ..
            } => {
                self.playlist_write_busy = false;
                match result {
                    Ok(PlaylistOpResult::Deleted { playlist_id, name }) => {
                        if let Ok(cache) = LibraryCache::open(&config::library_db_path()) {
                            if let Err(error) = cache.delete_playlist(&playlist_id) {
                                log::warn(format!("删除本地歌单缓存失败：{error:#}"));
                            }
                        }
                        self.playlists.retain(|playlist| playlist.id != playlist_id);
                        if self
                            .config
                            .playlist_sort_modes
                            .remove(&playlist_id)
                            .is_some()
                        {
                            if let Err(error) = self.config.save_to(&config::config_path()) {
                                log::warn(format!("清理歌单排序方式配置失败：{error:#}"));
                            }
                        }
                        if matches!(&self.detail, Some(DetailView::Playlist(id)) if id == &playlist_id)
                        {
                            self.detail = None;
                            self.playlist_sort_draft = None;
                        }
                        log::info(format!("歌单已删除：《{}》", name));
                        self.show_toast(
                            NoticeKind::Success,
                            format!("已删除歌单：《{name}》"),
                            cx,
                        );
                    }
                    Ok(_) => task_failed = Some("服务器返回了意外的结果".into()),
                    Err(message) => task_failed = Some(message),
                }
                let _ = (playlist_id, name);
            }
            PlaylistOp::AddSongs {
                playlist_id,
                playlist_name,
                success_text,
                ..
            } => {
                self.playlist_write_busy = false;
                match result {
                    Ok(PlaylistOpResult::Updated(detail)) => {
                        self.apply_playlist_detail(detail, cx);
                        self.modal = None;
                        self.modal_input_focused = false;
                        log::info(format!("歌曲已加入歌单：《{}》", playlist_name));
                        self.show_toast(NoticeKind::Success, success_text, cx);
                    }
                    Ok(_) => task_failed = Some("服务器返回了意外的结果".into()),
                    Err(message) => task_failed = Some(message),
                }
                let _ = playlist_id;
                if task_failed.is_some() {
                    if let Some(ModalState::AddToPlaylist(modal)) = self.modal.as_mut() {
                        modal.busy = false;
                    }
                    if let Some(ModalState::PickSongs(modal)) = self.modal.as_mut() {
                        modal.busy = false;
                    }
                }
            }
            PlaylistOp::RemoveAt {
                playlist_id,
                playlist_name,
                track_title,
                ..
            } => {
                self.playlist_write_busy = false;
                match result {
                    Ok(PlaylistOpResult::Updated(detail)) => {
                        self.apply_playlist_detail(detail, cx);
                        log::info(format!(
                            "已从歌单《{}》移除：{}",
                            playlist_name, track_title
                        ));
                        self.show_toast(
                            NoticeKind::Success,
                            format!("已从歌单移除：{track_title}"),
                            cx,
                        );
                    }
                    Ok(_) => task_failed = Some("服务器返回了意外的结果".into()),
                    Err(message) => task_failed = Some(message),
                }
                let _ = playlist_id;
            }
            PlaylistOp::Reorder {
                playlist_id,
                playlist_name,
                rev,
                ..
            } => {
                self.playlist_write_busy = false;
                self.handle_playlist_sort_finished(playlist_id, playlist_name, rev, result, cx);
            }
            PlaylistOp::RefreshList { manual } => {
                self.list_refresh_busy = false;
                match result {
                    Ok(PlaylistOpResult::PlaylistList(summaries)) => {
                        self.apply_playlist_list(summaries, cx);
                        if manual {
                            self.show_toast(NoticeKind::Success, "歌单列表已刷新", cx);
                        }
                    }
                    Ok(_) => task_failed = Some("服务器返回了意外的结果".into()),
                    Err(message) => task_failed = Some(message),
                }
                if let Some(message) = &task_failed {
                    log::warn(format!(
                        "刷新歌单列表失败（{}）：{}",
                        if manual { "手动" } else { "自动" },
                        message
                    ));
                    if manual {
                        self.show_toast(
                            NoticeKind::Error,
                            format!("刷新歌单失败：{message}"),
                            cx,
                        );
                    } else {
                        self.show_toast(
                            NoticeKind::Error,
                            "歌单刷新失败，当前显示本地缓存",
                            cx,
                        );
                    }
                }
            }
            PlaylistOp::RefreshPlaylist {
                playlist_id,
                manual,
            } => {
                if self.detail_refresh_inflight.as_deref() == Some(playlist_id.as_str()) {
                    self.detail_refresh_inflight = None;
                }
                match result {
                    Ok(PlaylistOpResult::PlaylistDetail(detail)) => {
                        let detail_id = detail.id.clone();
                        self.apply_playlist_detail(detail, cx);
                        if manual
                            && matches!(&self.detail, Some(DetailView::Playlist(id)) if id == &detail_id)
                        {
                            self.show_toast(NoticeKind::Success, "歌单已刷新", cx);
                        }
                    }
                    Ok(_) => task_failed = Some("服务器返回了意外的结果".into()),
                    Err(message) => task_failed = Some(message),
                }
                if let Some(message) = &task_failed {
                    log::warn(format!(
                        "刷新歌单详情失败（{}）：{}",
                        if manual { "手动" } else { "自动" },
                        message
                    ));
                    if manual {
                        self.show_toast(
                            NoticeKind::Error,
                            format!("刷新歌单失败：{message}"),
                            cx,
                        );
                    } else {
                        self.show_toast(
                            NoticeKind::Error,
                            "歌单刷新失败，当前显示本地缓存",
                            cx,
                        );
                    }
                }
            }
        }
        if let Some(message) = task_failed {
            if let Some(ModalState::Prompt(prompt)) = self.modal.as_mut() {
                prompt.busy = false;
                prompt.error = Some(message.clone());
            }
            self.show_toast(NoticeKind::Error, format!("操作失败：{message}"), cx);
        }
        cx.notify();
    }

    // ---------- 设置页新增行 ----------

    pub(super) fn set_show_track_tech_ids(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.config.show_track_tech_ids == enabled {
            return;
        }
        self.config.show_track_tech_ids = enabled;
        if let Err(error) = self.config.save_to(&config::config_path()) {
            log::warn(format!("保存技术 ID 显示设置失败：{error:#}"));
        }
        log::info(format!(
            "查看信息中的技术 ID：{}",
            if enabled { "显示" } else { "隐藏" }
        ));
        cx.notify();
    }

    pub(super) fn reset_download_dir(&mut self, cx: &mut Context<Self>) {
        if self.config.download_dir.is_none() {
            self.show_toast(NoticeKind::Info, "当前已是默认下载目录", cx);
            return;
        }
        self.config.download_dir = None;
        if let Err(error) = self.config.save_to(&config::config_path()) {
            log::warn(format!("恢复默认下载目录失败：{error:#}"));
            self.show_toast(NoticeKind::Error, "恢复默认下载目录失败", cx);
            return;
        }
        log::info(format!(
            "下载目录恢复默认：{}",
            config::default_download_dir().display()
        ));
        self.show_toast(NoticeKind::Success, "已恢复默认下载目录", cx);
        cx.notify();
    }

    pub(super) fn render_setting_tech_ids_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let enabled = self.config.show_track_tech_ids;
        div()
            .flex()
            .items_center()
            .gap(px(24.))
            .py(px(5.))
            .child(
                div()
                    .w(px(120.))
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .child("查看信息显示技术 ID"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(rgb(theme::TEXT_SECONDARY()))
                            .child("开启后，歌曲右键「查看信息」里会显示歌曲 ID、专辑 ID、艺术家 ID 等技术字段；默认关闭。"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .id("setting-show-tech-ids")
                                    .px(px(12.))
                                    .py(px(5.))
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(rgb(if enabled {
                                        theme::ACCENT()
                                    } else {
                                        theme::BORDER()
                                    }))
                                    .bg(rgb(if enabled {
                                        theme::ACCENT_DIM()
                                    } else {
                                        theme::SURFACE()
                                    }))
                                    .text_size(px(12.))
                                    .text_color(rgb(if enabled {
                                        theme::ACCENT_SOFT()
                                    } else {
                                        theme::TEXT_SECONDARY()
                                    }))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::ROW_HOVER())))
                                    .child(if enabled { "已开启" } else { "已关闭" })
                                    .on_click(cx.listener(|this, _event, _window, cx| {
                                        let target = !this.config.show_track_tech_ids;
                                        this.set_show_track_tech_ids(target, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(rgb(theme::TEXT_MUTED()))
                                    .child(if enabled {
                                        "当前：显示技术 ID"
                                    } else {
                                        "当前：隐藏技术 ID"
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_setting_download_dir_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let dir = config::resolve_download_dir(&self.config);
        let is_default = self.config.download_dir.is_none();
        let mut actions = div().flex().items_center().gap(px(8.)).child(
            div()
                .id("setting-download-dir-change")
                .px(px(12.))
                .py(px(5.))
                .rounded_lg()
                .border_1()
                .border_color(rgb(theme::BORDER()))
                .bg(rgb(theme::SURFACE()))
                .text_size(px(12.))
                .text_color(rgb(theme::TEXT_SECONDARY()))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(theme::ROW_HOVER())))
                .child("修改目录")
                .on_click(cx.listener(|this, _event, window, cx| {
                    this.open_download_dir_prompt(window, cx);
                })),
        );
        if !is_default {
            actions = actions.child(
                div()
                    .id("setting-download-dir-reset")
                    .px(px(12.))
                    .py(px(5.))
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(theme::BORDER()))
                    .bg(rgb(theme::SURFACE()))
                    .text_size(px(12.))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::ROW_HOVER())))
                    .child("恢复默认")
                    .on_click(cx.listener(|this, _event, _window, cx| {
                        this.reset_download_dir(cx);
                    })),
            );
        }
        div()
            .flex()
            .items_center()
            .gap(px(24.))
            .py(px(5.))
            .child(
                div()
                    .w(px(120.))
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .child("单曲下载目录"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(rgb(theme::TEXT_SECONDARY()))
                            .child("下载的原始音频保存在这里；同名文件不会覆盖。"),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(theme::TEXT_MUTED()))
                            .truncate()
                            .child(format!(
                                "{}（{}）",
                                dir.display(),
                                if is_default { "默认" } else { "自定义" }
                            )),
                    )
                    .child(actions),
            )
            .into_any_element()
    }

    // ---------- 渲染入口 ----------

    pub(super) fn render_overlays(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut overlays = Vec::new();
        if self.modal.is_none() {
            if let Some(menu) = self.render_context_menu(cx) {
                overlays.push(menu);
            }
            if let Some(menu) = self.render_playlist_context_menu(cx) {
                overlays.push(menu);
            }
            if let Some(menu) = self.render_playlist_sort_menu(cx) {
                overlays.push(menu);
            }
        }
        if let Some(modal) = self.render_modal(cx) {
            overlays.push(modal);
        }
        if let Some(toast) = self.render_toast(cx) {
            overlays.push(toast);
        }
        overlays
    }

    fn render_toast(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let toast = self.toast.as_ref()?;
        let (icon_glyph, border, text_color) = match toast.kind {
            NoticeKind::Info => ("i", theme::ACCENT(), theme::TEXT()),
            NoticeKind::Success => ("✓", theme::ACCENT(), theme::TEXT()),
            NoticeKind::Error => ("!", theme::DANGER(), theme::TEXT()),
        };
        Some(
            div()
                .absolute()
                .top(px(14.))
                .left(px(0.))
                .right(px(0.))
                .flex()
                .justify_center()
                .child(
                    div()
                        .id("global-toast")
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .max_w(px(520.))
                        .px(px(14.))
                        .py(px(8.))
                        .rounded_full()
                        .bg(rgb(theme::SURFACE_2()))
                        .border_1()
                        .border_color(rgb(border))
                        .shadow_lg()
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _event, _window, cx| {
                            this.dismiss_toast(cx);
                            cx.stop_propagation();
                        }))
                        .child(
                            div()
                                .size(px(18.))
                                .rounded_full()
                                .bg(rgb(border))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(11.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(0xFFFFFF))
                                .child(icon_glyph),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .line_height(px(18.))
                                .text_color(rgb(text_color))
                                .truncate()
                                .child(toast.text.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(theme::TEXT_MUTED()))
                                .child("×"),
                        ),
                )
                .into_any_element(),
        )
    }

    fn render_playlist_context_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.playlist_context_menu.as_ref()?.clone();
        let items = self.playlist_context_items(&state.playlist_id);
        if items.is_empty() {
            return None;
        }
        let mut menu = div()
            .id("playlist-context-menu")
            .w(px(188.))
            .py(px(6.))
            .px(px(6.))
            .rounded_xl()
            .bg(rgb(theme::SURFACE()))
            .border_1()
            .border_color(rgb(theme::BORDER()))
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(px(1.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation());
        for (index, item) in items.into_iter().enumerate() {
            let enabled = item.enabled;
            let color = if !enabled {
                theme::TEXT_MUTED()
            } else if item.danger {
                theme::DANGER()
            } else {
                theme::TEXT()
            };
            let action = item.action;
            let action_for_click = action.clone();
            let mut row = div()
                .id(("playlist-context-menu-item", index))
                .px(px(10.))
                .h(px(32.))
                .flex_none()
                .rounded_lg()
                .flex()
                .items_center()
                .text_size(px(12.5))
                .text_color(rgb(color))
                .child(item.label);
            if enabled {
                row = row.cursor(CursorStyle::PointingHand).hover(|style| {
                    style.bg(rgb(theme::ROW_HOVER()))
                });
                row = row.on_click(cx.listener(move |this, _event, window, cx| {
                    this.handle_playlist_context_action(action_for_click.clone(), window, cx);
                    cx.stop_propagation();
                }));
            }
            menu = menu.child(row);
        }
        Some(
            anchored()
                .position(state.position)
                .snap_to_window_with_margin(px(10.))
                .child(menu)
                .into_any_element(),
        )
    }

    fn render_playlist_sort_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.playlist_sort_menu.as_ref()?.clone();
        let items = self.playlist_sort_menu_items(&state.playlist_id);
        if items.is_empty() {
            return None;
        }
        let mut menu = div()
            .id("playlist-sort-menu")
            .w(px(208.))
            .py(px(6.))
            .px(px(6.))
            .rounded_xl()
            .bg(rgb(theme::SURFACE()))
            .border_1()
            .border_color(rgb(theme::BORDER()))
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(px(1.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation());
        for (index, item) in items.into_iter().enumerate() {
            let enabled = item.enabled;
            let color = if enabled {
                if item.active {
                    theme::ACCENT()
                } else {
                    theme::TEXT()
                }
            } else {
                theme::TEXT_MUTED()
            };
            let action = item.action;
            let action_for_click = action.clone();
            let mut row = div()
                .id(("playlist-sort-menu-item", index))
                .px(px(8.))
                .h(px(32.))
                .flex_none()
                .rounded_lg()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.5))
                .text_color(rgb(color))
                .child(
                    div()
                        .w(px(14.))
                        .flex_none()
                        .text_size(px(12.))
                        .child(if item.active { "✓" } else { "" }),
                )
                .child(
                    div()
                        .flex_1()
                        .font_weight(if item.active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .child(item.label),
                );
            if enabled {
                row = row.cursor(CursorStyle::PointingHand).hover(|style| {
                    style.bg(rgb(theme::ROW_HOVER()))
                });
                row = row.on_click(cx.listener(move |this, _event, _window, cx| {
                    this.handle_playlist_sort_menu_action(action_for_click.clone(), cx);
                    cx.stop_propagation();
                }));
            }
            menu = menu.child(row);
        }
        Some(
            anchored()
                .position(state.position)
                .snap_to_window_with_margin(px(10.))
                .child(menu)
                .into_any_element(),
        )
    }

    fn render_context_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.context_menu.as_ref()?.clone();
        let items = self.context_menu_items(&state);
        if items.is_empty() {
            return None;
        }
        let mut menu = div()
            .id("track-context-menu")
            .w(px(216.))
            .py(px(6.))
            .px(px(6.))
            .rounded_xl()
            .bg(rgb(theme::SURFACE()))
            .border_1()
            .border_color(rgb(theme::BORDER()))
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(px(1.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation());
        for (index, item) in items.into_iter().enumerate() {
            let enabled = item.enabled;
            let color = if !enabled {
                theme::TEXT_MUTED()
            } else if item.danger {
                theme::DANGER()
            } else {
                theme::TEXT()
            };
            let action = item.action;
            let action_for_click = action.clone();
            let mut row = div()
                .id(("context-menu-item", index))
                .px(px(10.))
                .h(px(32.))
                .flex_none()
                .rounded_lg()
                .flex()
                .items_center()
                .text_size(px(12.5))
                .text_color(rgb(color))
                .child(item.label);
            if enabled {
                row = row.cursor(CursorStyle::PointingHand).hover(|style| {
                    style.bg(rgb(theme::ROW_HOVER()))
                });
                row = row.on_click(cx.listener(move |this, _event, window, cx| {
                    this.handle_context_action(action_for_click.clone(), window, cx);
                    cx.stop_propagation();
                }));
            }
            menu = menu.child(row);
        }
        Some(
            anchored()
                .position(state.position)
                .snap_to_window_with_margin(px(10.))
                .child(menu)
                .into_any_element(),
        )
    }

    fn modal_backdrop(&self, card: AnyElement, close_on_click: bool, cx: &mut Context<Self>) -> AnyElement {
        let mut backdrop = div()
            .id("modal-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(rgba(0x00000099))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(card),
            );
        if close_on_click {
            backdrop = backdrop.on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, window, cx| {
                    this.close_modal(window, cx);
                    cx.stop_propagation();
                }),
            );
        }
        backdrop.into_any_element()
    }

    fn modal_card_shell(title: String, width: f32) -> gpui::Div {
        div()
            .flex()
            .flex_col()
            .w(px(width))
            .max_h(px(620.))
            .rounded_2xl()
            .bg(rgb(theme::SURFACE()))
            .border_1()
            .border_color(rgb(theme::BORDER()))
            .shadow_lg()
            .overflow_hidden()
            .child(
                div()
                    .h(px(48.))
                    .flex_none()
                    .px(px(18.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(rgb(theme::BORDER()))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::TEXT()))
                            .child(title),
                    ),
            )
    }

    fn render_modal_input_box(&self, cx: &mut Context<Self>, placeholder: &str) -> AnyElement {
        let (content, focused) = if let Some(input) = self.active_modal_input() {
            (
                render_modal_field_content(
                    input,
                    placeholder,
                    self.modal_input_focused,
                    self.cursor_blink_visible,
                ),
                self.modal_input_focused,
            )
        } else {
            (div().into_any_element(), false)
        };
        let canvas = if self.active_modal_input().is_some() {
            Some(register_modal_input_canvas(self, cx))
        } else {
            None
        };
        div()
            .id("modal-input-box")
            .relative()
            .h(px(38.))
            .w_full()
            .px(px(12.))
            .rounded_lg()
            .bg(rgb(theme::BG()))
            .border_1()
            .border_color(rgb(if focused {
                theme::ACCENT()
            } else {
                theme::BORDER()
            }))
            .flex()
            .items_center()
            .overflow_hidden()
            .track_focus(&self.modal_input_focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event, window, cx| {
                    this.handle_modal_input_click(event, window, cx);
                }),
            )
            .on_key_down(cx.listener(|this, event, window, cx| {
                this.handle_modal_input_key(event, window, cx);
            }))
            .child(content)
            .children(canvas)
            .into_any_element()
    }

    fn modal_button(
        &self,
        id: impl Into<String>,
        label: String,
        style: ChoiceStyle,
        enabled: bool,
        cx: &mut Context<Self>,
        handler: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let (bg, fg, border) = match style {
            ChoiceStyle::Primary => (theme::ACCENT(), 0xFFFFFF, theme::ACCENT()),
            ChoiceStyle::Danger => (theme::DANGER(), 0xFFFFFF, theme::DANGER()),
            ChoiceStyle::Secondary => (theme::SURFACE_2(), theme::TEXT(), theme::BORDER()),
        };
        div()
            .id(gpui::SharedString::from(id.into()))
            .h(px(34.))
            .px(px(14.))
            .rounded_lg()
            .bg(rgb(if enabled { bg } else { theme::SURFACE_2() }))
            .border_1()
            .border_color(rgb(border))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(12.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(if enabled { fg } else { theme::TEXT_MUTED() }))
            .cursor(if enabled {
                CursorStyle::PointingHand
            } else {
                CursorStyle::Arrow
            })
            .when(enabled, |el| {
                el.hover(|style| style.opacity(0.88))
                    .on_click(cx.listener(move |this, _event, window, cx| {
                        handler(this, window, cx);
                        cx.stop_propagation();
                    }))
            })
            .child(label)
            .into_any_element()
    }

    fn render_modal(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let modal = self.modal.as_ref()?.clone();
        match modal {
            ModalState::Prompt(prompt) => {
                let mut card = Self::modal_card_shell(prompt.title.clone(), 440.0);
                let body = div()
                    .p(px(18.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(self.render_modal_input_box(cx, &prompt.placeholder))
                    .child(
                        div()
                            .h(px(18.))
                            .text_size(px(11.5))
                            .text_color(rgb(theme::DANGER()))
                            .child(prompt.error.clone().unwrap_or_default()),
                    );
                let submit_label = if prompt.busy {
                    "处理中…".to_string()
                } else {
                    match prompt.purpose {
                        PromptPurpose::NewPlaylist => "创建".into(),
                        PromptPurpose::RenamePlaylist { .. } => "保存".into(),
                        PromptPurpose::SaveQueueAsPlaylist { .. } => "保存为歌单".into(),
                        PromptPurpose::NewPlaylistAndAdd { .. } => "创建并加入".into(),
                        PromptPurpose::DownloadDir => "保存".into(),
                    }
                };
                let enabled = !prompt.busy;
                let buttons = div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(self.modal_button(
                        "prompt-cancel",
                        "取消".into(),
                        ChoiceStyle::Secondary,
                        true,
                        cx,
                        |this, window, cx| this.close_modal(window, cx),
                    ))
                    .child(self.modal_button(
                        "prompt-confirm",
                        submit_label,
                        ChoiceStyle::Primary,
                        enabled,
                        cx,
                        |this, window, cx| this.confirm_prompt(window, cx),
                    ));
                card = card.child(body.child(buttons));
                Some(self.modal_backdrop(card.into_any_element(), !prompt.busy, cx))
            }
            ModalState::Choice(choice) => {
                let card = Self::modal_card_shell(choice.title.clone(), 480.0).child(
                    div()
                        .p(px(18.))
                        .flex()
                        .flex_col()
                        .gap(px(16.))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .line_height(px(20.))
                                .text_color(rgb(theme::TEXT_SECONDARY()))
                                .child(choice.message.clone()),
                        )
                        .child({
                            let mut row = div().flex().justify_end().gap(px(8.));
                            for (index, item) in choice.choices.iter().enumerate() {
                                let label = item.label.clone();
                                let style = item.style;
                                let action = item.action.clone();
                                row = row.child(self.modal_button(
                                    format!("choice-action-{index}"),
                                    label,
                                    style,
                                    !choice.busy,
                                    cx,
                                    move |this, window, cx| {
                                        let item = ChoiceItem {
                                            label: String::new(),
                                            style,
                                            action: action.clone(),
                                        };
                                        this.handle_choice(item, window, cx);
                                    },
                                ));
                            }
                            row
                        }),
                );
                Some(self.modal_backdrop(card.into_any_element(), false, cx))
            }
            ModalState::TrackInfo(info) => Some(self.render_track_info_modal(info, cx)),
            ModalState::AddToPlaylist(modal) => Some(self.render_add_to_playlist_modal(modal, cx)),
            ModalState::PickSongs(modal) => Some(self.render_pick_songs_modal(modal, cx)),
        }
    }

    fn render_track_info_modal(&self, info: TrackInfoModal, cx: &mut Context<Self>) -> AnyElement {
        let track = info.track;
        let mut card = Self::modal_card_shell("歌曲信息".into(), 520.0);
        let mut rows: Vec<(String, String)> = vec![
            ("歌名".into(), track.title.clone()),
            ("艺术家".into(), track.artist.clone()),
            ("专辑".into(), track.album.clone()),
            ("时长".into(), track.duration_text()),
            (
                "来源".into(),
                match track.source {
                    SourceKind::Navidrome => "Navidrome".into(),
                    SourceKind::Local => "本地".into(),
                    SourceKind::LxMusic => "LX Music".into(),
                },
            ),
        ];
        if self.config.show_track_tech_ids {
            rows.push(("歌曲 ID".into(), track.id.clone()));
            rows.push((
                "专辑 ID".into(),
                track.album_id.clone().unwrap_or_else(|| "—".into()),
            ));
            rows.push((
                "艺术家 ID".into(),
                track.artist_id.clone().unwrap_or_else(|| "—".into()),
            ));
        }
        let mut body = div().p(px(18.)).flex().flex_col().gap(px(8.));
        for (label, value) in rows {
            body = body.child(
                div()
                    .flex()
                    .gap(px(12.))
                    .text_size(px(12.5))
                    .child(
                        div()
                            .w(px(76.))
                            .flex_none()
                            .text_color(rgb(theme::TEXT_MUTED()))
                            .child(label),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_color(rgb(theme::TEXT()))
                            .child(value),
                    ),
            );
        }
        if !self.config.show_track_tech_ids {
            body = body.child(
                div()
                    .mt(px(4.))
                    .text_size(px(11.5))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .child("技术 ID（歌曲 / 专辑 / 艺术家 ID）默认隐藏，可在设置页开启。"),
            );
        }
        let buttons = div().flex().justify_end().child(self.modal_button(
            "track-info-close",
            "关闭".into(),
            ChoiceStyle::Secondary,
            true,
            cx,
            |this, window, cx| this.close_modal(window, cx),
        ));
        card = card.child(body.child(buttons));
        self.modal_backdrop(card.into_any_element(), true, cx)
    }

    fn render_add_to_playlist_modal(
        &self,
        modal: AddToPlaylistModal,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let query = modal.search.trimmed().to_lowercase();
        let filtered: Vec<Playlist> = self
            .playlists
            .iter()
            .filter(|playlist| query.is_empty() || playlist.name.to_lowercase().contains(&query))
            .cloned()
            .collect();
        let mut card = Self::modal_card_shell("加入歌单".into(), 420.0);
        let mut list = div()
            .id("add-playlist-list")
            .flex()
            .flex_col()
            .gap(px(2.))
            .max_h(px(300.))
            .overflow_y_scroll();
        if filtered.is_empty() {
            list = list.child(
                div()
                    .py(px(16.))
                    .px(px(8.))
                    .text_size(px(12.))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .child(if self.playlists.is_empty() {
                        "还没有歌单，新建一个并加入这首歌吧"
                    } else {
                        "没有匹配的歌单"
                    }),
            );
        }
        for (index, playlist) in filtered.into_iter().enumerate() {
            let playlist_id = playlist.id.clone();
            let playlist_name = playlist.name.clone();
            let track_id = modal.track_id.clone();
            let track_title = modal.track_title.clone();
            let enabled = !modal.busy && !self.playlist_write_busy;
            let mut row = div()
                .id(("add-playlist-row", index))
                .h(px(42.))
                .px(px(10.))
                .rounded_lg()
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(12.5))
                .text_color(rgb(theme::TEXT()))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .truncate()
                        .child(playlist_name.clone()),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(theme::TEXT_MUTED()))
                        .child(format!("{} 首", playlist.song_count)),
                );
            if enabled {
                row = row.cursor(CursorStyle::PointingHand).hover(|style| {
                    style.bg(rgb(theme::ROW_HOVER()))
                });
                row = row.on_click(cx.listener(move |this, _event, _window, cx| {
                    this.add_track_to_playlist_click(
                        &playlist_id,
                        &track_id,
                        &track_title,
                        cx,
                    );
                    cx.stop_propagation();
                }));
            }
            list = list.child(row);
        }
        let new_and_add_enabled = !modal.busy && !self.playlist_write_busy;
        let new_and_add = self.modal_button(
            "add-playlist-new",
            "＋ 新建歌单并加入".into(),
            ChoiceStyle::Secondary,
            new_and_add_enabled,
            cx,
            move |this, window, cx| {
                this.modal = Some(ModalState::Prompt(PromptModal {
                    purpose: PromptPurpose::NewPlaylistAndAdd {
                        track_id: modal.track_id.clone(),
                    },
                    title: "新建歌单并加入".into(),
                    placeholder: "歌单名称".into(),
                    input: SearchBox::new(),
                    error: None,
                    busy: false,
                }));
                this.focus_modal_input(window, cx);
            },
        );
        let body = div()
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .truncate()
                    .child(format!("将《{}》加入歌单：", modal.track_title)),
            )
            .child(self.render_modal_input_box(cx, "搜索歌单名称"))
            .child(new_and_add)
            .child(list)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .child(self.modal_button(
                        "add-playlist-cancel",
                        "关闭".into(),
                        ChoiceStyle::Secondary,
                        true,
                        cx,
                        |this, window, cx| this.close_modal(window, cx),
                    )),
            );
        card = card.child(body);
        self.modal_backdrop(card.into_any_element(), !modal.busy, cx)
    }

    fn render_pick_songs_modal(
        &self,
        modal: PickSongsModal,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let query = modal.search.trimmed().to_lowercase();
        let filtered: Vec<usize> = if query.is_empty() {
            Vec::new()
        } else {
            self.tracks
                .iter()
                .enumerate()
                .filter(|(_, track)| {
                    track.title.to_lowercase().contains(&query)
                        || track.artist.to_lowercase().contains(&query)
                        || track.album.to_lowercase().contains(&query)
                })
                .map(|(index, _)| index)
                .collect()
        };
        let selected_set: HashSet<String> = modal.selected.iter().cloned().collect();
        let mut card = Self::modal_card_shell(
            format!("添加歌曲到《{}》", modal.playlist_name),
            560.0,
        );
        let body_top = div()
            .px(px(16.))
            .pt(px(14.))
            .pb(px(10.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(self.render_modal_input_box(cx, "搜索歌名、艺术家或专辑"))
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(theme::TEXT_MUTED()))
                    .child(if query.is_empty() {
                        "输入关键词搜索曲库歌曲，勾选后可一次加入歌单。".to_string()
                    } else {
                        format!("找到 {} 首歌曲，点击行即可勾选 / 取消。", filtered.len())
                    }),
            );

        let count = filtered.len();
        let filtered = Arc::new(filtered);
        let tracks_len = self.tracks.len();
        let rows_tracks: Arc<Vec<(String, String, String)>> = Arc::new(
            self.tracks
                .iter()
                .map(|track| (track.title.clone(), track.artist.clone(), track.album.clone()))
                .collect(),
        );
        let list = if query.is_empty() {
            div()
                .h(px(300.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .text_color(rgb(theme::TEXT_MUTED()))
                .child("搜索结果会显示在这里")
                .into_any_element()
        } else if count == 0 {
            div()
                .h(px(300.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .text_color(rgb(theme::TEXT_MUTED()))
                .child("没有找到匹配的歌曲")
                .into_any_element()
        } else {
            let list = uniform_list(
                "pick-songs-list",
                count,
                cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                    let entity = cx.entity();
                    let mut rows = Vec::with_capacity(range.len());
                    for local_index in range {
                        let Some(&track_index) = filtered.get(local_index) else {
                            continue;
                        };
                        if track_index >= tracks_len {
                            continue;
                        }
                        let Some((title, artist, album)) = rows_tracks.get(track_index).cloned()
                        else {
                            continue;
                        };
                        let track_id = this
                            .tracks
                            .get(track_index)
                            .map(|track| track.id.clone())
                            .unwrap_or_default();
                        let checked = selected_set.contains(&track_id);
                        let row_entity = entity.clone();
                        let check_id = track_id.clone();
                        rows.push(
                            div()
                                .id(("pick-song-row", local_index))
                                .h(px(44.))
                                .w_full()
                                .px(px(12.))
                                .rounded_md()
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .cursor(CursorStyle::PointingHand)
                                .hover(|style| style.bg(rgb(theme::ROW_HOVER())))
                                .child(
                                    div()
                                        .size(px(18.))
                                        .flex_none()
                                        .rounded(px(4.))
                                        .border_1()
                                        .border_color(rgb(if checked {
                                            theme::ACCENT()
                                        } else {
                                            theme::BORDER()
                                        }))
                                        .bg(rgb(if checked {
                                            theme::ACCENT()
                                        } else {
                                            theme::BG()
                                        }))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(0xFFFFFF))
                                        .child(if checked { "✓" } else { "" }),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .flex()
                                        .flex_col()
                                        .gap(px(1.))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(12.5))
                                                .text_color(rgb(theme::TEXT()))
                                                .child(title),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(11.))
                                                .text_color(rgb(theme::TEXT_MUTED()))
                                                .child(format!("{artist} · {album}")),
                                        ),
                                )
                                .on_click(move |_event, _window, cx| {
                                    let id = check_id.clone();
                                    row_entity.update(cx, |this, cx| {
                                        if let Some(ModalState::PickSongs(modal)) =
                                            this.modal.as_mut()
                                        {
                                            if modal.busy {
                                                return;
                                            }
                                            if let Some(pos) =
                                                modal.selected.iter().position(|item| item == &id)
                                            {
                                                modal.selected.remove(pos);
                                            } else {
                                                modal.selected.push(id);
                                            }
                                        }
                                        cx.notify();
                                    });
                                    cx.stop_propagation();
                                }),
                        );
                    }
                    rows
                }),
            )
            .h(px(300.))
            .w_full();
            div().h(px(300.)).w_full().child(list).into_any_element()
        };

        let selected_count = modal.selected.len();
        let can_add = selected_count > 0 && !modal.busy && !self.playlist_write_busy;
        let footer = div()
            .px(px(16.))
            .py(px(12.))
            .border_t_1()
            .border_color(rgb(theme::BORDER()))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme::TEXT_SECONDARY()))
                    .child(format!("已选 {selected_count} 首")),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(self.modal_button(
                        "pick-songs-cancel",
                        "取消".into(),
                        ChoiceStyle::Secondary,
                        !modal.busy,
                        cx,
                        |this, window, cx| this.close_modal(window, cx),
                    ))
                    .child(self.modal_button(
                        "pick-songs-add",
                        if modal.busy {
                            "添加中…".into()
                        } else {
                            "添加到歌单".into()
                        },
                        ChoiceStyle::Primary,
                        can_add,
                        cx,
                        |this, window, cx| this.submit_picked_songs(window, cx),
                    )),
            );
        card = card.child(body_top).child(list).child(footer);
        self.modal_backdrop(card.into_any_element(), !modal.busy, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(ids: &[&str]) -> PlaylistSortDraft {
        PlaylistSortDraft::new(
            "pl-1".into(),
            ids.iter().map(|id| (*id).to_string()).collect(),
        )
    }

    #[test]
    fn new_draft_is_synced_and_has_no_unsynced_changes() {
        let draft = draft(&["a", "b"]);
        assert_eq!(draft.sync, PlaylistSortSyncState::Synced);
        assert!(!draft.has_unsynced_changes());
        assert_eq!(draft.rev, 0);
        assert_eq!(draft.confirmed_rev, 0);
    }

    #[test]
    fn mark_changed_resets_retry_and_marks_pending() {
        let mut draft = draft(&["a", "b"]);
        let seq1 = draft.mark_changed(vec!["b".into(), "a".into()]);
        assert_eq!(seq1, 1);
        assert_eq!(draft.rev, 1);
        assert_eq!(draft.sync, PlaylistSortSyncState::Pending);
        assert_eq!(draft.retry_left, 1);
        assert!(!draft.exit_after_sync);
        assert!(draft.has_unsynced_changes());

        let seq2 = draft.mark_changed(vec!["a".into(), "b".into()]);
        assert_eq!(seq2, 2);
        assert_eq!(draft.rev, 2);
    }

    #[test]
    fn save_success_for_latest_rev_syncs_and_accepts_server_order() {
        let mut draft = draft(&["a", "b"]);
        draft.mark_changed(vec!["b".into(), "a".into()]);
        let needs_more = draft.record_save_success(vec!["b".into(), "a".into()], 1);
        assert!(!needs_more);
        assert_eq!(draft.sync, PlaylistSortSyncState::Synced);
        assert_eq!(draft.inflight_rev, None);
        assert_eq!(draft.confirmed_ids, vec!["b".to_string(), "a".to_string()]);
        assert_eq!(draft.ids, draft.confirmed_ids);
        assert!(!draft.has_unsynced_changes());
    }

    #[test]
    fn save_success_with_newer_local_rev_keeps_optimistic_order_and_needs_more() {
        let mut draft = draft(&["a", "b"]);
        draft.mark_changed(vec!["b".into(), "a".into()]);
        draft.mark_changed(vec!["a".into(), "b".into()]);
        let needs_more = draft.record_save_success(vec!["b".into(), "a".into()], 1);
        assert!(needs_more);
        assert_eq!(draft.sync, PlaylistSortSyncState::Pending);
        assert_eq!(draft.inflight_rev, None);
        assert_eq!(draft.confirmed_ids, vec!["b".to_string(), "a".to_string()]);
        assert_eq!(draft.ids, vec!["a".to_string(), "b".to_string()]);
        assert_eq!(draft.confirmed_rev, 1);
        assert_eq!(draft.retry_left, 1);
    }

    #[test]
    fn save_failure_retries_once_then_enters_failed_state() {
        let mut draft = draft(&["a", "b"]);
        draft.mark_changed(vec!["b".into(), "a".into()]);
        draft.exit_after_sync = true;
        let seq_before = draft.schedule_seq;

        assert!(draft.record_save_failure("timeout".into()));
        assert_eq!(draft.sync, PlaylistSortSyncState::Pending);
        assert_eq!(draft.retry_left, 0);
        assert_eq!(draft.schedule_seq, seq_before + 1);

        assert!(!draft.record_save_failure("timeout".into()));
        assert_eq!(
            draft.sync,
            PlaylistSortSyncState::Failed("timeout".into())
        );
        assert!(!draft.exit_after_sync);
        assert!(draft.has_unsynced_changes());
    }

    #[test]
    fn rollback_restores_confirmed_order_and_clears_unsynced_state() {
        let mut draft = draft(&["a", "b", "c"]);
        draft.mark_changed(vec!["c".into(), "b".into(), "a".into()]);
        draft.confirmed_ids = vec!["b".into(), "a".into(), "c".into()];
        draft.confirmed_rev = 2;
        draft.exit_after_sync = true;
        draft.retry_left = 0;
        let seq_before = draft.schedule_seq;

        let ids = draft.rollback_to_confirmed();
        assert_eq!(ids, vec!["b".to_string(), "a".to_string(), "c".to_string()]);
        assert_eq!(draft.ids, draft.confirmed_ids);
        assert_eq!(draft.rev, 2);
        assert_eq!(draft.sync, PlaylistSortSyncState::Synced);
        assert!(!draft.exit_after_sync);
        assert!(!draft.has_unsynced_changes());
        assert_eq!(draft.schedule_seq, seq_before + 1);
    }

    #[test]
    fn inflight_rev_counts_as_unsynced_even_when_ids_match() {
        let mut draft = draft(&["a", "b"]);
        draft.inflight_rev = Some(1);
        assert!(draft.has_unsynced_changes());
    }
}
