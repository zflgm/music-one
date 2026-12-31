//! 运行时可切换主题色板（深色 / 浅色）。
//!
//! 界面绘制时读取当前色板；`MusicApp` 根据配置 `theme`（深色 / 浅色 / 跟随系统）
//! 在启动、切换设置或系统外观变化时调用 `set_light`。

use std::sync::atomic::{AtomicBool, Ordering};

static LIGHT: AtomicBool = AtomicBool::new(false);

pub fn set_light(light: bool) {
    LIGHT.store(light, Ordering::Relaxed);
}

pub fn is_light() -> bool {
    LIGHT.load(Ordering::Relaxed)
}

fn pick(dark: u32, light: u32) -> u32 {
    if is_light() { light } else { dark }
}

#[allow(non_snake_case)]
pub fn BG() -> u32 { pick(0x0F1116, 0xF4F5F8) }
#[allow(non_snake_case)]
pub fn SIDEBAR() -> u32 { pick(0x13151B, 0xECEFF4) }
#[allow(non_snake_case)]
pub fn PLAYER_BAR() -> u32 { pick(0x121419, 0xFFFFFF) }
#[allow(non_snake_case)]
pub fn SURFACE() -> u32 { pick(0x191D25, 0xFFFFFF) }
#[allow(non_snake_case)]
pub fn SURFACE_2() -> u32 { pick(0x232937, 0xE6EAF0) }
#[allow(non_snake_case)]
pub fn ROW_HOVER() -> u32 { pick(0x1A1F29, 0xEAEEF5) }
#[allow(non_snake_case)]
pub fn ROW_ACTIVE() -> u32 { pick(0x262C3B, 0xFBDDE2) }
#[allow(non_snake_case)]
pub fn NAV_ACTIVE() -> u32 { pick(0x212633, 0xF3DDE2) }
#[allow(non_snake_case)]
pub fn BORDER() -> u32 { pick(0x252B37, 0xD8DEE8) }
#[allow(non_snake_case)]
pub fn BORDER_SOFT() -> u32 { pick(0x1D212B, 0xE3E8F0) }

#[allow(non_snake_case)]
pub fn TEXT() -> u32 { pick(0xECF0F6, 0x151922) }
#[allow(non_snake_case)]
pub fn TEXT_SECONDARY() -> u32 { pick(0xA4ADBC, 0x4B5565) }
#[allow(non_snake_case)]
pub fn TEXT_MUTED() -> u32 { pick(0x6D7788, 0x7C8798) }

#[allow(non_snake_case)]
pub fn ACCENT() -> u32 { pick(0xFA233B, 0xE01A32) }
#[allow(non_snake_case)]
pub fn ACCENT_HOVER() -> u32 { pick(0xFF3D53, 0xC8162B) }
#[allow(non_snake_case)]
pub fn ACCENT_SOFT() -> u32 { pick(0xFF6074, 0xD91B33) }
#[allow(non_snake_case)]
pub fn ACCENT_DIM() -> u32 { pick(0x3A1720, 0xFBDFE4) }

#[allow(non_snake_case)]
pub fn COVER_BG() -> u32 { pick(0x2B1820, 0xF3E1E6) }
#[allow(non_snake_case)]
pub fn PROGRESS_TRACK() -> u32 { pick(0x2A303C, 0xD9DEE7) }
#[allow(non_snake_case)]
pub fn KEYCAP_BG() -> u32 { pick(0x232936, 0xE8ECF3) }

#[allow(non_snake_case)]
pub fn SUCCESS() -> u32 { pick(0x4ADE80, 0x15803D) }
#[allow(non_snake_case)]
pub fn DANGER() -> u32 { pick(0xF87171, 0xDC2626) }
#[allow(non_snake_case)]
pub fn WARNING() -> u32 { pick(0xFBBF24, 0xB45309) }

/// 当前主题下原生标题栏配色（caption 背景、标题文字）。
pub fn titlebar_colors() -> (u32, u32) {
    if is_light() {
        (0x00F4F3F8, 0x00221915) // #F8F3F4 / #151922
    } else {
        (0x001B1513, 0x00F6F0EC) // #13151B / #ECF0F6
    }
}
