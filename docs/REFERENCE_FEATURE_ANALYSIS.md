# Music One 第一阶段：参考项目源码级功能盘点与差距报告

- 日期：2026-12-31
- 基线：Music One `main` @ `654e2a1`（Batch 5 完成）
- 参考源码快照（只读，位于项目仓库外 `refs/`，不纳入 Git）：
  - Feishin `a221aa82`（2026-12-29，`package.json` 1.17.0，GPL-3.0；Electron + React + TypeScript）
  - Supersonic `dfa3b6b7`（2026-12-30，GPL-3.0；Go + Fyne 原生桌面 UI，libmpv 播放）
- 本报告只做行为/交互层面的功能分析，不复制参考项目代码；后续实现全部独立编写（清洁室边界）。

---

## 1. 结论摘要

两家参考项目的功能可以分成四类：

1. **核心听歌闭环（Music One 目前明显缺）**：随机/循环模式；真正可编辑的队列（下一首播放、加入队尾、移除、清空、移动）；右键菜单；歌单创建/编辑/删除/加减歌；专辑与艺术家收藏；启动恢复队列并回到上次播放位置。
2. **体验增强（值得第二阶段前补一批）**：列表排序与筛选、流派与最近添加/最近播放入口、播放详情/曲目信息、星级评分、暂停于当前曲后、睡眠定时、ReplayGain、播放速度。
3. **重能力（与「纯听歌」定位不符，本阶段不做）**：15 段均衡器、波形进度条、自动 DJ / 电台续播、DLNA 投送、多服务器、在线歌词搜索、标签编辑、下载/离线。
4. **平台扩展（明确不做）**：Jellyfin 兼容、服务端 jukebox、文件夹浏览、远程控制 PWA、Discord RPC、移动端。

**建议第一阶段（功能打磨）只做第 1 类 + 少量第 2 类**，即下面的 **F1–F5 五个批次**：

| 批次 | 内容 | 优先级 |
| --- | --- | --- |
| F1 | 播放模式与队列内核：Repeat 关/列表/单曲、Shuffle 双向队列（关闭可还原原序）、真实的队列操作（播/下一首/队尾/移除/清空/移动）、队列与位置持久化、播完即停 | P0 |
| F2 | 列表右键菜单与播放入口：播放、随机播放、下一首播放、加入队列、收藏、加入歌单、查看专辑/艺术家、查看信息 | P0 |
| F3 | 歌单管理：新建、重命名、公开开关、删除、加歌、删歌、队列另存为歌单 | P0 |
| F4 | 收藏扩展：专辑/艺术家收藏、收藏页分「歌曲/专辑/艺术家」三栏 | P0 |
| F5 | 浏览与续播体验：列表排序与筛选（年份/流派/收藏）、流派页、最近添加/最常听/随机、启动恢复队列+曲目+进度、暂停于当前曲后 | P1 |

其中 F1 是地基，F2/F3/F4 的右键菜单项和队列操作都依赖 F1 的队列与播放模式 API。

---

## 2. 参考项目功能盘点（附源码定位）

### 2.1 Feishin

技术栈为 Electron/React，功能面最全，很多能力直接对应 Navidrome/Subsonic 标准接口。

