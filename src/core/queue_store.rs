//! 播放队列持久化：只保存曲目标识顺序，不保存音频数据。
//!
//! 应用重启后按当前曲库重新映射队列，曲库里已不存在的歌曲会被自动跳过。

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::core::models::{SourceKind, Track};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QueueSnapshot {
    /// 形如 `navidrome:song-id` 的曲目标识。
    pub track_keys: Vec<String>,
}

pub fn track_key(track: &Track) -> String {
    format!("{}:{}", track.source.as_str(), track.id)
}

impl QueueSnapshot {
    pub fn from_keys(track_keys: Vec<String>) -> Self {
        Self { track_keys }
    }

    /// 把持久化标识映射回当前曲库的歌曲下标。
    pub fn resolve_indices(&self, tracks: &[Track]) -> Vec<usize> {
        let mut indices = Vec::with_capacity(self.track_keys.len());
        for key in &self.track_keys {
            if let Some(index) = tracks.iter().position(|track| &track_key(track) == key) {
                indices.push(index);
            }
        }
        indices
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("创建队列保存目录失败：{}", parent.display()))?;
            }
        }
        let text = serde_json::to_string_pretty(self).context("序列化播放队列失败")?;
        fs::write(path, format!("{text}\n"))
            .with_context(|| format!("写入播放队列失败：{}", path.display()))?;
        Ok(())
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        let text =
            fs::read_to_string(path).with_context(|| format!("读取播放队列失败：{}", path.display()))?;
        serde_json::from_str(&text).context("解析播放队列 JSON 失败")
    }
}

#[allow(dead_code)]
pub fn source_label(source: SourceKind) -> &'static str {
    source.label()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::models::SourceKind;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn track(id: &str, title: &str) -> Track {
        Track {
            id: id.into(),
            title: title.into(),
            artist: "artist".into(),
            artist_id: None,
            album: "album".into(),
            album_id: None,
            duration_secs: 100,
            track_number: None,
            disc_number: None,
            source: SourceKind::Navidrome,
            cover_art_id: None,
        }
    }

    #[test]
    fn snapshot_roundtrip_and_resolves_missing() {
        let tracks = vec![track("a", "A"), track("b", "B"), track("c", "C")];
        let snapshot = QueueSnapshot::from_keys(vec![
            track_key(&tracks[2]),
            "navidrome:missing".into(),
            track_key(&tracks[0]),
        ]);
        assert_eq!(snapshot.resolve_indices(&tracks), vec![2, 0]);

        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("music-one-queue-{stamp}.json"));
        snapshot.save_to(&path).unwrap();
        let loaded = QueueSnapshot::load_from(&path).unwrap();
        assert_eq!(loaded, snapshot);
        let _ = fs::remove_file(path);
    }
}
