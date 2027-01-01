//! Music One 主界面状态与协调层。
//!
//! 具体界面拆到 `app/` 子模块：
//! - `sidebar.rs`：左侧导航与曲库状态卡
//! - `views.rs`：顶部栏、全部歌曲列表、占位页
//! - `player_bar.rs`：底部播放条
//! - `settings.rs` / `settings_form.rs`：Navidrome 设置、测试连接与同步

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use gpui::{
    Bounds, Context, FocusHandle, Image, ImageFormat, IntoElement, Keystroke, Pixels, Render,
    ScrollStrategy, Subscription, UniformListScrollHandle, Window, WindowAppearance, div,
    prelude::*, px,
};

use crate::{
    core::{
        config::{self, AppConfig, BackgroundSource, ThemePreference},
        credential::CredentialStore,
        demo,
        download::DownloadError,
        library::{self, LibraryCache, LibraryStats},
        log,
        lyrics::Lyrics,
        models::{Album, Artist, Playlist, SourceKind, Track},
        navidrome::{NavidromeClient, ServerInfo},
        queue_store::QueueSnapshot,
        sync::{SyncProgress, SyncSummary},
    },
    platform::{self, TrayCommand},
    player::{
        MpvEngine, PlayQueue, PlaybackEngine, UnavailableEngine, resolve_track_uri,
    },
};

use super::{icons, theme};

mod background_settings;
mod cover_ui;
mod list_views;
mod lyrics_panel;
mod mini_player;
mod overlays;
mod player_bar;
mod playlist_drag;
mod playlist_sort;
mod search_box;
mod settings;
mod settings_form;
mod sidebar;
mod slider;
mod text_input;
mod titlebar;
mod views;

use background_settings::{BG_SLIDER_COUNT, BgSliderDrag};
use overlays::{
    ContextMenuState, GlobalNotice, ModalState, PlaylistContextMenuState, PlaylistOp,
    PlaylistOpResult, PlaylistSortDraft, PlaylistSortMenuState,
};
use playlist_drag::PlaylistDragUi;
use search_box::SearchBox;
use settings_form::SettingsForm;
use slider::{ProgressHold, SliderDragState};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum DetailView {
    Album(String),
    Artist(String),
    Playlist(String),
}

#[derive(Debug, Default)]
pub(super) struct SearchMatches {
    pub song_indices: Vec<usize>,
    pub album_indices: Vec<usize>,
    pub artist_indices: Vec<usize>,
}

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
    /// 收藏 star/unstar 后台请求结果：track_id、歌名、期望状态、结果。
    FavoriteFinished {
        track_id: String,
        title: String,
        desired: bool,
        result: Result<(), String>,
    },
    /// 单曲下载完成（或失败 / 同名已存在）。
    DownloadFinished {
        track_id: String,
        title: String,
        result: Result<PathBuf, DownloadError>,
    },
    /// Navidrome 歌单读写 / 刷新任务结果。
    PlaylistOpFinished {
        op: PlaylistOp,
        result: Result<PlaylistOpResult, String>,
    },
    /// 封面下载完成：cover_id 与缓存后的本地文件路径（失败为中文原因）。
    CoverReady {
        cover_id: String,
        result: Result<PathBuf, String>,
    },
    /// 歌词拉取完成：track_id 与 LRC 文本（None 表示无歌词）。
    LyricsLoaded {
        track_id: String,
        result: Result<Option<String>, String>,
    },
    /// 自定义壁纸后台处理完成：缓存指纹 key 与生成的缓存图路径（失败为中文原因）。
    BackgroundReady {
        key: String,
        result: Result<PathBuf, String>,
    },
    /// 原生「选择壁纸」对话框在后台线程返回：Some 为选中路径，None 为取消/关闭。
    WallpaperPicked(Option<PathBuf>),
}