**播放模式与队列动作**（`src/renderer/store/player.store.ts`）
- 播放位点枚举 `Play`：`NOW / NEXT / LAST / SHUFFLE / NEXT_SHUFFLE / LAST_SHUFFLE`（`src/shared/types/types.ts:122` 起）。
- 队列动作：`addToQueueByType`、`addToQueueByUniqueId`、`setQueue`、`clearQueue`、`clearSelected`、`moveSelectedToTop/Next/Bottom`、`moveSelectedTo`、`shuffle/shuffleAll/shuffleSelected`（`player.store.ts:34-86`）。
- 播放模式：`PlayerRepeat = ALL / ONE / NONE`，`PlayerShuffle = ALBUM / TRACK / NONE`（`src/shared/types/types.ts:137-147`）。
- 随机实现不是打乱原数组，而是维护 `queue.shuffled: number[]` 索引映射，关闭随机或增删队列项时做索引换算（`player.store.ts:162-198`）。
- 播放控制：`mediaNext`、`mediaPrevious`、`mediaSeekToTimestamp`、`mediaSkipForward/Backward`、`mediaToggleMute`、`setVolume`、`setSpeed`（倍速）、`setPauseOnNextSongEnd`、`setCrossfadeDuration`、`restore/hydrate` 播放器状态（`player.store.ts:53-86`）。
- 启动恢复队列并 seek 到上次位置：`features/player/hooks/use-queue-restore.ts`（`onQueueRestored` 时恢复 `position`）。

**右键菜单**（`src/renderer/features/context-menu/menus/`）
- 歌曲菜单 `song-context-menu.tsx` + `actions/play-action.tsx`：播放子菜单（立即播/下一首播/队尾播/随机播/随机下一首/随机队尾）、歌曲电台、加入歌单（带搜索与最近歌单）、收藏/取消、评分 1–5 星、下载、分享、跳转专辑/艺术家、在资源管理器显示、编辑元数据、查看信息。
- 队列菜单 `queue-context-menu.tsx`：从队列移除、播放、移动到顶/下一首/底部、随机选中项、加入歌单、收藏、评分、下载、分享、跳转、查看信息。
- 另有专辑、艺术家、专辑艺术家、流派、文件夹、歌单、歌单内歌曲菜单。

**歌单**（`src/renderer/features/playlists/`）
- 创建/更新/删除歌单，上传/删除封面，加歌/移歌，从队列另存为歌单，最近歌单，歌单查询构建器（`components/create-playlist-form.tsx`、`update-playlist-form.tsx`、`add-to-playlist-context-modal.tsx`、`save-as-playlist-form.tsx`、`mutations/create-playlist-mutation.ts` 等）。

**收藏与评分**
- 收藏页按类型切换：歌曲 / 专辑 / 专辑艺术家（`features/favorites/components/favorites-content.tsx:30-32` 的 `LibraryItem.SONG/ALBUM/ALBUM_ARTIST`）。
- 评分通过标准接口 `setRating.view`（`src/renderer/api/subsonic/subsonic-api.ts`）。

**列表与筛选**
- Navidrome 歌曲筛选 `features/songs/components/navidrome-song-filters.tsx`、专辑筛选 `navidrome-album-filters.tsx`：按艺术家多选、流派、收藏状态、评分、年份区间等。
- 表格/网格视图、排序字段与方向、分页/无限滚动、列显示配置（`settings.store.ts` 的 `lists` 段）。

**播放器增强**
- `features/player/`：MPV/Web/DLNA/Jukebox 多引擎、auto-dj、睡眠定时器、全屏播放器、波形进度条、可视化、倍速、交叉淡入淡出。
- 睡眠定时器预置（`features/player/components/sleep-timer-button.tsx:32-44`）：播完当前曲、播完当前专辑、5–240 分钟定时。
- `features/lyrics/`：同步歌词、卡拉 OK 歌词、翻译、假名、歌词搜索（在线歌词超出 Music One 既定范围）。

**快捷键**
- 可自定义，可设为全局（`src/renderer/store/settings.store.ts:1448-1488`）：默认 `Space` 播放/暂停，`mod+k` 全局搜索，`mod+f` 本地搜索，`mod+l` 定位正在播放；可绑定上一首/下一首/快进/快退/音量/静音/随机/循环/收藏当前曲/评分等，另有 `globalMediaHotkeys`。

**其他模块目录**：`home`、`genres`、`folders`、`radio`、`similar-songs`、`sharing`、`tag-editor`、`servers`（多服务器）、`remote`（远程控制）、`settings`（MPV、EQ、转码、缓存、窗口、Discord RPC）。

