use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::core::{
    log,
    models::{PlaylistSortMode, SourceKind},
};

/// 主题偏好。Batch 1 只实现深色外观，其余选项保留给后续批次。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub theme: ThemePreference,
    /// 音量百分比，0–100。
    pub volume: f64,
    pub active_source: SourceKind,
    pub window: WindowConfig,
    pub navidrome: NavidromeConfig,
    pub local_library: LocalLibraryConfig,
    /// 是否在「全部歌曲」页显示「随机播放全部」按钮（默认关闭）。
    pub show_random_all: bool,
    /// 是否在「查看信息」弹层显示歌曲 ID / 专辑 ID / 艺术家 ID 等技术 ID（默认关闭）。
    pub show_track_tech_ids: bool,
    /// 单曲下载目录；None 表示使用默认目录 `%USERPROFILE%\Music\Music One`。
    pub download_dir: Option<String>,
    /// 各歌单的本地展示排序方式；只保存非自定义模式，未出现的歌单默认自定义排序。
    #[serde(default)]
    pub playlist_sort_modes: BTreeMap<String, PlaylistSortMode>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: ThemePreference::Dark,
            volume: 65.0,
            active_source: SourceKind::Local,
            window: WindowConfig::default(),
            navidrome: NavidromeConfig::default(),
            local_library: LocalLibraryConfig::default(),
            show_random_all: false,
            show_track_tech_ids: false,
            download_dir: None,
            playlist_sort_modes: BTreeMap::new(),
        }
    }
}

impl AppConfig {
    /// 把越界或非法的值拉回安全范围，避免坏配置影响启动。
    pub fn normalized(mut self) -> Self {
        if !self.volume.is_finite() {
            self.volume = 65.0;
        }
        self.volume = self.volume.clamp(0.0, 100.0);
        self.window.width = self.window.width.clamp(960.0, 3840.0);
        self.window.height = self.window.height.clamp(640.0, 2160.0);
        if self
            .download_dir
            .as_deref()
            .is_some_and(|value| value.trim().is_empty())
        {
            self.download_dir = None;
        }
        self
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowConfig {
    pub width: f32,
    pub height: f32,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            width: 1280.0,
            height: 820.0,
        }
    }
}

/// Navidrome 连接信息。密码不在这里保存：Batch 2 会改用系统凭据存储。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct NavidromeConfig {
    pub server_url: String,
    pub username: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct LocalLibraryConfig {
    pub folders: Vec<String>,
}

/// 配置与日志所在目录。可用 `MUSIC_ONE_HOME` 覆盖（便于测试和便携运行）。
pub fn app_dir() -> PathBuf {
    if let Some(home) = env::var_os("MUSIC_ONE_HOME") {
        if !home.is_empty() {
            return PathBuf::from(home);
        }
    }
    if let Some(appdata) = env::var_os("APPDATA") {
        if !appdata.is_empty() {
            return PathBuf::from(appdata).join("MusicOne");
        }
    }
    PathBuf::from(".music-one")
}

pub fn config_path() -> PathBuf {
    app_dir().join("config.json")
}

pub fn log_dir() -> PathBuf {
    app_dir().join("logs")
}

/// Windows DPAPI 加密后的 Navidrome 密码文件（不放进 config.json）。
pub fn credential_path() -> PathBuf {
    app_dir().join("credential.dat")
}

/// SQLite 曲库缓存文件。它只是缓存，随时可以从 Navidrome 重新拉取。
pub fn library_db_path() -> PathBuf {
    app_dir().join("library.db")
}

/// 播放队列顺序持久化文件。
pub fn queue_path() -> PathBuf {
    app_dir().join("queue.json")
}

/// 封面图片缓存目录。
pub fn covers_dir() -> PathBuf {
    app_dir().join("covers")
}

/// 本地歌词缓存目录（.lrc 文件）。
pub fn lyrics_dir() -> PathBuf {
    app_dir().join("lyrics")
}

/// 单曲下载默认目录：`%USERPROFILE%\Music\Music One`（非 Windows 环境下退回 HOME）。
pub fn default_download_dir() -> PathBuf {
    let home = env::var_os("USERPROFILE")
        .or_else(|| env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| app_dir());
    home.join("Music").join("Music One")
}

/// 解析最终下载目录：配置里指定了有效绝对路径就用它，否则使用默认目录。
pub fn resolve_download_dir(config: &AppConfig) -> PathBuf {
    match config.download_dir.as_deref().map(str::trim) {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => default_download_dir(),
    }
}

