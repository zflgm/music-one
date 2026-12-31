//! Navidrome / Subsonic API 客户端。
//!
//! 只负责请求拼装、token 认证、JSON 解析与错误信息中文化，不碰 UI 和数据库。
//! 认证使用 Subsonic 推荐的 salt + md5(password + salt)，明文密码不会出现在 URL 中。

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use md5::{Digest, Md5};
use serde::Deserialize;
use url::Url;

const API_VERSION: &str = "1.16.1";
const CLIENT_NAME: &str = "MusicOne";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavidromeErrorKind {
    InvalidUrl,
    Auth,
    Api,
    Network,
    Parse,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavidromeError {
    pub kind: NavidromeErrorKind,
    pub message: String,
}

impl NavidromeError {
    fn new(kind: NavidromeErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

impl fmt::Display for NavidromeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for NavidromeError {}

type Result<T> = std::result::Result<T, NavidromeError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerInfo {
    pub api_version: String,
    pub server_type: String,
    pub server_version: String,
    pub open_subsonic: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumSummary {
    pub id: String,
    pub name: String,
    pub artist: String,
    pub artist_id: Option<String>,
    pub year: Option<u32>,
    pub song_count: u32,
    pub cover_art_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumDetail {
    pub id: String,
    pub name: String,
    pub artist: String,
    pub artist_id: Option<String>,
    pub year: Option<u32>,
    pub song_count: u32,
    pub cover_art_id: Option<String>,
    pub songs: Vec<SongDetail>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistSummary {
    pub id: String,
    pub name: String,
    pub song_count: u32,
}

/// 单个歌单的完整信息（名称 + 按顺序排列的歌曲 ID，允许重复）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistDetail {
    pub id: String,
    pub name: String,
    pub song_count: u32,
    pub track_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SongDetail {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub artist_id: Option<String>,
    pub album: String,
    pub album_id: Option<String>,
    pub duration_secs: u32,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub cover_art_id: Option<String>,
}

pub struct NavidromeClient {
    agent: ureq::Agent,
    base_url: String,
    username: String,
    password: String,
}

impl NavidromeClient {
    pub fn new(server_url: &str, username: &str, password: &str) -> Result<Self> {
        let base_url = normalize_server_url(server_url)?;
        let username = username.trim();
        if username.is_empty() {
            return Err(NavidromeError::new(
                NavidromeErrorKind::InvalidUrl,
                "用户名不能为空",
            ));
        }
        if password.is_empty() {
            return Err(NavidromeError::new(
                NavidromeErrorKind::Auth,
                "密码不能为空",
            ));
        }
        let agent = ureq::AgentBuilder::new()
            .timeout(REQUEST_TIMEOUT)
            .build();
        Ok(Self {
            agent,
            base_url,
            username: username.to_string(),
            password: password.to_string(),
        })
    }

    /// `ping`：验证服务器可达、认证有效，并取回服务器版本信息。
    pub fn ping(&self) -> Result<ServerInfo> {
        let response = self.request("ping", &[])?;
        Ok(ServerInfo {
            api_version: response
                .version
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| API_VERSION.to_string()),
            server_type: response.server_type.unwrap_or_default(),
            server_version: response.server_version.unwrap_or_default(),
            open_subsonic: response.open_subsonic,
        })
    }

    /// 分页拉取专辑列表（按名称字母序）。
    pub fn get_album_list(&self, offset: usize, size: usize) -> Result<Vec<AlbumSummary>> {
        let offset_text = offset.to_string();
        let size_text = size.to_string();
        let response = self.request(
            "getAlbumList2",
            &[
                ("type", "alphabeticalByName"),
                ("offset", offset_text.as_str()),
                ("size", size_text.as_str()),
            ],
        )?;
        let albums = response
            .album_list2
            .and_then(|list| list.album)
            .unwrap_or_default();
        Ok(albums
            .into_iter()
            .map(|album| {
                let name = pick_name(album.name, album.title, "未知专辑");
                let artist = album.artist.unwrap_or_default();
                AlbumSummary {
                    id: album.id,
                    name,
                    artist,
                    artist_id: non_empty(album.artist_id),
                    year: album.year.and_then(normalize_year),
                    song_count: album.song_count.unwrap_or(0),
                    cover_art_id: non_empty(album.cover_art),
                }
            })
            .collect())
    }

    /// 拉取单张专辑及其中歌曲。
    pub fn get_album(&self, id: &str) -> Result<AlbumDetail> {
        let response = self.request("getAlbum", &[("id", id)])?;
        let album = response
            .album
            .ok_or_else(|| NavidromeError::new(NavidromeErrorKind::Parse, "响应缺少 album 字段"))?;
        let album_id = non_empty(album.id).unwrap_or_else(|| id.to_string());
        let name = pick_name(album.name, album.title, "未知专辑");
        let album_artist = album.artist.unwrap_or_default();
        let album_artist_id = non_empty(album.artist_id);
        let cover_art_id = non_empty(album.cover_art);
        let songs = album
            .song
            .unwrap_or_default()
            .into_iter()
            .map(|song| {
                let artist = non_empty(song.artist)
                    .unwrap_or_else(|| album_artist.clone());
                let artist_id = non_empty(song.artist_id)
                    .or_else(|| album_artist_id.clone());
                let album_name =
                    non_empty(song.album).unwrap_or_else(|| name.clone());
                let song_album_id =
                    non_empty(song.album_id).unwrap_or_else(|| album_id.clone());
                SongDetail {
                    id: song.id,
                    title: non_empty(song.title).unwrap_or_else(|| "未知歌曲".to_string()),
                    artist,
                    artist_id,
                    album: album_name,
                    album_id: Some(song_album_id),
                    duration_secs: duration_secs(song.duration),
                    track_number: song.track.filter(|track| *track > 0),
                    disc_number: song.disc_number.filter(|disc| *disc > 0),
                    cover_art_id: non_empty(song.cover_art)
                        .or_else(|| cover_art_id.clone()),
                }
            })
            .collect::<Vec<_>>();
        let song_count = album.song_count.unwrap_or(songs.len() as u32);
        Ok(AlbumDetail {
            id: album_id,
            name,
            artist: album_artist,
            artist_id: album_artist_id,
            year: album.year.and_then(normalize_year),
            song_count,
            cover_art_id,
            songs,
        })
    }

    /// 构造 Subsonic `stream` 播放地址（带 salt + token 认证，原始音质不转码）。
    /// 该 URL 含有密码派生出的临时 token，不能写入日志或展示到界面。
    pub fn stream_url(&self, song_id: &str) -> String {
        self.build_url_with_format(
            "stream",
            &[("id", song_id), ("maxBitRate", "0")],
            false,
        )
    }

    /// 构造 Subsonic `download` 原始文件下载地址（带认证，不转码）。
    pub fn download_url(&self, song_id: &str) -> String {
        self.build_url_with_format("download", &[("id", song_id)], false)
    }

    /// 发起下载请求，返回 ureq 响应，交由下载模块流式写入文件。
    pub fn open_download(&self, song_id: &str) -> Result<ureq::Response> {
        let url = self.download_url(song_id);
        self.agent.get(&url).call().map_err(map_ureq_error)
    }

    /// 拉取当前账号可见的全部歌单摘要。
    pub fn get_playlists(&self) -> Result<Vec<PlaylistSummary>> {
        let response = self.request("getPlaylists", &[])?;
        let playlists = response
            .playlists
            .and_then(|list| list.playlist)
            .unwrap_or_default();
        Ok(playlists
            .into_iter()
            .map(|playlist| PlaylistSummary {
                name: non_empty(playlist.name).unwrap_or_else(|| "未命名歌单".to_string()),
                song_count: playlist.song_count.unwrap_or(0),
                id: playlist.id,
            })
            .collect())
    }

    /// 拉取歌单内歌曲 ID 顺序。
    pub fn get_playlist_track_ids(&self, id: &str) -> Result<Vec<String>> {
        Ok(self.get_playlist_detail(id)?.track_ids)
    }

    /// 拉取单个歌单完整信息（名称与按顺序排列的歌曲 ID）。
    pub fn get_playlist_detail(&self, id: &str) -> Result<PlaylistDetail> {
        let response = self.request("getPlaylist", &[("id", id)])?;
        let playlist = response
            .playlist
            .ok_or_else(|| NavidromeError::new(NavidromeErrorKind::Parse, "响应缺少 playlist 字段"))?;
        Ok(self.playlist_detail_from_json(playlist, Some(id)))
    }

    fn playlist_detail_from_json(
        &self,
        playlist: PlaylistJson,
        fallback_id: Option<&str>,
    ) -> PlaylistDetail {
        let PlaylistJson {
            id: playlist_id,
            name: playlist_name,
            song_count: playlist_song_count,
            entry,
        } = playlist;
        let id = non_empty(playlist_id)
            .or_else(|| fallback_id.map(str::to_string))
            .unwrap_or_default();
        let name = non_empty(playlist_name).unwrap_or_else(|| "未命名歌单".to_string());
        let entry_missing = entry.is_none();
        let track_ids: Vec<String> = entry
            .unwrap_or_default()
            .into_iter()
            .map(|song| song.id)
            .collect();
        if entry_missing && !id.is_empty() {
            if let Ok(fetched) = self.fetch_playlist_entries(&id) {
                if fetched.entry.is_some() {
                    let track_ids = fetched
                        .entry
                        .unwrap_or_default()
                        .into_iter()
                        .map(|song| song.id)
                        .collect::<Vec<_>>();
                    let song_count = fetched
                        .song_count
                        .unwrap_or(track_ids.len() as u32);
                    return PlaylistDetail {
                        id,
                        name,
                        song_count,
                        track_ids,
                    };
                }
            }
        }
        let song_count = playlist_song_count.unwrap_or(track_ids.len() as u32);
        PlaylistDetail {
            id,
            name,
            song_count,
            track_ids,
        }
    }

    fn fetch_playlist_entries(&self, id: &str) -> Result<PlaylistJson> {
        let response = self.request("getPlaylist", &[("id", id)])?;
        response
            .playlist
            .ok_or_else(|| NavidromeError::new(NavidromeErrorKind::Parse, "响应缺少 playlist 字段"))
    }

    /// 新建歌单。`song_ids` 为空时创建空歌单；否则按给定顺序加入歌曲（允许重复）。
    pub fn create_playlist(&self, name: &str, song_ids: &[String]) -> Result<PlaylistDetail> {
        let mut params: Vec<(&str, &str)> = vec![("name", name)];
        for id in song_ids {
            params.push(("songId", id.as_str()));
        }
        let response = self.request_post_form("createPlaylist", &params)?;
        let playlist = response.playlist.ok_or_else(|| {
            NavidromeError::new(NavidromeErrorKind::Parse, "响应缺少 playlist 字段")
        })?;
        Ok(self.playlist_detail_from_json(playlist, None))
    }

    /// 用给定歌曲 ID 顺序整体替换歌单曲目（`createPlaylist` 带 `playlistId`，保留歌单原名）。
    pub fn replace_playlist_tracks(
        &self,
        playlist_id: &str,
        song_ids: &[String],
    ) -> Result<PlaylistDetail> {
        let mut params: Vec<(&str, &str)> = vec![("playlistId", playlist_id)];
        for id in song_ids {
            params.push(("songId", id.as_str()));
        }
        self.request_post_form("createPlaylist", &params)?;
        self.get_playlist_detail(playlist_id)
    }

    /// 重命名歌单（`updatePlaylist` 只传 `name`）。
    pub fn rename_playlist(&self, playlist_id: &str, name: &str) -> Result<PlaylistDetail> {
        self.request_post_form(
            "updatePlaylist",
            &[("playlistId", playlist_id), ("name", name)],
        )?;
        self.get_playlist_detail(playlist_id)
    }

    /// 按顺序把歌曲追加到歌单末尾（允许重复）。
    pub fn add_songs_to_playlist(
        &self,
        playlist_id: &str,
        song_ids: &[String],
    ) -> Result<PlaylistDetail> {
        let mut params: Vec<(&str, &str)> = vec![("playlistId", playlist_id)];
        for id in song_ids {
            params.push(("songIdToAdd", id.as_str()));
        }
        self.request_post_form("updatePlaylist", &params)?;
        self.get_playlist_detail(playlist_id)
    }

    /// 按位置下标（从 0 开始）移除歌单中的一首歌。
    pub fn remove_song_at(&self, playlist_id: &str, index: usize) -> Result<PlaylistDetail> {
        let index_text = index.to_string();
        self.request_post_form(
            "updatePlaylist",
            &[
                ("playlistId", playlist_id),
                ("songIndexToRemove", index_text.as_str()),
            ],
        )?;
        self.get_playlist_detail(playlist_id)
    }

    /// 删除歌单（只删歌单本身，不删除曲库歌曲）。
    pub fn delete_playlist(&self, playlist_id: &str) -> Result<()> {
        self.request("deletePlaylist", &[("id", playlist_id)])?;
        Ok(())
    }

    /// 拉取当前账号收藏（starred）的歌曲 ID。
    pub fn get_starred_song_ids(&self) -> Result<Vec<String>> {
        let response = self.request("getStarred2", &[])?;
        Ok(response
            .starred2
            .and_then(|starred| starred.song)
            .unwrap_or_default()
            .into_iter()
            .map(|song| song.id)
            .collect())
    }

    /// 收藏或取消收藏一首歌曲。
    pub fn set_song_star(&self, song_id: &str, starred: bool) -> Result<()> {
        let endpoint = if starred { "star" } else { "unstar" };
        self.request(endpoint, &[("id", song_id)])?;
        Ok(())
    }

    /// 播放上报：`submission=false` 为正在播放，`true` 为记录一次完整播放。
    pub fn scrobble(&self, song_id: &str, submission: bool) -> Result<()> {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis().to_string())
            .unwrap_or_else(|_| "0".to_string());
        self.request(
            "scrobble",
            &[
                ("id", song_id),
                ("submission", if submission { "true" } else { "false" }),
                ("time", millis.as_str()),
            ],
        )?;
        Ok(())
    }

    /// 拉取封面图片（Subsonic `getCoverArt`），可指定服务端缩放尺寸。
    pub fn get_cover_art(&self, cover_id: &str, size: u32) -> Result<CoverArt> {
        let size_text = size.to_string();
        let url = self.build_url_with_format(
            "getCoverArt",
            &[("id", cover_id), ("size", size_text.as_str())],
            false,
        );
        let response = self.agent.get(&url).call().map_err(map_ureq_error)?;
        let content_type = response
            .header("Content-Type")
            .unwrap_or("application/octet-stream")
            .to_string();
        let mut bytes = Vec::new();
        use std::io::Read;
        response
            .into_reader()
            .take((crate::core::covers::MAX_COVER_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|error| {
                NavidromeError::new(
                    NavidromeErrorKind::Network,
                    format!("读取封面数据失败：{error}"),
                )
            })?;
        if bytes.is_empty() {
            return Err(NavidromeError::new(
                NavidromeErrorKind::Parse,
                "服务器返回了空封面",
            ));
        }
        if bytes.len() > crate::core::covers::MAX_COVER_BYTES {
            return Err(NavidromeError::new(
                NavidromeErrorKind::Parse,
                "服务器返回的封面文件过大",
            ));
        }
        Ok(CoverArt {
            bytes,
            content_type,
        })
    }

    /// 拉取 OpenSubsonic 歌词（`getLyricsBySongId`），统一转成 LRC 文本；无歌词返回 None。
    pub fn get_lyrics_text(&self, song_id: &str) -> Result<Option<String>> {
        let response = match self.request("getLyricsBySongId", &[("id", song_id)]) {
            Ok(response) => response,
            Err(error) => {
                // 服务器不支持该 OpenSubsonic 接口时按“无歌词”处理，不打扰播放。
                if error.kind == NavidromeErrorKind::Api {
                    crate::core::log::info(format!(
                        "歌词接口不可用或歌曲无歌词（按无歌词处理）：{}",
                        error.message
                    ));
                    return Ok(None);
                }
                return Err(error);
            }
        };
        let structured = response
            .lyrics_list
            .and_then(|list| list.structured_lyrics)
            .unwrap_or_default();
        crate::core::log::info(format!("歌词接口返回：structuredLyrics 数量 {}", structured.len()));
        if structured.is_empty() {
            return Ok(None);
        }
        let chosen = structured
            .iter()
            .find(|entry| entry.synced == Some(true) && entry.line.as_ref().is_some_and(|l| !l.is_empty()))
            .or_else(|| {
                structured
                    .iter()
                    .find(|entry| entry.line.as_ref().is_some_and(|l| !l.is_empty()) || entry.value.is_some())
            })
            .or_else(|| structured.first());
        let Some(entry) = chosen else {
            return Ok(None);
        };
        let mut out = String::new();
        if let Some(lines) = entry.line.as_ref() {
            for line in lines {
                let value = line.value.clone().unwrap_or_default();
                if let Some(start) = line.start {
                    let minutes = start / 60_000;
                    let seconds = (start % 60_000) / 1000;
                    let centis = (start % 1000) / 10;
                    use std::fmt::Write;
                    let _ = writeln!(out, "[{minutes:02}:{seconds:02}.{centis:02}]{value}");
                } else {
                    out.push_str(&value);
                    out.push('\n');
                }
            }
        } else if let Some(value) = entry.value.as_ref() {
            out.push_str(value);
        }
        let trimmed = out.trim();
        if trimmed.is_empty() {
            Ok(None)
        } else {
            Ok(Some(out))
        }
    }

    fn build_url(&self, endpoint: &str, extra: &[(&str, &str)]) -> String {
        self.build_url_with_format(endpoint, extra, true)
    }

    fn build_url_with_format(
        &self,
        endpoint: &str,
        extra: &[(&str, &str)],
        include_json_format: bool,
    ) -> String {
        let salt = make_salt();
        let token = md5_hex(&format!("{}{}", self.password, salt));
        let mut params: Vec<(&str, &str)> = vec![
            ("u", self.username.as_str()),
            ("t", token.as_str()),
            ("s", salt.as_str()),
            ("v", API_VERSION),
            ("c", CLIENT_NAME),
        ];
        if include_json_format {
            params.push(("f", "json"));
        }
        params.extend_from_slice(extra);

        let mut url = format!("{}/rest/{}.view?", self.base_url, endpoint);
        for (index, (key, value)) in params.iter().enumerate() {
            if index > 0 {
                url.push('&');
            }
            url.push_str(&encode_query_component(key));
            url.push('=');
            url.push_str(&encode_query_component(value));
        }
        url
    }

    fn request(&self, endpoint: &str, extra: &[(&str, &str)]) -> Result<SubsonicResponse> {
        let url = self.build_url(endpoint, extra);
        let response = self
            .agent
            .get(&url)
            .call()
            .map_err(map_ureq_error)?;
        parse_subsonic_response(response)
    }

    fn request_post_form(
        &self,
        endpoint: &str,
        extra: &[(&str, &str)],
    ) -> Result<SubsonicResponse> {
        let url = self.build_url(endpoint, &[]);
        let response = self
            .agent
            .post(&url)
            .send_form(extra)
            .map_err(map_ureq_error)?;
        parse_subsonic_response(response)
    }
}

fn parse_subsonic_response(response: ureq::Response) -> Result<SubsonicResponse> {
    let envelope: Envelope = response.into_json().map_err(|error| {
        NavidromeError::new(
            NavidromeErrorKind::Parse,
            format!("服务器返回的内容不是有效的 Subsonic JSON：{error}"),
        )
    })?;
    let response = envelope.response;
    if response.status.eq_ignore_ascii_case("ok") {
        Ok(response)
    } else {
        let (code, message) = response
            .error
            .map(|error| (error.code, error.message))
            .unwrap_or((0, "服务器未提供错误详情".to_string()));
        Err(map_subsonic_error(code, &message))
    }
}

/// 规范化用户输入的服务器地址：补全 `http://`、去掉末尾 `/`、校验协议与主机名。
pub fn normalize_server_url(input: &str) -> Result<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(NavidromeError::new(
            NavidromeErrorKind::InvalidUrl,
            "服务器地址不能为空",
        ));
    }
    if trimmed.chars().any(|c| c.is_whitespace()) {
        return Err(NavidromeError::new(
            NavidromeErrorKind::InvalidUrl,
            "服务器地址中不能包含空格",
        ));
    }
    let lower = trimmed.to_ascii_lowercase();
    let candidate = if lower.starts_with("http://") || lower.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let parsed = Url::parse(&candidate).map_err(|_| {
        NavidromeError::new(
            NavidromeErrorKind::InvalidUrl,
            "服务器地址格式不正确，例如 http://navidrome.example.com:4533",
        )
    })?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(NavidromeError::new(
            NavidromeErrorKind::InvalidUrl,
            "服务器地址只支持 http:// 或 https://",
        ));
    }
    if parsed.host_str().unwrap_or("").is_empty() {
        return Err(NavidromeError::new(
            NavidromeErrorKind::InvalidUrl,
            "服务器地址缺少主机名或 IP",
        ));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(NavidromeError::new(
            NavidromeErrorKind::InvalidUrl,
            "服务器地址不要包含 ? 查询参数或 # 片段",
        ));
    }
    Ok(candidate.trim_end_matches('/').to_string())
}

fn make_salt() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    format!("{:016x}{:08x}{:06x}", nanos, count as u32, pid & 0x00ff_ffff)
}

pub(crate) fn md5_hex(input: &str) -> String {
    let mut digest = Md5::new();
    digest.update(input.as_bytes());
    let result = digest.finalize();
    let mut out = String::with_capacity(32);
    for byte in result {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn encode_query_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            use std::fmt::Write;
            let _ = write!(&mut out, "%{byte:02X}");
        }
    }
    out
}

