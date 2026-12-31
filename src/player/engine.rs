//! 播放内核抽象。
//!
//! `PlaybackEngine` 隔离 UI 和具体解码内核：正式运行时使用 `MpvEngine`（libmpv），
//! `MockEngine` 只用于单元测试与无音频环境下的界面逻辑验证，`UnavailableEngine`
//! 在 libmpv 初始化失败时兜底并向界面暴露错误原因。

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
    /// 最近一次播放错误（加载音频流失败、解码失败等），成功切换曲目后清空。
    pub error: Option<String>,
}

impl Default for PlayerState {
    fn default() -> Self {
        Self {
            current_index: None,
            playing: false,
            position_secs: 0.0,
            duration_secs: 0.0,
            volume: 65.0,
            error: None,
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

/// 播放内核接口（由 libmpv 实现，UI 不直接触碰 mpv handle）。
#[allow(dead_code)]
pub trait PlaybackEngine {
    /// 加载并开始播放队列中的某一首；`uri` 为带认证的 stream URL 或本地文件路径。
    fn load(&mut self, index: usize, uri: &str, duration_secs: f64);

    /// 加载某一首并定位到 `position_secs`，保持暂停（用于启动恢复上次播放进度）。
    fn load_paused(&mut self, index: usize, uri: &str, duration_secs: f64, position_secs: f64);

    /// 停止当前播放并回到未播放状态。
    fn stop(&mut self);

    /// 播放 / 暂停切换。
    fn toggle(&mut self);

    fn pause(&mut self);

    fn play(&mut self);

    /// 相对跳转（秒）。
    fn seek_by(&mut self, delta_secs: f64);

    /// 绝对跳转到指定秒数（进度条点击）。
    fn seek_to(&mut self, position_secs: f64);

    /// 设置音量百分比。
    fn set_volume(&mut self, volume_percent: f64);

    /// 推进并同步内核状态；返回 true 表示当前曲目刚自然播放结束（EOF）。
    fn tick(&mut self, delta_secs: f64) -> bool;

    fn state(&self) -> &PlayerState;
}

/// 单元测试与界面壳阶段使用的模拟播放器：不加载 libmpv，只按真实时间推进进度。
#[allow(dead_code)]
pub struct MockEngine {
    state: PlayerState,
}

#[allow(dead_code)]
impl MockEngine {
    pub fn new(volume_percent: f64) -> Self {
        let state = PlayerState {
            volume: normalize_volume(volume_percent),
            ..Default::default()
        };
        Self { state }
    }
}

impl PlaybackEngine for MockEngine {
    fn load(&mut self, index: usize, _uri: &str, duration_secs: f64) {
        self.state.current_index = Some(index);
        self.state.position_secs = 0.0;
        self.state.duration_secs = duration_secs.max(0.0);
        self.state.playing = true;
        self.state.error = None;
    }

    fn load_paused(&mut self, index: usize, _uri: &str, duration_secs: f64, position_secs: f64) {
        self.state.current_index = Some(index);
        self.state.duration_secs = duration_secs.max(0.0);
        self.state.position_secs = if position_secs.is_finite() {
            position_secs.clamp(0.0, self.state.duration_secs.max(0.0))
        } else {
            0.0
        };
        self.state.playing = false;
        self.state.error = None;
    }

    fn stop(&mut self) {
        self.state.current_index = None;
        self.state.playing = false;
        self.state.position_secs = 0.0;
        self.state.duration_secs = 0.0;
        self.state.error = None;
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
        let target = self.state.position_secs + delta_secs;
        self.seek_to(target);
    }

    fn seek_to(&mut self, position_secs: f64) {
        if self.state.current_index.is_none() || !position_secs.is_finite() {
            return;
        }
        self.state.position_secs = position_secs.clamp(0.0, self.state.duration_secs);
    }

    fn set_volume(&mut self, volume_percent: f64) {
        self.state.volume = normalize_volume(volume_percent);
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

/// libmpv 初始化失败时的兜底内核：接受所有调用但不播放，并把错误显示到播放条。
pub struct UnavailableEngine {
    state: PlayerState,
    reason: String,
}

impl UnavailableEngine {
    pub fn new(volume_percent: f64, reason: String) -> Self {
        let state = PlayerState {
            volume: normalize_volume(volume_percent),
            error: Some(reason.clone()),
            ..Default::default()
        };
        Self { state, reason }
    }
}

impl PlaybackEngine for UnavailableEngine {
    fn load(&mut self, _index: usize, _uri: &str, _duration_secs: f64) {
        self.state.error = Some(self.reason.clone());
    }

    fn load_paused(&mut self, _index: usize, _uri: &str, _duration_secs: f64, _position_secs: f64) {
        self.state.error = Some(self.reason.clone());
    }

    fn stop(&mut self) {
        self.state.current_index = None;
        self.state.playing = false;
        self.state.position_secs = 0.0;
        self.state.duration_secs = 0.0;
        self.state.error = Some(self.reason.clone());
    }

    fn toggle(&mut self) {}

    fn pause(&mut self) {}

    fn play(&mut self) {}

    fn seek_by(&mut self, _delta_secs: f64) {}

    fn seek_to(&mut self, _position_secs: f64) {}

    fn set_volume(&mut self, volume_percent: f64) {
        self.state.volume = normalize_volume(volume_percent);
    }

    fn tick(&mut self, _delta_secs: f64) -> bool {
        false
    }

    fn state(&self) -> &PlayerState {
        &self.state
    }
}

fn normalize_volume(volume_percent: f64) -> f64 {
    if volume_percent.is_finite() {
        volume_percent.clamp(0.0, 100.0)
    } else {
        65.0
    }
}

/// 给日志/界面使用的曲目提示。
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
        engine.load(3, "mock://track", 10.0);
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
    fn mock_engine_seek_is_clamped_and_absolute() {
        let mut engine = MockEngine::new(120.0);
        engine.load(0, "mock://track", 30.0);
        engine.seek_by(-10.0);
        assert_eq!(engine.state().position_secs, 0.0);
        engine.seek_by(100.0);
        assert_eq!(engine.state().position_secs, 30.0);
        engine.seek_to(12.5);
        assert_eq!(engine.state().position_secs, 12.5);
        assert_eq!(engine.state().volume, 100.0);
    }

    #[test]
    fn mock_engine_load_paused_restores_position_without_playing() {
        let mut engine = MockEngine::new(65.0);
        engine.load_paused(4, "mock://track", 180.0, 42.5);
        let state = engine.state();
        assert_eq!(state.current_index, Some(4));
        assert_eq!(state.position_secs, 42.5);
        assert_eq!(state.duration_secs, 180.0);
        assert!(!state.playing);
        assert!(!engine.tick(3.0), "恢复为暂停时不应自动推进进度");
        assert_eq!(engine.state().position_secs, 42.5);

        engine.load_paused(4, "mock://track", 180.0, 999.0);
        assert_eq!(engine.state().position_secs, 180.0, "超出时长应夹到曲尾");
    }

    #[test]
    fn mock_engine_stop_resets_state() {
        let mut engine = MockEngine::new(65.0);
        engine.load(2, "mock://track", 60.0);
        engine.tick(5.0);
        engine.stop();
        let state = engine.state();
        assert_eq!(state.current_index, None);
        assert!(!state.playing);
        assert_eq!(state.position_secs, 0.0);
        assert_eq!(state.duration_secs, 0.0);
        assert_eq!(state.volume, 65.0);
    }

    #[test]
    fn unavailable_engine_exposes_reason() {
        let mut engine = UnavailableEngine::new(65.0, "libmpv 初始化失败".into());
        engine.load(0, "http://example.test/stream", 10.0);
        assert_eq!(
            engine.state().error.as_deref(),
            Some("libmpv 初始化失败")
        );
        assert!(!engine.state().playing);
        assert!(!engine.tick(1.0));
    }
}
