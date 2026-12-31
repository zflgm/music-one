//! 曲库/音源抽象。
//!
//! 本地曲库和 Navidrome 属于同一类“曲库源”：提供元数据并解析可播放地址。
//! LX Music 兼容音源性质不同（搜索 + 解析播放链接的脚本），后续作为独立音源模式接入，
//! 这里只预留 `SourceKind::LxMusic`，不把脚本逻辑混进曲库模型。

use anyhow::Result;

use crate::core::models::{SourceKind, Track};

#[allow(dead_code)]
pub trait MusicSource: Send + Sync {
    fn kind(&self) -> SourceKind;

    fn display_name(&self) -> &str;

    /// 返回曲库内的全部歌曲（后续由本地扫描或 Navidrome API 实现）。
    fn list_tracks(&self) -> Result<Vec<Track>>;

    /// 按关键词搜索歌曲。
    fn search(&self, query: &str, limit: usize) -> Result<Vec<Track>>;

    /// 解析成 libmpv 可以直接加载的地址：本地文件路径或带认证的 stream URL。
    fn stream_uri(&self, track: &Track) -> Result<String>;
}