/// 读取配置；不存在时写入默认配置，损坏时备份后重建默认配置。
pub fn load_or_init() -> AppConfig {
    let path = config_path();
    if path.exists() {
        match load_from(&path) {
            Ok(config) => {
                log::info(format!("已加载配置：{}", path.display()));
                return config;
            }
            Err(error) => {
                let backup = path.with_extension("json.broken");
                let _ = fs::rename(&path, &backup);
                log::warn(format!(
                    "配置文件无法解析（{error}），已备份到 {} 并重建默认配置",
                    backup.display()
                ));
            }
        }
    }

    let config = AppConfig::default();
    match config.save_to(&path) {
        Ok(()) => log::info(format!("已写入默认配置：{}", path.display())),
        Err(error) => log::warn(format!("写入默认配置失败：{error}")),
    }
    config
}

pub fn load_from(path: &Path) -> Result<AppConfig> {
    let text =
        fs::read_to_string(path).with_context(|| format!("读取配置失败：{}", path.display()))?;
    let config: AppConfig = serde_json::from_str(&text).context("解析配置 JSON 失败")?;
    Ok(config.normalized())
}

impl AppConfig {
    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("创建配置目录失败：{}", parent.display()))?;
        }
        let text = serde_json::to_string_pretty(self).context("序列化配置失败")?;
        fs::write(path, format!("{text}\n"))
            .with_context(|| format!("写入配置失败：{}", path.display()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_config_path(name: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        env::temp_dir().join(format!("music-one-{name}-{stamp}.json"))
    }

    #[test]
    fn default_config_is_dark_and_safe() {
        let config = AppConfig::default();
        assert_eq!(config.theme, ThemePreference::Dark);
        assert_eq!(config.volume, 65.0);
        assert_eq!(config.window.width, 1280.0);
        assert!(!config.show_random_all);
        assert!(!config.show_track_tech_ids);
        assert_eq!(config.download_dir, None);
        assert!(config.playlist_sort_modes.is_empty());
    }

    #[test]
    fn playlist_sort_modes_roundtrip_and_old_config_defaults_to_empty() {
        let old = r#"{"theme":"dark","volume":70.0}"#;
        let config: AppConfig = serde_json::from_str(old).unwrap();
        assert!(config.playlist_sort_modes.is_empty());

        let mut config = AppConfig::default();
        config
            .playlist_sort_modes
            .insert("pl-1".into(), PlaylistSortMode::Title);
        config
            .playlist_sort_modes
            .insert("pl-2".into(), PlaylistSortMode::Album);
        let json = serde_json::to_string(&config).unwrap();
        let loaded: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(
            loaded.playlist_sort_modes.get("pl-1").copied(),
            Some(PlaylistSortMode::Title)
        );
        assert_eq!(
            loaded.playlist_sort_modes.get("pl-2").copied(),
            Some(PlaylistSortMode::Album)
        );
    }

    #[test]
    fn old_config_without_new_fields_uses_safe_defaults() {
        let old = r#"{"theme":"dark","volume":70.0,"show_random_all":true}"#;
        let config: AppConfig = serde_json::from_str(old).unwrap();
        assert!(config.show_random_all);
        assert!(!config.show_track_tech_ids);
        assert_eq!(config.download_dir, None);
    }

    #[test]
    fn old_config_without_show_random_all_defaults_to_off() {
        let old = r#"{"theme":"dark","volume":70.0,"window":{"width":1280.0,"height":820.0}}"#;
        let config: AppConfig = serde_json::from_str(old).unwrap();
        assert!(!config.show_random_all);
        assert_eq!(config.volume, 70.0);
    }

    #[test]
    fn config_roundtrip_and_password_never_serialized() {
        let path = temp_config_path("roundtrip");
        let mut config = AppConfig::default();
        config.volume = 72.0;
        config.navidrome.server_url = "http://navidrome.example.com:4533".into();
        config.navidrome.username = "demo".into();
        config.save_to(&path).unwrap();

        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"volume\": 72.0"));
        assert!(!text.to_lowercase().contains("password"));

        let loaded = load_from(&path).unwrap();
        assert_eq!(loaded, config);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn config_normalizes_bad_numbers() {
        let config = AppConfig {
            volume: 300.0,
            window: WindowConfig {
                width: 100.0,
                height: 100.0,
            },
            ..Default::default()
        }
        .normalized();
        assert_eq!(config.volume, 100.0);
        assert_eq!(config.window.width, 960.0);
        assert_eq!(config.window.height, 640.0);
    }
}