### 2.2 Supersonic

轻量原生桌面客户端，技术栈与 Music One（Rust + GPUI + libmpv）最接近，实现取舍参考价值更高。

**功能清单**（`README.md:40-63`）
- 原生轻量 UI + 无限滚动；明/暗/自动主题；MPV 无缝播放与独占模式。
- ReplayGain（依赖服务端文件标签）；波形进度条；自定义主题。
- MPRIS / Windows SMTC / macOS 媒体中心（媒体键与桌面控制）。
- 15 段图形均衡器；可配置条件的 scrobble；多服务器与主备主机名。
- 专辑浏览筛选；艺术家电台（依赖服务器相似歌曲能力）；按列排序与显示列配置。
- 下载歌曲/专辑/歌单；随机与循环（README 标注 partial：专辑/歌单/艺术家电台/随机歌曲，单曲与列表循环）。
- 歌词；Subsonic 网络电台；DLNA 投送。
- 计划中：服务端 jukebox、文件夹浏览、离线模式、移动端。

**队列与播放模式**（`backend/playbackengine.go:29-52`、`backend/playbackmanager.go`）
- 入队模式 `InsertQueueMode`：`Replace`（替换）、`InsertNext`（下一首插入）、`Append`（追加队尾）。
- 维护两份队列：`PlayQueue`（原序）与 `ShuffledPlayQueue`（随机序），`Both` 表示两者同步维护（`playbackengine.go:37-43`）。
- 循环 `LoopMode`：`LoopNone / LoopAll / LoopOne`（`playbackengine.go:46-52`），`SetNextLoopMode` / `SetLoopMode`（`playbackmanager.go:684-720`）。
- 队列操作：`RemoveTracksFromQueue(idxs)`（`playbackmanager.go:665`）、`StopAndClearPlayQueue()`（`:670`）、`SetShuffle`（`:722`）、`SeekNext` / `SeekBackOrPrevious`（`:731-735`）。
- 暂停于当前曲后：`SetPauseAfterCurrent`（`playbackmanager.go:797`）。
- 自动续播：`enqueueAutoplayTracks`（`playbackmanager.go:805`）通过 `GetSimilarSongs`/`GetSimilarTracks` 续播相似歌曲，失败时退化为同艺术家或同流派随机（`backend/mediaprovider/helpers/other.go:11-23`）。

**播放队列持久化与服务器同步**（`backend/savedplayqueue.go`、`backend/app.go:617-690`）
- 本地 JSON 保存 `serverID + trackIDs + trackIndex + timePos`（`savedplayqueue.go:11-48`）。
- 随机开启时分别保存原序队列与随机队列（`saved_shuffled_queue.json` / `saved_unshuffled_queue.json`），重启后校验服务器队列再恢复（`app.go:617-690`）。
- 支持通过 Subsonic `savePlayQueue` / `getPlayQueue` 把队列保存到服务器、从服务器恢复（`backend/mediaprovider/mediaprovider.go:301-303`，`subsonicmediaprovider.go` 中 `SavePlayQueue` / `GetPlayQueue`）。
- 恢复播放位置时支持 `LoadTrackPaused(idx, startTime)`（`playbackmanager.go`）。

**媒体库接口与歌单**（`backend/mediaprovider/mediaprovider.go:199-293`、`subsonicmediaprovider.go`）
- 歌单：`CreatePlaylistWithTracks`、`CreatePlaylist`、`EditPlaylist`、`AddPlaylistTracks`、`RemovePlaylistTracks`、`ReplacePlaylistTracks`、`DeletePlaylist`（`mediaprovider.go:261-275`）。
- 收藏与评分：`SetFavorite`（支持歌曲/专辑/艺术家参数），`SupportsRating` 的 `SetRating` 1–5 星（`mediaprovider.go:257, 292-293`）。
- 其他：`GetGenres`、`GetRandomTracks`、`GetSimilarTracks`、`GetTopTracks`、`GetArtistTracks`、`DownloadTrack`、`CreateShareURL`、`ReportPlayback`、歌词、网络电台、播放队列。
- 专辑筛选选项 `AlbumFilterOptions{MinYear, MaxYear, Genres, ExcludeFavorited, ExcludeUnfavorited}`（`mediaprovider.go:51`）。

