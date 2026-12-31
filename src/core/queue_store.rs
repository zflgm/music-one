//! 播放队列持久化：保存原顺序、随机顺序、当前曲目、播放进度与循环/随机状态。
//!
//! 只保存曲目标识，不保存音频数据；应用重启后按当前曲库重新映射，
//! 曲库里已不存在的歌曲会被自动跳过。旧版只有 `track_keys` 的 `queue.json` 仍可读取。

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::core::models::{SourceKind, Track};
use crate::player::{PlayQueue, RepeatMode};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct QueueSnapshot {
    /// 原始顺序（形如 `navidrome:song-id` 的曲目标识）。
    pub track_keys: Vec<String>,
    /// 开启随机时的当前播放顺序；关闭随机时为 None。
    pub shuffled_keys: Option<Vec<String>>,
    /// 当前曲目标识；没有播放过或无当前曲目时为 None。
    pub current_key: Option<String>,
    /// 当前曲目播放到的秒数。
    pub position_secs: f64,
    /// 是否开启随机。
    pub shuffle: bool,
    /// 循环模式。
    pub repeat: RepeatMode,
}

/// 快照映射回当前曲库后的结果。
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedQueue {
    pub queue: PlayQueue,
    pub position_secs: f64,
}

pub fn track_key(track: &Track) -> String {
    format!("{}:{}", track.source.as_str(), track.id)
}

impl QueueSnapshot {
    #[allow(dead_code)]
    pub fn from_keys(track_keys: Vec<String>) -> Self {
        Self {
            track_keys,
            ..Default::default()
        }
    }

    pub fn from_queue(queue: &PlayQueue, tracks: &[Track], position_secs: f64) -> Self {
        let keys_for = |items: &[usize]| -> Vec<String> {
            items
                .iter()
                .filter_map(|&index| tracks.get(index))
                .map(track_key)
                .collect()
        };
        let track_keys = keys_for(queue.base_items());
        let shuffled_keys = if queue.shuffle() {
            Some(keys_for(queue.items()))
        } else {
            None
        };
        let current_key = queue
            .current()
            .and_then(|index| tracks.get(index))
            .map(track_key);
        let position_secs = if position_secs.is_finite() && position_secs > 0.0 {
            position_secs
        } else {
            0.0
        };
        Self {
            track_keys,
            shuffled_keys,
            current_key,
            position_secs,
            shuffle: queue.shuffle(),
            repeat: queue.repeat_mode(),
        }
    }

    fn resolve_keys(keys: &[String], tracks: &[Track]) -> Vec<usize> {
        keys.iter()
            .filter_map(|key| tracks.iter().position(|track| &track_key(track) == key))
            .collect()
    }

    /// 兼容旧调用：只解析原始顺序曲目。
    #[allow(dead_code)]
    pub fn resolve_indices(&self, tracks: &[Track]) -> Vec<usize> {
        Self::resolve_keys(&self.track_keys, tracks)
    }

    pub fn resolve(&self, tracks: &[Track]) -> ResolvedQueue {
        let base = Self::resolve_keys(&self.track_keys, tracks);
        let active = if self.shuffle {
            self.shuffled_keys
                .as_ref()
                .map(|keys| Self::resolve_keys(keys, tracks))
        } else {
            None
        };
        let active_for_lookup: Vec<usize> = active.clone().unwrap_or_else(|| base.clone());
        let current_position = self.current_key.as_ref().and_then(|key| {
            active_for_lookup
                .iter()
                .position(|&index| tracks.get(index).map(track_key).as_deref() == Some(key.as_str()))
        });
        let queue = PlayQueue::restore(
            base,
            active,
            current_position,
            self.shuffle,
            self.repeat,
        );
        let position_secs = if current_position.is_some() && self.position_secs.is_finite() {
            self.position_secs.max(0.0)
        } else {
            0.0
        };
        ResolvedQueue {
            queue,
            position_secs,
        }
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
        let snapshot: Self = serde_json::from_str(&text).context("解析播放队列 JSON 失败")?;
        Ok(snapshot)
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
    fn legacy_snapshot_roundtrip_and_resolves_missing() {
        let tracks = vec![track("a", "A"), track("b", "B"), track("c", "C")];
        let legacy_json = format!(
            r#"{{"track_keys":["{}","navidrome:missing","{}"]}}"#,
            track_key(&tracks[2]),
            track_key(&tracks[0])
        );
        let snapshot: QueueSnapshot = serde_json::from_str(&legacy_json).unwrap();
        assert!(!snapshot.shuffle);
        assert_eq!(snapshot.repeat, RepeatMode::All);
        assert_eq!(snapshot.position_secs, 0.0);
        assert_eq!(snapshot.resolve_indices(&tracks), vec![2, 0]);
        let resolved = snapshot.resolve(&tracks);
        assert_eq!(resolved.queue.items(), &[2, 0]);
        assert_eq!(resolved.queue.current(), None);
        assert_eq!(resolved.position_secs, 0.0);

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

    #[test]
    fn full_snapshot_roundtrip_restores_shuffle_position_and_mode() {
        let tracks = vec![track("a", "A"), track("b", "B"), track("c", "C")];
        let queue = PlayQueue::from_list_clicked(vec![0, 1, 2], 1, true, RepeatMode::One);
        let snapshot = QueueSnapshot::from_queue(&queue, &tracks, 42.5);
        assert!(snapshot.shuffle);
        assert_eq!(snapshot.repeat, RepeatMode::One);
        assert_eq!(snapshot.current_key.as_deref(), Some("navidrome:b"));
        assert_eq!(snapshot.position_secs, 42.5);
        assert_eq!(snapshot.track_keys.len(), 3);
        assert_eq!(snapshot.shuffled_keys.as_ref().unwrap()[0], "navidrome:b");

        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("music-one-queue-full-{stamp}.json"));
        snapshot.save_to(&path).unwrap();
        let loaded = QueueSnapshot::load_from(&path).unwrap();
        let resolved = loaded.resolve(&tracks);
        assert!(resolved.queue.shuffle());
        assert_eq!(resolved.queue.repeat_mode(), RepeatMode::One);
        assert_eq!(resolved.queue.current(), Some(1));
        assert_eq!(resolved.position_secs, 42.5);
        assert_eq!(resolved.queue.base_items(), &[0, 1, 2]);
        assert_eq!(resolved.queue.position(), Some(0));
        let _ = fs::remove_file(path);
    }

    #[test]
    fn empty_queue_snapshot_restores_empty() {
        let tracks = vec![track("a", "A")];
        let queue = PlayQueue::new(Vec::new());
        let snapshot = QueueSnapshot::from_queue(&queue, &tracks, 0.0);
        let resolved = snapshot.resolve(&tracks);
        assert!(resolved.queue.is_empty());
        assert_eq!(resolved.queue.position(), None);
    }
}
