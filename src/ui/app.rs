//! Music One 主界面状态与协调层。
//!
//! 具体界面拆到 `app/` 子模块：
//! - `sidebar.rs`：左侧导航与曲库状态卡
//! - `views.rs`：顶部栏、全部歌曲列表、占位页
//! - `player_bar.rs`：底部播放条
//! - `settings.rs` / `settings_form.rs`：Navidrome 设置、测试连接与同步

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use gpui::{
    Bounds, Context, FocusHandle, Image, ImageFormat, IntoElement, Pixels, Render, Window, div,
    prelude::*, px, rgb,
};

use crate::{
    core::{
        config::{self, AppConfig},
        credential::CredentialStore,
        demo,
        library::{self, LibraryStats},
        log,
        models::Track,
        navidrome::ServerInfo,
        sync::{SyncProgress, SyncSummary},
    },
    player::{
        MpvEngine, PlayQueue, PlaybackEngine, UnavailableEngine, resolve_track_uri,
    },
};

use super::{icons, theme};

mod player_bar;
mod settings;
mod settings_form;
mod sidebar;
mod text_input;
mod views;

use settings_form::SettingsForm;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NavView {
    Songs,
    Albums,
    Artists,
    Playlists,
    Favorites,
    Queue,
    Settings,
}

impl NavView {
    pub(super) const LIBRARY: [NavView; 5] = [
        NavView::Songs,
        NavView::Albums,
        NavView::Artists,
        NavView::Playlists,
        NavView::Favorites,
    ];