**界面功能**（`ui/browsing/`、`ui/dialogs/`、`ui/widgets/`）
- 浏览页：`albumpage`、`albumspage`、`artistpage`、`artistspage`、`favoritespage`（专辑/艺术家/歌曲三组切换）、`genrepage`、`genrespage`、`nowplayingpage`、`playlistpage`、`playlistspage`、`radiospage`、`trackspage`。
- 对话框：`graphicequalizer`、`autoeqbrowser`、`editplaylistdialog`、`selectplaylist`、`trackinfodialog`、`albuminfodialog`、`quicksearch`、`searchdialog`、`settingsdialog`、`addeditserverdialog`。
- 控件：`playqueuelist`、`nowplayingcard`、`largenowplayingcard`、`lyricsviewer`、`waveformseekbar`、`sortchooserbutton`、`filterbutton`、`albumfilterbutton`、`favoritebutton`、`playercontrols`、`tracklist`、`starrating`。
- 曲目右键菜单（`ui/util/trackcontextmenu.go:30-124`）：Play、Shuffle、Play next、Add to queue、Play song radio、Add to playlist…、Download…、Show info…、Share…、Set favorite / Unset favorite、Rating 子菜单。
- 快捷键（`ui/shortcuts/shortcuts.go`）：`Ctrl+F` 搜索、`Ctrl+G` 快速搜索、`Ctrl+W` 关窗、`Ctrl+R` 刷新、`Ctrl+1..8` 页面切换；`shortcuts_default.go` 另有 `Ctrl+Q` 退出、`Alt+←/→` 切页。

**播放增强后端**：`eq_interpolate.go`、`eqpresets.go`、`autoeq.go`、`waveformimage.go`、`audiocache.go`、`mpris.go`、`lyricsmanager.go`、`lrclib.go`。

---

## 3. 与 Music One 现状的差距矩阵

### 3.1 Music One 现有能力（Batch 5 基线）

- 连接：单 Navidrome 服务器，DPAPI 存密码，连接测试；`ping`、`getAlbumList2`、`getAlbum`、`stream`、`getPlaylists`、`getPlaylist`、`getStarred`、`star/unstar`（仅歌曲）、`scrobble`、`getCoverArt`、`getLyricsBySongId`（`src/core/navidrome.rs`）。
- 曲库：SQLite 缓存（全部歌曲/专辑/艺术家/歌单/收藏）；全量同步。
- 页面：`NavView = Songs / Albums / Artists / Playlists / Favorites / Queue / Settings`（`src/ui/app.rs:74`）；专辑详情、艺术家详情。
- 播放：libmpv 播放/暂停、上一首/下一首、seek、音量、静音；队列为「当前列表完整顺序」，`peek_next` / `peek_previous` 始终首尾回绕（`src/player/queue.rs:75-97`）；队列只持久化 `track_keys`，不保存当前曲目与进度（`src/core/queue_store.rs:13-18`）。
- 收藏：只能收藏歌曲，收藏页只有歌曲。
- 歌单：只读列表与详情，无创建/修改/删除/加减歌。
- 搜索：本地过滤已加载曲库，未走服务端 `search3`。
- 歌词：Navidrome 服务端歌词 + 本地 LRC 缓存 + 侧栏高亮。
- 体验：封面缓存、深浅色/跟随系统、全局快捷键（`Space`、`Ctrl+←/→`、`Ctrl+↑/↓`、`M`、`Ctrl+K`、`Ctrl+L`、`Ctrl+Shift+M`）、托盘与媒体键、420×150 迷你模式、scrobble（开始 + 达到 `min(50%, 4 分钟)`）。
- 无：随机/循环、队列增删改、右键菜单、歌单写入、专辑/艺术家收藏、评分、流派、排序筛选、最近添加/播放、暂停于当前曲后、睡眠定时、倍速、ReplayGain、EQ、波形、下载、分享、多服务器、电台、DLNA。