fn non_empty(value: Option<String>) -> Option<String> {
    value
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
}

fn pick_name(name: Option<String>, title: Option<String>, fallback: &str) -> String {
    non_empty(name)
        .or_else(|| non_empty(title))
        .unwrap_or_else(|| fallback.to_string())
}

fn normalize_year(year: i32) -> Option<u32> {
    if (1000..=9999).contains(&year) {
        Some(year as u32)
    } else {
        None
    }
}

fn duration_secs(duration: Option<f64>) -> u32 {
    duration
        .filter(|value| value.is_finite() && *value > 0.0)
        .map(|value| value.round().min(u32::MAX as f64) as u32)
        .unwrap_or(0)
}

fn map_ureq_error(error: ureq::Error) -> NavidromeError {
    match error {
        ureq::Error::Status(code, response) => NavidromeError::new(
            NavidromeErrorKind::Network,
            format!("服务器返回 HTTP {} {}", code, response.status_text()),
        ),
        ureq::Error::Transport(transport) => {
            let raw = transport.to_string();
            let lower = raw.to_ascii_lowercase();
            let message = if lower.contains("timed out") || lower.contains("timeout") {
                "连接超时，请检查 Navidrome 服务器是否在线、地址和端口是否正确".to_string()
            } else if lower.contains("dns") || lower.contains("failed to lookup") {
                format!("无法解析服务器地址，请检查地址是否正确：{raw}")
            } else if lower.contains("refused") {
                format!("无法连接到服务器（连接被拒绝），请确认 Navidrome 正在运行且端口正确：{raw}")
            } else {
                format!("网络请求失败：{raw}")
            };
            NavidromeError::new(NavidromeErrorKind::Network, message)
        }
    }
}

