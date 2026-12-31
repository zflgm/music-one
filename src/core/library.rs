//! SQLite 曲库缓存。
//!
//! SQLite 只是本地缓存而不是曲库真相源：每次同步在单个事务里整体替换 Navidrome 的
//! 歌曲/专辑/艺术家，同步中途失败不会破坏上一次成功的缓存。

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};

use crate::core::models::{Album, Artist, Playlist, SourceKind, Track};

const SCHEMA_VERSION: &str = "1";
const META_LAST_SYNC: &str = "navidrome_last_sync_at";
const META_SERVER_URL: &str = "navidrome_server_url";
const META_SERVER_VERSION: &str = "navidrome_server_version";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LibraryStats {
    pub track_count: usize,
    pub album_count: usize,
    pub artist_count: usize,
    pub last_sync_at: Option<u64>,
    pub server_url: Option<String>,
    pub server_version: Option<String>,
}

/// 一次完整同步得到的内存快照，随后在一个事务里写入 SQLite。
#[derive(Debug, Clone, Default)]
pub struct LibrarySnapshot {
    pub artists: Vec<Artist>,
    pub albums: Vec<Album>,
    pub tracks: Vec<Track>,
    pub playlists: Vec<Playlist>,
    pub favorite_track_ids: Vec<String>,
    pub server_url: String,
    pub server_version: String,
}

pub struct LibraryCache {
    conn: Connection,
}

