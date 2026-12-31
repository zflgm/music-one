//! 平台集成（Batch 5）：系统托盘、全局媒体键与迷你窗口置顶。
//!
//! Windows 上托盘与媒体键共用一条独立消息线程：
//! - 托盘图标使用内嵌的 `assets/musicone.ico`，右键弹出菜单（显示主窗口 / 播放暂停 / 上一首 / 下一首 / 退出）；
//! - 媒体键通过 `RegisterHotKey` 注册播放/暂停、上一首、下一首；
//! - 托盘与媒体键事件通过 channel 交给 UI ticker 执行。

use std::sync::mpsc::Receiver;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    TogglePlay,
    Previous,
    Next,
    Quit,
}

pub struct TrayService {
    pub commands: Receiver<TrayCommand>,
}

#[cfg(not(target_os = "windows"))]
pub fn start_tray() -> Option<TrayService> {
    let (_tx, rx) = std::sync::mpsc::channel();
    Some(TrayService { commands: rx })
}

#[cfg(not(target_os = "windows"))]
pub fn set_always_on_top(_on: bool) {}

#[cfg(target_os = "windows")]
mod windows_impl {
    use std::mem::size_of;
    use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
    use std::sync::{Mutex, OnceLock};
    use std::sync::mpsc::{self, Sender};

