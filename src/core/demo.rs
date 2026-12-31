//! Batch 1 界面预览用的模拟曲库。Batch 2 接入真实数据后删除。

use crate::core::models::{SourceKind, Track};

const SEEDS: &[(&str, &str, &str, u32)] = &[
    ("夜曲", "周杰伦", "十一月的萧邦", 226),
    ("晴天", "周杰伦", "叶惠美", 269),
    ("富士山下", "陈奕迅", "What's Going On...?", 258),
    ("十年", "陈奕迅", "黑白灰", 205),
    ("遇见", "孙燕姿", "The Moment", 210),
    ("光年之外", "邓紫棋", "光年之外", 235),
    ("可惜没如果", "林俊杰", "新地球", 298),
    ("突然好想你", "五月天", "后青春期的诗", 263),
    ("红豆", "王菲", "唱游", 258),
    ("演员", "薛之谦", "绅士", 261),
    ("消愁", "毛不易", "平凡的一天", 288),
    ("隐形的翅膀", "张韶涵", "潘朵拉", 224),
    ("爱很简单", "陶喆", "黑色柳丁", 275),
    ("勇气", "梁静茹", "勇气", 239),
    ("平凡之路", "朴树", "猎户星座", 305),
    ("成都", "赵雷", "无法长大", 328),
    ("泡沫", "邓紫棋", "Xposed", 258),
    ("稻香", "周杰伦", "魔杰座", 223),
    ("七里香", "周杰伦", "七里香", 299),
    ("浮夸", "陈奕迅", "U87", 281),
    ("匆匆那年", "王菲", "匆匆那年", 250),
    ("夜空中最亮的星", "逃跑计划", "世界", 252),
    ("追光者", "岑宁儿", "夏至未至", 236),
    ("体面", "于文文", "前任3：再见前任", 234),
    ("凉凉", "张碧晨 / 杨宗纬", "三生三世十里桃花", 269),
    ("大鱼", "周深", "大鱼海棠", 245),
    ("慢慢喜欢你", "莫文蔚", "我们在中场相遇", 248),
    ("后来", "刘若英", "我等你", 341),
    ("一生所爱", "卢冠廷", "大话西游", 265),
    ("光辉岁月", "Beyond", "命运派对", 297),
    ("海阔天空", "Beyond", "乐与怒", 326),
    ("童话", "光良", "童话", 245),
];

const EDITIONS: &[&str] = &["", "（Live）", "（伴奏）", "（重制版）"];

pub const DEMO_TRACK_COUNT: usize = 128;

/// 生成 128 首模拟歌曲，覆盖多个导航页的数据量级并支持列表滚动验证。
pub fn demo_tracks() -> Vec<Track> {
    let mut tracks = Vec::with_capacity(DEMO_TRACK_COUNT);
    for index in 0..DEMO_TRACK_COUNT {
        let (title, artist, album, duration) = SEEDS[index % SEEDS.len()];
        let edition = EDITIONS[(index / SEEDS.len()) % EDITIONS.len()];
        tracks.push(Track {
            id: format!("demo-{:04}", index + 1),
            title: format!("{title}{edition}"),
            artist: artist.to_string(),
            artist_id: None,
            album: album.to_string(),
            album_id: None,
            duration_secs: duration,
            track_number: Some((index % 12 + 1) as u32),
            disc_number: None,
            source: SourceKind::Local,
            cover_art_id: None,
        });
    }
    tracks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_tracks_have_unique_ids_and_valid_durations() {
        let tracks = demo_tracks();
        assert_eq!(tracks.len(), DEMO_TRACK_COUNT);
        let mut ids: Vec<_> = tracks.iter().map(|track| track.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), DEMO_TRACK_COUNT);
        assert!(tracks.iter().all(|track| track.duration_secs > 0));
    }
}