impl LibraryCache {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("创建缓存目录失败：{}", parent.display()))?;
            }
        }
        let conn = Connection::open(path)
            .with_context(|| format!("打开曲库缓存失败：{}", path.display()))?;
        conn.busy_timeout(Duration::from_secs(5))
            .context("设置 SQLite busy_timeout 失败")?;
        let _journal_mode: String = conn
            .query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))
            .context("启用 SQLite WAL 模式失败")?;
        conn.execute_batch("PRAGMA synchronous=NORMAL;")
            .context("设置 SQLite synchronous 失败")?;

        let cache = Self { conn };
        cache.init_schema()?;
        Ok(cache)
    }

    fn init_schema(&self) -> Result<()> {
        self.conn
            .execute_batch(
                r#"
                CREATE TABLE IF NOT EXISTS meta (
                    key   TEXT PRIMARY KEY,
                    value TEXT NOT NULL
                );

                CREATE TABLE IF NOT EXISTS artists (
                    source        TEXT NOT NULL,
                    id            TEXT NOT NULL,
                    name          TEXT NOT NULL,
                    album_count   INTEGER NOT NULL DEFAULT 0,
                    cover_art_id  TEXT,
                    PRIMARY KEY (source, id)
                );

                CREATE TABLE IF NOT EXISTS albums (
                    source        TEXT NOT NULL,
                    id            TEXT NOT NULL,
                    name          TEXT NOT NULL,
                    artist        TEXT NOT NULL DEFAULT '',
                    artist_id     TEXT,
                    year          INTEGER,
                    song_count    INTEGER NOT NULL DEFAULT 0,
                    cover_art_id  TEXT,
                    PRIMARY KEY (source, id)
                );

                CREATE TABLE IF NOT EXISTS tracks (
                    source          TEXT NOT NULL,
                    id              TEXT NOT NULL,
                    title           TEXT NOT NULL,
                    artist          TEXT NOT NULL DEFAULT '',
                    artist_id       TEXT,
                    album           TEXT NOT NULL DEFAULT '',
                    album_id        TEXT,
                    duration_secs   INTEGER NOT NULL DEFAULT 0,
                    track_number    INTEGER,
                    disc_number     INTEGER,
                    cover_art_id    TEXT,
                    PRIMARY KEY (source, id)
                );

                CREATE TABLE IF NOT EXISTS playlists (
                    source       TEXT NOT NULL,
                    id           TEXT NOT NULL,
                    name         TEXT NOT NULL,
                    song_count   INTEGER NOT NULL DEFAULT 0,
                    PRIMARY KEY (source, id)
                );

                CREATE TABLE IF NOT EXISTS playlist_tracks (
                    source       TEXT NOT NULL,
                    playlist_id  TEXT NOT NULL,
                    position     INTEGER NOT NULL,
                    track_id     TEXT NOT NULL,
                    PRIMARY KEY (source, playlist_id, position)
                );

                CREATE TABLE IF NOT EXISTS favorites (
                    source    TEXT NOT NULL,
                    track_id  TEXT NOT NULL,
                    PRIMARY KEY (source, track_id)
                );

                CREATE INDEX IF NOT EXISTS idx_playlist_tracks_playlist
                    ON playlist_tracks (source, playlist_id, position);
                CREATE INDEX IF NOT EXISTS idx_albums_artist
                    ON albums (source, artist_id);
                CREATE INDEX IF NOT EXISTS idx_tracks_album
                    ON tracks (source, album_id);
                CREATE INDEX IF NOT EXISTS idx_tracks_artist
                    ON tracks (source, artist_id);
                "#,
            )
            .context("初始化曲库缓存表结构失败")?;
        self.conn
            .execute(
                "INSERT OR IGNORE INTO meta (key, value) VALUES ('schema_version', ?1)",
                params![SCHEMA_VERSION],
            )
            .context("写入缓存 schema 版本失败")?;
        Ok(())
    }

    /// 在单个事务里替换 Navidrome 来源的全部数据。
    /// 任何一步失败都会回滚，保留上一次成功同步的缓存。
    pub fn replace_navidrome_snapshot(&mut self, snapshot: &LibrarySnapshot) -> Result<()> {
        let source = SourceKind::Navidrome.as_str();
        let synced_at = now_unix().to_string();
        let tx = self
            .conn
            .transaction()
            .context("开启曲库缓存写入事务失败")?;

        tx.execute("DELETE FROM tracks WHERE source = ?1", params![source])
            .context("清理旧歌曲缓存失败")?;
        tx.execute("DELETE FROM albums WHERE source = ?1", params![source])
            .context("清理旧专辑缓存失败")?;
        tx.execute("DELETE FROM artists WHERE source = ?1", params![source])
            .context("清理旧艺术家缓存失败")?;
        tx.execute("DELETE FROM playlists WHERE source = ?1", params![source])
            .context("清理旧歌单缓存失败")?;
        tx.execute(
            "DELETE FROM playlist_tracks WHERE source = ?1",
            params![source],
        )
        .context("清理旧歌单歌曲缓存失败")?;
        tx.execute("DELETE FROM favorites WHERE source = ?1", params![source])
            .context("清理旧收藏缓存失败")?;

        {
            let mut stmt = tx
                .prepare(
                    "INSERT OR REPLACE INTO artists
                     (source, id, name, album_count, cover_art_id)
                     VALUES (?1, ?2, ?3, ?4, NULL)",
                )
                .context("准备写入艺术家缓存失败")?;
            for artist in &snapshot.artists {
                stmt.execute(params![
                    artist.source.as_str(),
                    artist.id,
                    artist.name,
                    artist.album_count as i64
                ])
                .with_context(|| format!("写入艺术家缓存失败：{}", artist.name))?;
            }
        }

        {
            let mut stmt = tx
                .prepare(
                    "INSERT OR REPLACE INTO albums
                     (source, id, name, artist, artist_id, year, song_count, cover_art_id)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                )
                .context("准备写入专辑缓存失败")?;
            for album in &snapshot.albums {
                stmt.execute(params![
                    album.source.as_str(),
                    album.id,
                    album.name,
                    album.artist,
                    album.artist_id,
                    album.year.map(|year| year as i64),
                    album.song_count as i64,
                    album.cover_art_id
                ])
                .with_context(|| format!("写入专辑缓存失败：{}", album.name))?;
            }
        }

        {
            let mut stmt = tx
                .prepare(
                    "INSERT OR REPLACE INTO tracks
                     (source, id, title, artist, artist_id, album, album_id,
                      duration_secs, track_number, disc_number, cover_art_id)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                )
                .context("准备写入歌曲缓存失败")?;
            for track in &snapshot.tracks {
                stmt.execute(params![
                    track.source.as_str(),
                    track.id,
                    track.title,
                    track.artist,
                    track.artist_id,
                    track.album,
                    track.album_id,
                    track.duration_secs as i64,
                    track.track_number.map(|value| value as i64),
                    track.disc_number.map(|value| value as i64),
                    track.cover_art_id
                ])
                .with_context(|| format!("写入歌曲缓存失败：{}", track.title))?;
            }
        }

        {
            let mut stmt = tx
                .prepare(
                    "INSERT OR REPLACE INTO playlists (source, id, name, song_count)
                     VALUES (?1, ?2, ?3, ?4)",
                )
                .context("准备写入歌单缓存失败")?;
            for playlist in &snapshot.playlists {
                stmt.execute(params![
                    playlist.source.as_str(),
                    playlist.id,
                    playlist.name,
                    playlist.song_count as i64
                ])
                .with_context(|| format!("写入歌单缓存失败：{}", playlist.name))?;
            }
        }

        {
            let mut stmt = tx
                .prepare(
                    "INSERT OR REPLACE INTO playlist_tracks
                     (source, playlist_id, position, track_id)
                     VALUES (?1, ?2, ?3, ?4)",
                )
                .context("准备写入歌单歌曲缓存失败")?;
            for playlist in &snapshot.playlists {
                for (position, track_id) in playlist.track_ids.iter().enumerate() {
                    stmt.execute(params![
                        playlist.source.as_str(),
                        playlist.id,
                        position as i64,
                        track_id
                    ])
                    .with_context(|| {
                        format!("写入歌单《{}》歌曲缓存失败", playlist.name)
                    })?;
                }
            }
        }

        {
            let mut stmt = tx
                .prepare(
                    "INSERT OR REPLACE INTO favorites (source, track_id) VALUES (?1, ?2)",
                )
                .context("准备写入收藏缓存失败")?;
            for track_id in &snapshot.favorite_track_ids {
                stmt.execute(params![SourceKind::Navidrome.as_str(), track_id])
                    .context("写入收藏缓存失败")?;
            }
        }

        set_meta(&tx, META_LAST_SYNC, &synced_at)?;
        set_meta(&tx, META_SERVER_URL, &snapshot.server_url)?;
        set_meta(&tx, META_SERVER_VERSION, &snapshot.server_version)?;
        tx.commit().context("提交曲库缓存事务失败")?;
        Ok(())
    }

    pub fn load_tracks(&self) -> Result<Vec<Track>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT source, id, title, artist, artist_id, album, album_id,
                        duration_secs, track_number, disc_number, cover_art_id
                 FROM tracks
                 ORDER BY source, artist COLLATE NOCASE, album COLLATE NOCASE,
                          COALESCE(disc_number, 0), COALESCE(track_number, 0),
                          title COLLATE NOCASE, id",
            )
            .context("准备读取歌曲缓存失败")?;
        let rows = stmt
            .query_map([], |row| {
                let source_text: String = row.get(0)?;
                let duration_secs: i64 = row.get(7)?;
                let track_number: Option<i64> = row.get(8)?;
                let disc_number: Option<i64> = row.get(9)?;
                Ok(Track {
                    source: SourceKind::from_db(&source_text),
                    id: row.get(1)?,
                    title: row.get(2)?,
                    artist: row.get(3)?,
                    artist_id: row.get(4)?,
                    album: row.get(5)?,
                    album_id: row.get(6)?,
                    duration_secs: clamp_u32(duration_secs),
                    track_number: track_number.map(clamp_u32),
                    disc_number: disc_number.map(clamp_u32),
                    cover_art_id: row.get(10)?,
                })
            })
            .context("查询歌曲缓存失败")?;
        let mut tracks = Vec::new();
        for row in rows {
            tracks.push(row.context("解析歌曲缓存行失败")?);
        }
        Ok(tracks)
    }

    pub fn load_albums(&self) -> Result<Vec<Album>> {
        let source = SourceKind::Navidrome.as_str();
        let mut stmt = self
            .conn
            .prepare(
                "SELECT source, id, name, artist, artist_id, year, song_count, cover_art_id
                 FROM albums
                 WHERE source = ?1
                 ORDER BY artist COLLATE NOCASE, year, name COLLATE NOCASE, id",
            )
            .context("准备读取专辑缓存失败")?;
        let rows = stmt
            .query_map(params![source], |row| {
                let source_text: String = row.get(0)?;
                let year: Option<i64> = row.get(5)?;
                let song_count: i64 = row.get(6)?;
                Ok(Album {
                    source: SourceKind::from_db(&source_text),
                    id: row.get(1)?,
                    name: row.get(2)?,
                    artist: row.get(3)?,
                    artist_id: row.get(4)?,
                    year: year.map(clamp_u32),
                    song_count: clamp_u32(song_count),
                    cover_art_id: row.get(7)?,
                })
            })
            .context("查询专辑缓存失败")?;
        let mut albums = Vec::new();
        for row in rows {
            albums.push(row.context("解析专辑缓存行失败")?);
        }
        Ok(albums)
    }

    pub fn load_artists(&self) -> Result<Vec<Artist>> {
        let source = SourceKind::Navidrome.as_str();
        let mut stmt = self
            .conn
            .prepare(
                "SELECT source, id, name, album_count
                 FROM artists
                 WHERE source = ?1
                 ORDER BY name COLLATE NOCASE, id",
            )
            .context("准备读取艺术家缓存失败")?;
        let rows = stmt
            .query_map(params![source], |row| {
                let source_text: String = row.get(0)?;
                let album_count: i64 = row.get(3)?;
                Ok(Artist {
                    source: SourceKind::from_db(&source_text),
                    id: row.get(1)?,
                    name: row.get(2)?,
                    album_count: clamp_u32(album_count),
                })
            })
            .context("查询艺术家缓存失败")?;
        let mut artists = Vec::new();
        for row in rows {
            artists.push(row.context("解析艺术家缓存行失败")?);
        }
        Ok(artists)
    }

    pub fn load_playlists(&self) -> Result<Vec<Playlist>> {
        let source = SourceKind::Navidrome.as_str();
        let mut playlists = Vec::new();
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, name, song_count FROM playlists
                 WHERE source = ?1
                 ORDER BY name COLLATE NOCASE, id",
            )
            .context("准备读取歌单缓存失败")?;
        let rows = stmt
            .query_map(params![source], |row| {
                let song_count: i64 = row.get(2)?;
                Ok(Playlist {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    song_count: clamp_u32(song_count),
                    source: SourceKind::Navidrome,
                    track_ids: Vec::new(),
                })
            })
            .context("查询歌单缓存失败")?;
        for row in rows {
            playlists.push(row.context("解析歌单缓存行失败")?);
        }

        let mut track_stmt = self
            .conn
            .prepare(
                "SELECT track_id FROM playlist_tracks
                 WHERE source = ?1 AND playlist_id = ?2
                 ORDER BY position",
            )
            .context("准备读取歌单歌曲缓存失败")?;
        for playlist in &mut playlists {
            let track_rows = track_stmt
                .query_map(params![source, &playlist.id], |row| row.get::<_, String>(0))
                .context("查询歌单歌曲缓存失败")?;
            for row in track_rows {
                playlist
                    .track_ids
                    .push(row.context("解析歌单歌曲缓存行失败")?);
            }
        }
        Ok(playlists)
    }

    pub fn load_favorite_track_ids(&self) -> Result<Vec<String>> {
        let source = SourceKind::Navidrome.as_str();
        let mut stmt = self
            .conn
            .prepare(
                "SELECT track_id FROM favorites WHERE source = ?1 ORDER BY track_id",
            )
            .context("准备读取收藏缓存失败")?;
        let rows = stmt
            .query_map(params![source], |row| row.get::<_, String>(0))
            .context("查询收藏缓存失败")?;
        let mut ids = Vec::new();
        for row in rows {
            ids.push(row.context("解析收藏缓存行失败")?);
        }
        Ok(ids)
    }

    /// 本地收藏状态写入（在 Navidrome star/unstar 成功后调用，保持一致）。
    pub fn set_favorite(&self, track_id: &str, favorite: bool) -> Result<()> {
        let source = SourceKind::Navidrome.as_str();
        if favorite {
            self.conn
                .execute(
                    "INSERT OR REPLACE INTO favorites (source, track_id) VALUES (?1, ?2)",
                    params![source, track_id],
                )
                .context("写入收藏缓存失败")?;
        } else {
            self.conn
                .execute(
                    "DELETE FROM favorites WHERE source = ?1 AND track_id = ?2",
                    params![source, track_id],
                )
                .context("删除收藏缓存失败")?;
        }
        Ok(())
    }

    /// 单个歌单的完整增量缓存：在事务中替换该歌单的名称、歌曲数与曲目顺序。
    /// 允许重复曲目（按 position 保存）。失败回滚，不影响其他歌单。
    pub fn save_playlist(&self, playlist: &Playlist) -> Result<()> {
        let source = SourceKind::Navidrome.as_str();
        let tx = self
            .conn
            .unchecked_transaction()
            .context("开启歌单缓存写入事务失败")?;
        tx.execute(
            "DELETE FROM playlists WHERE source = ?1 AND id = ?2",
            params![source, playlist.id],
        )
        .context("清理旧歌单缓存失败")?;
        tx.execute(
            "DELETE FROM playlist_tracks WHERE source = ?1 AND playlist_id = ?2",
            params![source, playlist.id],
        )
        .context("清理旧歌单歌曲缓存失败")?;
        tx.execute(
            "INSERT OR REPLACE INTO playlists (source, id, name, song_count)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                source,
                playlist.id,
                playlist.name,
                playlist.song_count as i64
            ],
        )
        .with_context(|| format!("写入歌单缓存失败：{}", playlist.name))?;
        {
            let mut stmt = tx
                .prepare(
                    "INSERT OR REPLACE INTO playlist_tracks
                     (source, playlist_id, position, track_id)
                     VALUES (?1, ?2, ?3, ?4)",
                )
                .context("准备写入歌单歌曲缓存失败")?;
            for (position, track_id) in playlist.track_ids.iter().enumerate() {
                stmt.execute(params![source, playlist.id, position as i64, track_id])
                    .with_context(|| format!("写入歌单《{}》歌曲缓存失败", playlist.name))?;
            }
        }
        tx.commit().context("提交歌单缓存事务失败")?;
        Ok(())
    }

    /// 只更新歌单摘要（名称 / 歌曲数），保留已有的曲目顺序缓存。
    /// 用于歌单列表自动刷新：详情在打开时再拉取完整曲目。
    pub fn save_playlist_summary(&self, playlist: &Playlist) -> Result<()> {
        let source = SourceKind::Navidrome.as_str();
        self.conn
            .execute(
                "INSERT INTO playlists (source, id, name, song_count)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(source, id) DO UPDATE SET
                    name = excluded.name,
                    song_count = excluded.song_count",
                params![
                    source,
                    playlist.id,
                    playlist.name,
                    playlist.song_count as i64
                ],
            )
            .with_context(|| format!("更新歌单摘要缓存失败：{}", playlist.name))?;
        Ok(())
    }

    /// 从本地缓存删除一个歌单（连同其曲目顺序缓存）。
    pub fn delete_playlist(&self, playlist_id: &str) -> Result<()> {
        let source = SourceKind::Navidrome.as_str();
        let tx = self
            .conn
            .unchecked_transaction()
            .context("开启歌单删除事务失败")?;
        tx.execute(
            "DELETE FROM playlists WHERE source = ?1 AND id = ?2",
            params![source, playlist_id],
        )
        .context("删除歌单缓存失败")?;
        tx.execute(
            "DELETE FROM playlist_tracks WHERE source = ?1 AND playlist_id = ?2",
            params![source, playlist_id],
        )
        .context("删除歌单歌曲缓存失败")?;
        tx.commit().context("提交歌单删除事务失败")?;
        Ok(())
    }

    pub fn stats(&self) -> Result<LibraryStats> {
        let source = SourceKind::Navidrome.as_str();
        let track_count = self.count("SELECT COUNT(*) FROM tracks WHERE source = ?1", source)?;
        let album_count = self.count("SELECT COUNT(*) FROM albums WHERE source = ?1", source)?;
        let artist_count = self.count("SELECT COUNT(*) FROM artists WHERE source = ?1", source)?;
        Ok(LibraryStats {
            track_count,
            album_count,
            artist_count,
            last_sync_at: self
                .meta(META_LAST_SYNC)?
                .and_then(|text| text.parse::<u64>().ok()),
            server_url: self.meta(META_SERVER_URL)?,
            server_version: self.meta(META_SERVER_VERSION)?,
        })
    }

    fn count(&self, sql: &str, source: &str) -> Result<usize> {
        let count: i64 = self
            .conn
            .query_row(sql, params![source], |row| row.get(0))
            .context("统计曲库缓存数量失败")?;
        Ok(count.max(0) as usize)
    }

    fn meta(&self, key: &str) -> Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .context("读取缓存元信息失败")
    }
}