    use windows_sys::Win32::Foundation::{
        GetLastError, HWND, LPARAM, LRESULT, POINT, WPARAM,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK,
    };
    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
        DestroyIcon, DestroyWindow, DispatchMessageW, EnumWindows, GetCursorPos,
        GetWindowThreadProcessId, GetMessageW, GetWindowLongPtrW, IsWindowVisible, LoadIconW,
        RegisterClassExW, SetForegroundWindow, SetWindowPos, ShowWindow, TrackPopupMenu,
        TranslateMessage, WNDCLASSEXW, GWL_EXSTYLE, HWND_NOTOPMOST, HWND_TOPMOST, IDI_APPLICATION,
        MF_SEPARATOR, MF_STRING, MSG, SW_RESTORE, SWP_NOMOVE, SWP_NOSIZE, TPM_RETURNCMD,
        TPM_RIGHTBUTTON, WM_APP, WM_CONTEXTMENU, WM_HOTKEY, WM_LBUTTONDBLCLK, WM_RBUTTONUP,
        WS_EX_APPWINDOW, WS_EX_TOOLWINDOW, WS_OVERLAPPED,
    };

    use super::TrayCommand;
    use super::TrayService;
    use crate::core::log;

    const TRAY_ICON_ID: u32 = 1;
    const TRAY_CALLBACK_MSG: u32 = WM_APP + 1;
    const MENU_SHOW: usize = 1;
    const MENU_TOGGLE: usize = 2;
    const MENU_PREV: usize = 3;
    const MENU_NEXT: usize = 4;
    const MENU_QUIT: usize = 5;
    const HOTKEY_TOGGLE: i32 = 1;
    const HOTKEY_NEXT: i32 = 2;
    const HOTKEY_PREV: i32 = 3;

    static TRAY_TX: OnceLock<Mutex<Option<Sender<TrayCommand>>>> = OnceLock::new();
    static APP_ICON: &[u8] = include_bytes!("../assets/musicone.ico");
    static MAIN_PID: AtomicU32 = AtomicU32::new(0);
    static FOUND_HWND: AtomicIsize = AtomicIsize::new(0);

    unsafe extern "system" fn enum_main_proc(hwnd: HWND, _lparam: LPARAM) -> i32 {
        let mut pid: u32 = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        if pid == MAIN_PID.load(Ordering::Relaxed)
            && unsafe { IsWindowVisible(hwnd) } != 0
            && unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } & (WS_EX_TOOLWINDOW as isize) == 0
        {
            FOUND_HWND.store(hwnd as isize, Ordering::Relaxed);
            return 0;
        }
        1
    }

    /// 当前进程主窗口 HWND（通过 EnumWindows 按进程 ID + 可见窗口查找）。
    pub fn main_window_handle() -> isize {
        MAIN_PID.store(std::process::id(), Ordering::Relaxed);
        FOUND_HWND.store(0, Ordering::Relaxed);
        unsafe {
            let _ = EnumWindows(Some(enum_main_proc), 0);
        }
        FOUND_HWND.load(Ordering::Relaxed)
    }

    fn send(command: TrayCommand) {
        if let Some(lock) = TRAY_TX.get() {
            if let Ok(guard) = lock.lock() {
                if let Some(tx) = guard.as_ref() {
                    let _ = tx.send(command);
                }
            }
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn show_main_window() {
        let raw = main_window_handle();
        if raw != 0 {
            let hwnd = raw as HWND;
            unsafe {
                ShowWindow(hwnd, SW_RESTORE);
                SetForegroundWindow(hwnd);
            }
        }
    }

    unsafe fn show_tray_menu(hwnd: HWND) {
        let menu = unsafe { CreatePopupMenu() };
        if menu.is_null() {
            return;
        }
        let labels = [
            (MENU_SHOW, "显示主窗口"),
            (MENU_TOGGLE, "播放 / 暂停"),
            (MENU_PREV, "上一首"),
            (MENU_NEXT, "下一首"),
        ];
        for (id, text) in labels {
            let w = wide(text);
            unsafe {
                AppendMenuW(menu, MF_STRING, id, w.as_ptr());
            }
        }
        unsafe {
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            let quit = wide("退出 Music One");
            AppendMenuW(menu, MF_STRING, MENU_QUIT, quit.as_ptr());
        }
        let mut point = POINT { x: 0, y: 0 };
        unsafe {
            GetCursorPos(&mut point);
            // 必须先置前，否则点击菜单外部时菜单不会消失。
            SetForegroundWindow(hwnd);
            let command = TrackPopupMenu(
                menu,
                TPM_RIGHTBUTTON | TPM_RETURNCMD,
                point.x,
                point.y,
                0,
                hwnd,
                std::ptr::null(),
            ) as usize;
            match command {
                MENU_SHOW => show_main_window(),
                MENU_TOGGLE => send(TrayCommand::TogglePlay),
                MENU_PREV => send(TrayCommand::Previous),
                MENU_NEXT => send(TrayCommand::Next),
                MENU_QUIT => send(TrayCommand::Quit),
                _ => {}
            }
        }
    }

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match message {
            TRAY_CALLBACK_MSG => {
                let event = (lparam & 0xFFFF) as u32;
                if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
                    unsafe { show_tray_menu(hwnd) };
                } else if event == WM_LBUTTONDBLCLK {
                    unsafe { show_main_window() };
                }
                0
            }
            WM_HOTKEY => {
                match wparam as i32 {
                    HOTKEY_TOGGLE => send(TrayCommand::TogglePlay),
                    HOTKEY_NEXT => send(TrayCommand::Next),
                    HOTKEY_PREV => send(TrayCommand::Previous),
                    _ => {}
                }
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
        }
    }

    fn load_app_icon() -> usize {
        // ICO 文件：6 字节头 + 16 字节目录项 + 图片数据。取第一张图作为托盘图标。
        let bytes = APP_ICON;
        if bytes.len() > 22 && bytes[0] == 0 && bytes[1] == 0 && bytes[2] == 1 && bytes[3] == 0 {
            let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
            if count > 0 {
                let size = u32::from_le_bytes([bytes[14], bytes[15], bytes[16], bytes[17]]) as usize;
                let offset =
                    u32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]) as usize;
                if offset.saturating_add(size) <= bytes.len() && size > 0 {
                    let icon = unsafe {
                        CreateIconFromResourceEx(
                            bytes[offset..].as_ptr(),
                            size as u32,
                            1,
                            0x0003_0000,
                            0,
                            0,
                            0,
                        )
                    };
                    if !icon.is_null() {
                        return icon as usize;
                    }
                }
            }
        }
        let icon = unsafe { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) };
        icon as usize
    }

    pub fn start_tray() -> Option<TrayService> {
        let (tx, rx) = mpsc::channel();
        let lock = TRAY_TX.get_or_init(|| Mutex::new(None));
        if let Ok(mut guard) = lock.lock() {
            *guard = Some(tx);
        }
        let spawn = std::thread::Builder::new()
            .name("music-one-tray".into())
            .spawn(|| {
                if let Err(error) = run_tray_thread() {
                    log::warn(format!("系统托盘/媒体键线程启动失败：{error}"));
                }
            });
        match spawn {
            Ok(_) => Some(TrayService { commands: rx }),
            Err(error) => {
                log::warn(format!("创建系统托盘线程失败：{error}"));
                None
            }
        }
    }

    fn run_tray_thread() -> Result<(), String> {
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let class_name = wide("MusicOneTrayHost");
            let window_name = wide("MusicOneTrayHost");
            let mut class: WNDCLASSEXW = std::mem::zeroed();
            class.cbSize = size_of::<WNDCLASSEXW>() as u32;
            class.lpfnWndProc = Some(window_proc);
            class.hInstance = instance;
            class.lpszClassName = class_name.as_ptr();
            if RegisterClassExW(&class) == 0 {
                let error = GetLastError();
                log::warn(format!("注册托盘窗口类失败（错误码 {error}）"));
            }
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                window_name.as_ptr(),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return Err("创建托盘消息窗口失败".into());
            }

            let icon = load_app_icon();
            let mut data: NOTIFYICONDATAW = std::mem::zeroed();
            data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            data.hWnd = hwnd;
            data.uID = TRAY_ICON_ID;
            data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
            data.uCallbackMessage = TRAY_CALLBACK_MSG;
            data.hIcon = icon as _;
            let tip: Vec<u16> = "Music One"
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            for (index, unit) in tip.iter().take(127).enumerate() {
                data.szTip[index] = *unit;
            }
            if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
                log::warn("添加系统托盘图标失败");
            } else {
                log::info("系统托盘图标已添加");
            }

            let hotkeys = [
                (HOTKEY_TOGGLE, VK_MEDIA_PLAY_PAUSE),
                (HOTKEY_NEXT, VK_MEDIA_NEXT_TRACK),
                (HOTKEY_PREV, VK_MEDIA_PREV_TRACK),
            ];
            for (id, vk) in hotkeys {
                if RegisterHotKey(hwnd, id, 0, vk as u32) != 0 {
                    log::info(format!("媒体键已注册：hotkey={id}"));
                } else {
                    let error = GetLastError();
                    log::warn(format!("媒体键注册失败（hotkey={id}, 错误码 {error}），可能被其他程序占用"));
                }
            }

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            if icon != 0 {
                let _ = DestroyIcon(icon as _);
            }
            let _ = DestroyWindow(hwnd);
            Ok(())
        }
    }

    pub fn set_always_on_top(on: bool) {
        let raw = main_window_handle();
        if raw == 0 {
            return;
        }
        let hwnd = raw as HWND;
        let insert_after = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
        unsafe {
            SetWindowPos(
                hwnd,
                insert_after,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE,
            );
        }
    }

    // 保留未使用告警抑制：这些常量/函数用于后续窗口停靠增强。
    #[allow(dead_code)]
    fn _keep_imports(hwnd: HWND) {
        unsafe {
            let _ = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let _ = WS_EX_TOOLWINDOW;
            let _ = WS_EX_APPWINDOW;
        }
    }
}

#[cfg(target_os = "windows")]
pub use windows_impl::{main_window_handle, set_always_on_top, start_tray};

#[cfg(not(target_os = "windows"))]
pub fn main_window_handle() -> isize {
    0
}
