//! 自定义壁纸缓存图片的 GPUI 加载。
//!
//! 默认背景已改为 `theme::ambient_light()` 在运行时栅格化的环境光 SVG；
//! 这里只负责读取已处理好的壁纸缓存 JPEG。

use std::{fs, path::Path, sync::Arc};

use gpui::{Image, ImageFormat};

/// 读取已生成的自定义壁纸缓存（固定为 JPEG）。
pub fn load_wallpaper_image(path: &Path) -> Option<Arc<Image>> {
    let bytes = fs::read(path).ok()?;
    Some(Arc::new(Image::from_bytes(ImageFormat::Jpeg, bytes)))
}
