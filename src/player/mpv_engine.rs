//! 基于 libmpv 的真实播放内核。
//!
//! 线程模型：所有 mpv 调用（创建、loadfile、pause、seek、volume、事件读取）都收拢在
//! 唯一的 `mpv-player` 线程里；UI 线程只通过 `mpsc` 发送命令，并读取一个轻量共享快照。
//! 这样不存在多线程同时操作原始 mpv handle 的问题，也不在 UI 线程做阻塞等待。

use std::{
    sync::{
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
        Arc, Mutex, MutexGuard,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use libmpv2::{
    events::{Event, PropertyData},
    mpv_end_file_reason, Format, Mpv,
};

use super::engine::{PlaybackEngine, PlayerState};

const COMMAND_POLL_INTERVAL: Duration = Duration::from_millis(25);
/// 切歌后的短时间内忽略上一次加载可能残留的 EOF 事件，避免误触发自动下一首。
const EOF_IGNORE_AFTER_LOAD: Duration = Duration::from_millis(600);

#[derive(Debug, Default)]
struct EngineShared {
    position_secs: f64,
    duration_secs: f64,
    paused: bool,
    idle_active: bool,
    eof_reached: bool,
    volume: f64,
    /// 每次自然播放结束（EOF）递增，UI tick 发现变化后自动切下一首。
    eof_seq: u64,
    /// 错误序号与最近错误文本。
    error_seq: u64,
    error: Option<String>,
    /// `Load` 命令处理完成后写回对应 load_id，避免 UI 在命令到达前同步到旧状态。
    load_ack_id: u64,
}

enum EngineCommand {
    Load {
        load_id: u64,
        uri: String,
        start_secs: f64,
        paused: bool,
    },
    Stop,
    SetPaused(bool),
    SeekAbsolute(f64),
    SeekRelative(f64),
    SetVolume(f64),
    Shutdown,
}

/// libmpv 播放器。`new` 在后台线程完成 mpv 初始化，失败时返回中文原因。
pub struct MpvEngine {
    cmd_tx: Sender<EngineCommand>,
    thread: Option<JoinHandle<()>>,
    shared: Arc<Mutex<EngineShared>>,
    state: PlayerState,
    load_id: u64,
    seen_eof_seq: u64,
    seen_error_seq: u64,
    ignore_eof_until: Instant,
}

impl MpvEngine {
    pub fn new(volume_percent: f64) -> Result<Self, String> {
        let initial_volume = if volume_percent.is_finite() {
            volume_percent.clamp(0.0, 100.0)
        } else {
            65.0
        };
        let shared = Arc::new(Mutex::new(EngineShared {
            volume: initial_volume,
            paused: true,
            idle_active: true,
            ..Default::default()
        }));
        let shared_for_thread = Arc::clone(&shared);
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (init_tx, init_rx) = mpsc::channel::<Result<(), String>>();

        let thread = thread::Builder::new()
            .name("mpv-player".into())
            .spawn(move || {
                run_player_thread(cmd_rx, shared_for_thread, initial_volume, init_tx);
            })
            .map_err(|error| format!("启动播放线程失败：{error}"))?;

        match init_rx.recv_timeout(Duration::from_secs(15)) {
            Ok(Ok(())) => {}
            Ok(Err(message)) => {
                let _ = thread.join();
                return Err(message);
            }
            Err(_) => {
                let _ = cmd_tx.send(EngineCommand::Shutdown);
                let _ = thread.join();
                return Err("libmpv 初始化超时".into());
            }
        }

        Ok(Self {
            cmd_tx,
            thread: Some(thread),
            shared,
            state: PlayerState {
                volume: initial_volume,
                ..Default::default()
            },
            load_id: 0,
            seen_eof_seq: 0,
            seen_error_seq: 0,
            ignore_eof_until: Instant::now(),
        })
    }

    fn send(&self, command: EngineCommand) {
        let _ = self.cmd_tx.send(command);
    }

    fn load_impl(
        &mut self,
        index: usize,
        uri: &str,
        duration_secs: f64,
        start_secs: f64,
        paused: bool,
    ) {
        self.load_id = self.load_id.wrapping_add(1);
        let load_id = self.load_id;
        {
            let shared = lock_shared(&self.shared);
            self.seen_eof_seq = shared.eof_seq;
            self.seen_error_seq = shared.error_seq;
        }
        self.ignore_eof_until = Instant::now() + EOF_IGNORE_AFTER_LOAD;
        let duration = duration_secs.max(0.0);
        let start = if start_secs.is_finite() {
            start_secs.clamp(0.0, duration.max(0.0))
        } else {
            0.0
        };
        self.state.current_index = Some(index);
        self.state.position_secs = start;
        self.state.duration_secs = duration;
        self.state.playing = !paused;
        self.state.error = None;
        self.send(EngineCommand::Load {
            load_id,
            uri: uri.to_string(),
            start_secs: start,
            paused,
        });
    }
}

impl PlaybackEngine for MpvEngine {
    fn load(&mut self, index: usize, uri: &str, duration_secs: f64) {
        self.load_impl(index, uri, duration_secs, 0.0, false);
    }

    fn load_paused(&mut self, index: usize, uri: &str, duration_secs: f64, position_secs: f64) {
        self.load_impl(index, uri, duration_secs, position_secs, true);
    }

    fn stop(&mut self) {
        self.send(EngineCommand::Stop);
        self.state.current_index = None;
        self.state.playing = false;
        self.state.position_secs = 0.0;
        self.state.duration_secs = 0.0;
        self.state.error = None;
    }

    fn toggle(&mut self) {
        if self.state.current_index.is_none() {
            return;
        }
        let target_paused = self.state.playing;
        self.state.playing = !target_paused;
        self.send(EngineCommand::SetPaused(target_paused));
    }

    fn pause(&mut self) {
        if self.state.current_index.is_some() {
            self.state.playing = false;
            self.send(EngineCommand::SetPaused(true));
        }
    }

    fn play(&mut self) {
        if self.state.current_index.is_some() {
            self.state.playing = true;
            self.send(EngineCommand::SetPaused(false));
        }
    }

    fn seek_by(&mut self, delta_secs: f64) {
        if self.state.current_index.is_none() || !delta_secs.is_finite() {
            return;
        }
        let target = (self.state.position_secs + delta_secs)
            .clamp(0.0, self.state.duration_secs.max(0.0));
        self.state.position_secs = target;
        self.send(EngineCommand::SeekRelative(delta_secs));
    }

    fn seek_to(&mut self, position_secs: f64) {
        if self.state.current_index.is_none() || !position_secs.is_finite() {
            return;
        }
        let target = position_secs.clamp(0.0, self.state.duration_secs.max(0.0));
        self.state.position_secs = target;
        self.send(EngineCommand::SeekAbsolute(target));
    }

    fn set_volume(&mut self, volume_percent: f64) {
        let volume = if volume_percent.is_finite() {
            volume_percent.clamp(0.0, 100.0)
        } else {
            self.state.volume
        };
        self.state.volume = volume;
        self.send(EngineCommand::SetVolume(volume));
    }

    fn tick(&mut self, _delta_secs: f64) -> bool {
        let mut ended = false;
        {
            let shared = lock_shared(&self.shared);
            let acked = shared.load_ack_id == self.load_id;
            if acked {
                self.state.volume = shared.volume;
            }
            if acked && self.state.current_index.is_some() {
                self.state.position_secs = shared.position_secs.max(0.0);
                if shared.duration_secs > 0.0 {
                    self.state.duration_secs = shared.duration_secs;
                }
                self.state.playing = !shared.paused;

                if shared.error_seq != self.seen_error_seq {
                    self.seen_error_seq = shared.error_seq;
                    if let Some(error) = shared.error.clone() {
                        self.state.error = Some(error);
                        self.state.playing = false;
                    }
                }

                if shared.eof_seq != self.seen_eof_seq {
                    self.seen_eof_seq = shared.eof_seq;
                    if Instant::now() >= self.ignore_eof_until {
                        self.state.playing = false;
                        ended = true;
                    }
                }
            }
        }
        ended
    }

    fn state(&self) -> &PlayerState {
        &self.state
    }
}

impl Drop for MpvEngine {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(EngineCommand::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn lock_shared(shared: &Arc<Mutex<EngineShared>>) -> MutexGuard<'_, EngineShared> {
    shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn run_player_thread(
    cmd_rx: Receiver<EngineCommand>,
    shared: Arc<Mutex<EngineShared>>,
    initial_volume: f64,
    init_tx: Sender<Result<(), String>>,
) {
    let mpv = match Mpv::with_initializer(|init| {
        let options: [(&str, &str); 8] = [
            ("vo", "null"),
            ("ao", "wasapi"),
            ("config", "no"),
            ("terminal", "no"),
            ("idle", "yes"),
            ("gapless-audio", "yes"),
            ("audio-display", "no"),
            ("keep-open", "no"),
        ];
        for (key, value) in options {
            init.set_option(key, value)?;
        }
        Ok(())
    }) {
        Ok(mpv) => mpv,
        Err(error) => {
            let _ = init_tx.send(Err(format!("libmpv 初始化失败：{error}")));
            return;
        }
    };

    if let Err(error) = mpv.set_property("volume", initial_volume) {
        let _ = init_tx.send(Err(format!("设置初始音量失败：{error}")));
        return;
    }

    let observed = [
        ("time-pos", Format::Double),
        ("duration", Format::Double),
        ("pause", Format::Flag),
        ("eof-reached", Format::Flag),
        ("idle-active", Format::Flag),
        ("volume", Format::Double),
    ];
    for (index, (name, format)) in observed.iter().enumerate() {
        if let Err(error) = mpv.observe_property(name, *format, index as u64 + 1) {
            let _ = init_tx.send(Err(format!("监听 mpv 属性 {name} 失败：{error}")));
            return;
        }
    }
    let _ = init_tx.send(Ok(()));

    loop {
        // 等命令（带超时，以便无命令时也能轮询 mpv 事件并刷新进度）。
        let mut commands = Vec::new();
        match cmd_rx.recv_timeout(COMMAND_POLL_INTERVAL) {
            Ok(command) => commands.push(command),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        while let Ok(command) = cmd_rx.try_recv() {
            commands.push(command);
        }

        let mut shutdown = false;
        for command in commands {
            if !apply_command(&mpv, &shared, command) {
                shutdown = true;
                break;
            }
        }
        if shutdown {
            break;
        }

        loop {
            match mpv.wait_event(0.0) {
                Some(Ok(Event::PropertyChange { name, change, .. })) => {
                    apply_property(&shared, name, change);
                }
                Some(Ok(Event::EndFile(reason))) => {
                    if reason == mpv_end_file_reason::Eof {
                        let mut state = lock_shared(&shared);
                        state.eof_reached = true;
                        state.eof_seq = state.eof_seq.wrapping_add(1);
                    } else if reason == mpv_end_file_reason::Error {
                        record_error(&shared, "无法播放该曲目（解码或音频输出失败）");
                    }
                }
                Some(Ok(Event::Shutdown)) => {
                    shutdown = true;
                    break;
                }
                Some(Ok(_)) => {}
                Some(Err(error)) => {
                    record_error(&shared, format!("无法播放该曲目：{error}"));
                }
                None => break,
            }
        }
        if shutdown {
            break;
        }
    }

    let _ = mpv.command("stop", &[]);
}

/// 返回 false 表示播放线程应当退出。
fn apply_command(mpv: &Mpv, shared: &Arc<Mutex<EngineShared>>, command: EngineCommand) -> bool {
    match command {
        EngineCommand::Load {
            load_id,
            uri,
            start_secs,
            paused,
        } => {
            {
                let mut state = lock_shared(shared);
                state.position_secs = start_secs;
                state.duration_secs = 0.0;
                state.paused = paused;
                state.idle_active = false;
                state.eof_reached = false;
                state.error = None;
                state.load_ack_id = load_id;
            }
            // `start` 是 mpv 的选项属性：恢复上次进度时在 loadfile 前设置，普通切歌时重置为 none。
            if start_secs > 0.0 {
                // mpv 的 start 是 time 选项，传字符串形式的秒数（传 f64 会被 mpv 以 INVALID_PARAMETER 拒绝）。
                let start_value = format!("{start_secs:.3}");
                if let Err(error) = mpv.set_property("start", start_value.as_str()) {
                    record_error(shared, format!("设置恢复进度失败：{error}"));
                    return true;
                }
            } else {
                let _ = mpv.set_property("start", "none");
            }
            if let Err(error) = mpv.set_property("pause", paused) {
                record_error(shared, format!("设置暂停状态失败：{error}"));
                return true;
            }
            if let Err(error) = mpv.command("loadfile", &[uri.as_str(), "replace"]) {
                record_error(shared, format!("无法加载音频：{error}"));
            } else if let Err(error) = mpv.set_property("pause", paused) {
                // 暂停状态下切歌时 mpv 会沿用 pause 属性，这里显式写回目标状态。
                record_error(shared, format!("设置播放状态失败：{error}"));
            }
        }
        EngineCommand::Stop => {
            let _ = mpv.command("stop", &[]);
            let mut state = lock_shared(shared);
            state.position_secs = 0.0;
            state.duration_secs = 0.0;
            state.paused = true;
            state.idle_active = true;
            state.eof_reached = false;
        }
        EngineCommand::SetPaused(paused) => {
            if let Err(error) = mpv.set_property("pause", paused) {
                record_error(shared, format!("切换播放/暂停失败：{error}"));
            } else {
                lock_shared(shared).paused = paused;
            }
        }
        EngineCommand::SeekAbsolute(target) => {
            let target = target.max(0.0);
            if let Err(error) = mpv.command("seek", &[&format!("{target:.3}"), "absolute"]) {
                record_error(shared, format!("跳转播放进度失败：{error}"));
            }
        }
        EngineCommand::SeekRelative(delta) => {
            if let Err(error) = mpv.command("seek", &[&format!("{delta:.3}"), "relative"]) {
                record_error(shared, format!("跳转播放进度失败：{error}"));
            }
        }
        EngineCommand::SetVolume(volume) => {
            if let Err(error) = mpv.set_property("volume", volume) {
                record_error(shared, format!("设置音量失败：{error}"));
            } else {
                lock_shared(shared).volume = volume;
            }
        }
        EngineCommand::Shutdown => {
            let _ = mpv.command("stop", &[]);
            return false;
        }
    }
    true
}

fn apply_property(shared: &Arc<Mutex<EngineShared>>, name: &str, change: PropertyData<'_>) {
    let mut state = lock_shared(shared);
    match (name, change) {
        ("time-pos", PropertyData::Double(value)) if value.is_finite() => {
            state.position_secs = value.max(0.0);
        }
        ("duration", PropertyData::Double(value)) if value.is_finite() && value > 0.0 => {
            state.duration_secs = value;
        }
        ("pause", PropertyData::Flag(value)) => {
            state.paused = value;
        }
        ("eof-reached", PropertyData::Flag(value)) => {
            state.eof_reached = value;
        }
        ("idle-active", PropertyData::Flag(value)) => {
            state.idle_active = value;
        }
        ("volume", PropertyData::Double(value)) if value.is_finite() => {
            state.volume = value.clamp(0.0, 100.0);
        }
        _ => {}
    }
}

fn record_error(shared: &Arc<Mutex<EngineShared>>, message: impl Into<String>) {
    let mut state = lock_shared(shared);
    state.error = Some(message.into());
    state.error_seq = state.error_seq.wrapping_add(1);
    state.paused = true;
}
