//! 歌词解析与 LRC 序列化（Batch 5）。
//!
//! 支持标准 LRC 时间标签 `[mm:ss.xx]`（含多时间标签、`[offset:ms]`），以及
//! 无时间标签的纯文本歌词；供 Navidrome 歌词接口和本地 `.lrc` 文件共用。

use std::fmt::Write;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricLine {
    /// 行开始时间（毫秒）；纯文本歌词为 None。
    pub start_ms: Option<u64>,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lyrics {
    pub lines: Vec<LyricLine>,
    pub synced: bool,
}

impl Lyrics {
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// 解析 LRC 或纯文本歌词；空内容返回 None。
    pub fn parse_lrc(input: &str) -> Option<Self> {
        let input = input.trim_start_matches('\u{feff}');
        let mut offset_ms: i64 = 0;
        let mut timed: Vec<(u64, String)> = Vec::new();
        let mut plain: Vec<String> = Vec::new();

        for raw_line in input.lines() {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            // 元数据标签 [ar:xxx] / [ti:xxx] / [offset:xxx]
            let mut rest = line;
            let mut timestamps: Vec<u64> = Vec::new();
            while let Some(after_open) = rest.strip_prefix('[') {
                let Some(close) = after_open.find(']') else {
                    break;
                };
                let tag = &after_open[..close];
                rest = after_open[close + 1..].trim_start();
                if let Some(value) = tag.strip_prefix("offset:") {
                    if let Ok(parsed) = value.trim().parse::<i64>() {
                        offset_ms = parsed;
                    }
                    continue;
                }
                if let Some(ms) = parse_timestamp(tag) {
                    timestamps.push(ms);
                }
                // 其他元数据标签（ar/ti/al/by）直接忽略。
            }
            let text = rest.trim().to_string();
            if timestamps.is_empty() {
                if !text.is_empty() {
                    plain.push(text);
                }
                continue;
            }
            for ms in timestamps {
                let adjusted = (ms as i64 + offset_ms).max(0) as u64;
                timed.push((adjusted, text.clone()));
            }
        }

        if !timed.is_empty() {
            timed.sort_by_key(|(ms, _)| *ms);
            let lines = timed
                .into_iter()
                .filter(|(_, text)| !text.is_empty())
                .map(|(ms, text)| LyricLine {
                    start_ms: Some(ms),
                    text,
                })
                .collect::<Vec<_>>();
            if lines.is_empty() {
                return None;
            }
            return Some(Self {
                lines,
                synced: true,
            });
        }

        if plain.is_empty() {
            return None;
        }
        Some(Self {
            lines: plain
                .into_iter()
                .map(|text| LyricLine {
                    start_ms: None,
                    text,
                })
                .collect(),
            synced: false,
        })
    }

    /// 给定播放位置（毫秒），返回当前高亮行下标（二分查找最后一个已开始的歌词行）。
    pub fn current_line(&self, position_ms: u64) -> Option<usize> {
        if !self.synced {
            return None;
        }
        let mut result = None;
        let mut lo = 0usize;
        let mut hi = self.lines.len();
        while lo < hi {
            let mid = (lo + hi) / 2;
            match self.lines[mid].start_ms {
                Some(start) if start <= position_ms => {
                    result = Some(mid);
                    lo = mid + 1;
                }
                _ => hi = mid,
            }
        }
        result
    }

    /// 序列化为标准 LRC 文本（用于本地缓存）。
    pub fn to_lrc(&self) -> String {
        let mut out = String::new();
        for line in &self.lines {
            if let Some(ms) = line.start_ms {
                let minutes = ms / 60_000;
                let seconds = (ms % 60_000) / 1000;
                let centis = (ms % 1000) / 10;
                let _ = writeln!(out, "[{minutes:02}:{seconds:02}.{centis:02}]{}", line.text);
            } else {
                let _ = writeln!(out, "{}", line.text);
            }
        }
        out
    }
}

fn parse_timestamp(tag: &str) -> Option<u64> {
    let (minutes_part, rest) = tag.split_once(':')?;
    let minutes: u64 = minutes_part.trim().parse().ok()?;
    let (seconds_part, fraction_part) = match rest.split_once('.') {
        Some((sec, frac)) => (sec, Some(frac)),
        None => (rest, None),
    };
    let seconds: u64 = seconds_part.trim().parse().ok()?;
    if seconds >= 60 && fraction_part.is_some() {
        // 允许略宽格式，但正常 LRC 秒数应小于 60。
    }
    let fraction_ms = match fraction_part {
        Some(frac) => {
            let digits: String = frac.chars().filter(|c| c.is_ascii_digit()).collect();
            if digits.is_empty() {
                0
            } else {
                let scale = 10u64.pow(3u32.saturating_sub(digits.len() as u32));
                let value: u64 = digits
                    .chars()
                    .take(3)
                    .collect::<String>()
                    .parse()
                    .unwrap_or(0);
                if digits.len() < 3 { value * scale } else { value }
            }
        }
        None => 0,
    };
    Some(minutes * 60_000 + seconds * 1000 + fraction_ms)
}

/// 本地歌词缓存键：先对歌曲 ID 做简单哈希，避免文件名出现非法字符。
pub fn cache_key(song_id: &str) -> String {
    crate::core::navidrome::md5_hex(&format!("lyrics:{song_id}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_synced_lrc_with_metadata_and_offset() {
        let lrc = "[ar:周杰伦]\n[ti:测试]\n[offset:500]\n[00:12.34]第一句\n[00:20.00][01:00.5]重复句\n[00:30]第三句\n";
        let lyrics = Lyrics::parse_lrc(lrc).unwrap();
        assert!(lyrics.synced);
        assert_eq!(lyrics.lines.len(), 4);
        assert_eq!(lyrics.lines[0].text, "第一句");
        assert_eq!(lyrics.lines[0].start_ms, Some(12_840));
        assert_eq!(lyrics.lines[1].start_ms, Some(20_500));
        assert_eq!(lyrics.lines[2].start_ms, Some(30_500));
        assert_eq!(lyrics.lines[3].start_ms, Some(61_000));
        assert_eq!(lyrics.lines[3].text, "重复句");
    }

    #[test]
    fn parses_plain_text_and_current_line() {
        let plain = "第一行\n\n第二行\n";
        let lyrics = Lyrics::parse_lrc(plain).unwrap();
        assert!(!lyrics.synced);
        assert_eq!(lyrics.lines.len(), 2);
        assert_eq!(lyrics.current_line(100_000), None);

        let timed = Lyrics::parse_lrc("[00:01.00]a\n[00:05.00]b\n[00:09.50]c\n").unwrap();
        assert_eq!(timed.current_line(0), None);
        assert_eq!(timed.current_line(1_000), Some(0));
        assert_eq!(timed.current_line(5_000), Some(1));
        assert_eq!(timed.current_line(9_000), Some(1));
        assert_eq!(timed.current_line(12_000), Some(2));
    }

    #[test]
    fn lrc_roundtrip_and_empty_input() {
        assert!(Lyrics::parse_lrc("   \n\n").is_none());
        let lyrics = Lyrics::parse_lrc("[00:01.20]第一句\n[01:02.03]第二句\n").unwrap();
        let text = lyrics.to_lrc();
        let parsed = Lyrics::parse_lrc(&text).unwrap();
        assert_eq!(parsed, lyrics);
        assert_eq!(text, "[00:01.20]第一句\n[01:02.03]第二句\n");
    }
}
