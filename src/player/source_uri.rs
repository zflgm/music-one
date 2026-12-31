//! 把曲库模型 `Track` 解析成 libmpv 可以直接加载的地址。
//!
//! - Navidrome：带 salt+token 认证参数的 Subsonic `stream` URL；
//! - 本地曲库：文件路径（Batch 2.5 扫描本地文件夹后使用）；
//! - 自定义音源：Batch 5.5 单独评估，这里先返回明确提示。

use std::path::Path;

use crate::core::{
    models::{SourceKind, Track},
    navidrome::NavidromeClient,
};

/// 解析播放地址。错误信息是直接展示给用户的中文提示，不包含密码或认证 token。
pub fn resolve_track_uri(
    track: &Track,
    server_url: &str,
    username: &str,
    password: Option<&str>,
) -> Result<String, String> {
    match track.source {
        SourceKind::Navidrome => {
            let server_url = server_url.trim();
            let username = username.trim();
            if server_url.is_empty() || username.is_empty() {
                return Err("请先在设置页填写 Navidrome 服务器地址和用户名并保存".into());
            }
            let password = password
                .filter(|value| !value.is_empty())
                .ok_or_else(|| "尚未保存 Navidrome 密码，请到设置页填写并保存".to_string())?;
            let client = NavidromeClient::new(server_url, username, password)
                .map_err(|error| error.to_string())?;
            Ok(client.stream_url(&track.id))
        }
        SourceKind::Local => {
            if track.id.starts_with("demo-") {
                return Err("当前是预览歌曲，请先在设置页连接 Navidrome 并同步真实曲库".into());
            }
            if Path::new(&track.id).is_file() {
                Ok(track.id.clone())
            } else {
                Err(format!("本地音频文件不存在：{}", track.id))
            }
        }
        SourceKind::LxMusic => Err("自定义音源尚未接入，后续版本单独支持".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(source: SourceKind, id: &str) -> Track {
        Track {
            id: id.into(),
            title: "测试歌曲".into(),
            artist: "测试歌手".into(),
            artist_id: None,
            album: "测试专辑".into(),
            album_id: None,
            duration_secs: 200,
            track_number: None,
            disc_number: None,
            source,
            cover_art_id: None,
        }
    }

    #[test]
    fn navidrome_track_builds_authenticated_stream_url() {
        let uri = resolve_track_uri(
            &track(SourceKind::Navidrome, "song-42"),
            "http://navidrome.example.com:4533/",
            "demo",
            Some("secret-pass"),
        )
        .unwrap();
        assert!(uri.starts_with("http://navidrome.example.com:4533/rest/stream.view?"));
        assert!(uri.contains("id=song-42"));
        assert!(uri.contains("u=demo"));
        assert!(uri.contains("t="));
        assert!(uri.contains("s="));
        assert!(uri.contains("v=1.16.1"));
        assert!(uri.contains("c=MusicOne"));
        assert!(!uri.contains("secret-pass"));
        assert!(!uri.contains("f=json"));
    }

    #[test]
    fn navidrome_requires_credentials() {
        let track = track(SourceKind::Navidrome, "song-1");
        assert!(
            resolve_track_uri(&track, "", "demo", Some("x"))
                .unwrap_err()
                .contains("设置页")
        );
        assert!(
            resolve_track_uri(&track, "http://nas:4533", "demo", None)
                .unwrap_err()
                .contains("密码")
        );
    }

    #[test]
    fn local_track_uses_existing_file_and_rejects_demo() {
        let demo = track(SourceKind::Local, "demo-0001");
        assert!(
            resolve_track_uri(&demo, "", "", None)
                .unwrap_err()
                .contains("预览歌曲")
        );

        let missing = track(SourceKind::Local, r"Z:\definitely-not-exist\song.flac");
        assert!(
            resolve_track_uri(&missing, "", "", None)
                .unwrap_err()
                .contains("不存在")
        );
    }

    #[test]
    fn custom_source_returns_clear_message() {
        let track = track(SourceKind::LxMusic, "lx-1");
        assert!(
            resolve_track_uri(&track, "", "", None)
                .unwrap_err()
                .contains("自定义音源")
        );
    }
}
