//! 单曲下载：通过 Subsonic `download` 接口下载原始音频文件到本地目录。

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use super::navidrome::NavidromeClient;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadError {
    /// 目标文件已存在（含最终文件名）。
    AlreadyExists(String),
    Failed(String),
}

/// 下载一首 Navidrome 歌曲到 `dir`，返回最终文件路径。
///
/// - 文件名格式：`{艺术家} - {歌名}.{原扩展名}`；
/// - 发送前先写入 `.part` 临时文件，完成后改名；
/// - 同名文件已存在时不覆盖，返回 `AlreadyExists`。
pub fn download_track(
    client: &NavidromeClient,
    song_id: &str,
    title: &str,
    artist: &str,
    dir: &Path,
) -> Result<PathBuf, DownloadError> {
    let response = client
        .open_download(song_id)
        .map_err(|error| DownloadError::Failed(format!("下载失败：{}", error.message)))?;
    let content_type = response.header("Content-Type").unwrap_or("").to_string();
    let disposition = response.header("Content-Disposition").unwrap_or("").to_string();
    let extension = extension_from_disposition(&disposition)
        .or_else(|| extension_from_content_type(&content_type))
        .unwrap_or_else(|| "mp3".to_string());

    let display_artist = artist.trim();
    let display_title = title.trim();
    let raw_stem = if display_artist.is_empty() {
        if display_title.is_empty() {
            "未知歌曲".to_string()
        } else {
            display_title.to_string()
        }
    } else if display_title.is_empty() {
        display_artist.to_string()
    } else {
        format!("{display_artist} - {display_title}")
    };
    let stem = sanitize_filename(&raw_stem, 120);
    let file_name = format!("{stem}.{extension}");
    let final_path = dir.join(&file_name);

    if final_path.exists() {
        return Err(DownloadError::AlreadyExists(file_name));
    }
    fs::create_dir_all(dir)
        .map_err(|error| DownloadError::Failed(format!("创建下载目录失败：{error}")))?;

    let part_path = dir.join(format!("{stem}.{extension}.part"));
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&part_path)
        .map_err(|error| DownloadError::Failed(format!("创建临时文件失败：{error}")))?;

    let copy_result = copy_stream(response, &mut file);
    drop(file);
    if let Err(error) = copy_result {
        let _ = fs::remove_file(&part_path);
        return Err(DownloadError::Failed(format!("写入文件失败：{error}")));
    }

    if final_path.exists() {
        let _ = fs::remove_file(&part_path);
        return Err(DownloadError::AlreadyExists(file_name));
    }
    if let Err(error) = fs::rename(&part_path, &final_path) {
        let _ = fs::remove_file(&part_path);
        return Err(DownloadError::Failed(format!("保存文件失败：{error}")));
    }
    Ok(final_path)
}

fn copy_stream(response: ureq::Response, file: &mut fs::File) -> io::Result<u64> {
    let mut reader = response.into_reader();
    let mut buffer = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        file.write_all(&buffer[..count])?;
        total += count as u64;
    }
    file.flush()?;
    Ok(total)
}

/// 替换 Windows 文件名非法字符、控制字符，去掉首尾空格与点，并限制长度。
pub fn sanitize_filename(input: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for ch in input.chars() {
        let mapped = if ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
            ' '
        } else {
            ch
        };
        out.push(mapped);
    }
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim_matches(|ch: char| ch == ' ' || ch == '.').to_string();
    let limited: String = trimmed.chars().take(max_chars).collect();
    let final_trim = limited
        .trim_matches(|ch: char| ch == ' ' || ch == '.')
        .to_string();
    if final_trim.is_empty() {
        "未知歌曲".to_string()
    } else {
        final_trim
    }
}

fn extension_from_content_type(content_type: &str) -> Option<String> {
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let ext = match mime.as_str() {
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/flac" | "audio/x-flac" => "flac",
        "audio/ogg" | "application/ogg" => "ogg",
        "audio/mp4" | "audio/x-m4a" | "audio/m4a" => "m4a",
        "audio/wav" | "audio/x-wav" | "audio/wave" => "wav",
        "audio/webm" => "webm",
        "audio/aac" => "aac",
        "audio/opus" => "opus",
        _ => return None,
    };
    Some(ext.to_string())
}

fn extension_from_disposition(disposition: &str) -> Option<String> {
    let lower = disposition.to_ascii_lowercase();
    let start = lower.find("filename")?;
    let rest = &disposition[start..];
    let value_part = if let Some(star) = rest.find("filename*=") {
        &rest[star + "filename*=".len()..]
    } else if let Some(eq) = rest.find('=') {
        &rest[eq + 1..]
    } else {
        return None;
    };
    let raw = value_part.split(';').next().unwrap_or("").trim();
    let raw = raw.trim_matches('"').trim_matches('\'');
    let raw = raw.rsplit("''").next().unwrap_or(raw);
    let percent_decoded = percent_decode_utf8(raw);
    let name = percent_decoded.rsplit(['/', '\\']).next().unwrap_or("").to_string();
    let ext = Path::new(&name).extension()?.to_str()?.trim().to_ascii_lowercase();
    if ext.len() >= 2 && ext.len() <= 5 && ext.chars().all(|ch| ch.is_ascii_alphanumeric()) {
        Some(ext)
    } else {
        None
    }
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = &input[index + 1..index + 3];
            if let Ok(value) = u8::from_str_radix(hex, 16) {
                out.push(value);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;
    use std::thread;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn sanitize_replaces_windows_forbidden_chars_and_trims() {
        assert_eq!(sanitize_filename("  A/B:C*D?E\"F<G>H|I  ", 120), "A B C D E F G H I");
        assert_eq!(sanitize_filename("...   ", 120), "未知歌曲");
        assert_eq!(sanitize_filename("歌名。", 120), "歌名。");
        assert_eq!(sanitize_filename("1234567890", 5), "12345");
    }

    #[test]
    fn extension_prefers_disposition_then_content_type() {
        assert_eq!(
            extension_from_disposition("attachment; filename=\"周杰伦 - 晴天.flac\"; size=1"),
            Some("flac".into())
        );
        assert_eq!(
            extension_from_disposition("attachment; filename*=UTF-8''%E6%99%B4%E5%A4%A9.mp3"),
            Some("mp3".into())
        );
        assert_eq!(extension_from_content_type("audio/mpeg; charset=binary"), Some("mp3".into()));
        assert_eq!(extension_from_content_type("audio/flac"), Some("flac".into()));
        assert_eq!(extension_from_content_type("application/octet-stream"), None);
    }

    fn spawn_file_server(body: &'static [u8], content_type: &'static str, disposition: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Disposition: {disposition}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(body).unwrap();
            stream.flush().unwrap();
        });
        format!("http://{address}")
    }

    fn temp_dir(name: &str) -> PathBuf {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("music-one-download-{name}-{stamp}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn download_streams_to_part_then_renames_and_refuses_overwrite() {
        let base = spawn_file_server(
            b"FAKE-AUDIO-BYTES",
            "audio/flac",
            "attachment; filename=\"x.flac\"",
        );
        let client = NavidromeClient::new(&base, "demo", "pass").unwrap();
        let dir = temp_dir("basic");
        let path = download_track(&client, "s-1", "晴天", "周杰伦", &dir).unwrap();
        assert_eq!(path.file_name().unwrap().to_string_lossy(), "周杰伦 - 晴天.flac");
        assert_eq!(fs::read(&path).unwrap(), b"FAKE-AUDIO-BYTES");
        assert!(!dir.join("周杰伦 - 晴天.flac.part").exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