### 3.2 差距矩阵

| 功能 | Feishin | Supersonic | Music One | 结论 |
| --- | --- | --- | --- | --- |
| 循环模式 关/列表/单曲 | 有 | 有 | 无；始终回绕 | **P0 必须补** |
| 随机播放（保留原序可还原） | 有 | 有（双队列） | 无 | **P0 必须补** |
| 队列：下一首播放 / 加入队尾 | 有 | 有 | 无；点歌即替换队列 | **P0 必须补** |
| 队列：移除 / 清空 / 移动排序 | 有 | 有（移除/清空） | 无 | **P0 必须补**（移动可简化为顶/底或上移/下移） |
| 队列持久化含当前曲目与进度 | 有 | 有（含服务端保存） | 仅顺序 | **P0 必须补**（先本地，服务端保存 P2） |
| 播完队列末尾即停 | 有 | 有 | 无（回绕到第一首） | **P0 必须补**（作为循环=关的语义） |
| 歌曲右键菜单 | 有 | 有 | 无 | **P0 必须补** |
| 歌单 CRUD / 加减歌 | 有 | 有 | 只读 | **P0 必须补** |
| 歌单公开/描述/封面 | 有 | 公开/描述 | 无 | 名称/描述/公开 P0；封面 P2 |
| 收藏专辑与艺术家 | 有 | 有 | 仅歌曲 | **P0 必须补** |
| 收藏页分类型 | 有（歌曲/专辑/艺术家） | 有（专辑/艺术家/歌曲） | 仅歌曲 | **P0 必须补** |
| 星级评分 1–5 | 有 | 有 | 无 | P1 |
| 列表排序（标题/艺术家/专辑/时长/年份） | 有 | 有 | 无 | P1 |
| 专辑筛选（年份/流派/收藏） | 有 | 有 | 无 | P1 |
| 流派页 / 按流派浏览 | 有 | 有 | 无 | P1 |
| 最近播放 / 最常听 / 最近添加 / 随机 | 有（Home） | 有（随机专辑/歌曲） | 无 | P1（Navidrome `getAlbumList2` 的 `recent/newest/frequent/random` 即可） |
| 曲目信息 / 查看专辑艺术家跳转 | 有 | 有 | 详情可进，但列表无右键入口 | P1（随 F2 菜单一起做） |
| 暂停于当前曲后 / 睡眠定时 | 有 | 有（暂停于当前曲后） | 无 | P1 |
| 播放速度 | 有 | 无 | 无 | P2 |
| ReplayGain | 有 | 有 | 无 | P2（需确认 Navidrome LAME 标签） |
| 交叉淡入淡出 | 有 | 无 | 无 | P2（与「纯听歌」可有可无） |
| 自定义/全局快捷键 | 有（可配） | 固定少量 | 固定 8 个 | P2（先补循环/随机切换键即可） |
| 15 段均衡器 / AutoEQ | 有 | 有 | 无 | 不做（第一阶段不做，定位不符） |
| 波形进度条 | 有 | 有 | 无 | 不做（成本高、收益低） |
| 自动 DJ / 相似歌曲续播 | 有 | 有 | 无 | P2（可复用 `getSimilarSongs2`） |
| 在线歌词（LRCLIB 等） | 有 | 有 | 无（既定不做） | 不做 |
| 网络电台 | 有 | 有 | 无 | P2 |
| 下载 / 离线缓存 | 有 | 有（`audiocache.go`） | 无 | P2 |
| 分享链接 | 有 | 有 | 无 | P2 |
| 多服务器 / Jellyfin | 有 | 有 | 单 Navidrome | 不做 |
| DLNA / 远程控制 / Discord RPC / 标签编辑 / 文件夹 / 服务端 jukebox | 有 | 部分 | 无 | 不做 |