#[derive(Debug, Default)]
pub(super) struct CoverState {
    pub paths: HashMap<String, PathBuf>,
    pub failed: HashSet<String>,
    pub queue: std::collections::VecDeque<String>,
    pub queued: HashSet<String>,
    pub in_flight: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NoticeKind {
    Info,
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
    albums: Vec<Album>,
    artists: Vec<Artist>,
    playlists: Vec<Playlist>,
    favorites: HashSet<String>,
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
    /// 顶部搜索框状态与焦点。
    search_box: SearchBox,
    search_focus: FocusHandle,
    search_focused: bool,
    search_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    search_matches: SearchMatches,
    /// 专辑 / 艺术家 / 歌单详情页（None 表示当前页面的列表态）。
    detail: Option<DetailView>,
    /// 当前歌曲是否已经提交过 scrobble（按曲库下标记录，切歌时重置）。
    scrobble_sent_for: Option<usize>,
    /// 播放进度条与音量条的窗口内边界，用于点击定位跳转/调节音量。
    progress_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    volume_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    /// 迷你播放器进度条的独立边界，避免与主播放条互相覆盖。
    mini_progress_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    /// 当前正在拖动的滑块（进度 / 迷你进度 / 音量）。
    slider_drag: Option<SliderDragState>,
    /// 设置页背景/玻璃滑杆：轨道边界、拖动状态。
    bg_slider_bounds: [Rc<RefCell<Option<Bounds<Pixels>>>>; BG_SLIDER_COUNT],
    bg_slider_drag: Option<BgSliderDrag>,
    /// 当前窗口背景图（默认预烘焙背景或已缓存的自定义壁纸）。
    background_image: Option<Arc<Image>>,
    /// 自定义壁纸后台处理状态：是否处理中、当前任务的缓存指纹、最近一次错误。
    background_processing: bool,
    background_job_key: Option<String>,
    background_error: Option<String>,
    /// 原生选择壁纸对话框是否已弹出（后台线程执行，避免阻塞窗口消息循环导致重入崩溃）。
    background_picker_open: bool,
    /// 进度条松手 seek 后的短暂显示保持，避免内核回传旧位置造成滑块回弹。
    progress_hold: Option<ProgressHold>,
    /// 音量拖动时上一次向播放内核发送预览音量的时间。
    volume_preview_last_at: Option<Instant>,
    /// 歌单自定义排序的拖拽状态（不进入独立编辑态，松手即自动保存）。
    playlist_drag: Option<PlaylistDragUi>,
    next_playlist_drag_id: u64,
    /// 拖拽结束后短暂抑制同一行的 click，避免松手时误触播放。
    suppress_playlist_click_until: Option<Instant>,
    /// 歌单排序列表滚动句柄与视口边界，用于拖拽时实时定位与边缘自动滚动。
    playlist_sort_scroll: UniformListScrollHandle,
    playlist_sort_list_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    worker_busy: Option<Operation>,
    sync_progress: Option<SyncProgress>,
    notice: Option<SettingsNotice>,
    /// 输入框光标闪烁状态：输入/移动光标/聚焦后重置为可见，静置后每 ~600ms 翻转一次。
    cursor_blink_visible: bool,
    cursor_blink_at: Instant,
    worker_tx: Sender<WorkerEvent>,
    worker_rx: Receiver<WorkerEvent>,
    /// 全局 Ctrl+K 聚焦搜索框等快捷键的按键拦截器（随 MusicApp 存活）。
    _search_shortcut: Subscription,
    /// 当前系统外观（用于「跟随系统」主题）。
    system_light: bool,
    _appearance_sub: Option<Subscription>,
    _bounds_sub: Option<Subscription>,
    /// 封面缓存状态（懒加载 + 有限并发下载）。
    cover_state: RefCell<CoverState>,
    /// 歌词面板状态。
    lyrics: Option<Lyrics>,
    lyrics_track_id: Option<String>,
    lyrics_loading: bool,
    lyrics_visible: bool,
    lyrics_current_line: Option<usize>,
    lyrics_scroll: UniformListScrollHandle,
    /// 迷你模式与普通窗口尺寸记忆。
    mini_mode: bool,
    normal_window_size: (f32, f32),
    setting_min_size: bool,
    /// 系统托盘命令接收端。
    tray_rx: Option<Receiver<TrayCommand>>,
    /// 静音前音量（用于恢复）。
    muted_volume: Option<f64>,
    /// 启动/刷新曲库后待恢复的播放进度（挂接窗口后执行）。
    pending_restore_position: Option<f64>,
    /// 队列页“清空队列”二次确认状态。
    queue_clear_confirm: bool,
    /// 上次把播放进度写入队列文件的时间（播放中定期保存）。
    last_queue_save: Instant,
    /// 全局轻提示（灵动岛雏形）：顶部居中胶囊，自动过期。
    toast: Option<GlobalNotice>,
    /// 歌曲列表右键菜单状态。
    context_menu: Option<ContextMenuState>,
    /// 歌单列表右键菜单状态。
    playlist_context_menu: Option<PlaylistContextMenuState>,
    /// 歌单详情「排序」下拉菜单状态。
    playlist_sort_menu: Option<PlaylistSortMenuState>,
    /// 当前居中弹层（输入 / 确认 / 查看信息 / 加入歌单 / 挑歌）。
    modal: Option<ModalState>,
    /// 弹层输入框（歌单名 / 弹层搜索）焦点与边界。
    modal_input_focus: FocusHandle,
    modal_input_focused: bool,
    modal_input_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    /// 正在下载中的歌曲 ID（防止同一首重复开任务）。
    downloading_tracks: HashSet<String>,
    /// 歌单写操作 / 刷新任务状态。
    playlist_write_busy: bool,
    list_refresh_busy: bool,
    detail_refresh_inflight: Option<String>,
    /// 歌单详情「排序」编辑态草稿。
    playlist_sort_draft: Option<PlaylistSortDraft>,
    _activation_sub: Option<Subscription>,
}

impl MusicApp {
    pub fn new(cx: &mut Context<Self>, config: AppConfig, system_light: bool) -> Self {
        let logo = Arc::new(Image::from_bytes(
            ImageFormat::Png,
            icons::LOGO_PNG.to_vec(),
        ));
        let initial_light = match config.theme {
            ThemePreference::Dark => false,
            ThemePreference::Light => true,
            ThemePreference::System => system_light,
        };
        theme::set_light(initial_light);
        theme::set_glass_tuning(
            config.background.glass_transparency,
            config.background.glass_highlight,
        );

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
        let extras = library::load_cached_extras(&db_path);
        let favorites: HashSet<String> = extras.favorite_track_ids.into_iter().collect();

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
        let mini_progress_bounds = Rc::new(RefCell::new(None));
        let playlist_sort_list_bounds = Rc::new(RefCell::new(None));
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
        let default_queue = PlayQueue::new((0..tracks.len()).collect());
        let (queue, pending_restore_position) = if tracks_are_demo {
            (default_queue, None)
        } else {
            match QueueSnapshot::load_from(&config::queue_path()) {
                Ok(snapshot) => {
                    let resolved = snapshot.resolve(&tracks);
                    let restore_position = resolved.queue.current().map(|_| resolved.position_secs);
                    log::info(format!(
                        "已恢复上次播放队列：{} 首（{}，{}）",
                        resolved.queue.len(),
                        if resolved.queue.shuffle() { "随机开启" } else { "随机关闭" },
                        resolved.queue.repeat_mode().label()
                    ));
                    (resolved.queue, restore_position)
                }
                Err(_) => (default_queue, None),
            }
        };
        let search_focus = cx.focus_handle();
        let modal_input_focus = cx.focus_handle();
        let weak_self = cx.weak_entity();
        let search_shortcut = cx.intercept_keystrokes(move |event, window, cx| {
            let keystroke = event.keystroke.clone();
            let handled = weak_self
                .update(cx, |app, cx| {
                    app.handle_global_shortcut(&keystroke, window, cx)
                })
                .unwrap_or(false);
            if handled {
                cx.stop_propagation();
            }
        });
        let default_window_size = (
            config.window.width.max(1024.0),
            config.window.height.max(660.0),
        );
        let tray_rx = platform::start_tray().map(|service| service.commands);

        let mut app = Self {
            config,
            active_view: NavView::Songs,
            tracks,
            albums: extras.albums,
            artists: extras.artists,
            playlists: extras.playlists,
            favorites,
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
            search_box: SearchBox::new(),
            search_focus,
            search_focused: false,
            search_bounds: Rc::new(RefCell::new(None)),
            search_matches: SearchMatches::default(),
            detail: None,
            scrobble_sent_for: None,
            progress_bounds,
            volume_bounds,
            mini_progress_bounds,
            slider_drag: None,
            bg_slider_bounds: std::array::from_fn(|_| Rc::new(RefCell::new(None))),
            bg_slider_drag: None,
            background_image: None,
            background_processing: false,
            background_job_key: None,
            background_error: None,
            background_picker_open: false,
            progress_hold: None,
            volume_preview_last_at: None,
            playlist_drag: None,
            next_playlist_drag_id: 0,
            suppress_playlist_click_until: None,
            playlist_sort_scroll: UniformListScrollHandle::new(),
            playlist_sort_list_bounds,
            worker_busy: None,
            sync_progress: None,
            notice,
            cursor_blink_visible: true,
            cursor_blink_at: Instant::now(),
            worker_tx,
            worker_rx,
            _search_shortcut: search_shortcut,
            system_light,
            _appearance_sub: None,
            _bounds_sub: None,
            cover_state: RefCell::new(CoverState::default()),
            lyrics: None,
            lyrics_track_id: None,
            lyrics_loading: false,
            lyrics_visible: false,
            lyrics_current_line: None,
            lyrics_scroll: UniformListScrollHandle::new(),
            mini_mode: false,
            normal_window_size: default_window_size,
            setting_min_size: false,
            tray_rx,
            muted_volume: None,
            pending_restore_position,
            queue_clear_confirm: false,
            last_queue_save: Instant::now(),
            toast: None,
            context_menu: None,
            playlist_context_menu: None,
            playlist_sort_menu: None,
            modal: None,
            modal_input_focus,
            modal_input_focused: false,
            modal_input_bounds: Rc::new(RefCell::new(None)),
            downloading_tracks: HashSet::new(),
            playlist_write_busy: false,
            list_refresh_busy: false,
            detail_refresh_inflight: None,
            playlist_sort_draft: None,
            _activation_sub: None,
        };
        app.init_background(cx);
        app.start_ticker(cx);
        // 配置已完整且密码已保存、但没有本地缓存时，后台自动同步一次。
        if app.should_auto_sync() {
            app.start_auto_sync(cx);
        }
        app
    }

