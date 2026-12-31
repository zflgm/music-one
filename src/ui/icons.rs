use gpui::{Styled, Svg, px, rgb, svg};

pub const LOGO_PNG: &[u8] = include_bytes!("../../assets/musicone.png");

pub const SONGS: &[u8] = include_bytes!("../../assets/icons/songs.svg");
pub const ALBUM: &[u8] = include_bytes!("../../assets/icons/album.svg");
pub const ARTIST: &[u8] = include_bytes!("../../assets/icons/artist.svg");
pub const PLAYLIST: &[u8] = include_bytes!("../../assets/icons/playlist.svg");
pub const HEART: &[u8] = include_bytes!("../../assets/icons/heart.svg");
pub const QUEUE: &[u8] = include_bytes!("../../assets/icons/queue.svg");
pub const SETTINGS: &[u8] = include_bytes!("../../assets/icons/settings.svg");
pub const SEARCH: &[u8] = include_bytes!("../../assets/icons/search.svg");
pub const PREV: &[u8] = include_bytes!("../../assets/icons/prev.svg");
pub const NEXT: &[u8] = include_bytes!("../../assets/icons/next.svg");
pub const PLAY: &[u8] = include_bytes!("../../assets/icons/play.svg");
pub const PAUSE: &[u8] = include_bytes!("../../assets/icons/pause.svg");
pub const VOLUME: &[u8] = include_bytes!("../../assets/icons/volume.svg");
pub const SHUFFLE: &[u8] = include_bytes!("../../assets/icons/shuffle.svg");
pub const REPEAT: &[u8] = include_bytes!("../../assets/icons/repeat.svg");
#[allow(dead_code)]
pub const FOLDER: &[u8] = include_bytes!("../../assets/icons/folder.svg");

/// GPUI 的 `svg()` 以文字颜色给单色 SVG 上色，所以图标统一用纯白模板 + text_color 着色。
pub fn icon(data: &'static [u8], size: f32, color: u32) -> Svg {
    svg()
        .data(data)
        .size(px(size))
        .flex_none()
        .text_color(rgb(color))
}