pub(crate) fn map_subsonic_error(code: i32, server_message: &str) -> NavidromeError {
    let server_message = server_message.trim();
    let (kind, message) = match code {
        40 => (
            NavidromeErrorKind::Auth,
            "用户名或密码错误".to_string(),
        ),
        41 => (
            NavidromeErrorKind::Auth,
            "服务器不支持 token 认证（请确认是 Navidrome / OpenSubsonic 服务）".to_string(),
        ),
        50 => (
            NavidromeErrorKind::Auth,
            "该账号没有权限访问此内容".to_string(),
        ),
        60 => (
            NavidromeErrorKind::Auth,
            "服务器提示试用期已结束".to_string(),
        ),
        70 => (
            NavidromeErrorKind::Api,
            "请求的数据不存在（曲库可能已变化，请重新同步）".to_string(),
        ),
        10 => (
            NavidromeErrorKind::Api,
            "请求缺少必要参数（客户端请求构造错误，请反馈日志）".to_string(),
        ),
        20 | 30 => (
            NavidromeErrorKind::Api,
            format!("客户端与服务器 API 版本不兼容：{server_message}"),
        ),
        _ => (
            NavidromeErrorKind::Api,
            if server_message.is_empty() {
                format!("Navidrome 返回错误（代码 {code}）")
            } else {
                format!("Navidrome 返回错误（代码 {code}）：{server_message}")
            },
        ),
    };
    NavidromeError::new(kind, message)
}

