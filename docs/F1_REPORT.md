# F1 实机验证报告：播放模式与队列

- 日期：2027-01-01
- 范围：按 [docs/F1_QUEUE_PLAYBACK_SCOPE.md](F1_QUEUE_PLAYBACK_SCOPE.md) 已确认稿实现并验收
- 真实后端：Navidrome `http://navidrome.example.com:4533`（账号 `demo`，本机缓存 4991 首歌曲）
- 环境：Windows 11，主显示器 1920×1080，窗口位于主屏 `(312, 87)`（客户区 1280×820）
- 结果：`cargo test` 67 项全部通过，`cargo build` 0 警告，主要功能已在真实曲库上通过 GUI 实机验证

## 1. 本批实现内容

| 编号 | 内容 | 实现说明 |
| --- | --- | --- |
| F1-01 | 循环三态：关 / 列表循环 / 单曲循环 | 默认列表循环；播放条循环按钮点击循环切换；关时自然播完队列末尾停止、手动首尾不回绕；单曲循环自然播完重播当前曲，手动切歌仍切歌 |
| F1-02 | 随机播放（保留原序可还原） | `PlayQueue` 同时维护原序与随机播放序；开启随机不打断当前曲；关闭随机按当前曲恢复原序且当前位置不变；随机状态持久化 |
| F1-03 | “随机播放全部”快捷入口 | 设置页“外观与播放”新增开关，默认关闭，写入 `AppConfig.show_random_all`；打开后「全部歌曲」页顶栏显示按钮，点击以全库 4991 首新建队列、开启随机并播放第一首；关闭开关隐藏按钮 |
| F1-04 | 下一首播放 | 队列内核提供 `insert_next`（插到当前曲之后，不自动播放）；列表右键入口按约定留给 F2 |
| F1-05 | 加入队尾 | 队列内核提供 `append`（追加到队尾，不自动播放）；列表右键入口留给 F2 |
| F1-06 | 队列移除单首 | 队列页每行有 × 按钮；移除当前曲时跳到下一首继续播，移除后为空则停止并清空 |
| F1-07 | 清空队列 | 队列页顶部“清空队列”按钮，点击出现二次确认条；确认后停止播放并写入空队列，不自动回退全库 |
| F1-08 | 队列上移 / 下移 | 每行 ↑ / ↓ 单步移动，不中断播放，当前曲位置跟随；不做拖拽 |
| F1-09 | 队列持久化升级 | `queue.json` 升级为双队列快照：原序、随机序、当前曲 ID、进度秒数、随机开关、循环模式；兼容旧版仅曲目列表格式；启动定位到上次曲目并 seek 到上次进度、保持暂停；每 10 秒播放中保存、关闭窗口时保存 |
| F1-10 | 播放条循环 / 随机按钮 | 控制区变为 随机 / 上一首 / 播放暂停 / 下一首 / 循环；循环与随机按钮有状态配色、单曲循环“1”角标与中文悬停提示 |

明确未做（按确认稿）：快捷键 `R` / `S`、队列云端同步 `savePlayQueue`、多选 / 批量操作 / 多套队列、迷你模式改造、拖拽排序、UI 风格重设计与动效。

## 2. 主要改动文件

- `src/player/queue.rs`：重写为双队列 `PlayQueue`（`base` + `order` + `position` + `shuffle` + `repeat`），新增 `RepeatMode`、随机洗牌、上一首 / 下一首边界规则、`insert_next`、`append`、`remove_at`、`clear`、`move_up/move_down` 等；8 项单测。
- `src/core/queue_store.rs`：`QueueSnapshot` v2（`track_keys`、`shuffled_keys`、`current_key`、`position_secs`、`shuffle`、`repeat`），兼容旧版 `{"track_keys":[...]}`；`from_queue` / `resolve` 保留缺失曲目跳过与进度夹取；3 项单测。
- `src/core/config.rs`：新增 `show_random_all: bool`（默认 `false`），旧配置缺字段按关闭处理；1 项单测。
- `src/player/engine.rs`、`src/player/mpv_engine.rs`：`PlaybackEngine::load_paused` 支持带初始进度暂停加载；mpv `start` 属性用字符串传值（实测传 `f64` 会返回 `Raw(-11) INVALID_PARAMETER`）。
- `src/ui/app.rs`：接入新队列逻辑、启动恢复、关闭保存、周期保存、循环 / 随机 / 清空 / 移除 / 移动、刷新缓存时保留并暂停恢复队列。
- `src/ui/app/player_bar.rs`、`src/ui/app/list_views.rs`、`src/ui/app/settings.rs`、`src/ui/app/views.rs`、`src/ui/icons.rs`、`assets/icons/shuffle.svg`、`assets/icons/repeat.svg`：播放条新按钮与提示、队列页新头部与行操作、清空确认条、设置开关、全部歌曲页“随机播放全部”按钮。
- `docs/F1_QUEUE_PLAYBACK_SCOPE.md`：确认稿；`docs/screenshots/f1-*.png`：16 张实机截图。

## 3. 自动化测试结果

```text
cargo test --offline
test result: ok. 67 passed; 0 failed; 0 ignored
```

```text
cargo build --offline
Finished `dev` profile [unoptimized + debuginfo] target(s) in 1.17s
```

无新增编译警告。

## 4. 实机验收记录