---

## 4. 各功能实现要点（对齐 Navidrome 0.66.0 / Subsonic 接口）

以下只列 Music One 需要落地的接口与数据，不涉及参考项目代码。

### 4.1 播放模式与队列（F1）

- 数据结构：保留「原始顺序 `base_order`」和「播放顺序 `play_order`」两份，`shuffle` 只重排 `play_order`；关闭随机时 `play_order = base_order`，当前曲位置按曲目索引找回（同 Supersonic 的双队列、Feishin 的 `queue.shuffled` 映射思路）。
- 循环语义：`Repeat::Off` 播到队尾停止（不自动切回第一首，手动点下一首仍按列表边界处理或回绕需明确，建议手动下一首到末尾也停）；`Repeat::All` 队尾回第一首；`Repeat::One` 当前曲单曲循环。
- 队列操作 API：`play_now(list, start_idx)`、`play_shuffle(list, start_idx)`、`play_next(track)`、`add_to_queue(track)`、`remove_at(pos)`、`clear()`、`move(pos, to)`、`set_repeat`、`set_shuffle`。
- 持久化升级 `queue.json`：`track_keys` + `base_order`（或原序 keys）+ `shuffled_keys` + `current_key` + `position_secs` + `repeat` + `shuffle`；启动时映射回曲库并恢复位置，歌曲缺失自动跳过，当前曲缺失回退到第一首暂停。
- 队列页（`NavView::Queue`）：当前曲高亮、右键或按钮移除、清空队列确认、拖拽或上移/下移即可；播放条附近补循环/随机两个切换按钮（图标 + 状态色 + tooltip）。

### 4.2 右键菜单（F2）

- GPUI 0.3.0 无现成系统右键菜单组件时，建议用应用内浮层（绝对定位的 `div` + 点击外部关闭 + 视口边缘翻转），与现有主题一致、便于键盘与后续 UI 打磨复用。
- 歌曲项：立即播放、下一首播放、加入队列、随机播放（当前列表）、收藏/取消收藏、加入歌单…（子面板）、查看专辑、查看艺术家、查看信息。
- 专辑/艺术家卡片：播放全部、随机播放、下一首播放、加入队列、收藏/取消收藏（随 F4）。
- 播放条/正在播放：收藏、查看专辑/艺术家、复制曲目信息（可选）。

### 4.3 歌单管理（F3）

- 接口（已在 Feishin/Supersonic 源码中确认）：`createPlaylist`、`updatePlaylist`（可传 `playlistId`、`name`、`comment`、`public`、`songIdToAdd`、`songIndexToRemove`）、`deletePlaylist`、`getPlaylist`。
- UI：歌单页「新建歌单」按钮；歌单详情页「编辑信息」「删除歌单」「添加歌曲」「移除选中」；右键「加入歌单…」弹层（可搜索歌单，重复曲目提示跳过或允许重复——建议默认跳过并提示，与 Supersonic/Feishin 常见行为一致；Navidrome 本身允许重复，需在实现前定选）。
- 队列「另存为歌单」：把当前队列曲目写入新歌单（`createPlaylist` 带 `songId` 列表）。
- 写操作后刷新本地 SQLite 对应歌单或触发一次轻量同步，并在失败时给出明确错误提示。

### 4.4 收藏扩展（F4）