    pub(super) fn id(self) -> &'static str {
        match self {
            NavView::Songs => "nav-songs",
            NavView::Albums => "nav-albums",
            NavView::Artists => "nav-artists",
            NavView::Playlists => "nav-playlists",
            NavView::Favorites => "nav-favorites",
            NavView::Queue => "nav-queue",
            NavView::Settings => "nav-settings",
        }
    }

    pub(super) fn title(self) -> &'static str {
        match self {
            NavView::Songs => "全部歌曲",
            NavView::Albums => "专辑",
            NavView::Artists => "艺术家",
            NavView::Playlists => "歌单",
            NavView::Favorites => "收藏",
            NavView::Queue => "队列",
            NavView::Settings => "设置",
        }
    }

    pub(super) fn subtitle(self) -> &'static str {
        match self {
            NavView::Songs => "全部歌曲",
            NavView::Albums => "按专辑浏览曲库",
            NavView::Artists => "按艺术家浏览曲库",
            NavView::Playlists => "来自 Navidrome 的歌单",
            NavView::Favorites => "你收藏的歌曲",
            NavView::Queue => "当前播放队列",
            NavView::Settings => "配置 Navidrome 连接、测试并同步曲库",
        }
    }

    pub(super) fn icon(self) -> &'static [u8] {
        match self {
            NavView::Songs => icons::SONGS,
            NavView::Albums => icons::ALBUM,
            NavView::Artists => icons::ARTIST,
            NavView::Playlists => icons::PLAYLIST,
            NavView::Favorites => icons::HEART,
            NavView::Queue => icons::QUEUE,
            NavView::Settings => icons::SETTINGS,
        }
    }

    pub(super) fn empty_title(self) -> &'static str {
        match self {
            NavView::Songs => "曲库为空",
            NavView::Albums => "还没有专辑数据",
            NavView::Artists => "还没有艺术家数据",
            NavView::Playlists => "还没有歌单",
            NavView::Favorites => "还没有收藏歌曲",
            NavView::Queue => "播放队列为空",
            NavView::Settings => "",
        }
    }

    pub(super) fn empty_desc(self) -> &'static str {
        match self {
            NavView::Songs => "连接 Navidrome 或添加本地文件夹后，歌曲会显示在这里。",
            NavView::Albums => "专辑数据已随同步写入本地缓存，专辑页将在 Batch 4 展示封面与曲目列表。",
            NavView::Artists => "艺术家数据已随同步写入本地缓存，艺术家页将在 Batch 4 展示聚合结果。",
            NavView::Playlists => "Batch 4 接入歌单后，这里展示 Navidrome 里的播放列表。",
            NavView::Favorites => "收藏歌曲会与 Navidrome 同步，在后续批次接入。",
            NavView::Queue => "Batch 4 将展示当前队列并支持拖拽排序与管理。",
            NavView::Settings => "",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Operation {
    Testing,
    Syncing,
}

pub(super) enum WorkerEvent {
    TestFinished(Result<ServerInfo, String>),
    SyncProgress(SyncProgress),
    SyncFinished(Result<SyncSummary, String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NoticeKind {
    Success,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SettingsNotice {
    pub kind: NoticeKind,
    pub text: String,
}

impl SettingsNotice {
    pub fn success(text: impl Into<String>) -> Self {
        Self {
            kind: NoticeKind::Success,
            text: text.into(),
        }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self {
            kind: NoticeKind::Error,
            text: text.into(),
        }
    }
}

pub struct MusicApp {
    config: AppConfig,
    active_view: NavView,
    tracks: Vec<Track>,
    engine: Box<dyn PlaybackEngine>,
    queue: PlayQueue,
    /// 解析播放地址阶段的错误（如未连接 Navidrome、预览歌曲、文件不存在），与内核错误一起显示在播放条。
    playback_error: Option<String>,
    logo: Arc<Image>,
    /// 当前列表是否为 Batch 1 的 128 首模拟歌曲。
    tracks_are_demo: bool,
    library_stats: LibraryStats,
    credential_store: CredentialStore,
    settings_form: SettingsForm,
    field_focus: [FocusHandle; 3],
    /// 最近一次绘制时三个输入框的窗口内边界，用于点击定位光标与输入法候选窗定位。
    field_bounds: [Rc<RefCell<Option<Bounds<Pixels>>>>; 3],
    /// 播放进度条与音量条的窗口内边界，用于点击定位跳转/调节音量。
    progress_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    volume_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    worker_busy: Option<Operation>,
    sync_progress: Option<SyncProgress>,
    notice: Option<SettingsNotice>,
    /// 输入框光标闪烁状态：输入/移动光标/聚焦后重置为可见，静置后每 ~600ms 翻转一次。
    cursor_blink_visible: bool,
    cursor_blink_at: Instant,
    worker_tx: Sender<WorkerEvent>,
    worker_rx: Receiver<WorkerEvent>,
}

impl MusicApp {
    pub fn new(cx: &mut Context<Self>, config: AppConfig) -> Self {
        let logo = Arc::new(Image::from_bytes(
            ImageFormat::Png,
            icons::LOGO_PNG.to_vec(),
        ));

        let db_path = config::library_db_path();
        let (cached_tracks, library_stats) = match library::load_cached_library(&db_path) {
            Ok(result) => result,
            Err(error) => {
                log::warn(format!("读取本地曲库缓存失败：{error:#}"));
                (Vec::new(), LibraryStats::default())
            }
        };
        let tracks_are_demo = cached_tracks.is_empty();
        let tracks = if tracks_are_demo {
            demo::demo_tracks()
        } else {
            cached_tracks
        };

        let credential_store = CredentialStore::default_store();
        let mut notice = None;
        let saved_password = match credential_store.load_password() {
            Ok(password) => password,
            Err(error) => {
                log::warn(format!("读取已保存密码失败：{error:#}"));
                notice = Some(SettingsNotice::error(format!(
                    "已保存的密码无法读取：{error:#}"
                )));
                None
            }
        };
        let settings_form = SettingsForm::new(&config.navidrome, saved_password);

        log::info(format!(
            "曲库初始化完成：列表 {} 首（{}），缓存歌曲 {} 首，缓存专辑 {} 张",
            tracks.len(),
            if tracks_are_demo {
                "Batch 1 预览数据"
            } else {
                "Navidrome 本地缓存"
            },
            library_stats.track_count,
            library_stats.album_count
        ));

        let (worker_tx, worker_rx) = mpsc::channel();
        let field_focus = [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()];
        let field_bounds = std::array::from_fn(|_| Rc::new(RefCell::new(None)));
        let progress_bounds = Rc::new(RefCell::new(None));
        let volume_bounds = Rc::new(RefCell::new(None));
        let engine: Box<dyn PlaybackEngine> = match MpvEngine::new(config.volume) {
            Ok(engine) => {
                log::info("libmpv 播放内核初始化完成（ao=wasapi, vo=null）");
                Box::new(engine)
            }
            Err(error) => {
                log::warn(format!("libmpv 初始化失败，播放不可用：{error}"));
                Box::new(UnavailableEngine::new(config.volume, error))
            }
        };
        let queue = PlayQueue::new((0..tracks.len()).collect());

        let mut app = Self {
            config,
            active_view: NavView::Songs,
            tracks,
            engine,
            queue,
            playback_error: None,
            logo,
            tracks_are_demo,
            library_stats,
            credential_store,
            settings_form,
            field_focus,
            field_bounds,
            progress_bounds,
            volume_bounds,
            worker_busy: None,
            sync_progress: None,
            notice,
            cursor_blink_visible: true,
            cursor_blink_at: Instant::now(),
            worker_tx,
            worker_rx,
        };
        app.start_ticker(cx);
        // 配置已完整且密码已保存、但没有本地缓存时，后台自动同步一次。
        if app.should_auto_sync() {
            app.start_auto_sync(cx);
        }
        app
    }

    /// 约 120ms 刷新一次播放状态与后台同步事件。
    fn start_ticker(&mut self, cx: &mut Context<Self>) {
        let mut last = Instant::now();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                let now = Instant::now();
                let delta = now.duration_since(last).as_secs_f64().min(2.0);
                last = now;

                let _ = this.update(cx, |app, cx| {
                    let was_playing = app.engine.state().playing;
                    let ended = app.engine.tick(delta);
                    if ended {
                        app.advance_after_end(cx);
                    }
                    let mut had_events = false;
                    loop {
                        match app.worker_rx.try_recv() {
                            Ok(event) => {
                                had_events = true;
                                app.handle_worker_event(event, cx);
                            }
                            Err(mpsc::TryRecvError::Empty)
                            | Err(mpsc::TryRecvError::Disconnected) => break,
                        }
                    }
                    if was_playing || ended || app.engine.state().playing || had_events {
                        cx.notify();
                    }
                    if app.settings_form.focused.is_some()
                        && app.cursor_blink_at.elapsed() >= Duration::from_millis(530)
                    {
                        app.cursor_blink_visible = !app.cursor_blink_visible;
                        app.cursor_blink_at = Instant::now();
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// 重置光标闪烁计时并立即显示光标（聚焦、点击、按键、文本变化时调用）。
    pub(super) fn reset_cursor_blink(&mut self) {
        self.cursor_blink_visible = true;
        self.cursor_blink_at = Instant::now();
    }

    pub(super) fn set_view(&mut self, view: NavView, cx: &mut Context<Self>) {
        if self.active_view != view {
            self.active_view = view;
            log::info(format!("切换页面：{}", view.title()));
            cx.notify();
        }
    }

    /// 加载并播放 `tracks[index]`：先解析带认证的音频流地址或本地文件路径，再交给 libmpv。
    pub(super) fn play_index(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(track) = self.tracks.get(index).cloned() else {
            return;
        };
        let password = self.settings_form.effective_password();
        let uri = match resolve_track_uri(
            &track,
            &self.config.navidrome.server_url,
            &self.config.navidrome.username,
            password.as_deref(),
        ) {
            Ok(uri) => uri,
            Err(message) => {
                self.playback_error = Some(message.clone());
                log::warn(format!(
                    "无法播放 {} - {}：{}",
                    track.artist, track.title, message
                ));
                cx.notify();
                return;
            }
        };
        self.playback_error = None;
        self.queue.start(index);
        self.engine
            .load(index, &uri, track.duration_secs as f64);
        log::info(format!("开始播放：{} - {}", track.artist, track.title));
        cx.notify();
    }

    fn toggle_play(&mut self, cx: &mut Context<Self>) {
        if self.engine.state().current_index.is_none() {
            if let Some(first) = self.queue.first() {
                self.play_index(first, cx);
            }
            return;
        }
        self.engine.toggle();
        let playing = self.engine.state().playing;
        log::info(if playing { "继续播放" } else { "暂停播放" });
        cx.notify();
    }

    fn play_relative(&mut self, offset: isize, cx: &mut Context<Self>) {
        let index = match offset {
            -1 => self.queue.peek_previous(),
            1 => self.queue.peek_next(),
            _ => None,
        };
        if let Some(index) = index {
            self.play_index(index, cx);
        }
    }

    fn advance_after_end(&mut self, cx: &mut Context<Self>) {
        if let Some(next) = self.queue.peek_next() {
            self.play_index(next, cx);
        }
    }

    /// 从 SQLite 缓存重新加载歌曲列表与统计信息；失败时保留当前列表。
    pub(super) fn reload_library_from_cache(&mut self, cx: &mut Context<Self>) -> bool {
        match library::load_cached_library(&config::library_db_path()) {
            Ok((tracks, stats)) => {
                self.library_stats = stats;
                if tracks.is_empty() {
                    self.tracks = demo::demo_tracks();
                    self.tracks_are_demo = true;
                    log::info(format!(
                        "本地缓存为空，列表回到预览数据 {} 首",
                        self.tracks.len()
                    ));
                } else {
                    self.tracks = tracks;
                    self.tracks_are_demo = false;
                    log::info(format!("已从本地缓存加载歌曲 {} 首", self.tracks.len()));
                }
                // 曲库替换后旧索引失效：停止当前播放并按新列表重建队列。
                self.engine.stop();
                self.queue = PlayQueue::new((0..self.tracks.len()).collect());
                self.playback_error = None;
                log::info("曲库已替换，停止当前播放并重置播放队列");
                cx.notify();
                true
            }
            Err(error) => {
                log::warn(format!("读取本地曲库缓存失败：{error:#}"));
                false
            }
        }
    }
}

impl Render for MusicApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.engine.state().clone();
        let sidebar = self.render_sidebar(cx);
        let main = self.render_main(cx);
        let player_bar = self.render_player_bar(cx, &state);

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(theme::BG))
            .text_color(rgb(theme::TEXT))
            .font_family("Microsoft YaHei")
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h(px(0.))
                    .child(sidebar)
                    .child(main),
            )
            .child(player_bar)
    }
}
