use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{
    AnyElement, Context, Div, FontWeight, Image, ImageFormat, IntoElement, Render, Window, div,
    img, prelude::*, px, relative, rgb, uniform_list,
};

use crate::{
    core::{
        config::{self, AppConfig},
        demo, log,
        models::{format_position, Track},
    },
    player::{MockEngine, PlaybackEngine, PlayerState},
};

use super::{icons, theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavView {
    Songs,
    Albums,
    Artists,
    Playlists,
    Favorites,
    Queue,
    Settings,
}

impl NavView {
    const LIBRARY: [NavView; 5] = [
        NavView::Songs,
        NavView::Albums,
        NavView::Artists,
        NavView::Playlists,
        NavView::Favorites,
    ];

    fn id(self) -> &'static str {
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

    fn title(self) -> &'static str {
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

    fn subtitle(self) -> &'static str {
        match self {
            NavView::Songs => "全部歌曲",
            NavView::Albums => "按专辑浏览曲库",
            NavView::Artists => "按艺术家浏览曲库",
            NavView::Playlists => "来自 Navidrome 的歌单",
            NavView::Favorites => "你收藏的歌曲",
            NavView::Queue => "当前播放队列",
            NavView::Settings => "查看本地配置与组件信息，连接与修改将在 Batch 2 开放",
        }
    }

    fn icon(self) -> &'static [u8] {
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

    fn empty_title(self) -> &'static str {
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

    fn empty_desc(self) -> &'static str {
        match self {
            NavView::Songs => "连接 Navidrome 或添加本地文件夹后，歌曲会显示在这里。",
            NavView::Albums => "Batch 2 连接 Navidrome 后，这里会展示专辑封面、发行年份和曲目列表。",
            NavView::Artists => "Batch 2 连接 Navidrome 后，这里会按艺术家聚合专辑与歌曲。",
            NavView::Playlists => "Batch 4 接入歌单后，这里展示 Navidrome 里的播放列表。",
            NavView::Favorites => "Batch 2 接入 star 后，收藏歌曲会与 Navidrome 同步。",
            NavView::Queue => "Batch 3 接入 libmpv 后，这里展示当前队列并支持拖拽排序。",
            NavView::Settings => "",
        }
    }
}

pub struct MusicApp {
    config: AppConfig,
    active_view: NavView,
    tracks: Vec<Track>,
    engine: MockEngine,
    logo: Arc<Image>,
}

impl MusicApp {
    pub fn new(cx: &mut Context<Self>, config: AppConfig) -> Self {
        let logo = Arc::new(Image::from_bytes(
            ImageFormat::Png,
            icons::LOGO_PNG.to_vec(),
        ));
        let tracks = demo::demo_tracks();
        let engine = MockEngine::new(config.volume);
        log::info(format!(
            "界面壳初始化完成：模拟歌曲 {} 首，主题深色，默认音量 {:.0}%",
            tracks.len(),
            config.volume
        ));

        let mut app = Self {
            config,
            active_view: NavView::Songs,
            tracks,
            engine,
            logo,
        };
        app.start_ticker(cx);
        app
    }