- `star` / `unstar` 已支持 `songId`，扩展 `albumId` / `artistId` 参数；`getStarred` 同时解析 `starred` 下的 `song`、`album`、`artist` 三段。
- 本地缓存 `library.db` 增加收藏专辑 ID / 艺术家 ID 表，或扩展 `favorites` 表带类型字段。
- 收藏页顶部三段切换「歌曲 / 专辑 / 艺术家」；专辑详情页、艺术家详情页加收藏按钮；现有播放条爱心仍只对应歌曲。

### 4.5 浏览与续播（F5）

- 排序：全部歌曲支持按标题/艺术家/专辑/时长/年份点击表头正反排序；专辑支持按名称/艺术家/年份/最近添加排序。
- 筛选：专辑页按年份区间、流派、仅收藏筛选；歌曲页按收藏筛选（可选加入流派）。
- 首页或浏览入口：复用 `getAlbumList2` 的 `recent`（最近添加）、`frequent`（最常听）、`random`（随机专辑），实现成本低；`getGenres` + `getSongsByGenre` 做流派页。
- 启动恢复：见 4.1。
- 暂停于当前曲后：队列页或播放条菜单提供开关，到当前曲结束暂停。
- 可选快捷键：`S` 切换随机、`R` 切换循环（避免与输入框冲突，输入框聚焦时不拦截）。

---

## 5. 第一阶段实施顺序与验收要点

| 批次 | 范围 | 验收要点 |
| --- | --- | --- |
| F1 | 队列内核 + 播放模式 + 持久化 | 单曲循环/列表循环/关循环行为正确；随机开启后再关闭，队列恢复原序且当前曲不变；播完末尾按循环模式停止或回绕；重启后回到上次曲目与进度；队列页可移除/清空/调整顺序；单元测试覆盖双队列映射与恢复 |
| F2 | 应用内右键菜单 + 播放入口 | 歌曲/专辑/艺术家/队列项右键菜单可用；下一首播放插入正确位置；加入队尾不打断当前播放；点击外部/Esc 关闭；输入框聚焦不误触快捷键 |
| F3 | 歌单 CRUD + 加歌/移除 + 队列另存 | 新建/重命名/公开切换/删除在 Navidrome 落库并同步回本地；加入歌单弹层可搜索；队列另存为歌单成功；失败有可读错误 |
| F4 | 专辑/艺术家收藏 + 收藏页三栏 | 收藏/取消收藏在 Navidrome 生效（重启/全量同步后仍在）；收藏页三段切换与空状态正常；播放条歌曲爱心不回归 |
| F5 | 排序筛选 + 流派/最近/随机 + 暂停于当前曲后 | 表头排序与筛选组合正确；最近添加/最常听/随机曲目可播；流派页可进入并播放；暂停于当前曲后在当前曲结束生效 |

每批沿用既定流程：本地编译 + `cargo test` + 主显示器实机验证 + 更新 `docs/BATCHx_REPORT.md` + 本地提交；按用户要求推送 `https://github.com/zflgm/music-one` 的 `main`。

---

## 6. 需要用户拍板的问题

1. **第一阶段范围**：是否按 F1–F5 全做，还是先做 F1–F4（把 F5 的排序筛选/流派/最近留到下一批）？建议 F1–F4 先闭环，F5 视验证后的手感再定。
2. **歌单重复曲目**：同一首歌重复加入同一歌单时，是「默认跳过并提示」还是允许重复？建议默认跳过。
3. **星级评分**：是否纳入第一阶段？Navidrome 支持 `setRating`，但界面需要星级控件与筛选配合，建议放 F5 或之后。
4. **随机播放的范围**：Shuffle 只支持「打乱当前队列」，还是也要在全部歌曲页提供「随机播放全部」按钮？建议两者都要，后者只是「以全库为队列并开启随机」的快捷入口。

---

## 7. 说明

- 参考仓库均为 GPL-3.0，本报告只记录功能行为、接口与交互结论；Music One 不复制参考项目任何源码、文案或资源。
- `refs/` 在项目仓库外，未纳入 Git；报告与后续实现不依赖其存在。
