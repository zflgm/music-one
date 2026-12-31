//! Navidrome 连通性测试与曲库同步（在后台线程调用，不阻塞 UI）。
//!
//! 同步策略：`ping` 验证连接与认证 → 分页 `getAlbumList2` 取全部专辑摘要 →
//! 逐张 `getAlbum` 取歌曲 → 一次性事务写入 SQLite。网络阶段失败时不会触碰旧缓存。

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::core::library::{LibraryCache, LibrarySnapshot};
use crate::core::models::{Album, Artist, SourceKind, Track};
use crate::core::navidrome::{NavidromeClient, ServerInfo};

const ALBUM_PAGE_SIZE: usize = 500;
const MAX_ALBUMS_PER_SYNC: usize = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncStage {
    Connecting,
    ListingAlbums,
    FetchingAlbums,
    FetchingExtras,
    WritingCache,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncProgress {
    pub stage: SyncStage,
    pub current: usize,
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncSummary {
    pub server_info: ServerInfo,
    pub artist_count: usize,
    pub album_count: usize,
    pub track_count: usize,
    pub playlist_count: usize,
    pub favorite_count: usize,
    pub synced_at: u64,
}

/// 只做 `ping` 验证，不写缓存。
pub fn test_connection(server_url: &str, username: &str, password: &str) -> Result<ServerInfo, String> {
    let client = NavidromeClient::new(server_url, username, password).map_err(|e| e.to_string())?;
    client.ping().map_err(|e| e.to_string())
}

/// 完整同步一次 Navidrome 曲库并写入 SQLite 缓存。
pub fn sync_library(
    server_url: &str,
    username: &str,
    password: &str,
    db_path: &Path,
    mut progress: impl FnMut(SyncProgress),
) -> Result<SyncSummary, String> {
    let client = NavidromeClient::new(server_url, username, password).map_err(|e| e.to_string())?;
    progress(SyncProgress {
        stage: SyncStage::Connecting,
        current: 0,
        total: 1,
    });
    let server_info = client
        .ping()
        .map_err(|error| format!("连接 Navidrome 失败：{error}"))?;

    // 1. 分页读取全部专辑摘要。
    let mut summaries = Vec::new();
    let mut offset = 0usize;
    loop {
        progress(SyncProgress {
            stage: SyncStage::ListingAlbums,
            current: summaries.len(),
            total: 0,
        });
        let page = client
            .get_album_list(offset, ALBUM_PAGE_SIZE)
            .map_err(|error| format!("读取专辑列表失败：{error}"))?;
        if page.is_empty() {
            break;
        }
        let page_len = page.len();
        summaries.extend(page);
        if page_len < ALBUM_PAGE_SIZE {
            break;
        }
        offset += page_len;
        if summaries.len() > MAX_ALBUMS_PER_SYNC {
            return Err(format!(
                "专辑数量超过安全上限（{MAX_ALBUMS_PER_SYNC}），已中止同步"
            ));
        }
    }

    // 2. 逐张拉取专辑详情与歌曲。
    let total_albums = summaries.len();
    let mut tracks = Vec::with_capacity(total_albums * 8);
    let mut albums = Vec::with_capacity(total_albums);
    let mut artists_map: BTreeMap<String, (String, u32)> = BTreeMap::new();

    for (index, summary) in summaries.iter().enumerate() {
        progress(SyncProgress {
            stage: SyncStage::FetchingAlbums,
            current: index,
            total: total_albums,
        });
        let detail = client.get_album(&summary.id).map_err(|error| {
            format!("拉取专辑《{}》失败：{error}", summary.name)
        })?;

        let album_name = if detail.name.trim().is_empty() {
            summary.name.clone()
        } else {
            detail.name.clone()
        };
        let album_artist = if !detail.artist.trim().is_empty() {
            detail.artist.clone()
        } else if !summary.artist.trim().is_empty() {
            summary.artist.clone()
        } else {
            "未知艺术家".to_string()
        };
        let artist_id = detail.artist_id.clone().or_else(|| summary.artist_id.clone());
        let artist_key = artist_id
            .clone()
            .unwrap_or_else(|| format!("name:{album_artist}"));
        let entry = artists_map
            .entry(artist_key)
            .or_insert_with(|| (album_artist.clone(), 0));
        if entry.0.trim().is_empty() {
            entry.0 = album_artist.clone();
        }
        entry.1 += 1;

        let cover_art_id = detail
            .cover_art_id
            .clone()
            .or_else(|| summary.cover_art_id.clone());
        let album_id = if detail.id.trim().is_empty() {
            summary.id.clone()
        } else {
            detail.id.clone()
        };
        let song_count = if detail.song_count > 0 {
            detail.song_count
        } else {
            detail.songs.len() as u32
        };
        albums.push(Album {
            id: album_id.clone(),
            name: album_name.clone(),
            artist: album_artist.clone(),
            artist_id: artist_id.clone(),
            year: detail.year.or(summary.year),
            song_count,
            cover_art_id: cover_art_id.clone(),
            source: SourceKind::Navidrome,
        });

        for song in detail.songs {
            let track_album_id = song.album_id.clone().or_else(|| Some(album_id.clone()));
            tracks.push(Track {
                id: song.id,
                title: song.title,
                artist: if song.artist.trim().is_empty() {
                    album_artist.clone()
                } else {
                    song.artist
                },
                artist_id: song.artist_id.or_else(|| artist_id.clone()),
                album: if song.album.trim().is_empty() {
                    album_name.clone()
                } else {
                    song.album
                },
                album_id: track_album_id,
                duration_secs: song.duration_secs,
                track_number: song.track_number,
                disc_number: song.disc_number,
                source: SourceKind::Navidrome,
                cover_art_id: song.cover_art_id.or_else(|| cover_art_id.clone()),
            });
        }
    }
    progress(SyncProgress {
        stage: SyncStage::FetchingAlbums,
        current: total_albums,
        total: total_albums,
    });

    // 3. 同步歌单与收藏（属于附加数据，接口失败不拖垮整个曲库同步）。
    progress(SyncProgress {
        stage: SyncStage::FetchingExtras,
        current: 0,
        total: 1,
    });
    let mut playlists = Vec::new();
    if let Ok(summaries) = client.get_playlists() {
        for summary in summaries {
            let track_ids = client
                .get_playlist_track_ids(&summary.id)
                .unwrap_or_default();
            let song_count = if summary.song_count > 0 {
                summary.song_count
            } else {
                track_ids.len() as u32
            };
            playlists.push(crate::core::models::Playlist {
                id: summary.id,
                name: summary.name,
                song_count,
                source: SourceKind::Navidrome,
                track_ids,
            });
        }
    }
    let favorite_track_ids = client.get_starred_song_ids().unwrap_or_default();
    progress(SyncProgress {
        stage: SyncStage::FetchingExtras,
        current: 1,
        total: 1,
    });

    // 4. 事务写入 SQLite 缓存。
    progress(SyncProgress {
        stage: SyncStage::WritingCache,
        current: 0,
        total: 1,
    });
    let artists: Vec<Artist> = artists_map
        .into_iter()
        .map(|(id, (name, album_count))| Artist {
            id,
            name,
            album_count,
            source: SourceKind::Navidrome,
        })
        .collect();
    let artist_count = artists.len();
    let album_count = albums.len();
    let track_count = tracks.len();
    let playlist_count = playlists.len();
    let favorite_count = favorite_track_ids.len();
    let snapshot = LibrarySnapshot {
        artists,
        albums,
        tracks,
        playlists,
        favorite_track_ids,
        server_url: crate::core::navidrome::normalize_server_url(server_url)
            .map_err(|e| e.to_string())?,
        server_version: server_info.server_version.clone(),
    };
    let summary = SyncSummary {
        server_info: server_info.clone(),
        artist_count,
        album_count,
        track_count,
        playlist_count,
        favorite_count,
        synced_at: now_unix(),
    };

    let mut cache = LibraryCache::open(db_path)
        .map_err(|error| format!("打开本地曲库缓存失败：{error:#}"))?;
    cache
        .replace_navidrome_snapshot(&snapshot)
        .map_err(|error| format!("写入本地曲库缓存失败：{error:#}"))?;
    progress(SyncProgress {
        stage: SyncStage::WritingCache,
        current: 1,
        total: 1,
    });
    Ok(summary)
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
    use crate::core::library::load_cached_library;
    use std::env;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;
    use std::time::Duration;

    fn spawn_mock_server(
        responses: Vec<&'static str>,
    ) -> (String, thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let mut requests = Vec::new();
            for body in responses {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut buffer = [0u8; 8192];
                let count = stream.read(&mut buffer).unwrap_or(0);
                requests.push(String::from_utf8_lossy(&buffer[..count]).to_string());
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                stream.write_all(response.as_bytes()).unwrap();
                stream.flush().unwrap();
            }
            requests
        });
        (format!("http://{address}"), handle)
    }

    fn temp_db_path(name: &str) -> std::path::PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        env::temp_dir().join(format!("music-one-sync-{name}-{stamp}.sqlite"))
    }

    #[test]
    fn full_sync_pipeline_writes_snapshot() {
        let (base, handle) = spawn_mock_server(vec![
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1","type":"navidrome","serverVersion":"0.66.0 (759695ae)","openSubsonic":true}}"#,
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1","albumList2":{"album":[{"id":"al-1","name":"叶惠美","artist":"周杰伦","artistId":"ar-1","year":2003,"songCount":2,"coverArt":"c-1"},{"id":"al-2","name":"黑白灰","artist":"陈奕迅","songCount":1}]}}}"#,
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1","album":{"id":"al-1","name":"叶惠美","artist":"周杰伦","artistId":"ar-1","year":2003,"songCount":2,"coverArt":"c-1","song":[{"id":"s-1","title":"晴天","artist":"周杰伦","artistId":"ar-1","album":"叶惠美","albumId":"al-1","duration":269,"track":3},{"id":"s-2","title":"以父之名","artist":"周杰伦","album":"叶惠美","duration":342,"track":1}]}}}"#,
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1","album":{"id":"al-2","name":"黑白灰","artist":"陈奕迅","artistId":"ar-2","year":2003,"songCount":1,"song":[{"id":"s-3","title":"十年","artist":"陈奕迅","album":"黑白灰","duration":205,"track":1}]}}}"#,
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1","playlists":{"playlist":[{"id":"pl-1","name":"深夜","songCount":2}]}}}"#,
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1","playlist":{"id":"pl-1","name":"深夜","entry":[{"id":"s-1","title":"晴天"},{"id":"s-3","title":"十年"}]}}}"#,
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1","starred2":{"song":[{"id":"s-1","title":"晴天"}]}}}"#,
        ]);
        let db_path = temp_db_path("full");
        let mut stages = Vec::new();
        let summary = sync_library(&base, "demo", "pass", &db_path, |progress| {
            stages.push(progress.stage);
        })
        .unwrap();

        assert_eq!(summary.track_count, 3);
        assert_eq!(summary.album_count, 2);
        assert_eq!(summary.artist_count, 2);
        assert_eq!(summary.playlist_count, 1);
        assert_eq!(summary.favorite_count, 1);
        assert_eq!(summary.server_info.server_version, "0.66.0 (759695ae)");
        assert!(stages.contains(&SyncStage::Connecting));
        assert!(stages.contains(&SyncStage::ListingAlbums));
        assert!(stages.contains(&SyncStage::FetchingAlbums));
        assert!(stages.contains(&SyncStage::FetchingExtras));
        assert!(stages.contains(&SyncStage::WritingCache));

        let (tracks, stats) = load_cached_library(&db_path).unwrap();
        assert_eq!(tracks.len(), 3);
        assert_eq!(stats.track_count, 3);
        assert_eq!(stats.album_count, 2);
        assert_eq!(stats.artist_count, 2);
        assert_eq!(stats.server_url.as_deref(), Some(base.as_str()));
        let titles: Vec<_> = tracks.iter().map(|track| track.title.as_str()).collect();
        assert!(titles.contains(&"晴天"));
        assert!(titles.contains(&"十年"));
        let qing_tian = tracks.iter().find(|track| track.id == "s-1").unwrap();
        assert_eq!(qing_tian.artist, "周杰伦");
        assert_eq!(qing_tian.cover_art_id.as_deref(), Some("c-1"));
        assert_eq!(qing_tian.album_id.as_deref(), Some("al-1"));
        let shi_nian = tracks.iter().find(|track| track.id == "s-3").unwrap();
        assert_eq!(shi_nian.artist_id.as_deref(), Some("ar-2"));

        let requests = handle.join().unwrap();
        assert_eq!(requests.len(), 7);
        assert!(requests[0].starts_with("GET /rest/ping.view?"));
        assert!(requests[1].starts_with("GET /rest/getAlbumList2.view?"));
        assert!(requests[2].starts_with("GET /rest/getAlbum.view?"));
        assert!(requests[2].contains("id=al-1"));
        assert!(requests[3].contains("id=al-2"));
        assert!(requests[4].starts_with("GET /rest/getPlaylists.view?"));
        assert!(requests[5].starts_with("GET /rest/getPlaylist.view?"));
        assert!(requests[5].contains("id=pl-1"));
        assert!(requests[6].starts_with("GET /rest/getStarred2.view?"));

        let cache = LibraryCache::open(&db_path).unwrap();
        let playlists = cache.load_playlists().unwrap();
        assert_eq!(playlists.len(), 1);
        assert_eq!(playlists[0].track_ids, vec!["s-1", "s-3"]);
        assert_eq!(cache.load_favorite_track_ids().unwrap(), vec!["s-1"]);

        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
        let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
    }

    #[test]
    fn sync_failure_before_write_keeps_old_cache() {
        let db_path = temp_db_path("keep-old");
        // 先写入一份有效缓存。
        let mut cache = LibraryCache::open(&db_path).unwrap();
        cache
            .replace_navidrome_snapshot(&LibrarySnapshot {
                artists: Vec::new(),
                albums: Vec::new(),
                tracks: vec![Track {
                    id: "old".into(),
                    title: "旧缓存歌曲".into(),
                    artist: "旧艺术家".into(),
                    artist_id: None,
                    album: "旧专辑".into(),
                    album_id: None,
                    duration_secs: 100,
                    track_number: None,
                    disc_number: None,
                    source: SourceKind::Navidrome,
                    cover_art_id: None,
                }],
                server_url: "http://old".into(),
                server_version: "old".into(),
                ..Default::default()
            })
            .unwrap();
        drop(cache);

        // mock 服务器返回认证失败，同步应在网络阶段失败。
        let (base, handle) = spawn_mock_server(vec![
            r#"{"subsonic-response":{"status":"failed","version":"1.16.1","error":{"code":40,"message":"Wrong username or password"}}}"#,
        ]);
        let error = sync_library(&base, "demo", "wrong", &db_path, |_| {}).unwrap_err();
        assert!(error.contains("用户名或密码错误"), "{error}");
        let _ = handle.join().unwrap();

        let (tracks, _) = load_cached_library(&db_path).unwrap();
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].title, "旧缓存歌曲");

        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
        let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
    }

    #[test]
    fn test_connection_against_live_navidrome_rejects_bad_credentials() {
        // 仅当本机网络能连到用户的 Navidrome 时运行；使用明显错误的临时凭据，
        // 验证真实服务器错误映射，不涉及任何真实密码。
        let Ok(server) = std::env::var("MUSIC_ONE_TEST_NAVIDROME_URL") else {
            return;
        };
        let error = test_connection(&server, "music-one-invalid-user", "invalid-pass")
            .expect_err("错误凭据不应通过 ping");
        assert!(error.contains("用户名或密码错误"), "{error}");
    }
}