    /// 窗口创建后挂接系统外观/窗口尺寸观察器，并立即套用配置主题。
    pub(crate) fn attach_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.system_light = matches!(window.appearance(), WindowAppearance::Light);
        self.apply_theme(cx);
        let weak = cx.weak_entity();
        let appearance_sub = window.observe_window_appearance(move |window, cx| {
            let light = matches!(window.appearance(), WindowAppearance::Light);
            let _ = weak.update(cx, |app, cx| {
                app.system_light = light;
                if app.config.theme == ThemePreference::System {
                    app.apply_theme(cx);
                }
            });
        });
        self._appearance_sub = Some(appearance_sub);

        let bounds_sub = cx.observe_window_bounds(window, move |app, window, _cx| {
            app.handle_window_bounds(window);
        });
        self._bounds_sub = Some(bounds_sub);

        self._activation_sub = Some(cx.observe_window_activation(window, |app, window, cx| {
            if window.is_window_active() {
                if app.active_view == NavView::Playlists {
                    app.refresh_playlists_for_current_page(cx);
                }
            } else {
                // 窗口失焦时系统可能不再派发鼠标松开事件，主动收尾避免控件或排序拖拽卡住。
                app.finish_active_drags(cx);
            }
        }));

        let weak_close = cx.weak_entity();
        window.on_window_should_close(cx, move |_window, cx| {
            weak_close
                .update(cx, |app, cx| app.request_window_close(cx))
                .unwrap_or(true)
        });

        self.restore_paused_playback(cx);
    }

    fn resolve_light(&self) -> bool {
        match self.config.theme {
            ThemePreference::Dark => false,
            ThemePreference::Light => true,
            ThemePreference::System => self.system_light,
        }
    }

    fn apply_theme(&mut self, cx: &mut Context<Self>) {
        let light = self.resolve_light();
        theme::set_light(light);
        self.reload_background_for_theme(light);
        crate::apply_titlebar_theme();
        cx.notify();
    }

    pub(super) fn set_theme_preference(
        &mut self,
        preference: ThemePreference,
        cx: &mut Context<Self>,
    ) {
        if self.config.theme == preference {
            return;
        }
        self.config.theme = preference;
        if let Err(error) = self.config.save_to(&config::config_path()) {
            log::warn(format!("保存主题配置失败：{error:#}"));
        }
        log::info(format!("切换主题：{}", theme_preference_label(preference)));
        self.apply_theme(cx);
    }

    /// 设置页开关：是否在「全部歌曲」页显示「随机播放全部」按钮（默认关闭）。
    pub(super) fn set_show_random_all(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.config.show_random_all == enabled {
            return;
        }
        self.config.show_random_all = enabled;
        if let Err(error) = self.config.save_to(&config::config_path()) {
            log::warn(format!("保存随机播放全部设置失败：{error:#}"));
        }
        log::info(format!(
            "「随机播放全部」按钮：{}",
            if enabled { "显示" } else { "隐藏" }
        ));
        cx.notify();
    }

    /// 处理窗口尺寸变化：普通模式保持最小 1024×660，迷你模式允许紧凑尺寸。
    fn handle_window_bounds(&mut self, window: &mut Window) {
        if self.mini_mode || self.setting_min_size {
            return;
        }
        let bounds = window.window_bounds().get_bounds();
        let width = bounds.size.width.as_f32();
        let height = bounds.size.height.as_f32();
        if width < 1023.5 || height < 659.5 {
            self.setting_min_size = true;
            let target_w = width.max(1024.0);
            let target_h = height.max(660.0);
            window.resize(gpui::size(px(target_w), px(target_h)));
            self.setting_min_size = false;
            return;
        }
        self.normal_window_size = (width, height);
    }

