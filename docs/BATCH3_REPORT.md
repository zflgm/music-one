# Music One Batch 3 报告：libmpv 真实播放

日期：2026-12-31
状态：✅ 已完成并在真实 Navidrome 曲库上实机验证

## 1. 目标与结果

| 目标 | 结果 |
| --- | --- |
| 真实曲链接入 libmpv（Subsonic `stream` 带认证 URL） | ✅ 已接入；真实曲库 4991 首可直接播放 |
| 本地文件路径解析 | ✅ `resolve_track_uri` 支持本地文件路径（本地曲库扫描在 Batch 2.5） |
| 播放 / 暂停 / 上一首 / 下一首 | ✅ 实机验证 |
| 进度条点击 seek | ✅ 实机跳转并显示新位置 |
| 音量条点击调节并持久化到 `config.json` | ✅ 实机验证 |
| 自动下一首 | ✅ 点击进度条跳到结尾后自然播完，自动切到下一首 |
| 播放错误提示 | ✅ 内核/解析错误显示在播放条副标题（红色），日志记录原因 |
| 队列 | ✅ `PlayQueue` 模块维护顺序与当前项，默认队列为当前歌曲列表，支持上下首循环 |
| FLAC / WMA / DTS | ✅ 复用 Batch 0 已验证的同一份 libmpv 动态库与解码链路；`maxBitRate=0` 请求原始音质不转码 |

## 2. 模块与职责

| 文件 | 职责 |
| --- | --- |
| `src/player/engine.rs` | `PlaybackEngine` trait、`PlayerState`（含 `error`）、`MockEngine`（单测用）、`UnavailableEngine`（libmpv 初始化失败兜底） |
| `src/player/mpv_engine.rs` | `MpvEngine`：单一线程独占 libmpv handle；命令通道 + 属性监听 + EOF/错误事件；UI 只读共享快照 |
| `src/player/queue.rs` | `PlayQueue`：曲目索引顺序、当前位置、上下首索引（首尾循环），返回候选索引不改状态 |
| `src/player/source_uri.rs` | `resolve_track_uri`：Navidrome → 带 salt+token 的 `stream.view` URL；本地 → 文件路径；LX 音源 → 明确提示；不把密码/token 放进错误信息或日志 |
| `src/core/navidrome.rs` | 新增 `NavidromeClient::stream_url`（无 `f=json`，`maxBitRate=0`），补充 URL 单测 |
| `src/ui/app.rs` | 播放协调：启动时初始化 `MpvEngine`、队列初始化、`play_index`、暂停/继续、上下首、自动下一首、曲库重载停播重置队列 |
| `src/ui/app/player_bar.rs` | 播放条错误显示；进度条 16px 点击热区 seek；音量条点击热区调节并保存音量；120ms ticker 驱动进度刷新 |
| `src/ui/app/views.rs` | 歌曲行点击改为 `play_index` |
| `src/ui/app/settings.rs` | 设置页“音频内核”说明更新为 libmpv 真实播放 |

## 3. 线程与状态模型

- 所有 mpv 调用（创建、`loadfile`、`pause`、`seek`、`volume`、事件读取）都在唯一的 `mpv-player` 线程中执行；UI 线程通过 `mpsc::Sender<EngineCommand>` 发送命令。
- 线程循环：`recv_timeout(25ms)` 取命令 → 批量执行 → `wait_event(0)` 非阻塞处理属性变更/EOF/错误事件。
- 共享快照 `EngineShared` 保存 `position / duration / paused / eof_seq / error_seq / load_ack_id / volume`；`MpvEngine::tick` 同步到 `PlayerState`，发现 EOF 返回 `true` 由 UI 自动切下一首。
- `Load` 命令带 `load_id`，处理完成后写回 `load_ack_id`，避免切歌瞬间把上一首旧状态同步到 UI。
- 切歌后 600ms 内忽略 EOF，避免 `loadfile replace` 残留事件误触发自动下一首。
- 从暂停状态直接点另一首歌时，`loadfile` 后显式 `pause=false`，保证新曲目自动开始播放（已实机验证）。
- mpv 初始化参数：`vo=null`、`ao=wasapi`、`config=no`、`terminal=no`、`idle=yes`、`gapless-audio=yes`、`audio-display=no`、`keep-open=no`。
- `Drop` 时发送 `Shutdown` 并 `join` 播放线程，干净停止音频输出。

## 4. 界面行为

- 播放条左侧显示当前曲名/歌手·专辑；发生错误时副标题变红显示错误原因。
- 进度条保持 4px 视觉高度，外层 16px 可点击热区；点击后按比例计算目标秒数调用 `seek_to`。
- 音量条同样为 4px 视觉 + 16px 点击热区；点击后设置音量、同步 `PlayerState.volume` 并写回 `config.json`。
- 默认队列为全部歌曲顺序；点击任意歌曲行会把队列定位到该曲，上一首/下一首/自动下一首都按队列循环。
- 曲库同步替换缓存时：停止当前播放、按新列表重建队列、清空播放错误。

## 5. 验证

- `cargo build`：0 警告。
- `cargo test`：44 项全部通过（新增 `PlayQueue` 3 项、`MockEngine`/`UnavailableEngine` 4 项、`stream_url` 1 项、`resolve_track_uri` 4 项）。
- 实机验证（真实 Navidrome 曲库 4991 首，真实数据目录）：
  1. 启动日志：`libmpv 播放内核初始化完成（ao=wasapi, vo=null）`。
  2. 点击《真爱》→ 选中高亮、播放条显示歌曲信息、暂停图标、进度 00:02 → 00:03 实时推进、时长 03:44，无错误。
  3. 暂停后等待 1.5 秒进度保持在 00:17 不变，继续播放后恢复。
  4. 下一首切到《就忘了吧(DJAh版)》并实时播放；上一首切回《真爱》。
  5. 点击音量条 19% → 音量数值与滑块同步，日志记录“音量调整为 19%”；测试后恢复默认 65%。
  6. 暂停状态下直接点击《就忘了吧(DJAh版)》→ 新曲目正常开始播放，进度推进。
  7. 点击进度条跳转到 220.8 / 224.2 秒 → 进度条尾部显示 03:41，约 3 秒后自然播完自动切到下一首并重新计时。
- 截图：`docs/screenshots/batch3-playing.png`（真实播放《真爱》）。

## 6. 已知限制与后续

- 队列页面仍是占位页，队列内部逻辑已就绪；队列展示、拖拽排序、持久化在 Batch 4。
- 进度条/音量条目前只支持点击，不支持按住拖动；音量无静音按钮与快捷键。
- 暂未实现循环模式、随机播放（随机需预生成洗牌序列，留到 Batch 4）。
- 无全局媒体键、托盘控制、系统媒体控制（Batch 5）。
- 本地文件夹扫描与导入（Batch 2.5）；LX 自定义音源（Batch 5.5）。
- 无缓存时的 128 首预览歌曲没有真实音频，点击会在播放条提示先连接 Navidrome 同步曲库。
