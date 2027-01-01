use gpui::{
    AnyElement, ClipboardItem, Context, CursorStyle, Div, FontWeight, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, Window, div, prelude::*, px, rgb,
};

use crate::core::{
    clock,
    config,
    log,
    models::SourceKind,
    navidrome,
    sync::{self, SyncStage},
};
use crate::ui::theme;

use super::settings_form::SettingsField;
use super::text_input::{
    INPUT_TEXT_PADDING, char_index_at_x, register_input_canvas, render_field_content,
    scroll_offset,
};
use super::{MusicApp, NoticeKind, Operation, SettingsNotice, WorkerEvent};

impl MusicApp {
    // ---------- 生命周期与后台任务 ----------

    /// 配置里已有完整连接信息与已保存密码、且本地没有缓存时，启动后自动同步一次。
    pub(super) fn should_auto_sync(&self) -> bool {
        self.tracks_are_demo
            && self.library_stats.track_count == 0
            && self.settings_form.effective_password().is_some()
            && !self.settings_form.server_url.trim().is_empty()
            && !self.settings_form.username.trim().is_empty()
    }

    pub(super) fn start_auto_sync(&mut self, cx: &mut Context<Self>) {
        let raw_url = self.settings_form.server_url.trim().to_string();
        let username = self.settings_form.username.trim().to_string();
        let Some(password) = self.settings_form.effective_password() else {
            return;
        };
        let server_url = match navidrome::normalize_server_url(&raw_url) {
            Ok(url) => url,
            Err(error) => {
                log::warn(format!("自动同步未开始：{error}"));
                self.notice = Some(SettingsNotice::error(format!("自动同步未开始：{error}")));
                return;
            }
        };
        log::info("检测到已保存连接且本地缓存为空，后台自动同步一次");
        self.spawn_sync_worker(server_url, username, password, cx);
    }

    fn validated_connection_inputs(&mut self, cx: &mut Context<Self>) -> Option<(String, String, String)> {
        let raw_url = self.settings_form.server_url.trim().to_string();
        if raw_url.is_empty() {
            self.notice = Some(SettingsNotice::error("请先填写 Navidrome 服务器地址"));
            cx.notify();
            return None;
        }
        let server_url = match navidrome::normalize_server_url(&raw_url) {
            Ok(url) => url,
            Err(error) => {
                self.notice = Some(SettingsNotice::error(error.to_string()));
                cx.notify();
                return None;
            }
        };
        let username = self.settings_form.username.trim().to_string();
        if username.is_empty() {
            self.notice = Some(SettingsNotice::error("请填写 Navidrome 用户名"));
            cx.notify();
            return None;
        }
        let Some(password) = self.settings_form.effective_password() else {
            self.notice = Some(SettingsNotice::error("请输入 Navidrome 密码"));
            cx.notify();
            return None;
        };
        // 回填规范化后的地址与去空白用户名，方便用户确认实际使用的值。
        self.settings_form
            .set_value(SettingsField::ServerUrl, server_url.clone());
        self.settings_form
            .set_value(SettingsField::Username, username.clone());
        Some((server_url, username, password))
    }

    pub(super) fn click_test_connection(&mut self, cx: &mut Context<Self>) {
        if self.worker_busy.is_some() {
            return;
        }
        let Some((server_url, username, password)) = self.validated_connection_inputs(cx) else {
            return;
        };
        log::info(format!("测试 Navidrome 连接：{server_url}（用户 {username}）"));
        let tx = self.worker_tx.clone();
        let spawn = std::thread::Builder::new()
            .name("navidrome-test".into())
            .spawn(move || {
                let result = sync::test_connection(&server_url, &username, &password);
                let _ = tx.send(WorkerEvent::TestFinished(result));
            });
        match spawn {
            Ok(_) => {
                self.worker_busy = Some(Operation::Testing);
                self.sync_progress = None;
                self.notice = None;
            }
            Err(error) => {
                log::warn(format!("启动连接测试线程失败：{error}"));
                self.notice = Some(SettingsNotice::error(format!(
                    "启动连接测试线程失败：{error}"
                )));
            }
        }
        cx.notify();
    }