    /// 全局快捷键：Ctrl+K 搜索；非输入状态支持空格播放暂停、Ctrl+方向键切歌/音量、
    /// Ctrl+L 歌词、Ctrl+Shift+M 迷你模式、M 静音。
    pub(super) fn handle_global_shortcut(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let modifiers = keystroke.modifiers;
        let key = keystroke.key.to_ascii_lowercase();
        let control = modifiers.control;
        let alt = modifiers.alt;
        let shift = modifiers.shift;

        if key == "escape" {
            if self.playlist_drag.is_some() {
                self.cancel_playlist_drag_restore(cx);
                return true;
            }
            if self.modal.is_some() {
                self.close_modal(window, cx);
                return true;
            }
            if self.context_menu.is_some()
                || self.playlist_context_menu.is_some()
                || self.playlist_sort_menu.is_some()
            {
                self.close_context_menu(cx);
                return true;
            }
        }
        // 弹层打开时，底层搜索框与全局快捷键不生效，避免操作弹层时误触播放。
        if self.modal.is_some() {
            return false;
        }

        // Ctrl+K 在任意状态下都能跳到搜索框。
        if control && !alt && !shift && key == "k" {
            self.focus_search(window, cx);
            return true;
        }
        // Ctrl+L（歌词）与 Ctrl+Shift+M（迷你模式）不参与文本编辑，输入框聚焦时也生效。
        if control && !alt {
            if !shift && key == "l" {
                self.toggle_lyrics(cx);
                return true;
            }
            if shift && key == "m" {
                self.toggle_mini_mode(window, cx);
                return true;
            }
        }

        // 正在输入搜索框/设置表单/弹层输入框时不拦截普通字符和空格。
        if self.search_focused || self.settings_form.focused.is_some() || self.modal_input_focused {
            return false;
        }

        if control && !alt {
            match key.as_str() {
                "left" => {
                    self.play_relative(-1, cx);
                    return true;
                }
                "right" => {
                    self.play_relative(1, cx);
                    return true;
                }
                "up" => {
                    self.adjust_volume(5.0, cx);
                    return true;
                }
                "down" => {
                    self.adjust_volume(-5.0, cx);
                    return true;
                }
                "l" if !shift => {
                    self.toggle_lyrics(cx);
                    return true;
                }
                "m" if shift => {
                    self.toggle_mini_mode(window, cx);
                    return true;
                }
                _ => {}
            }
        }

        if !control && !alt && !shift {
            match key.as_str() {
                "space" => {
                    self.toggle_play(cx);
                    return true;
                }
                "m" => {
                    self.toggle_mute(cx);
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    /// 关闭窗口/托盘退出前的统一收尾：保存队列；若歌单排序尚未同步，拦截退出并弹确认框。
    pub(super) fn request_window_close(&mut self, cx: &mut Context<Self>) -> bool {
        self.save_queue();
        if let Some(playlist_name) = self.unsynced_sort_playlist_name() {
            log::info(format!(
                "关窗时存在未同步的歌单排序：《{}》，等待用户确认",
                playlist_name
            ));
            self.open_unsynced_sort_close_confirm(playlist_name, cx);
            return false;
        }
        true
    }

    fn handle_tray_command(&mut self, command: TrayCommand, cx: &mut Context<Self>) {
        match command {
            TrayCommand::TogglePlay => self.toggle_play(cx),
            TrayCommand::Previous => self.play_relative(-1, cx),
            TrayCommand::Next => self.play_relative(1, cx),
            TrayCommand::Quit => {
                if !self.request_window_close(cx) {
                    return;
                }
                log::info("从系统托盘退出 Music One");
                cx.quit();
            }
        }
    }

    pub(super) fn toggle_lyrics(&mut self, cx: &mut Context<Self>) {
        self.lyrics_visible = !self.lyrics_visible;
        log::info(if self.lyrics_visible {
            "显示歌词面板"
        } else {
            "隐藏歌词面板"
        });
        cx.notify();
    }

    pub(super) fn toggle_mini_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 切换窗口形态时清理任何进行中的拖拽，避免旧坐标/旧悬停状态残留。
        self.finish_slider_drag(cx);
        self.cancel_playlist_drag_restore(cx);
        self.progress_hold = None;
        self.volume_preview_last_at = None;
        if self.mini_mode {
            self.mini_mode = false;
            platform::set_always_on_top(false);
            let (width, height) = self.normal_window_size;
            window.resize(gpui::size(px(width.max(1024.0)), px(height.max(660.0))));
            log::info("退出迷你模式");
        } else {
            let bounds = window.window_bounds().get_bounds();
            let width = bounds.size.width.as_f32();
            let height = bounds.size.height.as_f32();
            if width >= 1024.0 && height >= 660.0 {
                self.normal_window_size = (width, height);
            }
            self.mini_mode = true;
            platform::set_always_on_top(true);
            window.resize(gpui::size(px(420.0), px(150.0)));
            log::info("进入迷你模式");
        }
        cx.notify();
    }

    fn adjust_volume(&mut self, delta: f64, cx: &mut Context<Self>) {
        self.muted_volume = None;
        let current = self.engine.state().volume;
        let next = (current + delta).clamp(0.0, 100.0);
        self.set_volume(next, cx);
    }

    pub(super) fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        if let Some(previous) = self.muted_volume.take() {
            self.engine.set_volume(previous);
            log::info(format!("取消静音：音量 {previous:.0}%"));
        } else {
            let current = self.engine.state().volume;
            self.muted_volume = Some(current);
            self.engine.set_volume(0.0);
            log::info("静音");
        }
        cx.notify();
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
                    app.maybe_scrobble_current();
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
                    let mut tray_commands = Vec::new();
                    if let Some(rx) = &app.tray_rx {
                        while let Ok(command) = rx.try_recv() {
                            tray_commands.push(command);
                        }
                    }
                    for command in tray_commands {
                        had_events = true;
                        app.handle_tray_command(command, cx);
                    }
                    app.update_lyrics_highlight();
                    if let Some(toast) = &app.toast {
                        if Instant::now() >= toast.expires_at {
                            app.toast = None;
                            had_events = true;
                        }
                    }
                    if app.engine.state().playing
                        && app.queue.current().is_some()
                        && app.last_queue_save.elapsed() >= Duration::from_secs(10)
                    {
                        app.save_queue();
                        app.last_queue_save = Instant::now();
                    }
                    if was_playing || ended || app.engine.state().playing || had_events {
                        cx.notify();
                    }
                    if (app.settings_form.focused.is_some()
                        || app.search_focused
                        || app.modal_input_focused)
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

    /// 随播放进度更新歌词高亮行并滚动到该行。
    fn update_lyrics_highlight(&mut self) {
        let Some(lyrics) = self.lyrics.as_ref() else {
            if self.lyrics_current_line.is_some() {
                self.lyrics_current_line = None;
            }
            return;
        };
        if !lyrics.synced {
            return;
        }
        let position_ms = (self.engine.state().position_secs.max(0.0) * 1000.0) as u64;
        let next = lyrics.current_line(position_ms);
        if next != self.lyrics_current_line {
            self.lyrics_current_line = next;
            if let Some(index) = next {
                self.lyrics_scroll
                    .scroll_to_item(index, ScrollStrategy::Center);
            }
        }
    }

    /// 切换歌曲时加载歌词：先读本地缓存 `.lrc`，没有则后台请求 OpenSubsonic 歌词并写缓存。
    pub(super) fn load_lyrics_for(&mut self, track: &Track, cx: &mut Context<Self>) {
        self.lyrics = None;
        self.lyrics_current_line = None;
        self.lyrics_track_id = Some(track.id.clone());
        self.lyrics_loading = false;
        if self.tracks_are_demo || !matches!(track.source, SourceKind::Navidrome) {
            cx.notify();
            return;
        }
        let path = config::lyrics_dir().join(format!(
            "{}.lrc",
            crate::core::lyrics::cache_key(&track.id)
        ));
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Some(parsed) = Lyrics::parse_lrc(&text) {
                self.lyrics = Some(parsed);
                cx.notify();
                return;
            }
        }
        let Some((url, username, password)) = self.navidrome_credentials() else {
            cx.notify();
            return;
        };
        self.lyrics_loading = true;
        let tx = self.worker_tx.clone();
        let song_id = track.id.clone();
        let track_id = track.id.clone();
        std::thread::spawn(move || {
            let result = match NavidromeClient::new(&url, &username, &password) {
                Ok(client) => client.get_lyrics_text(&song_id).map_err(|error| error.to_string()),
                Err(error) => Err(error.to_string()),
            };
            let _ = tx.send(WorkerEvent::LyricsLoaded { track_id, result });
        });
        cx.notify();
    }

    fn handle_lyrics_loaded(
        &mut self,
        track_id: String,
        result: Result<Option<String>, String>,
        cx: &mut Context<Self>,
    ) {
        if self.lyrics_track_id.as_deref() != Some(track_id.as_str()) {
            return;
        }
        self.lyrics_loading = false;
        match result {
            Ok(Some(text)) => {
                if let Some(parsed) = Lyrics::parse_lrc(&text) {
                    let dir = config::lyrics_dir();
                    if std::fs::create_dir_all(&dir).is_ok() {
                        let path = dir.join(format!(
                            "{}.lrc",
                            crate::core::lyrics::cache_key(&track_id)
                        ));
                        let _ = std::fs::write(&path, parsed.to_lrc());
                    }
                    log::info(format!("歌词已加载：{} 行", parsed.lines.len()));
                    self.lyrics = Some(parsed);
                    self.lyrics_current_line = None;
                }
            }
            Ok(None) => {
                log::info("当前歌曲没有可用歌词");
            }
            Err(error) => {
                log::warn(format!("获取歌词失败：{error}"));
            }
        }
        cx.notify();
    }

    /// 重置光标闪烁计时并立即显示光标（聚焦、点击、按键、文本变化时调用）。
    pub(super) fn reset_cursor_blink(&mut self) {
        self.cursor_blink_visible = true;
        self.cursor_blink_at = Instant::now();
    }

    pub(super) fn set_view(&mut self, view: NavView, cx: &mut Context<Self>) {
        let had_search = self.search_box.is_active() || self.search_focused;
        let changed = self.active_view != view || self.detail.is_some() || had_search;
        self.leave_playlist_sort_on_navigation(cx);
        self.active_view = view;
        self.detail = None;
        self.context_menu = None;
        self.clear_search();
        if changed {
            log::info(format!("切换页面：{}", view.title()));
            cx.notify();
        }
        if view == NavView::Playlists {
            self.refresh_playlists_for_current_page(cx);
        }
    }

    pub(super) fn clear_search(&mut self) {
        let had_query = !self.search_box.query.is_empty();
        self.search_box.clear();
        self.search_focused = false;
        self.search_matches = SearchMatches::default();
        if had_query {
            log::info("清空搜索");
        }
    }

    pub(super) fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_form.blur();
        self.search_focused = true;
        self.search_box.focus();
        self.search_focus.focus(window, cx);
        self.reset_cursor_blink();
        cx.notify();
    }

    /// 根据搜索框内容重新计算歌曲 / 专辑 / 艺术家匹配下标。
    pub(super) fn refresh_search_results(&mut self) {
        let query = self.search_box.trimmed().to_lowercase();
        if query.is_empty() {
            self.search_matches = SearchMatches::default();
            return;
        }
        let contains = |text: &str| text.to_lowercase().contains(&query);
        let song_indices = self
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, track)| {
                contains(&track.title) || contains(&track.artist) || contains(&track.album)
            })
            .map(|(index, _)| index)
            .collect();
        let album_indices = self
            .albums
            .iter()
            .enumerate()
            .filter(|(_, album)| contains(&album.name) || contains(&album.artist))
            .map(|(index, _)| index)
            .collect();
        let artist_indices = self
            .artists
            .iter()
            .enumerate()
            .filter(|(_, artist)| contains(&artist.name))
            .map(|(index, _)| index)
            .collect();
        self.search_matches = SearchMatches {
            song_indices,
            album_indices,
            artist_indices,
        };
        log::info(format!(
            "搜索「{}」：歌曲 {}、专辑 {}、艺术家 {}",
            self.search_box.trimmed(),
            self.search_matches.song_indices.len(),
            self.search_matches.album_indices.len(),
            self.search_matches.artist_indices.len()
        ));
    }

    pub(super) fn open_detail(
        &mut self,
        detail: DetailView,
        view: NavView,
        cx: &mut Context<Self>,
    ) {
        self.leave_playlist_sort_on_navigation(cx);
        self.active_view = view;
        self.detail = Some(detail.clone());
        self.context_menu = None;
        self.clear_search();
        log::info(format!("打开{}详情", view.title()));
        cx.notify();
        if let DetailView::Playlist(playlist_id) = detail {
            self.auto_refresh_playlist(&playlist_id, cx);
        } else if view == NavView::Playlists {
            self.auto_refresh_playlists(cx);
        }
    }

    pub(super) fn close_detail(&mut self, cx: &mut Context<Self>) {
        if self.detail.take().is_some() {
            self.context_menu = None;
            self.leave_playlist_sort_on_navigation(cx);
            cx.notify();
            if self.active_view == NavView::Playlists {
                self.auto_refresh_playlists(cx);
            }
        }
    }

    /// 用给定曲库下标顺序替换播放队列，并从 `target`（全局下标）开始播放。
    ///
    /// 随机模式开启时：点击的歌曲立即播放，其余曲目随机排到后面。
    pub(super) fn play_in_context(
        &mut self,
        indices: Vec<usize>,
        target: usize,
        cx: &mut Context<Self>,
    ) {
        if !indices.contains(&target) || self.tracks.get(target).is_none() {
            return;
        }
        let repeat = self.queue.repeat_mode();
        let shuffle = self.queue.shuffle();
        self.queue = PlayQueue::from_list_clicked(indices, target, shuffle, repeat);
        self.queue_clear_confirm = false;
        if let Some(position) = self.queue.position() {
            self.play_queue_position(position, cx);
        } else {
            self.play_track_index(target, cx);
        }
    }

    /// 随机播放全部：以当前全部歌曲为新队列，开启随机并从第一首随机曲开始播放。
    pub(super) fn play_shuffle_all(&mut self, cx: &mut Context<Self>) {
        if self.tracks.is_empty() {
            return;
        }
        let repeat = self.queue.repeat_mode();
        let mut queue = PlayQueue::new((0..self.tracks.len()).collect());
        queue.set_repeat(repeat);
        queue.shuffle_all();
        self.queue = queue;
        self.queue_clear_confirm = false;
        log::info(format!("随机播放全部：共 {} 首", self.tracks.len()));
        self.play_queue_position(0, cx);
    }

    /// 按当前队列顺序播放指定位置（支持同一首歌重复排队）。
    pub(super) fn play_queue_position(&mut self, position: usize, cx: &mut Context<Self>) {
        if !self.queue.set_position(position) {
            return;
        }
        let Some(index) = self.queue.current() else {
            return;
        };
        self.play_track_index(index, cx);
    }

    pub(super) fn toggle_repeat(&mut self, cx: &mut Context<Self>) {
        let mode = self.queue.cycle_repeat();
        log::info(format!("循环模式：{}", mode.label()));
        self.save_queue();
        cx.notify();
    }

    pub(super) fn toggle_shuffle(&mut self, cx: &mut Context<Self>) {
        let target = !self.queue.shuffle();
        let enabled = self.queue.set_shuffle(target);
        log::info(format!(
            "随机播放：{}",
            if enabled { "开启" } else { "关闭（恢复原队列顺序）" }
        ));
        self.save_queue();
        cx.notify();
    }

    /// 从队列移除指定位置；若移除的是正在播放的曲目，自动播放下一首或停止。
    pub(super) fn remove_queue_item(&mut self, position: usize, cx: &mut Context<Self>) {
        let Some(outcome) = self.queue.remove_at(position) else {
            return;
        };
        self.queue_clear_confirm = false;
        log::info(format!("从队列移除第 {} 首", position + 1));
        if outcome.removed_current {
            if let Some(next_position) = outcome.next_position {
                self.play_queue_position(next_position, cx);
            } else {
                self.engine.stop();
                self.playback_error = None;
                self.scrobble_sent_for = None;
                log::info("当前曲目已从队列移除且队列为空，停止播放");
                self.save_queue();
                cx.notify();
            }
        } else {
            self.save_queue();
            cx.notify();
        }
    }

    /// 队列页上移 / 下移一项（`delta` 为 -1 或 1），播放不中断。
    pub(super) fn move_queue_item(&mut self, position: usize, delta: isize, cx: &mut Context<Self>) {
        let moved = match delta {
            d if d < 0 => self.queue.move_up(position),
            d if d > 0 => self.queue.move_down(position),
            _ => false,
        };
        if moved {
            log::info(format!(
                "调整队列顺序：第 {} 首{}",
                position + 1,
                if delta < 0 { "上移" } else { "下移" }
            ));
            self.save_queue();
            cx.notify();
        }
    }

    pub(super) fn request_clear_queue(&mut self, cx: &mut Context<Self>) {
        if !self.queue.is_empty() && !self.queue_clear_confirm {
            self.queue_clear_confirm = true;
            cx.notify();
        }
    }

    pub(super) fn cancel_clear_queue(&mut self, cx: &mut Context<Self>) {
        if self.queue_clear_confirm {
            self.queue_clear_confirm = false;
            cx.notify();
        }
    }

    pub(super) fn confirm_clear_queue(&mut self, cx: &mut Context<Self>) {
        self.queue.clear();
        self.queue_clear_confirm = false;
        self.engine.stop();
        self.playback_error = None;
        self.scrobble_sent_for = None;
        log::info("已清空播放队列并停止播放");
        self.save_queue();
        cx.notify();
    }

    pub(super) fn save_queue(&self) {
        let state = self.engine.state();
        let position_secs = if self.queue.current().is_some()
            && state.current_index == self.queue.current()
        {
            state.position_secs
        } else {
            0.0
        };
        let snapshot = QueueSnapshot::from_queue(&self.queue, &self.tracks, position_secs);
        if let Err(error) = snapshot.save_to(&config::queue_path()) {
            log::warn(format!("保存播放队列失败：{error:#}"));
        }
    }

    /// 启动或刷新曲库后，把上次听的那首歌加载到上次进度并保持暂停。
    fn restore_paused_playback(&mut self, cx: &mut Context<Self>) {
        let Some(saved_position) = self.pending_restore_position.take() else {
            return;
        };
        if self.tracks_are_demo {
            return;
        }
        let Some(index) = self.queue.current() else {
            cx.notify();
            return;
        };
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
                log::warn(format!("恢复上次播放位置失败：{message}"));
                cx.notify();
                return;
            }
        };
        let duration = track.duration_secs as f64;
        let start = clamp_restore_position(saved_position, duration);
        self.engine.load_paused(index, &uri, duration, start);
        self.playback_error = None;
        self.scrobble_sent_for = None;
        self.load_lyrics_for(&track, cx);
        log::info(format!(
            "已恢复上次播放进度：{} - {}（{:.0} 秒，暂停）",
            track.artist, track.title, start
        ));
        self.last_queue_save = Instant::now();
        cx.notify();
    }

    fn navidrome_credentials(&self) -> Option<(String, String, String)> {
        if self.tracks_are_demo {
            return None;
        }
        let password = self.settings_form.effective_password()?;
        let server_url = self.config.navidrome.server_url.clone();
        let username = self.config.navidrome.username.clone();
        if server_url.trim().is_empty() || username.trim().is_empty() {
            return None;
        }
        Some((server_url, username, password))
    }

    /// 在后台线程提交正在播放 / 完整播放（scrobble）上报，不阻塞界面。
    fn spawn_scrobble(&self, track: &Track, submission: bool) {
        if track.source != SourceKind::Navidrome || self.tracks_are_demo {
            return;
        }
        let Some((server_url, username, password)) = self.navidrome_credentials() else {
            return;
        };
        let song_id = track.id.clone();
        let title = track.title.clone();
        let spawn = std::thread::Builder::new()
            .name("navidrome-scrobble".into())
            .spawn(move || {
                match NavidromeClient::new(&server_url, &username, &password) {
                    Ok(client) => {
                        if let Err(error) = client.scrobble(&song_id, submission) {
                            log::warn(format!(
                                "播放上报失败（{}）：{}",
                                if submission { "完整播放" } else { "正在播放" },
                                error
                            ));
                        } else if submission {
                            log::info(format!("已上报播放记录：{title}"));
                        }
                    }
                    Err(error) => log::warn(format!("播放上报客户端初始化失败：{error}")),
                }
            });
        if let Err(error) = spawn {
            log::warn(format!("启动播放上报线程失败：{error}"));
        }
    }

    /// 播放达到一半时长或 4 分钟（取较早者）时提交一次 scrobble。
    pub(super) fn maybe_scrobble_current(&mut self) {
        let state = self.engine.state();
        let Some(index) = state.current_index else {
            return;
        };
        if self.scrobble_sent_for == Some(index) {
            return;
        }
        let duration = if state.duration_secs > 0.0 {
            state.duration_secs
        } else {
            self.tracks
                .get(index)
                .map(|track| track.duration_secs as f64)
                .unwrap_or(0.0)
        };
        if duration <= 0.0 {
            return;
        }
        let threshold = (duration * 0.5).min(240.0);
        if state.position_secs >= threshold {
            self.scrobble_sent_for = Some(index);
            if let Some(track) = self.tracks.get(index).cloned() {
                self.spawn_scrobble(&track, true);
            }
        }
    }

    /// 收藏 / 取消收藏当前正在播放的歌曲。
    pub(super) fn toggle_current_favorite(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.engine.state().current_index else {
            return;
        };
        self.toggle_favorite_at(index, cx);
    }

    pub(super) fn toggle_favorite_at(&mut self, track_index: usize, cx: &mut Context<Self>) {
        let Some(track) = self.tracks.get(track_index).cloned() else {
            return;
        };
        if track.source != SourceKind::Navidrome || self.tracks_are_demo {
            log::info("预览歌曲不支持收藏");
            self.show_toast(NoticeKind::Info, "预览歌曲不支持收藏", cx);
            return;
        }
        let Some((server_url, username, password)) = self.navidrome_credentials() else {
            log::warn("收藏失败：缺少 Navidrome 连接信息或密码");
            self.show_toast(NoticeKind::Error, "收藏失败：缺少 Navidrome 连接信息或密码", cx);
            return;
        };
        let target = !self.favorites.contains(&track.id);
        if target {
            self.favorites.insert(track.id.clone());
        } else {
            self.favorites.remove(&track.id);
        }
        if let Ok(cache) = LibraryCache::open(&config::library_db_path()) {
            if let Err(error) = cache.set_favorite(&track.id, target) {
                log::warn(format!("写入本地收藏缓存失败：{error:#}"));
            }
        }
        log::info(format!(
            "{}收藏：{} - {}",
            if target { "添加" } else { "取消" },
            track.artist,
            track.title
        ));
        let tx = self.worker_tx.clone();
        let track_id = track.id.clone();
        let title = track.title.clone();
        let spawn = std::thread::Builder::new()
            .name("navidrome-star".into())
            .spawn(move || {
                let result = match NavidromeClient::new(&server_url, &username, &password) {
                    Ok(client) => client.set_song_star(&track_id, target).map_err(|e| e.to_string()),
                    Err(error) => Err(error.to_string()),
                };
                let _ = tx.send(WorkerEvent::FavoriteFinished {
                    track_id,
                    title,
                    desired: target,
                    result,
                });
            });
        if let Err(error) = spawn {
            log::warn(format!("启动收藏请求线程失败：{error}"));
        }
        cx.notify();
    }

    /// 加载并播放 `tracks[index]`：先解析带认证的音频流地址或本地文件路径，再交给 libmpv。
    /// 队列当前位置由调用方（`play_queue_position` / `play_in_context`）设置。
    fn play_track_index(&mut self, index: usize, cx: &mut Context<Self>) {
        // 点歌后退出输入状态，避免空格 / M 等全局快捷键继续被输入框吞掉。
        if self.search_focused || self.settings_form.focused.is_some() {
            self.search_box.blur();
            self.search_focused = false;
            self.settings_form.blur();
        }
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
        self.engine.load(index, &uri, track.duration_secs as f64);
        self.scrobble_sent_for = None;
        self.spawn_scrobble(&track, false);
        self.save_queue();
        self.load_lyrics_for(&track, cx);
        log::info(format!(
            "开始播放：{} - {}（队列第 {}/{} 首，{}，{}）",
            track.artist,
            track.title,
            self.queue.position().map(|p| p + 1).unwrap_or(0),
            self.queue.len(),
            self.queue.repeat_mode().label(),
            if self.queue.shuffle() { "随机开启" } else { "随机关闭" }
        ));
        cx.notify();
    }

    fn toggle_play(&mut self, cx: &mut Context<Self>) {
        let state = self.engine.state().clone();
        if state.current_index.is_none() {
            let position = self
                .queue
                .position()
                .or_else(|| if self.queue.is_empty() { None } else { Some(0) });
            if let Some(position) = position {
                self.play_queue_position(position, cx);
            }
            return;
        }
        // 队列播完后停在末尾（或恢复的进度已到曲尾）：再按播放从头重播当前曲。
        let at_end = !state.playing
            && state.duration_secs > 0.0
            && state.position_secs >= state.duration_secs - 0.5;
        if at_end {
            if let Some(position) = self.queue.position() {
                self.play_queue_position(position, cx);
            }
            return;
        }
        self.engine.toggle();
        let playing = self.engine.state().playing;
        log::info(if playing { "继续播放" } else { "暂停播放" });
        self.save_queue();
        cx.notify();
    }

    fn play_relative(&mut self, offset: isize, cx: &mut Context<Self>) {
        let position = match offset {
            -1 => self.queue.previous_position(),
            1 => self.queue.next_position(),
            _ => None,
        };
        if let Some(position) = position {
            self.play_queue_position(position, cx);
        } else {
            log::info(format!(
                "已到队列{}（{}），未切换曲目",
                if offset < 0 { "开头" } else { "末尾" },
                self.queue.repeat_mode().label()
            ));
        }
    }

    fn advance_after_end(&mut self, cx: &mut Context<Self>) {
        if let Some(next_position) = self.queue.next_after_end_position() {
            self.play_queue_position(next_position, cx);
        } else {
            log::info("队列播放结束（循环关闭），停在当前曲目末尾");
            self.save_queue();
            cx.notify();
        }
    }

    /// 从 SQLite 缓存重新加载歌曲列表与统计信息；失败时保留当前列表。
    pub(super) fn reload_library_from_cache(&mut self, cx: &mut Context<Self>) -> bool {
        match library::load_cached_library(&config::library_db_path()) {
            Ok((tracks, stats)) => {
                self.library_stats = stats;
                let extras = library::load_cached_extras(&config::library_db_path());
                self.albums = extras.albums;
                self.artists = extras.artists;
                self.playlists = extras.playlists;
                self.favorites = extras.favorite_track_ids.into_iter().collect();
                self.detail = None;
                self.refresh_search_results();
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
                // 若队列文件存在，保留原顺序/随机序/循环模式，并把上次曲目恢复到原进度（暂停）。
                self.engine.stop();
                let full_queue = PlayQueue::new((0..self.tracks.len()).collect());
                let restore_position = if self.tracks_are_demo {
                    self.queue = full_queue;
                    None
                } else {
                    match QueueSnapshot::load_from(&config::queue_path()) {
                        Ok(snapshot) => {
                            let resolved = snapshot.resolve(&self.tracks);
                            let restore = resolved.queue.current().map(|_| resolved.position_secs);
                            self.queue = resolved.queue;
                            restore
                        }
                        Err(_) => {
                            self.queue = full_queue;
                            None
                        }
                    }
                };
                self.pending_restore_position = restore_position;
                self.queue_clear_confirm = false;
                self.playback_error = None;
                self.scrobble_sent_for = None;
                log::info(format!(
                    "曲库已刷新，已停止当前播放并按新曲库重置播放队列（{} 首）",
                    self.queue.len()
                ));
                if self.pending_restore_position.is_some() {
                    self.restore_paused_playback(cx);
                }
                self.save_queue();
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
        if self.mini_mode {
            return self.render_mini_player(cx, &state);
        }
        let sidebar = self.render_sidebar(cx);
        let main = self.render_main(cx);
        let lyrics_panel = if self.lyrics_visible {
            Some(self.render_lyrics_panel(cx))
        } else {
            None
        };
        let player_bar = self.render_player_bar(cx, &state);
        let titlebar = self.render_titlebar(cx);
        let overlays = self.render_overlays(cx);
        let playlist_drag_overlay = self.render_playlist_drag_overlay();
        let background_image = self.background_image.clone();
        let dim = (self.config.background.dim.clamp(0.0, 70.0) / 100.0).clamp(0.0, 1.0);
        let uses_ambient = self.config.background.source == BackgroundSource::Preset;
        theme::set_lens_active(uses_ambient);

        let mut root = div()
            .id("app-root")
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .bg(theme::app_background())
            .text_color(theme::text_primary_hsla())
            .font_family("Microsoft YaHei")
            .on_mouse_move(cx.listener(|_this, _event, window, _cx| {
                window.refresh();
            }))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.close_context_menu_on_root_click(cx);
                }),
            )
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(|this, _event, _window, cx| {
                    this.close_context_menu_on_root_click(cx);
                }),
            );
        if uses_ambient {
            root = root.child(theme::ambient_light());
        } else if let Some(image) = background_image {
            root = root.child(
                div()
                    .id("app-background-image")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .child(
                        gpui::img(image)
                            .size_full()
                            .object_fit(gpui::ObjectFit::Cover),
                    ),
            );
        }
        if dim > 0.0001 {
            root = root.child(
                div()
                    .id("app-background-dim")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(gpui::Hsla::from(gpui::rgb(0x000000)).opacity(dim)),
            );
        }
        root = root.child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .child(titlebar)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_1()
                        .min_h(px(0.))
                        .px(px(20.))
                        .pb(px(100.))
                        .gap(px(16.))
                        .child(sidebar)
                        .child(main)
                        .children(lyrics_panel),
                ),
        );
        root.child(
            div()
                .absolute()
                .bottom(px(14.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .px(px(20.))
                .child(div().w_full().max_w(px(1480.)).child(player_bar)),
        )
        .children(overlays)
        .children(playlist_drag_overlay)
        .child(slider::window_drag_mouse_listeners(cx))
        .into_any_element()
    }
}

