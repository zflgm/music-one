//! 封面 UI：按需请求 128px 缩略图、有限并发（4）下载、磁盘缓存后重绘。
//!
//! 封面下载走 Navidrome `getCoverArt?id=...&size=128`，结果写入
//! `%APPDATA%\MusicOne\covers\<md5>.<ext>`；界面只在拿到缓存路径后调用 `img()`。

use std::path::PathBuf;

use gpui::{AnyElement, Context, ObjectFit, StyledImage, div, img, prelude::*, px, rgb};

use super::{MusicApp, WorkerEvent, theme};
use crate::{
    core::{covers, log, navidrome::NavidromeClient},
    ui::icons,
};

pub(super) const COVER_THUMB_PX: u32 = 128;
const MAX_CONCURRENT_DOWNLOADS: usize = 4;

impl MusicApp {
    /// 渲染封面缩略图（已缓存则直接显示；未缓存时返回占位图并在后台下载）。
    pub(super) fn cover_thumbnail(
        &self,
        cover_id: Option<&str>,
        size: f32,
        fallback_icon: &'static [u8],
    ) -> AnyElement {
        let Some(id) = cover_id.map(str::trim).filter(|id| !id.is_empty()) else {
            return placeholder(size, fallback_icon);
        };
        let cached = {
            let state = self.cover_state.borrow();
            if let Some(path) = state.paths.get(id) {
                Some(path.clone())
            } else if state.failed.contains(id) {
                return placeholder(size, fallback_icon);
            } else if let Some(path) = covers::existing_cover(id) {
                drop(state);
                self.cover_state.borrow_mut().paths.insert(id.to_string(), path.clone());
                Some(path)
            } else {
                None
            }
        };
        if let Some(path) = cached {
            return img(path)
                .size(px(size))
                .flex_none()
                .object_fit(ObjectFit::Cover)
                .rounded(px(6.))
                .into_any_element();
        }
        self.enqueue_cover(id);
        placeholder(size, fallback_icon)
    }

    fn enqueue_cover(&self, cover_id: &str) {
        {
            let mut state = self.cover_state.borrow_mut();
            if state.queued.contains(cover_id)
                || state.failed.contains(cover_id)
                || state.paths.contains_key(cover_id)
            {
                return;
            }
            state.queued.insert(cover_id.to_string());
            state.queue.push_back(cover_id.to_string());
        }
        self.pump_cover_downloads();
    }

    /// 从队列取出封面并启动下载线程。
    fn pump_cover_downloads(&self) {
        let mut to_start: Vec<String> = Vec::new();
        {
            let mut state = self.cover_state.borrow_mut();
            while state.in_flight < MAX_CONCURRENT_DOWNLOADS {
                let Some(id) = state.queue.pop_front() else {
                    break;
                };
                state.queued.remove(&id);
                if state.paths.contains_key(&id) || state.failed.contains(&id) {
                    continue;
                }
                state.in_flight += 1;
                to_start.push(id);
            }
        }
        if to_start.is_empty() {
            return;
        }
        let Some((url, username, password)) = self.navidrome_credentials() else {
            let mut state = self.cover_state.borrow_mut();
            for id in to_start {
                state.in_flight = state.in_flight.saturating_sub(1);
                state.failed.insert(id);
            }
            return;
        };
        let tx = self.worker_tx.clone();
        for id in to_start {
            let url = url.clone();
            let username = username.clone();
            let password = password.clone();
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = (|| -> Result<PathBuf, String> {
                    let client = NavidromeClient::new(&url, &username, &password)
                        .map_err(|error| error.to_string())?;
                    let art = client
                        .get_cover_art(&id, COVER_THUMB_PX)
                        .map_err(|error| error.to_string())?;
                    covers::store_cover(&id, &art.bytes, &art.content_type)
                        .map_err(|error| format!("{error:#}"))
                })();
                let _ = tx.send(WorkerEvent::CoverReady {
                    cover_id: id,
                    result,
                });
            });
        }
    }

    pub(super) fn handle_cover_ready(
        &mut self,
        cover_id: String,
        result: Result<PathBuf, String>,
        cx: &mut Context<Self>,
    ) {
        {
            let mut state = self.cover_state.borrow_mut();
            state.in_flight = state.in_flight.saturating_sub(1);
            match result {
                Ok(path) => {
                    state.paths.insert(cover_id, path);
                }
                Err(error) => {
                    state.failed.insert(cover_id.clone());
                    log::warn(format!("封面下载失败（{cover_id}）：{error}"));
                }
            }
        }
        self.pump_cover_downloads();
        cx.notify();
    }
}

fn placeholder(size: f32, icon: &'static [u8]) -> AnyElement {
    div()
        .size(px(size))
        .flex_none()
        .rounded(px(6.))
        .bg(rgb(theme::COVER_BG()))
        .flex()
        .items_center()
        .justify_center()
        .child(icons::icon(icon, size * 0.5, theme::TEXT_MUTED()))
        .into_any_element()
}