    pub(super) fn click_save_and_sync(&mut self, cx: &mut Context<Self>) {
        if self.worker_busy.is_some() {
            return;
        }
        let Some((server_url, username, password)) = self.validated_connection_inputs(cx) else {
            return;
        };

        // 只有用户本次输入了新密码时才重新加密保存；留空沿用已保存密码。
        if !self.settings_form.password.is_empty() {
            if let Err(error) = self.credential_store.save_password(&password) {
                log::warn(format!("保存密码失败：{error:#}"));
                self.notice = Some(SettingsNotice::error(format!("保存密码失败：{error:#}")));
                cx.notify();
                return;
            }
            self.settings_form.mark_password_saved();
            log::info("Navidrome 密码已使用 Windows DPAPI 加密保存");
        }

        self.config.navidrome.server_url = server_url.clone();
        self.config.navidrome.username = username.clone();
        self.config.active_source = SourceKind::Navidrome;
        if let Err(error) = self.config.save_to(&config::config_path()) {
            log::warn(format!("保存配置失败：{error:#}"));
            self.notice = Some(SettingsNotice::error(format!("保存配置失败：{error:#}")));
            cx.notify();
            return;
        }
        log::info(format!("已保存 Navidrome 配置：{server_url}（用户 {username}）"));
        self.spawn_sync_worker(server_url, username, password, cx);
    }

    fn spawn_sync_worker(
        &mut self,
        server_url: String,
        username: String,
        password: String,
        cx: &mut Context<Self>,
    ) {
        let tx = self.worker_tx.clone();
        let db_path = config::library_db_path();
        log::info(format!("开始同步 Navidrome 曲库：{server_url}（用户 {username}）"));
        let spawn = std::thread::Builder::new()
            .name("navidrome-sync".into())
            .spawn(move || {
                let progress_tx = tx.clone();
                let result = sync::sync_library(
                    &server_url,
                    &username,
                    &password,
                    &db_path,
                    |progress| {
                        let _ = progress_tx.send(WorkerEvent::SyncProgress(progress));
                    },
                );
                let _ = tx.send(WorkerEvent::SyncFinished(result));
            });
        match spawn {
            Ok(_) => {
                self.worker_busy = Some(Operation::Syncing);
                self.sync_progress = None;
                self.notice = None;
            }
            Err(error) => {
                log::warn(format!("启动同步线程失败：{error}"));
                self.notice = Some(SettingsNotice::error(format!(
                    "启动同步线程失败：{error}"
                )));
            }
        }
        cx.notify();
    }

