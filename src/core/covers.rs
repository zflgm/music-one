//! 封面图片磁盘缓存（Batch 5）。
//!
//! 封面缓存到 `%APPDATA%\MusicOne\covers\<md5(cover_id)>.<ext>`；GPUI 的 `img()`
//! 需要根据文件扩展名识别格式，因此按实际图片类型使用 jpg/png/webp/gif 扩展名。

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};

const EXTENSIONS: [&str; 4] = ["jpg", "png", "webp", "gif"];
/// 单张封面最大 8 MiB，防止异常响应占满内存/磁盘。
pub const MAX_COVER_BYTES: usize = 8 * 1024 * 1024;

pub fn cache_dir() -> PathBuf {
    crate::core::config::covers_dir()
}

/// 返回已缓存的封面文件路径（按扩展名依次检查）。
pub fn existing_cover(cover_id: &str) -> Option<PathBuf> {
    if cover_id.trim().is_empty() {
        return None;
    }
    let dir = cache_dir();
    let key = cache_key(cover_id);
    for ext in EXTENSIONS {
        let path = dir.join(format!("{key}.{ext}"));
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

pub fn cache_key(cover_id: &str) -> String {
    crate::core::navidrome::md5_hex(&format!("cover:{cover_id}"))
}

/// 根据图片字节头（优先）或 Content-Type 判断扩展名。
pub fn detect_extension(bytes: &[u8], content_type: &str) -> &'static str {
    if bytes.len() >= 8 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" {
        return "png";
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return "jpg";
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return "webp";
    }
    if bytes.len() >= 6 && (&bytes[..6] == b"GIF87a" || &bytes[..6] == b"GIF89a") {
        return "gif";
    }
    let lower = content_type.to_ascii_lowercase();
    if lower.contains("png") {
        "png"
    } else if lower.contains("webp") {
        "webp"
    } else if lower.contains("gif") {
        "gif"
    } else {
        "jpg"
    }
}

/// 将下载的封面写入磁盘缓存并返回最终路径；旧扩展名的缓存会被清理。
pub fn store_cover(cover_id: &str, bytes: &[u8], content_type: &str) -> Result<PathBuf> {
    if bytes.is_empty() {
        bail!("封面内容为空");
    }
    if bytes.len() > MAX_COVER_BYTES {
        bail!("封面文件过大：{} 字节", bytes.len());
    }
    let dir = cache_dir();
    fs::create_dir_all(&dir).with_context(|| format!("创建封面缓存目录失败：{}", dir.display()))?;
    let key = cache_key(cover_id);
    let ext = detect_extension(bytes, content_type);
    let path = dir.join(format!("{key}.{ext}"));
    let tmp = dir.join(format!("{key}.{ext}.tmp"));
    fs::write(&tmp, bytes).with_context(|| format!("写入封面缓存失败：{}", tmp.display()))?;
    // 覆盖旧扩展名缓存（例如服务器更换封面后格式变化）。
    for old_ext in EXTENSIONS {
        if old_ext != ext {
            let old = dir.join(format!("{key}.{old_ext}"));
            if old.exists() {
                let _ = fs::remove_file(old);
            }
        }
    }
    if path.exists() {
        let _ = fs::remove_file(&path);
    }
    fs::rename(&tmp, &path).with_context(|| format!("保存封面缓存失败：{}", path.display()))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_image_extensions() {
        assert_eq!(detect_extension(b"\x89PNG\r\n\x1a\nrest", "image/jpeg"), "png");
        assert_eq!(detect_extension(&[0xFF, 0xD8, 0xFF, 0xE0], "application/octet-stream"), "jpg");
        assert_eq!(detect_extension(b"RIFFxxxxWEBPxxxx", "image/webp"), "webp");
        assert_eq!(detect_extension(b"GIF89a...", ""), "gif");
        assert_eq!(detect_extension(b"xxxx", "image/png"), "png");
        assert_eq!(detect_extension(b"xxxx", "application/octet-stream"), "jpg");
    }

    #[test]
    fn cache_key_is_stable_and_filename_safe() {
        let key = cache_key("../cover id/中文");
        assert_eq!(key.len(), 32);
        assert!(key.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(key, cache_key("../cover id/中文"));
    }
}
