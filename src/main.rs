mod core;
mod player;
mod platform;
mod ui;

use std::time::Duration;

use gpui::{
    App, AppContext, Bounds, SharedString, TaskExt, TitlebarOptions, WindowAppearance, WindowBounds,
    WindowOptions, px, size,
};
use gpui_platform::application;

use crate::{
    core::{config, log},
    ui::{MusicApp, theme},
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
                    // 自绘标题栏：隐藏 Windows 原生标题栏，窗口控制按钮放进软件自己的顶栏。
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                // 最小尺寸由普通/迷你模式各自在窗口尺寸观察器中约束，便于迷你模式缩小窗口。
                window_min_size: Some(size(px(360.0), px(132.0))),
                focus: true,
                ..Default::default()
            },
            move |window, cx| {
                let system_light = matches!(window.appearance(), WindowAppearance::Light);
                let app = cx.new(|cx| MusicApp::new(cx, config, system_light));
                let _ = app.update(cx, |app, cx| app.attach_window(window, cx));
                app
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);

        // 窗口创建后给系统标题栏套上当前主题配色（Windows 11 DWM），并写一条就绪日志。
        cx.spawn(async move |cx| {
            for _ in 0..12 {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                if apply_titlebar_theme() {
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

/// 按当前主题给原生标题栏套用深色/浅色配色。
#[cfg(target_os = "windows")]
pub(crate) fn apply_titlebar_theme() -> bool {
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Debug)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    unsafe extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: *mut c_void,
            attribute: u32,
            value: *const c_void,
            size: u32,
        ) -> i32;
        fn SetWindowPos(
            hwnd: *mut c_void,
            insert_after: *mut c_void,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
        fn GetWindowRect(hwnd: *mut c_void, rect: *mut Rect) -> i32;
    }

    let (caption_color, text_color) = theme::titlebar_colors();
    let dark: i32 = if theme::is_light() { 0 } else { 1 };
    let raw = crate::platform::main_window_handle();
    if raw == 0 {
        return false;
    }
    let hwnd = raw as *mut c_void;
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, 20, &dark as *const _ as *const c_void, 4);
        // 33 = DWMWA_WINDOW_CORNER_PREFERENCE，2 = DWMWCP_ROUND。无边框窗口也保留 Win11 圆角。
        let corner: i32 = 2;
        let _ = DwmSetWindowAttribute(hwnd, 33, &corner as *const _ as *const c_void, 4);
        // 35 = DWMWA_CAPTION_COLOR，COLORREF 为 0x00BBGGRR。
        let _ = DwmSetWindowAttribute(
            hwnd,
            35,
            &caption_color as *const _ as *const c_void,
            4,
        );
        // 36 = DWMWA_TEXT_COLOR。
        let _ = DwmSetWindowAttribute(hwnd, 36, &text_color as *const _ as *const c_void, 4);
        // 以原始位置/尺寸重新应用一次窗口位置，强制 DWM 重绘非客户区（标题栏）。
        let mut rect = Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetWindowRect(hwnd, &mut rect) != 0 {
            let width = (rect.right - rect.left).max(1);
            let height = (rect.bottom - rect.top).max(1);
            let _ = SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                rect.left,
                rect.top,
                width,
                height,
                0x0004 | 0x0020, // SWP_NOZORDER | SWP_FRAMECHANGED
            );
        }
        true
    }
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn apply_titlebar_theme() -> bool {
    true
}