    pub(super) fn handle_worker_event(&mut self, event: WorkerEvent, cx: &mut Context<Self>) {
        match event {
            WorkerEvent::TestFinished(result) => {
                if self.worker_busy == Some(Operation::Testing) {
                    self.worker_busy = None;
                }
                match result {
                    Ok(info) => {
                        let label = if info.server_type.is_empty() {
                            "Navidrome".to_string()
                        } else {
                            info.server_type.clone()
                        };
                        let version = if info.server_version.is_empty() {
                            "未知版本".to_string()
                        } else {
                            info.server_version.clone()
                        };
                        log::info(format!(
                            "Navidrome 连接测试成功：{} {}（API {}）",
                            label, version, info.api_version
                        ));
                        let text = format!(
                            "连接成功：{} {}（API {}）",
                            label, version, info.api_version
                        );
                        self.notice = Some(SettingsNotice::success(text.clone()));
                        self.show_toast(NoticeKind::Success, text, cx);
                    }
                    Err(message) => {
                        log::warn(format!("Navidrome 连接测试失败：{message}"));
                        let text = format!("连接测试失败：{message}");
                        self.notice = Some(SettingsNotice::error(text.clone()));
                        self.show_toast(NoticeKind::Error, text, cx);
                    }
                }
                cx.notify();
            }
            WorkerEvent::FavoriteFinished {
                track_id,
                title,
                desired,
                result,
            } => {
                match result {
                    Ok(()) => {
                        self.show_toast(
                            NoticeKind::Success,
                            format!(
                                "{}：{}",
                                if desired { "已收藏" } else { "已取消收藏" },
                                title
                            ),
                            cx,
                        );
                    }
                    Err(message) => {
                        log::warn(format!("收藏同步失败：{message}"));
                        // 服务器失败时回滚本地乐观状态。
                        if desired {
                            self.favorites.remove(&track_id);
                        } else {
                            self.favorites.insert(track_id.clone());
                        }
                        if let Ok(cache) = crate::core::library::LibraryCache::open(&config::library_db_path()) {
                            let _ = cache.set_favorite(&track_id, !desired);
                        }
                        self.show_toast(
                            NoticeKind::Error,
                            format!("收藏同步失败：{message}"),
                            cx,
                        );
                        cx.notify();
                    }
                }
            }
            WorkerEvent::DownloadFinished {
                track_id,
                title,
                result,
            } => {
                self.handle_download_finished(track_id, title, result, cx);
            }
            WorkerEvent::PlaylistOpFinished { op, result } => {
                self.handle_playlist_op_finished(op, result, cx);
            }
            WorkerEvent::CoverReady { cover_id, result } => {
                self.handle_cover_ready(cover_id, result, cx);
            }
            WorkerEvent::LyricsLoaded { track_id, result } => {
                self.handle_lyrics_loaded(track_id, result, cx);
            }
            WorkerEvent::BackgroundReady { key, result } => {
                self.handle_background_ready(key, result, cx);
            }
            WorkerEvent::WallpaperPicked(picked) => {
                self.handle_wallpaper_picked(picked, cx);
            }
            WorkerEvent::SyncProgress(progress) => {
                if self.worker_busy == Some(Operation::Syncing) {
                    self.sync_progress = Some(progress);
                    cx.notify();
                }
            }
            WorkerEvent::SyncFinished(result) => {
                self.worker_busy = None;
                self.sync_progress = None;
                match result {
                    Ok(summary) => {
                        log::info(format!(
                            "Navidrome 同步完成：{} 首歌曲，{} 张专辑，{} 位艺术家，{} 个歌单，{} 首收藏，服务器版本 {}",
                            summary.track_count,
                            summary.album_count,
                            summary.artist_count,
                            summary.playlist_count,
                            summary.favorite_count,
                            summary.server_info.server_version
                        ));
                        if self.config.active_source != SourceKind::Navidrome {
                            self.config.active_source = SourceKind::Navidrome;
                            if let Err(error) = self.config.save_to(&config::config_path()) {
                                log::warn(format!("保存配置失败：{error:#}"));
                            }
                        }
                        if self.reload_library_from_cache(cx) {
                            let text = format!(
                                "同步完成：{} 首歌曲 · {} 张专辑 · {} 位艺术家 · {} 个歌单 · {} 首收藏",
                                summary.track_count,
                                summary.album_count,
                                summary.artist_count,
                                summary.playlist_count,
                                summary.favorite_count
                            );
                            self.notice = Some(SettingsNotice::success(text.clone()));
                            self.show_toast(NoticeKind::Success, text, cx);
                        } else {
                            let text = "同步完成但读取本地缓存失败，请查看日志".to_string();
                            self.notice = Some(SettingsNotice::error(text.clone()));
                            self.show_toast(NoticeKind::Error, text, cx);
                        }
                    }
                    Err(message) => {
                        log::warn(format!("Navidrome 同步失败：{message}"));
                        let text = format!("同步失败：{message}");
                        self.notice = Some(SettingsNotice::error(text.clone()));
                        self.show_toast(NoticeKind::Error, text, cx);
                    }
                }
                cx.notify();
            }
        }
    }

    // ---------- 输入框事件 ----------

    fn focus_field(&mut self, field: SettingsField, window: &mut Window, cx: &mut Context<Self>) {
        let focus_handle = self.field_focus[field.index()].clone();
        focus_handle.focus(window, cx);
        self.search_focused = false;
        self.search_box.blur();
        self.settings_form.focus(field);
        self.reset_cursor_blink();
        window.notify_text_selection_changed(&focus_handle);
        cx.notify();
    }

    fn handle_settings_field_click(
        &mut self,
        field: SettingsField,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus_handle = self.field_focus[field.index()].clone();
        focus_handle.focus(window, cx);
        self.search_focused = false;
        self.search_box.blur();
        self.settings_form.focus(field);
        self.reset_cursor_blink();
        if event.click_count >= 2 {
            self.settings_form.select_all(field);
        } else if let Some(bounds) = self.field_bounds[field.index()].borrow().clone() {
            let display = self.settings_form.display_value(field);
            let scroll = scroll_offset(field, &display, self.settings_form.edit(field).cursor);
            let local_x =
                (event.position.x - bounds.origin.x).as_f32() - INPUT_TEXT_PADDING + scroll;
            let char_index = char_index_at_x(field, &display, local_x);
            self.settings_form
                .set_cursor_from_click(field, char_index, event.modifiers.shift);
        }
        window.notify_text_selection_changed(&focus_handle);
        cx.notify();
    }

