# Music One · Batch 4 报告（曲库功能）

日期：2026-12-31
范围：搜索、专辑/艺术家浏览、歌单、收藏、队列页面与持久化、播放上报（scrobble）。

## 1. 本轮实现

### 数据层与 Navidrome API

- `core/navidrome.rs`
  - 新增 `getPlaylists`（歌单摘要）、`getPlaylist`（按顺序取歌曲 ID）、`getStarred2`（收藏歌曲 ID）、`star` / `unstar`、`scrobble`（`submission=false` 正在播放，`submission=true` 完整播放记录，附带毫秒时间戳）。
  - 新增 `PlaylistSummary` 与对应容错 JSON 结构；所有新增接口共用现有 salt + MD5 token 认证与中文错误映射。
- `core/models.rs`
  - `Playlist` 增加 `track_ids: Vec<String>`（`#[serde(default)]`）。
- `core/library.rs`
  - SQLite 新增 `playlists`、`playlist_tracks`、`favorites` 三张表，随 Navidrome 全量快照在同一事务内替换；
  - 新增 `load_albums` / `load_artists` / `load_playlists` / `load_favorite_track_ids`、`set_favorite`（本地乐观收藏写入）与 `load_cached_extras` 启动读取入口。
- `core/sync.rs`
  - 专辑同步完成后新增 `SyncStage::FetchingExtras`：拉取全部歌单与每个歌单的歌曲顺序、拉取收藏歌曲 ID；
  - 歌单/收藏属于附加数据，接口失败时降级为空而不拖垮整个曲库同步；
  - `SyncSummary` 增加 `playlist_count`、`favorite_count`。
- `core/queue_store.rs`（新增）与 `core/config.rs::queue_path`
  - 队列持久化到 `%APPDATA%\MusicOne\queue.json`，只保存 `navidrome:<song-id>` 标识顺序，不保存音频数据；
  - 启动后按当前曲库重新映射，已不存在的歌曲自动跳过；队列为空时回退为全部歌曲。
- `player/queue.rs`
  - 新增 `items()`、`position()`、`set_position()` 只读/恢复接口及单测。

### 搜索框（GPUI 输入）

- 新增 `ui/app/search_box.rs`：独立搜索编辑状态（光标、锚点选区、IME 预编辑范围），支持点击定位、双击/三击全选逻辑所在状态层、方向键（含 Ctrl 按词移动）、Home/End、Delete/Backspace、Ctrl+A/C/X/V、粘贴、UTF-16 与字符索引转换、200 字符上限；含 5 项单测。
- `ui/app/text_input.rs` 扩展为「设置页输入框 + 搜索框」共用的 `MusicApp` `EntityInputHandler`，按 `search_focused` 路由：
  - 搜索框允许平台输入法组合（`accepts_text_input` 返回 true），支持中文/拼音输入法与候选窗定位；
  - 设置页三个 ASCII 字段仍关闭 IME 组合，保持 Batch 2 行为；
  - 绘制选区高亮、IME 预编辑下划线、光标闪烁；只为当前聚焦的输入框绘制并闪烁光标。
- `ui/app.rs` 通过 `App::intercept_keystrokes` 注册全局 `Ctrl+K` 聚焦搜索框。
- 搜索结果实时筛选全部本地曲库：
  - 歌曲匹配标题 / 艺术家 / 专辑（最多展示前 30 首，但点击时以全部匹配歌曲作为播放队列，Enter 播放第一首）；
  - 专辑匹配专辑名 / 艺术家（前 12 张）；艺术家匹配姓名（前 12 位）；
  - 点击专辑/艺术家结果进入对应详情；`Esc` 清空搜索并释放焦点，侧栏切页时也会清空搜索。

### 浏览页面与播放条

- 新增 `ui/app/list_views.rs`：
  - **专辑页**：2986 张专辑按艺术家排序的虚拟列表；专辑详情展示专辑信息与歌曲列表，歌曲点击以本专辑为播放上下文。
  - **艺术家页**：1097 位艺术家虚拟列表；详情展示专辑标签（点击跳转专辑详情）与该艺术家歌曲列表。
  - **歌单页**：展示 Navidrome 歌单列表与详情（按服务端顺序映射到本地歌曲）；当前账号同步结果为 0 个歌单，页面给出同步提示空状态。
  - **收藏页**：列出本地收藏集中的歌曲，支持点击播放与行内爱心取消收藏；空状态有操作提示。
  - **队列页**：展示当前队列顺序、正在播放项高亮、当前序号；点击任意项从该位置播放；队列变化与切歌时实时写入 `queue.json`。
  - **搜索结果页**：歌曲/专辑/艺术家三段结果与计数，点击行为与上述页面一致。
