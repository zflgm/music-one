use serde::{Deserialize, Serialize};

/// 曲库/音源类型。Batch 2 接入 Navidrome，本地曲库在 Batch 2.5 接入。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    /// 本地文件夹里的音频文件。
    #[default]
    Local,
    /// 家用 NAS 上的 Navidrome（Subsonic / OpenSubsonic API）。
    Navidrome,
    /// LX Music 兼容的自定义音源脚本（后续独立批次评估）。
    LxMusic,
}

impl SourceKind {
    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            SourceKind::Local => "本地曲库",
            SourceKind::Navidrome => "Navidrome",
            SourceKind::LxMusic => "自定义音源",
        }
    }

    /// 数据库中保存的稳定字符串标识。
    pub fn as_str(self) -> &'static str {
        match self {
            SourceKind::Local => "local",
            SourceKind::Navidrome => "navidrome",
            SourceKind::LxMusic => "lxmusic",
        }
    }

    pub fn from_db(value: &str) -> Self {
        match value {
            "navidrome" => SourceKind::Navidrome,
            "lxmusic" => SourceKind::LxMusic,
            _ => SourceKind::Local,
        }
    }
}

/// 客户端统一使用的歌曲模型。曲库真相源是 Navidrome 或本地文件，SQLite 只是缓存。
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    /// 来源内唯一 ID；本地曲库可以是路径，Navidrome 是歌曲 ID。
    pub id: String,
    pub title: String,
    pub artist: String,
    pub artist_id: Option<String>,
    pub album: String,
    pub album_id: Option<String>,
    pub duration_secs: u32,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub source: SourceKind,
    /// Navidrome 的 coverArt 标识（本地曲库以后可存封面路径）。
    pub cover_art_id: Option<String>,
}

impl Track {
    pub fn duration_text(&self) -> String {
        format_duration(self.duration_secs)
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Album {
    pub id: String,
    pub name: String,
    pub artist: String,
    pub artist_id: Option<String>,
    pub year: Option<u32>,
    pub song_count: u32,
    pub cover_art_id: Option<String>,
    pub source: SourceKind,
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Artist {
    pub id: String,
    pub name: String,
    pub album_count: u32,
    pub source: SourceKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub song_count: u32,
    pub source: SourceKind,
    /// 歌单内歌曲 ID 顺序（与曲库 tracks 的 id 对应）。
    #[serde(default)]
    pub track_ids: Vec<String>,
}

/// 歌单展示排序方式。仅作为本地视图状态，不改变服务端保存的自定义顺序。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlaylistSortMode {
    #[default]
    Manual,
    Title,
    Artist,
    Album,
}

impl PlaylistSortMode {
    pub fn label(self) -> &'static str {
        match self {
            PlaylistSortMode::Manual => "自定义排序",
            PlaylistSortMode::Title => "按歌名排序",
            PlaylistSortMode::Artist => "按歌手排序",
            PlaylistSortMode::Album => "按专辑排序",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            PlaylistSortMode::Manual => "自定义",
            PlaylistSortMode::Title => "歌名",
            PlaylistSortMode::Artist => "歌手",
            PlaylistSortMode::Album => "专辑",
        }
    }
}

pub fn format_duration(total_secs: u32) -> String {
    let minutes = total_secs / 60;
    let seconds = total_secs % 60;
    format!("{minutes:02}:{seconds:02}")
}

pub fn format_position(position_secs: f64) -> String {
    if !position_secs.is_finite() || position_secs <= 0.0 {
        return "00:00".into();
    }
    format_duration(position_secs.floor() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_formatting() {
        assert_eq!(format_duration(0), "00:00");
        assert_eq!(format_duration(226), "03:46");
        assert_eq!(format_duration(3661), "61:01");
        assert_eq!(format_position(74.9), "01:14");
        assert_eq!(format_position(f64::NAN), "00:00");
    }

    #[test]
    fn source_kind_db_roundtrip() {
        for kind in [SourceKind::Local, SourceKind::Navidrome, SourceKind::LxMusic] {
            assert_eq!(SourceKind::from_db(kind.as_str()), kind);
        }
        assert_eq!(SourceKind::from_db("unknown"), SourceKind::Local);
    }
}