/// 启动时读取缓存；缓存文件不存在或为空时返回空结果，不创建数据库文件。
pub fn load_cached_library(path: &Path) -> Result<(Vec<Track>, LibraryStats)> {
    if !path.exists() {
        return Ok((Vec::new(), LibraryStats::default()));
    }
    let cache = LibraryCache::open(path)?;
    let tracks = cache.load_tracks()?;
    let stats = cache.stats()?;
    Ok((tracks, stats))
}

#[derive(Debug, Clone, Default)]
pub struct LibraryExtras {
    pub albums: Vec<Album>,
    pub artists: Vec<Artist>,
    pub playlists: Vec<Playlist>,
    pub favorite_track_ids: Vec<String>,
}

/// 读取专辑、艺术家、歌单、收藏等浏览类缓存（失败时退回空集合，不影响启动）。
pub fn load_cached_extras(path: &Path) -> LibraryExtras {
    if !path.exists() {
        return LibraryExtras::default();
    }
    let Ok(cache) = LibraryCache::open(path) else {
        return LibraryExtras::default();
    };
    LibraryExtras {
        albums: cache.load_albums().unwrap_or_default(),
        artists: cache.load_artists().unwrap_or_default(),
        playlists: cache.load_playlists().unwrap_or_default(),
        favorite_track_ids: cache.load_favorite_track_ids().unwrap_or_default(),
    }
}