    pub(super) fn handle_settings_key(
        &mut self,
        field: SettingsField,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_form.focused != Some(field) {
            return;
        }
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        let control = modifiers.control;
        let alt = modifiers.alt;

        if key == "tab" {
            let next = if modifiers.shift {
                field.previous()
            } else {
                field.next()
            };
            self.focus_field(next, window, cx);
            cx.stop_propagation();
            return;
        }
        if key == "enter" {
            if self.worker_busy.is_none() {
                self.click_save_and_sync(cx);
            }
            cx.stop_propagation();
            return;
        }
        if key == "escape" {
            self.settings_form.blur();
            self.reset_cursor_blink();
            window.blur(cx);
            self.search_focused = false;
            cx.notify();
            cx.stop_propagation();
            return;
        }

        let mut text_changed = false;
        let mut selection_changed = false;
        let mut handled = false;

        match key {
            "backspace" => {
                if !alt {
                    text_changed = self.settings_form.delete_backward(field, control);
                    handled = true;
                }
            }
            "delete" => {
                if !alt {
                    text_changed = self.settings_form.delete_forward(field, control);
                    handled = true;
                }
            }
            "left" => {
                if !alt {
                    selection_changed =
                        self.settings_form.move_left(field, modifiers.shift, control);
                    handled = true;
                }
            }
            "right" => {
                if !alt {
                    selection_changed =
                        self.settings_form.move_right(field, modifiers.shift, control);
                    handled = true;
                }
            }
            "home" => {
                selection_changed = self.settings_form.move_home(field, modifiers.shift);
                handled = true;
            }
            "end" => {
                selection_changed = self.settings_form.move_end(field, modifiers.shift);
                handled = true;
            }
            _ if control && !alt => match key.to_ascii_lowercase().as_str() {
                "a" => {
                    self.settings_form.select_all(field);
                    selection_changed = true;
                    handled = true;
                }
                "c" => {
                    if let Some(text) = self.settings_form.selected_text(field) {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    handled = true;
                }
                "x" => {
                    if let Some(text) = self.settings_form.cut_selection(field) {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        text_changed = true;
                    }
                    handled = true;
                }
                "v" => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        text_changed = self.settings_form.paste_text(field, &text);
                    }
                    handled = true;
                }
                _ => {}
            },
            _ => {}
        }

        if !handled {
            // 可打印字符不在这里插入：让按键继续走平台字符输入（WM_CHAR / 输入法），
            // 由 `EntityInputHandler::replace_text_in_range` 统一写入，避免双重输入。
            return;
        }