// ---------- Subsonic JSON 响应结构 ----------

#[derive(Debug, Deserialize)]
struct Envelope {
    #[serde(rename = "subsonic-response")]
    response: SubsonicResponse,
}

#[derive(Debug, Deserialize)]
struct SubsonicResponse {
    status: String,
    #[serde(default)]
    version: Option<String>,
    #[serde(rename = "type", default)]
    server_type: Option<String>,
    #[serde(rename = "serverVersion", default)]
    server_version: Option<String>,
    #[serde(rename = "openSubsonic", default)]
    open_subsonic: bool,
    #[serde(default)]
    error: Option<SubsonicErrorJson>,
    #[serde(rename = "albumList2", default)]
    album_list2: Option<AlbumList2Json>,
    #[serde(default)]
    album: Option<AlbumJson>,
    #[serde(default)]
    playlists: Option<PlaylistsJson>,
    #[serde(default)]
    playlist: Option<PlaylistJson>,
    #[serde(rename = "starred2", default)]
    starred2: Option<Starred2Json>,
    #[serde(rename = "lyricsList", default)]
    lyrics_list: Option<LyricsListJson>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverArt {
    pub bytes: Vec<u8>,
    pub content_type: String,
}

#[derive(Debug, Deserialize)]
struct LyricsListJson {
    #[serde(rename = "structuredLyrics", default)]
    structured_lyrics: Option<Vec<StructuredLyricsJson>>,
}

#[derive(Debug, Deserialize)]
struct StructuredLyricsJson {
    #[serde(default)]
    synced: Option<bool>,
    #[serde(default)]
    line: Option<Vec<LyricsLineJson>>,
    #[serde(default)]
    value: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LyricsLineJson {
    #[serde(default)]
    start: Option<u64>,
    #[serde(default)]
    value: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PlaylistsJson {
    #[serde(default)]
    playlist: Option<Vec<PlaylistSummaryJson>>,
}

#[derive(Debug, Deserialize)]
struct PlaylistSummaryJson {
    id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(rename = "songCount", default)]
    song_count: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct PlaylistJson {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(rename = "songCount", default)]
    song_count: Option<u32>,
    #[serde(default)]
    entry: Option<Vec<SongJson>>,
}

#[derive(Debug, Deserialize)]
struct Starred2Json {
    #[serde(default)]
    song: Option<Vec<SongJson>>,
}

#[derive(Debug, Deserialize)]
struct SubsonicErrorJson {
    code: i32,
    #[serde(default)]
    message: String,
}

#[derive(Debug, Deserialize)]
struct AlbumList2Json {
    #[serde(default)]
    album: Option<Vec<AlbumSummaryJson>>,
}

#[derive(Debug, Deserialize)]
struct AlbumSummaryJson {
    id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    artist: Option<String>,
    #[serde(rename = "artistId", default)]
    artist_id: Option<String>,
    #[serde(default)]
    year: Option<i32>,
    #[serde(rename = "songCount", default)]
    song_count: Option<u32>,
    #[serde(rename = "coverArt", default)]
    cover_art: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AlbumJson {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    artist: Option<String>,
    #[serde(rename = "artistId", default)]
    artist_id: Option<String>,
    #[serde(default)]
    year: Option<i32>,
    #[serde(rename = "songCount", default)]
    song_count: Option<u32>,
    #[serde(rename = "coverArt", default)]
    cover_art: Option<String>,
    #[serde(default)]
    song: Option<Vec<SongJson>>,
}

#[derive(Debug, Deserialize)]
struct SongJson {
    id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    artist: Option<String>,
    #[serde(rename = "artistId", default)]
    artist_id: Option<String>,
    #[serde(default)]
    album: Option<String>,
    #[serde(rename = "albumId", default)]
    album_id: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    track: Option<u32>,
    #[serde(rename = "discNumber", default)]
    disc_number: Option<u32>,
    #[serde(rename = "coverArt", default)]
    cover_art: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    fn spawn_mock_server(responses: Vec<&'static str>) -> (String, thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let mut requests = Vec::new();
            for body in responses {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut buffer = [0u8; 4096];
                let mut data: Vec<u8> = Vec::new();
                loop {
                    let count = match stream.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(count) => count,
                        Err(_) => break,
                    };
                    data.extend_from_slice(&buffer[..count]);
                    if let Some(header_end) =
                        data.windows(4).position(|window| window == b"\r\n\r\n")
                    {
                        let header_text = String::from_utf8_lossy(&data[..header_end]);
                        let content_length = header_text
                            .lines()
                            .find_map(|line| {
                                let lower = line.to_ascii_lowercase();
                                lower
                                    .strip_prefix("content-length:")
                                    .and_then(|value| value.trim().parse::<usize>().ok())
                            })
                            .unwrap_or(0);
                        if data.len() >= header_end + 4 + content_length {
                            break;
                        }
                    }
                }
                requests.push(String::from_utf8_lossy(&data).to_string());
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

    #[test]
    fn md5_matches_known_vector() {
        assert_eq!(md5_hex("abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(md5_hex(""), "d41d8cd98f00b204e9800998ecf8427e");
    }

    #[test]
    fn normalize_url_adds_scheme_and_trims_slash() {
        assert_eq!(
            normalize_server_url(" navidrome.example.com:4533/ ").unwrap(),
            "http://navidrome.example.com:4533"
        );
        assert_eq!(
            normalize_server_url("https://music.example.com/navidrome/").unwrap(),
            "https://music.example.com/navidrome"
        );
        assert!(normalize_server_url("").is_err());
        assert!(normalize_server_url("http://host/?a=1").is_err());
        assert!(normalize_server_url("http://a b:4533").is_err());
    }

    #[test]
    fn query_contains_token_auth_and_encoding() {
        let client = NavidromeClient::new("http://127.0.0.1:4533/", "demo user&1", "secret").unwrap();
        let url = client.build_url("getAlbum", &[("id", "al-1 /?")]);
        assert!(url.starts_with("http://127.0.0.1:4533/rest/getAlbum.view?"));
        assert!(url.contains("u=demo%20user%261"));
        assert!(url.contains("v=1.16.1"));
        assert!(url.contains("c=MusicOne"));
        assert!(url.contains("f=json"));
        assert!(url.contains("id=al-1%20%2F%3F"));
        assert!(!url.contains("secret"));

        let salt = url
            .split("&s=")
            .nth(1)
            .unwrap()
            .split('&')
            .next()
            .unwrap()
            .to_string();
        let expected_token = md5_hex(&format!("secret{salt}"));
        assert!(url.contains(&format!("t={expected_token}")));
    }

    #[test]
    fn ping_success_parses_server_info() {
        let (base, handle) = spawn_mock_server(vec![
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1","type":"navidrome","serverVersion":"0.66.0 (759695ae)","openSubsonic":true}}"#,
        ]);
        let client = NavidromeClient::new(&base, "demo", "pass").unwrap();
        let info = client.ping().unwrap();
        assert_eq!(info.server_type, "navidrome");
        assert_eq!(info.server_version, "0.66.0 (759695ae)");
        assert_eq!(info.api_version, "1.16.1");
        assert!(info.open_subsonic);
        let requests = handle.join().unwrap();
        assert!(requests[0].starts_with("GET /rest/ping.view?"));
    }

    #[test]
    fn ping_failure_maps_auth_error() {
        let (base, handle) = spawn_mock_server(vec![
            r#"{"subsonic-response":{"status":"failed","version":"1.16.1","type":"navidrome","serverVersion":"0.66.0 (759695ae)","openSubsonic":true,"error":{"code":40,"message":"Wrong username or password"}}}"#,
        ]);
        let client = NavidromeClient::new(&base, "demo", "wrong").unwrap();
        let error = client.ping().unwrap_err();
        assert_eq!(error.kind, NavidromeErrorKind::Auth);
        assert_eq!(error.message, "用户名或密码错误");
        let _ = handle.join().unwrap();
    }

    #[test]
    fn album_list_and_detail_parse_with_tolerant_fields() {
        let (base, handle) = spawn_mock_server(vec![
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1","albumList2":{"album":[{"id":"al-1","name":"叶惠美","artist":"周杰伦","artistId":"ar-1","year":2003,"songCount":2,"coverArt":"al-1_cover"},{"id":"al-2","title":"没有 artistId 的专辑","artist":"某人","songCount":1}]}}}"#,
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1","album":{"id":"al-1","name":"叶惠美","artist":"周杰伦","artistId":"ar-1","year":2003,"songCount":2,"coverArt":"al-1_cover","song":[{"id":"s-1","title":"晴天","artist":"周杰伦","artistId":"ar-1","album":"叶惠美","albumId":"al-1","duration":269.4,"track":3,"discNumber":1,"coverArt":"al-1_cover"},{"id":"s-2","title":"  缺字段歌曲  ","duration":0}]}}}"#,
        ]);
        let client = NavidromeClient::new(&base, "demo", "pass").unwrap();

        let albums = client.get_album_list(0, 500).unwrap();
        assert_eq!(albums.len(), 2);
        assert_eq!(albums[0].name, "叶惠美");
        assert_eq!(albums[0].year, Some(2003));
        assert_eq!(albums[0].artist_id.as_deref(), Some("ar-1"));
        assert_eq!(albums[1].name, "没有 artistId 的专辑");
        assert_eq!(albums[1].artist_id, None);
        assert_eq!(albums[1].song_count, 1);

        let detail = client.get_album("al-1").unwrap();
        assert_eq!(detail.name, "叶惠美");
        assert_eq!(detail.songs.len(), 2);
        assert_eq!(detail.songs[0].duration_secs, 269);
        assert_eq!(detail.songs[0].track_number, Some(3));
        assert_eq!(detail.songs[0].disc_number, Some(1));
        assert_eq!(detail.songs[1].title, "缺字段歌曲");
        assert_eq!(detail.songs[1].artist, "周杰伦");
        assert_eq!(detail.songs[1].album, "叶惠美");
        assert_eq!(detail.songs[1].album_id.as_deref(), Some("al-1"));
        assert_eq!(detail.songs[1].duration_secs, 0);
        assert_eq!(detail.songs[1].cover_art_id.as_deref(), Some("al-1_cover"));

        let requests = handle.join().unwrap();
        assert!(requests[0].contains("/rest/getAlbumList2.view?"));
        assert!(requests[0].contains("type=alphabeticalByName"));
        assert!(requests[0].contains("offset=0"));
        assert!(requests[0].contains("size=500"));
    }

    #[test]
    fn stream_url_contains_auth_and_song_id_without_plaintext_password() {
        let client = NavidromeClient::new("http://nas.local:4533/", "demo", "s3cret").unwrap();
        let url = client.stream_url("song & 1");
        assert!(url.starts_with("http://nas.local:4533/rest/stream.view?"));
        assert!(url.contains("id=song%20%26%201"));
        assert!(url.contains("maxBitRate=0"));
        assert!(url.contains("u=demo"));
        assert!(url.contains("t="));
        assert!(url.contains("s="));
        assert!(url.contains("v=1.16.1"));
        assert!(url.contains("c=MusicOne"));
        assert!(!url.contains("s3cret"));
        assert!(!url.contains("f=json"));
    }

    #[test]
    fn subsonic_missing_album_is_parse_error() {
        let (base, handle) = spawn_mock_server(vec![
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#,
        ]);
        let client = NavidromeClient::new(&base, "demo", "pass").unwrap();
        let error = client.get_album("missing").unwrap_err();
        assert_eq!(error.kind, NavidromeErrorKind::Parse);
        let _ = handle.join().unwrap();
    }

    #[test]
    fn playlists_starred_and_scrobble_endpoints_parse_and_request() {
        let (base, handle) = spawn_mock_server(vec![
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1","playlists":{"playlist":[{"id":"pl-1","name":"深夜","songCount":2,"owner":"demo"},{"id":"pl-2","songCount":0}]}}}"#,
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1","playlist":{"id":"pl-1","name":"深夜","entry":[{"id":"s-1","title":"晴天"},{"id":"s-2"}]}}}"#,
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1","starred2":{"song":[{"id":"s-1","title":"晴天"},{"id":"s-3"}]}}}"#,
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#,
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#,
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#,
        ]);
        let client = NavidromeClient::new(&base, "demo", "pass").unwrap();

        let playlists = client.get_playlists().unwrap();
        assert_eq!(playlists.len(), 2);
        assert_eq!(playlists[0].name, "深夜");
        assert_eq!(playlists[0].song_count, 2);
        assert_eq!(playlists[1].name, "未命名歌单");

        let ids = client.get_playlist_track_ids("pl-1").unwrap();
        assert_eq!(ids, vec!["s-1", "s-2"]);
        let starred = client.get_starred_song_ids().unwrap();
        assert_eq!(starred, vec!["s-1", "s-3"]);

        client.set_song_star("s-1", true).unwrap();
        client.set_song_star("s-1", false).unwrap();
        client.scrobble("s-1", false).unwrap();

        let requests = handle.join().unwrap();
        assert!(requests[0].contains("/rest/getPlaylists.view?"));
        assert!(requests[1].contains("/rest/getPlaylist.view?"));
        assert!(requests[1].contains("id=pl-1"));
        assert!(requests[2].contains("/rest/getStarred2.view?"));
        assert!(requests[3].contains("/rest/star.view?"));
        assert!(requests[3].contains("id=s-1"));
        assert!(requests[4].contains("/rest/unstar.view?"));
        assert!(requests[5].contains("/rest/scrobble.view?"));
        assert!(requests[5].contains("submission=false"));
    }

    #[test]
    fn playlist_write_endpoints_use_post_forms_and_refetch_detail() {
        let (base, handle) = spawn_mock_server(vec![
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1","playlist":{"id":"pl-new","name":"跑步","songCount":0,"entry":[]}}}"#,
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#,
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1","playlist":{"id":"pl-new","name":"跑步","entry":[{"id":"s-2"},{"id":"s-1"},{"id":"s-2"}]}}}"#,
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#,
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1","playlist":{"id":"pl-new","name":"晨跑","entry":[{"id":"s-2"},{"id":"s-1"},{"id":"s-2"}]}}}"#,
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#,
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1","playlist":{"id":"pl-new","name":"晨跑","entry":[{"id":"s-2"},{"id":"s-1"},{"id":"s-2"},{"id":"s-3"}]}}}"#,
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#,
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1","playlist":{"id":"pl-new","name":"晨跑","entry":[{"id":"s-2"},{"id":"s-2"},{"id":"s-3"}]}}}"#,
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#,
        ]);
        let client = NavidromeClient::new(&base, "demo", "pass").unwrap();

        let created = client.create_playlist("跑步", &[]).unwrap();
        assert_eq!(created.id, "pl-new");
        assert_eq!(created.track_ids.len(), 0);

        let replaced = client
            .replace_playlist_tracks("pl-new", &["s-2".into(), "s-1".into(), "s-2".into()])
            .unwrap();
        assert_eq!(replaced.track_ids, vec!["s-2", "s-1", "s-2"]);

        let renamed = client.rename_playlist("pl-new", "晨跑").unwrap();
        assert_eq!(renamed.name, "晨跑");

        let added = client
            .add_songs_to_playlist("pl-new", &["s-3".into()])
            .unwrap();
        assert_eq!(added.track_ids.last().map(String::as_str), Some("s-3"));

        let removed = client.remove_song_at("pl-new", 1).unwrap();
        assert_eq!(removed.track_ids, vec!["s-2", "s-2", "s-3"]);
        assert_eq!(removed.song_count, 3);

        client.delete_playlist("pl-new").unwrap();

        let requests = handle.join().unwrap();
        assert!(requests[0].starts_with("POST /rest/createPlaylist.view?"));
        assert!(requests[0].contains("name=%E8%B7%91%E6%AD%A5"));

        assert!(requests[1].starts_with("POST /rest/createPlaylist.view?"));
        assert!(requests[1].contains("playlistId=pl-new"));
        assert!(requests[1].contains("songId=s-2&songId=s-1&songId=s-2"));
        assert!(requests[2].starts_with("GET /rest/getPlaylist.view?"));
        assert!(requests[2].contains("id=pl-new"));

        assert!(requests[3].starts_with("POST /rest/updatePlaylist.view?"));
        assert!(requests[3].contains("name=%E6%99%A8%E8%B7%91"));

        assert!(requests[5].contains("songIdToAdd=s-3"));
        assert!(requests[7].contains("songIndexToRemove=1"));
        assert!(requests[9].contains("/rest/deletePlaylist.view?"));
        assert!(requests[9].contains("id=pl-new"));

        let download_url = client.download_url("s 1");
        assert!(download_url.contains("/rest/download.view?"));
        assert!(download_url.contains("id=s%201"));
        assert!(!download_url.contains("f=json"));
    }

    #[test]
    fn subsonic_error_mapping_keeps_codes() {
        assert_eq!(map_subsonic_error(40, "x").message, "用户名或密码错误");
        assert_eq!(map_subsonic_error(70, "").kind, NavidromeErrorKind::Api);
        assert!(map_subsonic_error(0, "boom").message.contains("boom"));
    }
}