- `ui/app/views.rs`：顶部标题/副标题随搜索结果、详情页、各列表页动态变化；顶部搜索框改为真实可编辑输入框（点击聚焦、清空按钮、`Ctrl K` 提示）；全部歌曲点击改为以全曲库作为播放上下文，避免恢复的子队列导致上一首/下一首错位。
- `ui/app/player_bar.rs`：播放条新增爱心收藏按钮，收藏/取消收藏会立即更新界面与本地 SQLite，后台线程调用 Navidrome `star/unstar`，失败自动回滚并记录日志。
- `ui/app.rs`：
  - 播放时后台线程发送 `scrobble(submission=false)`；进度达到 `min(50%, 4 分钟)` 时发送一次 `scrobble(submission=true)`，不阻塞 UI；
  - 收藏、播放上报、搜索、队列切换均不包含密码或 token 日志；
  - 曲库同步完成后同时刷新专辑/艺术家/歌单/收藏数据与搜索结果。

## 2. 自动化验证

- `cargo build`：0 警告。
- `cargo test`：53 项全部通过（原 44 项 + 新增 9 项）：
  - `navidrome::playlists_starred_and_scrobble_endpoints_parse_and_request`
  - `library::playlists_and_favorites_roundtrip_and_toggle`（并在 snapshot 测试中覆盖 `load_albums`/`load_artists`）
  - `sync::full_sync_pipeline_writes_snapshot` 更新为 7 个请求，验证歌单/收藏写入与请求参数
  - `queue_store::snapshot_roundtrip_and_resolves_missing`
  - `queue::items_and_position_accessors`
  - `search_box` 5 项（编辑、全选剪切粘贴、UTF-16 emoji、IME 预编辑、选区与按词移动）

## 3. 实机验证（真实 Navidrome 0.66.0，4991 首曲库）

测试窗口置于主显示器（1920×1080），验证完成后已关闭测试进程并清理临时脚本。

| 项目 | 结果 |
| --- | --- |
| 设置页「保存并同步」 | 同步成功：4991 首歌曲 / 2986 张专辑 / 1097 位艺术家 / 0 个歌单 / 0 首收藏（账号暂无歌单与收藏，属实际数据） |
| 专辑列表与详情 | 2986 张专辑正常虚拟滚动；打开首张专辑显示《真爱》，点击歌曲正常播放 |
| 艺术家列表与详情 | 1097 位艺术家正常；打开 `183Club` 显示专辑标签与歌曲，播放正常 |
| 搜索 | 粘贴「周杰伦」命中歌曲 67 / 专辑 23 / 艺术家 5；截图见 `docs/screenshots/batch4-search.png` |
| 搜索编辑快捷键 | `Ctrl+A` 全选高亮、`Ctrl+C` 写入剪贴板（回读为「周杰伦」）、`Ctrl+X` 清空、`Ctrl+V` 恢复、`Backspace` 删除末字为「周杰」、`Esc` 清空、`Ctrl+K` 全局聚焦输入框后逐字输入 `jay`（匹配 3 首歌 / 3 张专辑 / 1 位艺术家，期间中文输入法候选窗正常弹出） |
| 收藏 | 播放《真爱》后点击播放条爱心：日志「添加收藏」，收藏页显示 1 首且爱心高亮；点击取消后收藏页恢复空状态（测试后已恢复账号原状态） |
| 搜索上下文播放 | 点击「周杰伦」首条结果后，队列页显示「队列共 67 首 · 正在播放第 1 首」 |
| 队列持久化 | 关闭应用前保存 67 首子队列；重启后日志「已恢复上次播放队列：67 首」，队列页顺序一致；点击第 1 首正常播放，下一首切到第 2 首《一路向北》 |
| 播放上报 | 播放《爱我别走(Live)》时跳转到 136.4 / 234.5 秒（超过 50% 阈值），日志记录「已上报播放记录：爱我别走(Live)」，无错误 |
| 清空搜索 | 搜索激活时点击侧栏「全部歌曲」会清空搜索并回到列表 |

截图：`docs/screenshots/batch4-search.png`、`batch4-albums.png`、`batch4-album-detail.png`、`batch4-artist-detail.png`、`batch4-favorites.png`、`batch4-queue.png`。

## 4. 已知限制 / 留待后续

- 歌单功能已接通 Subsonic `getPlaylists/getPlaylist` 并随同步写入缓存；当前账号下没有歌单，实机仅验证了空状态，完整解析与缓存写入由单测覆盖。用户以后在 Navidrome 创建歌单后重新同步即可显示。
- 封面图尚未加载，列表和详情使用图标占位；真实封面缓存安排到 Batch 5。
- 队列页目前支持查看、点击播放与持久化恢复，尚未提供拖拽排序/删除单项；随机与循环模式也在 Batch 5 的听歌体验里统一设计。
- 收藏失败时的回滚只写日志，界面暂无全局错误提示条。
- 搜索每次按键全量本地筛选 4991 首歌曲/2986 张专辑/1097 位艺术家，耗时很低；曲库大幅增长后再考虑 FTS 或索引。
