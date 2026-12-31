mod core;
mod player;
mod ui;

use std::time::Duration;

use gpui::{
    App, AppContext, Bounds, SharedString, TaskExt, TitlebarOptions, WindowBounds, WindowOptions,
    px, size,
};
use gpui_platform::application;

use crate::{
    core::{config, log},
    ui::MusicApp,
};

fn main() {
    application().run(|cx: &mut App| {
        let log_dir = config::log_dir();
        let log_path = log::init(&log_dir);
        let config = config::load_or_init();
        log::info(format!("日志文件：{}", log_path.display()));

        let window_width = config.window.width;
        let window_height = config.window.height;
        let bounds = Bounds::centered(None, size(px(window_width), px(window_height)), cx);

        cx.open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some(SharedString::from("Music One")),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(1024.0), px(660.0))),
                focus: true,
                ..Default::default()
            },
            move |_window, cx| cx.new(|cx| MusicApp::new(cx, config)),
        )
        .detach_and_log_err(cx);
        cx.activate(true);

        // 窗口创建后给系统标题栏套上深色（Windows 11 DWM），并写一条就绪日志。
        cx.spawn(async move |cx| {
            for _ in 0..12 {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                if apply_dark_titlebar() {
                    break;
                }
            }
            let _ = cx.update(|cx| {
                log::info(format!("界面已启动：打开窗口数 {}", cx.windows().len()));
            });
        })
        .detach();
    });
}

/// 把原生标题栏染成与侧边栏一致的深色，并用白色标题文字。
#[cfg(target_os = "windows")]
fn apply_dark_titlebar() -> bool {
    use std::ffi::c_void;

    unsafe extern "system" {
        fn FindWindowW(class_name: *const u16, window_name: *const u16) -> *mut c_void;
        fn DwmSetWindowAttribute(
            hwnd: *mut c_void,
            attribute: u32,
            value: *const c_void,
            size: u32,
        ) -> i32;
    }

    let title: Vec<u16> = "Music One\0".encode_utf16().collect();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
        if hwnd.is_null() {
            return false;
        }
        let dark: i32 = 1;
        let _ = DwmSetWindowAttribute(hwnd, 20, &dark as *const _ as *const c_void, 4);
        // 35 = DWMWA_CAPTION_COLOR，COLORREF 为 0x00BBGGRR（#13151B）。
        let caption_color: u32 = 0x001B1513;
        let _ = DwmSetWindowAttribute(hwnd, 35, &caption_color as *const _ as *const c_void, 4);
        // 36 = DWMWA_TEXT_COLOR（#ECF0F6）。
        let text_color: u32 = 0x00F6F0EC;
        let _ = DwmSetWindowAttribute(hwnd, 36, &text_color as *const _ as *const c_void, 4);
        true
    }
}

#[cfg(not(target_os = "windows"))]
fn apply_dark_titlebar() -> bool {
    true
}