fn theme_preference_label(preference: ThemePreference) -> &'static str {
    match preference {
        ThemePreference::Dark => "深色 · 石墨玻璃",
        ThemePreference::Light => "浅色 · 晨雾珍珠",
        ThemePreference::System => "跟随系统",
    }
}

/// 恢复播放进度时把秒数限制在曲目有效范围内；接近曲尾时从头开始。
fn clamp_restore_position(position: f64, duration: f64) -> f64 {
    if !position.is_finite() || position <= 0.0 {
        return 0.0;
    }
    if duration > 1.0 {
        let clamped = position.min(duration - 1.0);
        if clamped >= 0.0 {
            clamped
        } else {
            0.0
        }
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::clamp_restore_position;

    #[test]
    fn restore_position_is_clamped_to_track_range() {
        assert_eq!(clamp_restore_position(0.0, 200.0), 0.0);
        assert_eq!(clamp_restore_position(-5.0, 200.0), 0.0);
        assert_eq!(clamp_restore_position(f64::NAN, 200.0), 0.0);
        assert_eq!(clamp_restore_position(45.0, 200.0), 45.0);
        assert_eq!(clamp_restore_position(199.8, 200.0), 199.0);
        assert_eq!(clamp_restore_position(20.0, 0.0), 0.0);
    }
}
