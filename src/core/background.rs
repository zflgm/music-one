//! 自定义壁纸的一次性处理与磁盘缓存。
//!
//! 自定义壁纸只在首次选择、或修改模糊/饱和度时处理一次，生成
//! `%APPDATA%\MusicOne\backgrounds\wallpaper-<fingerprint>.jpg`；之后启动直接读取
//! 匹配指纹的缓存图，不再做解码模糊。内置预设是预烘焙图片，不经过这里。

use std::{
    fs::{self, File},
    io::BufWriter,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use image::{Rgb, RgbImage, codecs::jpeg::JpegEncoder, imageops};

use crate::core::{
    config::{self, BackgroundConfig},
    navidrome::md5_hex,
};

const MAX_WIDTH: u32 = 1600;
const MAX_HEIGHT: u32 = 1000;
const JPEG_QUALITY: u8 = 86;

pub fn cache_dir() -> PathBuf {
    config::app_dir().join("backgrounds")
}

/// 源文件路径 + 大小 + 修改时间 + 模糊/饱和度参数共同组成缓存指纹。
pub fn fingerprint(path: &Path, blur: f32, saturation: f32) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let modified = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let blur_key = (blur.clamp(0.0, 60.0) * 10.0).round() as i32;
    let sat_key = (saturation.clamp(80.0, 140.0) * 10.0).round() as i32;
    let input = format!(
        "background-v1|{}|{}|{}|{}|{}",
        path.to_string_lossy(),
        meta.len(),
        modified,
        blur_key,
        sat_key
    );
    Some(md5_hex(&input))
}

/// 若缓存已存在且参数一致，返回可直接加载的缓存文件路径。
pub fn cached_wallpaper_for(background: &BackgroundConfig) -> Option<PathBuf> {
    let path = Path::new(background.wallpaper_path.as_deref()?.trim());
    let fp = fingerprint(path, background.blur, background.saturation)?;
    let cache = cache_dir().join(format!("wallpaper-{fp}.jpg"));
    cache.is_file().then_some(cache)
}

/// 处理一次壁纸并写入缓存；同指纹缓存已存在时直接复用。
pub fn build_wallpaper_cache(
    path: &Path,
    blur: f32,
    saturation: f32,
) -> Result<PathBuf, String> {
    if !path.is_file() {
        return Err(format!("找不到壁纸文件：{}", path.display()));
    }
    let fp = fingerprint(path, blur, saturation)
        .ok_or_else(|| format!("无法读取壁纸文件信息：{}", path.display()))?;
    let dir = cache_dir();
    fs::create_dir_all(&dir).map_err(|error| format!("创建背景缓存目录失败：{error}"))?;
    let output = dir.join(format!("wallpaper-{fp}.jpg"));
    if output.is_file() {
        return Ok(output);
    }

    let decoded = image::open(path).map_err(|error| format!("图片无法读取或格式不支持：{error}"))?;
    let mut rgb: RgbImage = decoded.to_rgb8();
    let (src_w, src_h) = rgb.dimensions();
    if src_w == 0 || src_h == 0 {
        return Err("图片尺寸无效".into());
    }
    let scale = ((MAX_WIDTH as f32 / src_w as f32).min(MAX_HEIGHT as f32 / src_h as f32)).min(1.0);
    if scale < 0.999 {
        let new_w = ((src_w as f32 * scale).round() as u32).max(1);
        let new_h = ((src_h as f32 * scale).round() as u32).max(1);
        rgb = imageops::resize(&rgb, new_w, new_h, imageops::FilterType::Lanczos3);
    }
    let blur = blur.clamp(0.0, 60.0);
    if blur >= 0.5 {
        rgb = imageops::fast_blur(&rgb, blur);
    }
    apply_saturation(&mut rgb, saturation.clamp(80.0, 140.0) / 100.0);

    let temp = dir.join(format!("wallpaper-{fp}.tmp"));
    {
        let file = File::create(&temp).map_err(|error| format!("写入背景缓存失败：{error}"))?;
        let mut writer = BufWriter::new(file);
        let mut encoder = JpegEncoder::new_with_quality(&mut writer, JPEG_QUALITY);
        encoder
            .encode_image(&rgb)
            .map_err(|error| format!("编码背景缓存失败：{error}"))?;
        use std::io::Write;
        writer
            .flush()
            .map_err(|error| format!("刷新背景缓存失败：{error}"))?;
    }
    if output.exists() {
        let _ = fs::remove_file(&output);
    }
    fs::rename(&temp, &output).map_err(|error| format!("保存背景缓存失败：{error}"))?;
    cleanup_old_cache(&dir, &fp);
    Ok(output)
}

fn cleanup_old_cache(dir: &Path, keep_fingerprint: &str) {
    let keep_name = format!("wallpaper-{keep_fingerprint}.jpg");
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name == keep_name {
            continue;
        }
        if name.starts_with("wallpaper-") && (name.ends_with(".jpg") || name.ends_with(".tmp")) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// 饱和度系数 1.0 不变，<1 更灰，>1 更艳；按感知亮度回插。
fn apply_saturation(image: &mut RgbImage, factor: f32) {
    if (factor - 1.0).abs() < 0.001 {
        return;
    }
    for Rgb([r, g, b]) in image.pixels_mut() {
        let (rf, gf, bf) = (*r as f32, *g as f32, *b as f32);
        let gray = 0.2126 * rf + 0.7152 * gf + 0.0722 * bf;
        *r = (gray + (rf - gray) * factor).round().clamp(0.0, 255.0) as u8;
        *g = (gray + (gf - gray) * factor).round().clamp(0.0, 255.0) as u8;
        *b = (gray + (bf - gray) * factor).round().clamp(0.0, 255.0) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_is_stable_and_changes_with_params() {
        let path = std::env::temp_dir().join(format!(
            "music-one-bg-test-{}.tmp",
            std::process::id()
        ));
        fs::write(&path, b"not-an-image").unwrap();
        let a = fingerprint(&path, 28.0, 100.0).unwrap();
        let b = fingerprint(&path, 28.0, 100.0).unwrap();
        let c = fingerprint(&path, 40.0, 100.0).unwrap();
        let d = fingerprint(&path, 28.0, 120.0).unwrap();
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_ne!(a, d);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn saturation_preserves_gray_and_scales_color() {
        let mut img = RgbImage::from_pixel(1, 1, Rgb([100, 100, 100]));
        apply_saturation(&mut img, 1.4);
        assert_eq!(img.get_pixel(0, 0).0, [100, 100, 100]);

        let mut img = RgbImage::from_pixel(1, 1, Rgb([200, 100, 100]));
        apply_saturation(&mut img, 1.3);
        let [r, g, b] = img.get_pixel(0, 0).0;
        assert!(r > 200);
        assert!(g < 100 && b < 100);
    }
}