fn set_meta(tx: &rusqlite::Transaction<'_>, key: &str, value: &str) -> Result<()> {
    tx.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .with_context(|| format!("写入缓存元信息失败：{key}"))?;
    Ok(())
}

fn clamp_u32(value: i64) -> u32 {
    value.clamp(0, u32::MAX as i64) as u32
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::time::UNIX_EPOCH;

    fn temp_db_path(name: &str) -> std::path::PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        env::temp_dir().join(format!("music-one-db-{name}-{stamp}.sqlite"))
    }

    fn sample_snapshot() -> LibrarySnapshot {
        LibrarySnapshot {
            artists: vec![Artist {
                id: "ar-1".into(),
                name: "周杰伦".into(),
                album_count: 2,
                source: SourceKind::Navidrome,
            }],
            albums: vec![Album {
                id: "al-1".into(),
                name: "叶惠美".into(),
                artist: "周杰伦".into(),
                artist_id: Some("ar-1".into()),
                year: Some(2003),
                song_count: 2,
                cover_art_id: Some("al-1_cover".into()),
                source: SourceKind::Navidrome,
            }],
            tracks: vec![
                Track {
                    id: "s-2".into(),
                    title: "晴天".into(),
                    artist: "周杰伦".into(),
                    artist_id: Some("ar-1".into()),
                    album: "叶惠美".into(),
                    album_id: Some("al-1".into()),
                    duration_secs: 269,
                    track_number: Some(3),
                    disc_number: Some(1),
                    source: SourceKind::Navidrome,
                    cover_art_id: Some("al-1_cover".into()),
                },
                Track {
                    id: "s-1".into(),
                    title: "以父之名".into(),
                    artist: "周杰伦".into(),
                    artist_id: Some("ar-1".into()),
                    album: "叶惠美".into(),
                    album_id: Some("al-1".into()),
                    duration_secs: 342,
                    track_number: Some(1),
                    disc_number: None,
                    source: SourceKind::Navidrome,
                    cover_art_id: None,
                },
                Track {
                    id: "s-3".into(),
                    title: "无编号歌曲".into(),
                    artist: "某人".into(),
                    artist_id: None,
                    album: "未知专辑".into(),
                    album_id: None,
                    duration_secs: 0,
                    track_number: None,
                    disc_number: None,
                    source: SourceKind::Navidrome,
                    cover_art_id: None,
                },
            ],
            server_url: "http://navidrome.example.com:4533".into(),
            server_version: "0.66.0 (759695ae)".into(),
            playlists: vec![Playlist {
                id: "pl-1".into(),
                name: "深夜单曲".into(),
                song_count: 2,
                source: SourceKind::Navidrome,
                track_ids: vec!["s-1".into(), "s-2".into()],
            }],
            favorite_track_ids: vec!["s-2".into()],
        }
    }

    #[test]
    fn snapshot_roundtrip_persists_and_orders_tracks() {
        let path = temp_db_path("roundtrip");
        let snapshot = sample_snapshot();
        {
            let mut cache = LibraryCache::open(&path).unwrap();
            cache.replace_navidrome_snapshot(&snapshot).unwrap();
        }

        let (tracks, stats) = load_cached_library(&path).unwrap();
        assert_eq!(tracks.len(), 3);
        assert_eq!(stats.track_count, 3);
        assert_eq!(stats.album_count, 1);
        assert_eq!(stats.artist_count, 1);
        assert!(stats.last_sync_at.unwrap() > 0);
        assert_eq!(
            stats.server_url.as_deref(),
            Some("http://navidrome.example.com:4533")
        );
        assert_eq!(stats.server_version.as_deref(), Some("0.66.0 (759695ae)"));

        // 同一专辑内按 disc/track 排序；无编号的“某人”排在其后。
        assert_eq!(tracks[0].title, "以父之名");
        assert_eq!(tracks[1].title, "晴天");
        assert_eq!(tracks[2].title, "无编号歌曲");
        assert_eq!(tracks[1].duration_secs, 269);
        assert_eq!(tracks[1].track_number, Some(3));
        assert_eq!(tracks[1].disc_number, Some(1));
        assert_eq!(tracks[1].source, SourceKind::Navidrome);
        assert_eq!(tracks[1].cover_art_id.as_deref(), Some("al-1_cover"));
        assert_eq!(tracks[2].album_id, None);

        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(path.with_extension("sqlite-wal"));
        let _ = fs::remove_file(path.with_extension("sqlite-shm"));
    }

    #[test]
    fn replacing_snapshot_removes_old_rows() {
        let path = temp_db_path("replace");
        let mut cache = LibraryCache::open(&path).unwrap();
        cache.replace_navidrome_snapshot(&sample_snapshot()).unwrap();

        let mut smaller = sample_snapshot();
        smaller.tracks.truncate(1);
        smaller.albums.clear();
        smaller.artists.clear();
        cache.replace_navidrome_snapshot(&smaller).unwrap();

        let tracks = cache.load_tracks().unwrap();
        assert_eq!(tracks.len(), 1);
        let stats = cache.stats().unwrap();
        assert_eq!(stats.track_count, 1);
        assert_eq!(stats.album_count, 0);
        assert_eq!(stats.artist_count, 0);

        drop(cache);
        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(path.with_extension("sqlite-wal"));
        let _ = fs::remove_file(path.with_extension("sqlite-shm"));
    }

    #[test]
    fn playlists_and_favorites_roundtrip_and_toggle() {
        let path = temp_db_path("extras");
        let mut cache = LibraryCache::open(&path).unwrap();
        cache.replace_navidrome_snapshot(&sample_snapshot()).unwrap();
        let albums = cache.load_albums().unwrap();
        assert_eq!(albums.len(), 1);
        assert_eq!(albums[0].name, "叶惠美");
        let artists = cache.load_artists().unwrap();
        assert_eq!(artists.len(), 1);
        assert_eq!(artists[0].name, "周杰伦");

        let playlists = cache.load_playlists().unwrap();
        assert_eq!(playlists.len(), 1);
        assert_eq!(playlists[0].name, "深夜单曲");
        assert_eq!(playlists[0].track_ids, vec!["s-1", "s-2"]);
        assert_eq!(cache.load_favorite_track_ids().unwrap(), vec!["s-2"]);

        cache.set_favorite("s-1", true).unwrap();
        cache.set_favorite("s-2", false).unwrap();
        assert_eq!(cache.load_favorite_track_ids().unwrap(), vec!["s-1"]);

        drop(cache);
        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(path.with_extension("sqlite-wal"));
        let _ = fs::remove_file(path.with_extension("sqlite-shm"));
    }

    #[test]
    fn single_playlist_incremental_cache_handles_duplicates_and_delete() {
        let path = temp_db_path("playlist-mutations");
        let mut cache = LibraryCache::open(&path).unwrap();
        cache.replace_navidrome_snapshot(&sample_snapshot()).unwrap();

        // 重排并加入重复曲目，按位置保存。
        let updated = Playlist {
            id: "pl-1".into(),
            name: "深夜单曲（改）".into(),
            song_count: 4,
            source: SourceKind::Navidrome,
            track_ids: vec!["s-2".into(), "s-1".into(), "s-2".into(), "s-3".into()],
        };
        cache.save_playlist(&updated).unwrap();
        let loaded = cache.load_playlists().unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "深夜单曲（改）");
        assert_eq!(loaded[0].song_count, 4);
        assert_eq!(
            loaded[0].track_ids,
            vec!["s-2", "s-1", "s-2", "s-3"]
        );

        // 移除第 2 个（下标 1）后，重复的 s-2 仍保留两份。
        let mut removed = updated.clone();
        removed.track_ids.remove(1);
        removed.song_count = 3;
        cache.save_playlist(&removed).unwrap();
        let loaded = cache.load_playlists().unwrap();
        assert_eq!(loaded[0].track_ids, vec!["s-2", "s-2", "s-3"]);

        // 摘要更新不改曲目；删除同时清掉曲目。
        let mut renamed = removed.clone();
        renamed.name = "新名字".into();
        cache.save_playlist_summary(&renamed).unwrap();
        let loaded = cache.load_playlists().unwrap();
        assert_eq!(loaded[0].name, "新名字");
        assert_eq!(loaded[0].track_ids, vec!["s-2", "s-2", "s-3"]);

        cache.delete_playlist("pl-1").unwrap();
        assert!(cache.load_playlists().unwrap().is_empty());
        assert!(cache.load_favorite_track_ids().unwrap().contains(&"s-2".to_string()));

        drop(cache);
        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(path.with_extension("sqlite-wal"));
        let _ = fs::remove_file(path.with_extension("sqlite-shm"));
    }

    #[test]
    fn missing_cache_returns_empty_without_creating_file() {
        let path = temp_db_path("missing");
        let (tracks, stats) = load_cached_library(&path).unwrap();
        assert!(tracks.is_empty());
        assert_eq!(stats, LibraryStats::default());
        assert!(!path.exists());
    }
}
