//! 播放内核抽象。
//!
//! Batch 1 只提供 `MockEngine` 驱动界面上的模拟进度和切歌；
//! Batch 3 会用 `MpvEngine`（libmpv 单控制线程 + 事件线程）实现同一个 trait，
//! UI 不直接触碰原始 mpv handle。

use crate::core::models::Track;

/// UI 读取的播放状态快照。
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerState {
    pub current_index: Option<usize>,
    pub playing: bool,
    pub position_secs: f64,
    pub duration_secs: f64,
    /// 音量百分比 0–100。
    pub volume: f64,
}

impl Default for PlayerState {
    fn default() -> Self {
        Self {
            current_index: None,
            playing: false,
            position_secs: 0.0,
            duration_secs: 0.0,
            volume: 65.0,
        }
    }
}

impl PlayerState {
    pub fn progress(&self) -> f32 {
        if self.duration_secs > 0.0 {
            (self.position_secs / self.duration_secs).clamp(0.0, 1.0) as f32
        } else {
            0.0
        }
    }
}

/// 播放内核接口（后续由 libmpv 实现）。
#[allow(dead_code)]
pub trait PlaybackEngine {
    /// 加载并开始播放队列中的某一首。
    fn load(&mut self, index: usize, duration_secs: f64);

    /// 播放 / 暂停切换。
    fn toggle(&mut self);

    fn pause(&mut self);

    fn play(&mut self);

    /// 相对跳转（秒），用于 ±10 秒快捷键等。
    fn seek_by(&mut self, delta_secs: f64);

    /// 设置音量百分比。
    fn set_volume(&mut self, volume_percent: f64);

    /// 推进时间；返回 true 表示当前曲目刚播放结束。
    fn tick(&mut self, delta_secs: f64) -> bool;

    fn state(&self) -> &PlayerState;
}

/// 界面壳阶段使用的模拟播放器：不加载 libmpv，只按真实时间推进进度。
#[allow(dead_code)]
pub struct MockEngine {
    state: PlayerState,
}

impl MockEngine {
    pub fn new(volume_percent: f64) -> Self {
        let state = PlayerState {
            volume: if volume_percent.is_finite() {
                volume_percent.clamp(0.0, 100.0)
            } else {
                65.0
            },
            ..Default::default()
        };
        Self { state }
    }
}

impl PlaybackEngine for MockEngine {
    fn load(&mut self, index: usize, duration_secs: f64) {
        self.state.current_index = Some(index);
        self.state.position_secs = 0.0;
        self.state.duration_secs = duration_secs.max(0.0);
        self.state.playing = true;
    }

    fn toggle(&mut self) {
        if self.state.current_index.is_some() {
            self.state.playing = !self.state.playing;
        }
    }

    fn pause(&mut self) {
        self.state.playing = false;
    }

    fn play(&mut self) {
        if self.state.current_index.is_some() {
            self.state.playing = true;
        }
    }

    fn seek_by(&mut self, delta_secs: f64) {
        if self.state.current_index.is_none() || !delta_secs.is_finite() {
            return;
        }
        self.state.position_secs =
            (self.state.position_secs + delta_secs).clamp(0.0, self.state.duration_secs);
    }

    fn set_volume(&mut self, volume_percent: f64) {
        if volume_percent.is_finite() {
            self.state.volume = volume_percent.clamp(0.0, 100.0);
        }
    }

    fn tick(&mut self, delta_secs: f64) -> bool {
        if !self.state.playing || self.state.current_index.is_none() || delta_secs <= 0.0 {
            return false;
        }
        if self.state.duration_secs <= 0.0 {
            return false;
        }
        self.state.position_secs += delta_secs;
        if self.state.position_secs >= self.state.duration_secs {
            self.state.position_secs = self.state.duration_secs;
            self.state.playing = false;
            return true;
        }
        false
    }

    fn state(&self) -> &PlayerState {
        &self.state
    }
}

/// 占位说明：Batch 3 使用的 libmpv 引擎会实现 `PlaybackEngine`。
/// 当前批次只保留依赖与 DLL，不在启动时初始化 libmpv，避免界面壳阶段引入音频副作用。
#[allow(dead_code)]
pub type MpvHandlePlaceholder = libmpv2::Mpv;

#[allow(dead_code)]
pub fn engine_track_hint(track: &Track) -> String {
    format!("{} - {}", track.artist, track.title)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_engine_plays_advances_and_finishes() {
        let mut engine = MockEngine::new(65.0);
        engine.load(3, 10.0);
        assert!(engine.state().playing);
        assert_eq!(engine.state().current_index, Some(3));

        assert!(!engine.tick(4.0));
        assert!((engine.state().position_secs - 4.0).abs() < f64::EPSILON);
        assert!((engine.state().progress() - 0.4).abs() < 1e-6);

        engine.toggle();
        assert!(!engine.state().playing);
        assert!(!engine.tick(4.0), "暂停时不应推进进度");

        engine.toggle();
        assert!(engine.tick(6.0), "到达曲目结尾应返回 true");
        assert_eq!(engine.state().position_secs, 10.0);
        assert!(!engine.state().playing);
    }

    #[test]
    fn mock_engine_seek_is_clamped() {
        let mut engine = MockEngine::new(120.0);
        engine.load(0, 30.0);
        engine.seek_by(-10.0);
        assert_eq!(engine.state().position_secs, 0.0);
        engine.seek_by(100.0);
        assert_eq!(engine.state().position_secs, 30.0);
        assert_eq!(engine.state().volume, 100.0);
    }
}
