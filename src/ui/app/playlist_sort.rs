//! 歌单字段排序的纯展示逻辑。
//!
//! 排序只影响当前客户端的显示/播放顺序，永远不改写服务端保存的自定义顺序。
//! 重复曲目保留原始条目身份；未缓存曲目统一放在末尾并保持相对顺序。

use std::collections::HashMap;

use crate::core::models::{Playlist, PlaylistSortMode, Track};

#[derive(Debug, Clone)]
pub(super) struct PlaylistDisplayEntry {
    /// 曲库中的全局下标；`None` 表示曲库暂未缓存该曲目。
    pub track_index: Option<usize>,
    /// 该条目在服务端歌单中的原始位置（从 0 开始），用于移除操作。
    pub server_index: usize,
    title_key: String,
    artist_key: String,
    album_key: String,
    disc_number: u32,
    track_number: u32,
}

impl PlaylistDisplayEntry {
    fn missing(server_index: usize) -> Self {
        Self {
            track_index: None,
            server_index,
            title_key: String::new(),
            artist_key: String::new(),
            album_key: String::new(),
            disc_number: 0,
            track_number: 0,
        }
    }

    fn from_track(track: &Track, track_index: usize, server_index: usize) -> Self {
        Self {
            track_index: Some(track_index),
            server_index,
            title_key: sort_key(&track.title),
            artist_key: sort_key(&track.artist),
            album_key: sort_key(&track.album),
            disc_number: track.disc_number.unwrap_or(0),
            track_number: track.track_number.unwrap_or(0),
        }
    }
}

fn sort_key(value: &str) -> String {
    value.trim().to_string()
}

/// 中文用户环境下按拼音和自然数字顺序比较字段。
///
/// Windows 的 `CompareStringEx` 在 `zh-CN` 规则下按拼音排列汉字，并可通过
/// `SORT_DIGITSASNUMBERS` 让 `2` 排在 `10` 前面；大小写不敏感。
/// 非 Windows 构建或系统调用失败时退回大小写不敏感比较做兜底。
fn compare_sort_text(a: &str, b: &str) -> std::cmp::Ordering {
    if a == b {
        return std::cmp::Ordering::Equal;
    }
    #[cfg(windows)]
    if let Some(ordering) = compare_sort_text_windows(a, b) {
        return ordering;
    }
    a.to_lowercase().cmp(&b.to_lowercase())
}

#[cfg(windows)]
fn compare_sort_text_windows(a: &str, b: &str) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering;
    use windows_sys::Win32::Globalization::{
        CSTR_EQUAL, CSTR_GREATER_THAN, CSTR_LESS_THAN, CompareStringEx, LINGUISTIC_IGNORECASE,
        SORT_DIGITSASNUMBERS,
    };

    const LOCALE_ZH_CN: [u16; 6] = [0x007A, 0x0068, 0x002D, 0x0043, 0x004E, 0];

    let a_wide: Vec<u16> = a.encode_utf16().chain(std::iter::once(0)).collect();
    let b_wide: Vec<u16> = b.encode_utf16().chain(std::iter::once(0)).collect();
    let a_len = a_wide.len().saturating_sub(1) as i32;
    let b_len = b_wide.len().saturating_sub(1) as i32;
    // SAFETY: 两个字符串都以 NUL 结尾且长度不含结尾 NUL；locale 常量以 NUL 结尾。
    let result = unsafe {
        CompareStringEx(
            LOCALE_ZH_CN.as_ptr(),
            LINGUISTIC_IGNORECASE | SORT_DIGITSASNUMBERS,
            a_wide.as_ptr(),
            a_len,
            b_wide.as_ptr(),
            b_len,
            std::ptr::null(),
            std::ptr::null(),
            0,
        )
    };
    match result {
        CSTR_LESS_THAN => Some(Ordering::Less),
        CSTR_EQUAL => Some(Ordering::Equal),
        CSTR_GREATER_THAN => Some(Ordering::Greater),
        _ => None,
    }
}