验收前备份了本机 `config.json` / `queue.json`，验收结束后已关闭测试进程并原样还原备份（用户原队列 4991 首、主题浅色、音量 55、`show_random_all` 缺省关闭）。测试日志保留在 `%APPDATA%\MusicOne\logs\music-one.log`。

| 验收项 | 结果 | 证据 |
| --- | --- | --- |
| 旧版 `queue.json` 兼容启动 | ✅ | 启动日志“已恢复上次播放队列：4991 首（随机关闭，列表循环）”；`f1-01-start.png` |
| 播放条随机 / 循环按钮展示与默认态 | ✅ | 默认列表循环高亮、随机关闭灰色、无“随机播放全部”按钮；`f1-01-start.png`、`f1-02-playing.png` |
| 真实曲目播放与进度推进 | ✅ | 点击《真爱》日志“开始播放：183Club - 真爱（队列第 1/4991 首，列表循环，随机关闭）”；`f1-02-playing.png` |
| 循环三态切换与悬停提示 | ✅ | 连续点击日志：单曲循环 → 循环关闭 → 列表循环；单曲态带“1”角标；`f1-03-repeat-tooltip.png` |
| 随机开启、关闭恢复原序且不打断当前曲 | ✅ | 开：日志“随机播放：开启”，`queue.json` 写入 4991 首随机序；关：日志“随机播放：关闭（恢复原队列顺序）”，`shuffled_keys` 清空，同一首继续播且无重新开始播放日志；`f1-04-queue-shuffle.png`、`f1-13-shuffle-off-restored-order.png` |
| 队列页上移 / 下移 | ✅ | 第 1 首下移日志“调整队列顺序：第 1 首下移”，随机序前两项交换，当前曲跟随到索引 1；`f1-05-queue-moved.png` |
| 队列页移除单首 | ✅ | 日志“从队列移除第 1 首”，队列与原序均变 4990 首；`f1-06-queue-removed.png` |
| 清空队列二次确认（取消 / 确认） | ✅ | 取消后恢复原头部；确认后日志“已清空播放队列并停止播放”，队列 0 首、播放条“未在播放”；`f1-07-queue-clear-confirm.png`、`f1-15-queue-cleared.png` |
| 单曲循环曲尾重播 | ✅ | 点击进度条跳到 137.8/140.0 秒，自然播完后日志重新“开始播放：David Guetta&Anne-Marie&Coi Leray - Baby Don't Hurt Me（队列第 1045/4991 首，单曲循环，随机关闭）”；`f1-14-repeat-one-reload.png` |
| 循环关闭曲尾自动切下一首 | ✅ | 循环关闭时跳到 137.8/140.0 秒，播完后日志“开始播放：Deep Side - booty music（队列第 1046/4991 首，循环关闭，随机关闭）” |
| 窗口关闭保存 + 重启恢复队列与进度（暂停） | ✅ | `WM_CLOSE` 后 `queue.json` 写入 4990 首随机序、当前曲、进度 63.59 秒；重启日志“已恢复上次播放队列：4990 首（随机开启，列表循环）”“已恢复上次播放进度：183Club - 真爱（64 秒，暂停）”，界面显示暂停在 01:03、随机高亮、列表循环高亮、无报错；`f1-08-restored-paused.png` |
| 恢复后点播放从原进度继续 | ✅ | 点击播放日志“继续播放”，进度从 01:03 推进到 01:06；`f1-09-resumed.png` |
| 设置开关默认关闭 → 打开显示按钮 → 点击随机播放全部 → 关闭隐藏 | ✅ | 设置默认“已关闭 / 当前：隐藏”；打开后日志“「随机播放全部」按钮：显示”，`config.json` 写入 `"show_random_all": true`，全部歌曲页顶栏出现按钮；点击后日志“随机播放全部：共 4991 首”“开始播放：…（队列第 1/4991 首，列表循环，随机开启）”；`f1-10-settings-off.png`、`f1-11-settings-on.png`、`f1-12-random-all-visible.png` |
| 空队列重启仍保持空 | ✅ | 清空后关闭并重启，日志“已恢复上次播放队列：0 首（随机关闭，循环关闭）”，队列页仍为“播放队列为空”，未回退全库；`f1-16-empty-restarted.png` |

### 仅由单元测试覆盖、未做 GUI 实机操作的项目

- F1-04 下一首播放 / F1-05 加入队尾的界面入口按约定在 F2 右键菜单接入；本批内核方法与单测已覆盖。
- “循环关闭且播到队列最后一首时停住、点播放从头重播”的队列末尾分支由 `PlayQueue` 单测与 `toggle_play` 曲尾判断覆盖；实机验证了循环关闭曲尾自动切下一首。
- “同步刷新曲库时保留队列并暂停恢复”已按实现接入，未单独在 GUI 中触发同步验证。

## 5. 遗留与后续

- F2：精简右键菜单（立即播放 / 下一首播放 / 加入队列 / 随机播放 / 收藏 / 加入歌单 / 查看专辑艺术家 / 查看信息），将接入本批已完成的 `insert_next` / `append` 内核能力。
- F2 详细需求待讨论确认；F3 服务端歌单 CRUD（多端同步）为下一阶段重点。
- 收尾时发现的小问题：用户消息中提到的临时验收脚本与截图未纳入仓库（仅仓库 `docs/screenshots/f1-*.png` 归档）；测试进程已关闭，本机用户数据已还原。