    /// 200ms 刷新一次模拟进度，仅在播放中或刚切歌时通知界面重绘。
    fn start_ticker(&mut self, cx: &mut Context<Self>) {
        let mut last = Instant::now();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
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
                    if was_playing || ended || app.engine.state().playing {
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn set_view(&mut self, view: NavView, cx: &mut Context<Self>) {
        if self.active_view != view {
            self.active_view = view;
            log::info(format!("切换页面：{}", view.title()));
            cx.notify();
        }
    }

    fn load_index(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(track) = self.tracks.get(index).cloned() else {
            return;
        };
        self.engine.load(index, track.duration_secs as f64);
        log::info(format!("（模拟）播放：{} - {}", track.artist, track.title));
        cx.notify();
    }

    fn toggle_play(&mut self, cx: &mut Context<Self>) {
        if self.engine.state().current_index.is_none() && !self.tracks.is_empty() {
            self.load_index(0, cx);
            return;
        }
        self.engine.toggle();
        cx.notify();
    }

    fn play_relative(&mut self, offset: isize, cx: &mut Context<Self>) {
        let total = self.tracks.len();
        if total == 0 {
            return;
        }
        let current = self.engine.state().current_index;
        let index = match (current, offset) {
            (Some(index), -1) => (index + total - 1) % total,
            (Some(index), 1) => (index + 1) % total,
            (None, _) => 0,
            (Some(index), _) => index,
        };
        self.load_index(index, cx);
    }

    fn advance_after_end(&mut self, cx: &mut Context<Self>) {
        let total = self.tracks.len();
        if total == 0 {
            return;
        }
        let next = self
            .engine
            .state()
            .current_index
            .map(|index| (index + 1) % total)
            .unwrap_or(0);
        self.load_index(next, cx);
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let brand = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(8.))
            .h(px(44.))
            .child(img(self.logo.clone()).size(px(34.)).flex_none())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(theme::TEXT))
                            .child("Music One"),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgb(theme::TEXT_MUTED))
                            .child("轻量桌面音乐客户端"),
                    ),
            );

        let mut library_nav = div().flex().flex_col().gap(px(2.));
        for view in NavView::LIBRARY {
            library_nav = library_nav.child(self.render_nav_item(view, cx));
        }

        let status_card = div()
            .mt(px(10.))
            .px(px(12.))
            .py(px(10.))
            .rounded_lg()
            .bg(rgb(theme::SURFACE))
            .border_1()
            .border_color(rgb(theme::BORDER))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().size(px(6.)).rounded_full().bg(rgb(theme::ACCENT)))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::TEXT_SECONDARY))
                            .child("界面预览"),
                    ),
            )
            .child(
                div()
                    .text_size(px(10.5))
                    .line_height(px(15.))
                    .text_color(rgb(theme::TEXT_MUTED))
                    .child("Batch 1 · 模拟数据"),
            )
            .child(
                div()
                    .text_size(px(10.5))
                    .line_height(px(15.))
                    .text_color(rgb(theme::TEXT_MUTED))
                    .child("尚未连接真实曲库"),
            );

        div()
            .w(px(212.))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(rgb(theme::SIDEBAR))
            .border_r_1()
            .border_color(rgb(theme::BORDER))
            .px(px(12.))
            .pt(px(18.))
            .pb(px(14.))
            .child(brand)
            .child(section_label("音乐库"))
            .child(library_nav)
            .child(section_label("播放"))
            .child(self.render_nav_item(NavView::Queue, cx))
            .child(div().flex_1())
            .child(self.render_nav_item(NavView::Settings, cx))
            .child(status_card)
            .into_any_element()
    }

    fn render_nav_item(&self, view: NavView, cx: &mut Context<Self>) -> AnyElement {
        let active = self.active_view == view;
        let mut item = div()
            .id(view.id())
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(38.))
            .px(px(10.))
            .rounded_lg()
            .cursor_pointer()
            .bg(rgb(if active {
                theme::NAV_ACTIVE
            } else {
                theme::SIDEBAR
            }))
            .hover(move |style| {
                style.bg(rgb(if active {
                    theme::NAV_ACTIVE
                } else {
                    theme::ROW_HOVER
                }))
            })
            .child(icons::icon(
                view.icon(),
                18.0,
                if active {
                    theme::ACCENT_SOFT
                } else {
                    theme::TEXT_MUTED
                },
            ))
            .child(
                div()
                    .flex_1()
                    .text_size(px(13.5))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(rgb(if active {
                        theme::TEXT
                    } else {
                        theme::TEXT_SECONDARY
                    }))
                    .child(view.title()),
            );

        if view == NavView::Songs {
            item = item.child(
                div()
                    .h(px(18.))
                    .px(px(7.))
                    .rounded_full()
                    .bg(rgb(theme::ACCENT_DIM))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(10.5))
                    .text_color(rgb(theme::ACCENT_SOFT))
                    .child(self.tracks.len().to_string()),
            );
        }

        item.on_click(cx.listener(move |this, _event, _window, cx| this.set_view(view, cx)))
            .into_any_element()
    }

    fn render_main(&self, cx: &mut Context<Self>, state: &PlayerState) -> AnyElement {
        let subtitle = if self.active_view == NavView::Songs {
            format!(
                "共 {} 首歌曲 · 当前为模拟数据，Batch 2 接入真实曲库",
                self.tracks.len()
            )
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
                            .child(subtitle),
                    ),
            )
            .child(self.render_search_box());

        let content = match self.active_view {
            NavView::Songs => self.render_song_list(cx, state),
            NavView::Settings => self.render_settings(),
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

    fn render_song_list(&self, cx: &mut Context<Self>, state: &PlayerState) -> AnyElement {
        let current_index = state.current_index;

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
                        let _ = current_index;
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
                    .w(px(420.))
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

    fn render_settings(&self) -> AnyElement {
        let navidrome = &self.config.navidrome;
        let server_url = if navidrome.server_url.is_empty() {
            "未配置".to_string()
        } else {
            navidrome.server_url.clone()
        };
        let username = if navidrome.username.is_empty() {
            "未配置".to_string()
        } else {
            navidrome.username.clone()
        };

        let source_card = settings_card("曲库与连接")
            .child(setting_row(
                "当前曲源",
                format!("{}（模拟数据）", self.config.active_source.label()),
            ))
            .child(setting_row("Navidrome 地址", server_url))
            .child(setting_row("用户名", username))
            .child(setting_row(
                "密码",
                "不写入配置文件，Batch 2 接入系统凭据存储",
            ));

        let app_card = settings_card("外观与播放")
            .child(setting_row("主题", "深色（Batch 1 仅提供深色）"))
            .child(setting_row("默认音量", format!("{:.0}%", self.config.volume)))
            .child(setting_row("界面框架", "GPUI 0.3.0"))
            .child(setting_row("音频内核", "libmpv（Batch 3 接入播放）"))
            .child(setting_row(
                "曲库抽象",
                "MusicSource · 预留本地 / Navidrome / 自定义音源",
            ));

        let paths_card = settings_card("文件位置")
            .child(setting_row(
                "配置文件",
                config::config_path().display().to_string(),
            ))
            .child(setting_row(
                "日志目录",
                config::log_dir().display().to_string(),
            ));

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .px(px(28.))
            .pt(px(20.))
            .gap(px(14.))
            .child(source_card)
            .child(app_card)
            .child(paths_card)
            .into_any_element()
    }

    fn render_player_bar(&self, cx: &mut Context<Self>, state: &PlayerState) -> AnyElement {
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

impl Render for MusicApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.engine.state().clone();
        let sidebar = self.render_sidebar(cx);
        let main = self.render_main(cx, &state);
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

fn section_label(text: &'static str) -> Div {
    div()
        .px(px(10.))
        .pt(px(18.))
        .pb(px(6.))
        .text_size(px(11.))
        .text_color(rgb(theme::TEXT_MUTED))
        .child(text)
}

fn settings_card(title: &'static str) -> Div {
    div()
        .flex()
        .flex_col()
        .rounded_xl()
        .bg(rgb(theme::SURFACE))
        .border_1()
        .border_color(rgb(theme::BORDER))
        .px(px(18.))
        .py(px(14.))
        .child(
            div()
                .pb(px(6.))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::TEXT_SECONDARY))
                .child(title),
        )
}

fn setting_row(label: &'static str, value: impl Into<String>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(24.))
        .py(px(7.))
        .child(
            div()
                .w(px(116.))
                .flex_none()
                .text_size(px(12.))
                .text_color(rgb(theme::TEXT_MUTED))
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .truncate()
                .text_size(px(12.5))
                .text_color(rgb(theme::TEXT_SECONDARY))
                .child(value.into()),
        )
}