        self.reset_cursor_blink();
        let focus_handle = self.field_focus[field.index()].clone();
        if text_changed {
            window.notify_text_input_changed(&focus_handle);
        }
        if text_changed || selection_changed {
            window.notify_text_selection_changed(&focus_handle);
            cx.notify();
        }
        cx.stop_propagation();
    }

    // ---------- 设置页渲染 ----------

    pub(super) fn render_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        use super::background_settings::BgSliderKind;

        let connection_card = self.render_connection_card(cx);
        let appearance_card = settings_card("外观与背景")
            .child(self.render_theme_row(cx))
            .child(self.render_background_wallpaper_row(cx))
            .child(self.render_background_slider_row(BgSliderKind::Blur, cx))
            .child(self.render_background_slider_row(BgSliderKind::Dim, cx))
            .child(self.render_background_slider_row(BgSliderKind::Saturation, cx))
            .child(self.render_background_slider_row(BgSliderKind::GlassTransparency, cx))
            .child(self.render_background_slider_row(BgSliderKind::GlassHighlight, cx))
            .child(self.render_background_hint());
        let app_card = settings_card("播放与显示")
            .child(self.render_show_random_all_row(cx))
            .child(self.render_setting_tech_ids_row(cx))
            .child(self.render_setting_download_dir_row(cx))
            .child(setting_row("默认音量", format!("{:.0}%", self.config.volume)))
            .child(setting_row("界面框架", "GPUI 0.3.0"))
            .child(setting_row("音频内核", "libmpv（真实播放）"))
            .child(setting_row(
                "曲库抽象",
                "MusicSource · 本地 / Navidrome / 自定义音源",
            ));

        let shortcuts_card = settings_card("快捷键")
            .child(setting_row("播放 / 暂停", "空格（输入框聚焦时不触发）"))
            .child(setting_row("上一首 / 下一首", "Ctrl + ← / Ctrl + →"))
            .child(setting_row("音量 ±5%", "Ctrl + ↑ / Ctrl + ↓"))
            .child(setting_row("静音 / 取消静音", "M"))
            .child(setting_row("搜索", "Ctrl + K（任意页面可用）"))
            .child(setting_row("歌词面板", "Ctrl + L"))
            .child(setting_row("迷你模式", "Ctrl + Shift + M"))
            .child(setting_row(
                "全局媒体键",
                "键盘播放/暂停、上一首、下一首（系统托盘同款）",
            ));

        let paths_card = settings_card("文件位置")
            .child(setting_row(
                "配置文件",
                config::config_path().display().to_string(),
            ))
            .child(setting_row(
                "日志目录",
                config::log_dir().display().to_string(),
            ))
            .child(setting_row(
                "曲库缓存",
                config::library_db_path().display().to_string(),
            ))
            .child(setting_row(
                "密码凭据",
                format!(
                    "{}（Windows DPAPI 加密）",
                    self.credential_store.path().display()
                ),
            ));

        div()
            .id("settings-scroll")
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .px(px(28.))
            .pt(px(18.))
            .pb(px(24.))
            .gap(px(12.))
            .child(appearance_card)
            .child(connection_card)
            .child(app_card)
            .child(shortcuts_card)
            .child(paths_card)
            .into_any_element()
    }

    fn render_theme_row(&self, cx: &mut Context<Self>) -> AnyElement {
        use config::ThemePreference;
        let choices = [
            (ThemePreference::Dark, "深色 · 石墨玻璃", "theme-dark", false),
            (ThemePreference::Light, "浅色 · 晨雾珍珠", "theme-light", true),
        ];
        let mut buttons = div().flex().items_center().gap(px(8.));
        for (preference, label, id, is_light_swatch) in choices {
            let active = self.config.theme == preference;
            let swatch = div()
                .size(px(18.))
                .flex_none()
                .rounded(px(6.))
                .bg(if is_light_swatch {
                    gpui::linear_gradient(
                        135.0,
                        gpui::linear_color_stop(rgb(0xF4F7FD), 0.0),
                        gpui::linear_color_stop(rgb(0xD9E1F0), 1.0),
                    )
                } else {
                    gpui::linear_gradient(
                        135.0,
                        gpui::linear_color_stop(rgb(0x13161F), 0.0),
                        gpui::linear_color_stop(rgb(0x07080C), 1.0),
                    )
                })
                .border_1()
                .border_color(theme::glass_border())
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .size(px(6.))
                        .rounded_full()
                        .bg(if is_light_swatch {
                            rgb(0xF7673B)
                        } else {
                            rgb(0xFF4D7C)
                        }),
                );
            buttons = buttons.child(
                div()
                    .id(id)
                    .h(px(34.))
                    .px(px(12.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(if active {
                        theme::accent_border()
                    } else {
                        theme::glass_border()
                    })
                    .bg(if active {
                        theme::accent_soft_background()
                    } else {
                        theme::subtle_surface()
                    })
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if active {
                        theme::accent_text_hsla()
                    } else {
                        theme::text_secondary_hsla()
                    })
                    .cursor_pointer()
                    .hover(|style| style.bg(theme::hover_bg()))
                    .child(swatch)
                    .child(label)
                    .on_click(cx.listener(move |this, _event, _window, cx| {
                        this.set_theme_preference(preference, cx);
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
                    .child("主题"),
            )
            .child(buttons)
            .into_any_element()
    }

    /// 设置开关：是否在「全部歌曲」页显示「随机播放全部」按钮（默认关闭）。
    fn render_show_random_all_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let enabled = self.config.show_random_all;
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
                    .child("随机播放全部按钮"),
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
                            .child("开启后在「全部歌曲」页顶部显示「随机播放全部」按钮，默认关闭。"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .id("setting-show-random-all")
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
                                        let target = !this.config.show_random_all;
                                        this.set_show_random_all(target, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(rgb(theme::TEXT_MUTED()))
                                    .child(if enabled {
                                        "当前：显示"
                                    } else {
                                        "当前：隐藏（不显示该按钮）"
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_connection_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.worker_busy.is_some();
        let hint = div()
            .text_size(px(11.5))
            .line_height(px(18.))
            .text_color(rgb(theme::TEXT_MUTED()))
            .child("曲库来源为家用 NAS 上的 Navidrome（Subsonic API）。密码用 Windows DPAPI 加密后仅保存在本机，不写入配置文件；密码留空表示沿用已保存的密码。尚未同步真实曲库时，主界面继续显示 128 首预览歌曲。");

        let inputs = div()
            .mt(px(8.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(self.render_input_row(SettingsField::ServerUrl, cx))
            .child(self.render_input_row(SettingsField::Username, cx))
            .child(self.render_input_row(SettingsField::Password, cx));

        let test_label = if self.worker_busy == Some(Operation::Testing) {
            "测试中…"
        } else {
            "测试连接"
        };
        let test_button = div()
            .id("settings-test-connection")
            .h(px(36.))
            .px(px(16.))
            .rounded_lg()
            .bg(rgb(theme::SURFACE_2()))
            .border_1()
            .border_color(rgb(theme::BORDER()))
            .flex()
            .items_center()
            .justify_center()
            .cursor(CursorStyle::PointingHand)
            .hover(|style| style.bg(rgb(theme::NAV_ACTIVE())))
            .text_size(px(12.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(if busy {
                theme::TEXT_MUTED()
            } else {
                theme::TEXT()
            }))
            .child(test_label)
            .on_click(cx.listener(|this, _event, _window, cx| this.click_test_connection(cx)));

        let save_label = if self.worker_busy == Some(Operation::Syncing) {
            "同步中…"
        } else {
            "保存并同步"
        };
        let save_button = div()
            .id("settings-save-sync")
            .h(px(36.))
            .px(px(18.))
            .rounded_lg()
            .bg(rgb(if busy {
                theme::SURFACE_2()
            } else {
                theme::ACCENT()
            }))
            .flex()
            .items_center()
            .justify_center()
            .cursor(CursorStyle::PointingHand)
            .hover(|style| style.bg(rgb(theme::ACCENT_HOVER())))
            .text_size(px(12.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(if busy {
                theme::TEXT_MUTED()
            } else {
                0xFFFFFF
            }))
            .child(save_label)
            .on_click(cx.listener(|this, _event, _window, cx| this.click_save_and_sync(cx)));

        let buttons = div()
            .mt(px(12.))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(test_button)
            .child(save_button);

        let status_row = if let Some(text) = self.busy_text() {
            Some(status_line(theme::WARNING(), text))
        } else {
            self.notice
                .as_ref()
                .map(|notice| status_line(notice_color(notice.kind), notice.text.clone()))
        };

        let cache_text = if self.library_stats.track_count > 0 || self.library_stats.album_count > 0 {
            format!(
                "{} 首歌曲 · {} 张专辑 · {} 位艺术家",
                self.library_stats.track_count,
                self.library_stats.album_count,
                self.library_stats.artist_count
            )
        } else {
            "尚无缓存（主界面当前显示预览数据）".to_string()
        };
        let last_sync_text = match self.library_stats.last_sync_at {
            Some(timestamp) => {
                let base = clock::format_local_timestamp(timestamp);
                match self.library_stats.server_version.as_deref() {
                    Some(version) if !version.is_empty() => {
                        format!("{base}（Navidrome {version}）")
                    }
                    _ => base,
                }
            }
            None => "尚未同步".to_string(),
        };
        let password_text = if self.settings_form.has_saved_password() {
            "已保存（Windows DPAPI 加密）"
        } else {
            "未保存"
        };
        let display_text = if self.tracks_are_demo {
            format!("主界面正在显示 {} 首预览歌曲", self.tracks.len())
        } else {
            format!("主界面正在显示 Navidrome 缓存的 {} 首歌曲", self.tracks.len())
        };

        let details = div()
            .mt(px(10.))
            .pt(px(4.))
            .border_t_1()
            .border_color(rgb(theme::BORDER_SOFT()))
            .flex()
            .flex_col()
            .child(setting_row("当前列表", display_text))
            .child(setting_row("缓存概况", cache_text))
            .child(setting_row("上次同步", last_sync_text))
            .child(setting_row("密码状态", password_text));

        let mut card = settings_card("Navidrome 连接")
            .child(hint)
            .child(inputs)
            .child(buttons);
        if let Some(row) = status_row {
            card = card.child(row);
        }
        card.child(details).into_any_element()
    }

    fn render_input_row(&self, field: SettingsField, cx: &mut Context<Self>) -> AnyElement {
        let focused = self.settings_form.focused == Some(field);
        let focus_handle = self.field_focus[field.index()].clone();
        let content = render_field_content(field, &self.settings_form, self.cursor_blink_visible);
        let input_canvas = register_input_canvas(self, field, cx);

        div()
            .flex()
            .items_center()
            .gap(px(18.))
            .child(
                div()
                    .w(px(88.))
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(rgb(if focused {
                        theme::TEXT_SECONDARY()
                    } else {
                        theme::TEXT_MUTED()
                    }))
                    .child(field.label()),
            )
            .child(
                div()
                    .id(field.element_id())
                    .w(px(560.))
                    .h(px(38.))
                    .rounded_lg()
                    .bg(rgb(theme::BG()))
                    .border_1()
                    .border_color(rgb(if focused {
                        theme::ACCENT()
                    } else {
                        theme::BORDER()
                    }))
                    .overflow_hidden()
                    .cursor(CursorStyle::IBeam)
                    .track_focus(&focus_handle)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            this.handle_settings_field_click(field, event, window, cx)
                        }),
                    )
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                        this.handle_settings_key(field, event, window, cx)
                    }))
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .px(px(INPUT_TEXT_PADDING))
                            .flex()
                            .items_center()
                            .overflow_hidden()
                            .child(content),
                    )
                    .child(input_canvas),
            )
            .into_any_element()
    }

    fn busy_text(&self) -> Option<String> {
        let operation = self.worker_busy?;
        match operation {
            Operation::Testing => Some("正在测试连接…".to_string()),
            Operation::Syncing => match self.sync_progress.as_ref() {
                None => Some("正在启动同步任务…".to_string()),
                Some(progress) => Some(match progress.stage {
                    SyncStage::Connecting => "正在连接并验证 Navidrome…".to_string(),
                    SyncStage::ListingAlbums => {
                        if progress.total == 0 {
                            format!("正在读取专辑列表（已发现 {} 张）…", progress.current)
                        } else {
                            format!("已发现 {} 张专辑，准备同步…", progress.total)
                        }
                    }
                    SyncStage::FetchingAlbums => {
                        if progress.total == 0 {
                            "正在同步专辑…".to_string()
                        } else {
                            format!(
                                "正在同步专辑 {}/{} …",
                                progress.current.min(progress.total),
                                progress.total
                            )
                        }
                    }
                    SyncStage::FetchingExtras => "正在同步歌单与收藏…".to_string(),
                    SyncStage::WritingCache => "正在写入本地缓存…".to_string(),
                }),
            },
        }
    }
}

fn notice_color(kind: NoticeKind) -> u32 {
    match kind {
        NoticeKind::Info => theme::ACCENT(),
        NoticeKind::Success => theme::SUCCESS(),
        NoticeKind::Error => theme::DANGER(),
    }
}

fn status_line(color: u32, text: String) -> AnyElement {
    div()
        .mt(px(12.))
        .flex()
        .items_start()
        .gap(px(8.))
        .child(
            div()
                .mt(px(5.))
                .size(px(6.))
                .flex_none()
                .rounded_full()
                .bg(rgb(color)),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(rgb(theme::TEXT_SECONDARY()))
                .child(text),
        )
        .into_any_element()
}

pub(super) fn settings_card(title: &'static str) -> Div {
    div()
        .flex_none()
        .flex()
        .flex_col()
        .rounded_xl()
        .overflow_hidden()
        .bg(theme::panel_background())
        .border_1()
        .border_color(theme::glass_border())
        .shadow(theme::panel_shadow())
        .px(px(18.))
        .py(px(14.))
        .child(
            div()
                .pb(px(8.))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::TEXT_SECONDARY()))
                .child(title),
        )
}

fn setting_row(label: &'static str, value: impl Into<String>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(24.))
        .py(px(5.))
        .child(
            div()
                .w(px(88.))
                .flex_none()
                .text_size(px(12.))
                .text_color(rgb(theme::TEXT_MUTED()))
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .truncate()
                .text_size(px(12.5))
                .text_color(rgb(theme::TEXT_SECONDARY()))
                .child(value.into()),
        )
}