/// 按当前展示模式生成歌单条目顺序。
pub(super) fn build_playlist_display_entries(
    tracks: &[Track],
    playlist: &Playlist,
    mode: PlaylistSortMode,
) -> Vec<PlaylistDisplayEntry> {
    let lookup: HashMap<&str, usize> = tracks
        .iter()
        .enumerate()
        .map(|(index, track)| (track.id.as_str(), index))
        .collect();
    let mut entries = playlist
        .track_ids
        .iter()
        .enumerate()
        .map(|(server_index, track_id)| {
            lookup
                .get(track_id.as_str())
                .and_then(|&track_index| {
                    tracks
                        .get(track_index)
                        .map(|track| PlaylistDisplayEntry::from_track(track, track_index, server_index))
                })
                .unwrap_or_else(|| PlaylistDisplayEntry::missing(server_index))
        })
        .collect::<Vec<_>>();

    if mode == PlaylistSortMode::Manual {
        return entries;
    }

    entries.sort_by(|a, b| {
        // 曲库中未找到的条目一律排在有可播放歌曲的条目之后，并保持原相对顺序。
        match (a.track_index.is_some(), b.track_index.is_some()) {
            (true, false) => return std::cmp::Ordering::Less,
            (false, true) => return std::cmp::Ordering::Greater,
            (false, false) => return a.server_index.cmp(&b.server_index),
            _ => {}
        }
        let primary = match mode {
            PlaylistSortMode::Manual => std::cmp::Ordering::Equal,
            PlaylistSortMode::Title => compare_sort_text(&a.title_key, &b.title_key)
                .then_with(|| compare_sort_text(&a.artist_key, &b.artist_key))
                .then_with(|| compare_sort_text(&a.album_key, &b.album_key)),
            PlaylistSortMode::Artist => compare_sort_text(&a.artist_key, &b.artist_key)
                .then_with(|| compare_sort_text(&a.album_key, &b.album_key))
                .then_with(|| a.disc_number.cmp(&b.disc_number))
                .then_with(|| a.track_number.cmp(&b.track_number))
                .then_with(|| compare_sort_text(&a.title_key, &b.title_key)),
            PlaylistSortMode::Album => compare_sort_text(&a.album_key, &b.album_key)
                .then_with(|| a.disc_number.cmp(&b.disc_number))
                .then_with(|| a.track_number.cmp(&b.track_number))
                .then_with(|| compare_sort_text(&a.title_key, &b.title_key))
                .then_with(|| compare_sort_text(&a.artist_key, &b.artist_key)),
        };
        // 完全同键（含重复曲目）时按服务端原始位置稳定排列。
        primary.then_with(|| a.server_index.cmp(&b.server_index))
    });
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::models::SourceKind;

    fn track(id: &str, title: &str, artist: &str, album: &str, track_no: u32) -> Track {
        Track {
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            artist_id: None,
            album: album.into(),
            album_id: None,
            duration_secs: 180,
            track_number: Some(track_no),
            disc_number: Some(1),
            source: SourceKind::Navidrome,
            cover_art_id: None,
        }
    }

    fn playlist(ids: &[&str]) -> Playlist {
        Playlist {
            id: "pl".into(),
            name: "测试歌单".into(),
            song_count: ids.len() as u32,
            source: SourceKind::Navidrome,
            track_ids: ids.iter().map(|id| (*id).to_string()).collect(),
        }
    }

    fn ids_for(entries: &[PlaylistDisplayEntry]) -> Vec<(Option<usize>, usize)> {
        entries
            .iter()
            .map(|entry| (entry.track_index, entry.server_index))
            .collect()
    }

    #[test]
    fn manual_mode_keeps_server_order_and_server_indices() {
        let tracks = vec![
            track("a", "Zebra", "B Artist", "B Album", 2),
            track("b", "Apple", "A Artist", "A Album", 1),
        ];
        let pl = playlist(&["a", "b"]);
        let entries = build_playlist_display_entries(&tracks, &pl, PlaylistSortMode::Manual);
        assert_eq!(ids_for(&entries), vec![(Some(0), 0), (Some(1), 1)]);
    }

    #[test]
    fn title_artist_album_sort_are_case_insensitive_and_keep_server_index() {
        let tracks = vec![
            track("1", "zebra", "B", "Beta", 2),
            track("2", "Apple", "A", "Alpha", 1),
            track("3", "apple", "C", "Gamma", 1),
            track("4", "Banana", "A", "Alpha", 2),
        ];
        let pl = playlist(&["1", "2", "3", "4"]);

        let title = build_playlist_display_entries(&tracks, &pl, PlaylistSortMode::Title);
        assert_eq!(
            ids_for(&title),
            vec![(Some(1), 1), (Some(2), 2), (Some(3), 3), (Some(0), 0)]
        );

        let artist = build_playlist_display_entries(&tracks, &pl, PlaylistSortMode::Artist);
        assert_eq!(
            ids_for(&artist),
            vec![(Some(1), 1), (Some(3), 3), (Some(0), 0), (Some(2), 2)]
        );

        let album = build_playlist_display_entries(&tracks, &pl, PlaylistSortMode::Album);
        assert_eq!(
            ids_for(&album),
            vec![(Some(1), 1), (Some(3), 3), (Some(0), 0), (Some(2), 2)]
        );
    }

    #[test]
    fn missing_tracks_go_last_and_duplicates_keep_order() {
        let tracks = vec![
            track("b", "Beta", "A", "Alpha", 1),
            track("a", "Alpha", "A", "Alpha", 2),
        ];
        let pl = playlist(&["missing-1", "b", "a", "b", "missing-2"]);
        let entries = build_playlist_display_entries(&tracks, &pl, PlaylistSortMode::Title);
        assert_eq!(
            ids_for(&entries),
            vec![
                (Some(1), 2),
                (Some(0), 1),
                (Some(0), 3),
                (None, 0),
                (None, 4),
            ]
        );
        // 排序视图不修改原始歌单顺序。
        assert_eq!(pl.track_ids, vec!["missing-1", "b", "a", "b", "missing-2"]);
    }

    #[test]
    fn chinese_title_sort_uses_pinyin_order() {
        let tracks = vec![
            track("1", "偏爱", "心歌", "华语专辑", 1),
            track("2", "此生不换", "心歌", "华语专辑", 2),
            track("3", "多远都要在一起", "心歌", "华语专辑", 3),
        ];
        let pl = playlist(&["1", "2", "3"]);

        let entries = build_playlist_display_entries(&tracks, &pl, PlaylistSortMode::Title);
        // ci < duo < pian
        assert_eq!(
            ids_for(&entries),
            vec![(Some(1), 1), (Some(2), 2), (Some(0), 0)]
        );
    }

    #[test]
    fn chinese_artist_and_album_sort_use_pinyin_order() {
        let tracks = vec![
            track("1", "稻香", "周杰伦", "叶惠美", 1),
            track("2", "江南", "林俊杰", "七里香", 2),
            track("3", "十年", "陈奕迅", "稻香", 3),
        ];
        let pl = playlist(&["1", "2", "3"]);

        let artist = build_playlist_display_entries(&tracks, &pl, PlaylistSortMode::Artist);
        // chen < lin < zhou
        assert_eq!(
            ids_for(&artist),
            vec![(Some(2), 2), (Some(1), 1), (Some(0), 0)]
        );

        let album = build_playlist_display_entries(&tracks, &pl, PlaylistSortMode::Album);
        // dao < qi < ye
        assert_eq!(
            ids_for(&album),
            vec![(Some(2), 2), (Some(1), 1), (Some(0), 0)]
        );
    }

    #[test]
    fn natural_number_order_sorts_2_before_10() {
        let tracks = vec![
            track("1", "Song 10", "A", "A", 1),
            track("2", "Song 2", "A", "A", 2),
            track("3", "Song 1", "A", "A", 3),
            track("4", "第10章", "B", "B", 4),
            track("5", "第2章", "B", "B", 5),
        ];
        let pl = playlist(&["1", "2", "3", "4", "5"]);

        let entries = build_playlist_display_entries(&tracks, &pl, PlaylistSortMode::Title);
        assert_eq!(
            ids_for(&entries),
            vec![
                (Some(2), 2),
                (Some(1), 1),
                (Some(0), 0),
                (Some(4), 4),
                (Some(3), 3),
            ]
        );
    }

    #[test]
    fn empty_and_whitespace_fields_do_not_break_collation() {
        let tracks = vec![
            track("1", "  ", "B", "", 1),
            track("2", "Alpha", "", "A", 2),
        ];
        let pl = playlist(&["1", "2"]);
        let entries = build_playlist_display_entries(&tracks, &pl, PlaylistSortMode::Title);
        assert_eq!(ids_for(&entries), vec![(Some(0), 0), (Some(1), 1)]);
    }
}
