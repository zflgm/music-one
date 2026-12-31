# Music One

纯听歌的 Windows 桌面音乐客户端，基于 **Rust + GPUI + libmpv**，界面风格简洁，默认深色主题。

![Music One 全部歌曲页](docs/screenshots/batch2-songs.png)

## 当前进度

| 批次 | 内容 | 状态 |
| --- | --- | --- |
| Batch 0 | 技术验证（GPUI + libmpv） | ✅ 已完成 |
| Batch 1 | 正式工程骨架 + 深色界面壳（模拟数据） | ✅ 已完成 |
| Batch 2 | 连接 Navidrome（Subsonic API / SQLite 缓存 / 凭据存储） | ✅ 已完成（真实 Navidrome 同步 4991 首验证通过） |
| Batch 2.5 | 本地曲库（本地文件夹扫描与浏览） | 计划中 |
| Batch 3 | 真正听歌（libmpv 播放、队列、自动下一首、seek、音量） | ✅ 已完成（真实曲库实机验证） |
| Batch 4 | 曲库功能（搜索、专辑/艺术家页、歌单、收藏、队列持久化、scrobble） | ✅ 已完成（真实曲库实机验证，歌单实机为空状态、接口由单测覆盖） |
| Batch 5 | 听歌体验（封面缓存、本地歌词、浅色主题、快捷键、托盘、媒体键、迷你模式） | ✅ 已完成（真实曲库实机验证，含歌词加载与迷你模式） |
| 功能打磨 F1 | 播放模式与队列（循环三态、随机、队列操作、持久化恢复） | ✅ 已完成（真实曲库实机验证，67 项单测通过） |
| Batch 5.5 | LX Music 兼容自定义音源（独立模式，需单独评估） | 计划中 |
| Batch 6 | 打包交付（安装包或绿色版 + `libmpv-2.dll`、图标、README） | 计划中 |

详细自测记录见 [docs/BATCH1_REPORT.md](docs/BATCH1_REPORT.md)、[docs/BATCH2_REPORT.md](docs/BATCH2_REPORT.md)、[docs/BATCH3_REPORT.md](docs/BATCH3_REPORT.md)、[docs/BATCH4_REPORT.md](docs/BATCH4_REPORT.md)、[docs/BATCH5_REPORT.md](docs/BATCH5_REPORT.md)、[docs/F1_REPORT.md](docs/F1_REPORT.md)。

## 曲库与音源

- **本地曲库**：本地文件夹里的音频文件。
- **Navidrome**：家用 NAS 上的 Navidrome（Subsonic / OpenSubsonic API），曲库真相源。
- **自定义音源（LX Music 兼容）**：类似洛雪音乐的自定义音源脚本，后续作为独立音源模式接入，不混入曲库模型。

> 客户端 SQLite 只是缓存与状态持久化，不是曲库真相源；密码不会写入配置文件或日志。

## 技术栈

- Rust 1.101.0（`x86_64-pc-windows-msvc`，edition 2024）
- UI：`gpui = "=0.3.0"`、`gpui_platform = "=0.3.0"`（纯 GPUI 自绘，不引入组件库）
- 音频内核：`libmpv2 = "=7.0.1"` + `vendor/mpv/libmpv-2.dll`
- 配置：JSON（`%APPDATA%\MusicOne\config.json`，可用 `MUSIC_ONE_HOME` 覆盖），不含密码
- 密码存储：Windows DPAPI 加密（`%APPDATA%\MusicOne\credential.dat`）
- 曲库缓存：SQLite（`rusqlite` bundled，WAL，`%APPDATA%\MusicOne\library.db`）
- 网络：`ureq`（Subsonic API，salt + MD5 token 认证）
- 日志：单一文件 `logs/music-one.log`

## 目录结构

```text
music-one/
├─ assets/
│  ├─ musicone.svg / musicone.png / musicone.ico   应用图标
│  └─ icons/                                       单色 SVG 图标
├─ docs/                                           批次报告与截图
├─ scripts/run-dev.ps1                             开发编译并启动
├─ src/
│  ├─ core/        配置、日志、数据模型、曲库抽象、模拟数据
│  │               navidrome.rs（Subsonic API）、sync.rs（同步编排）、
│  │               library.rs（SQLite 缓存）、credential.rs（DPAPI）、clock.rs
│  ├─ player/      PlaybackEngine trait、MpvEngine（单线程 libmpv）、PlayQueue、resolve_track_uri、MockEngine/UnavailableEngine
│  └─ ui/          主题、图标、GPUI 界面
│     ├─ app.rs                应用状态协调层
│     └─ app/                  sidebar / views / player_bar / settings / settings_form
├─ vendor/mpv/     libmpv 头文件、导入库与 libmpv-2.dll
└─ .cargo/config.toml
```

## 构建与运行

需要已配置好的 MSVC Build Tools 与 Rust 工具链。

```powershell
cargo build --offline
# 运行时 libmpv-2.dll 必须与 exe 同目录
Copy-Item -LiteralPath vendor\mpv\libmpv-2.dll -Destination target\debug\libmpv-2.dll -Force
.\target\debug\music-one.exe
```

或直接使用开发脚本：

```powershell
.\scripts\run-dev.ps1
```

运行单元测试：

```powershell
cargo test --offline
```

## Batch 1 已实现

- 深色主题界面：左侧导航、顶部搜索框（样式）、中间 128 首模拟歌曲虚拟列表、底部播放条。
- 左侧导航：全部歌曲、专辑、艺术家、歌单、收藏、队列、设置。
- 底部播放条：上一首 / 播放暂停 / 下一首、模拟进度推进、自动下一首、音量显示。
- 设置页只读展示当前配置、组件版本和文件位置。
- 配置读写与损坏备份重建；日志写入单一文件。
- 原生标题栏通过 Windows DWM 设为深色，与应用配色一致。

## Batch 2 已实现

- **设置页 Navidrome 连接区**：服务器地址、用户名、密码三个可编辑输入框（基于 GPUI `EntityInputHandler` 接入，支持光标闪烁、点击定位、双击全选、选区、Home/End/方向键、Delete/Backspace、Ctrl+A/C/X/V、粘贴、横向滚动、密码掩码、Tab 切换、Enter 提交；三个 ASCII 字段关闭 IME 组合，中文可通过粘贴输入）；说明文字与“测试连接 / 保存并同步”按钮；成功后展示缓存统计、上次同步时间、服务器版本与密码状态。
- **真实认证与测试连接**：Subsonic salt + MD5 token；中文错误提示（如用户名或密码错误）。
- **全量同步与 SQLite 缓存**：分页拉取专辑列表并逐张获取详情，事务化写入 `artists` / `albums` / `tracks` / `meta`；同步进度实时显示，失败不破坏旧缓存。
- **密码安全**：Windows DPAPI 加密保存，配置文件与日志不出现密码。
- **全部歌曲页展示真实曲库**：同步完成后列表、歌曲数、侧栏状态卡切到 Navidrome 缓存；重启离线读取缓存；无缓存时保留 128 首预览歌曲，不显示空状态；有已保存连接且无缓存时启动后台自动同步。
- **模块化拆分**：`ui/app.rs` 仅保留状态协调，页面拆分到 `ui/app/` 下独立模块。
- 自动化测试 34 项全部通过，编译 0 警告；mock Navidrome 全流程实机验证通过，详见 [docs/BATCH2_REPORT.md](docs/BATCH2_REPORT.md)。

## Batch 3 已实现

- **libmpv 真实播放**：`MpvEngine` 用独立 `mpv-player` 线程独占 mpv handle，UI 通过命令通道与状态快照交互；启动参数 `vo=null`、`ao=wasapi`、`gapless-audio=yes`、`audio-display=no`。
- **Navidrome 音频流**：按歌曲 ID 生成带 salt + MD5 token 的 Subsonic `stream.view` URL（`maxBitRate=0` 请求原始音质，不转码），URL 与密码不写入日志/错误信息。
- **播放控制**：点击歌曲播放、播放/暂停、上一首/下一首（队列首尾循环）、点击进度条 seek、点击音量条调节并记住音量、自然播完自动下一首。
- **队列模块**：`PlayQueue` 维护曲目顺序与当前位置；队列页面展示与持久化留到 Batch 4。
- **错误处理**：解析音频地址失败、libmpv 加载/解码失败时停止播放并在播放条副标题以红色显示中文错误，日志记录原因；初始化失败使用兜底内核避免崩溃。
- **验证**：`cargo build` 0 警告、`cargo test` 44 项全部通过；真实 Navidrome 曲库（4991 首）实机验证播放、暂停、切歌、seek、音量、暂停中切歌、播完自动下一首全部通过，详见 [docs/BATCH3_REPORT.md](docs/BATCH3_REPORT.md)。

## Batch 4 已实现

- **顶部真实搜索框**：支持点击聚焦、`Ctrl+K` 全局聚焦、光标闪烁（仅聚焦时）、选区、Home/End、方向键/Ctrl 按词移动、Delete/Backspace、Ctrl+A/C/X/V、粘贴、中文输入法预编辑与候选窗；`Esc` 清空并退出。
- **搜索结果**：本地实时筛选歌曲（标题/艺术家/专辑）、专辑（名称/艺术家）、艺术家（姓名）；歌曲以全部匹配项作为播放队列（Enter 播放首条），点击专辑/艺术家结果进入详情。
- **专辑页**：2986 张专辑虚拟列表与专辑详情（信息 + 歌曲列表，以本专辑为播放上下文）。
- **艺术家页**：1097 位艺术家虚拟列表与详情（专辑标签可跳转 + 该艺术家歌曲列表）。
- **歌单**：同步 Navidrome `getPlaylists/getPlaylist` 写入 SQLite（`playlists`/`playlist_tracks`），歌单列表与详情按服务端顺序播放；当前账号 0 个歌单，空状态提示重新同步。
- **收藏**：同步 `getStarred2` 到本地 `favorites`；播放条爱心与歌曲行爱心可收藏/取消收藏，后台调用 `star/unstar`，失败回滚；收藏页可播放与取消。
- **队列页面与持久化**：显示队列顺序、当前播放项与序号、点击任意项播放；队列按 `navidrome:<song-id>` 写入 `%APPDATA%\MusicOne\queue.json`，重启后自动映射恢复并跳过已删除歌曲。
- **播放上报**：播放开始时后台 `scrobble(submission=false)`，播放进度达到 `min(50%, 4 分钟)` 时提交一次 `scrobble(submission=true)`。
- **验证**：`cargo build` 0 警告、`cargo test` 53 项全部通过；真实曲库（4991 首）实机验证同步（含新接口）、专辑/艺术家/收藏/队列页面、搜索与快捷键、收藏与取消、队列重启恢复、播放上报，详见 [docs/BATCH4_REPORT.md](docs/BATCH4_REPORT.md)。

## Batch 5 已实现

- **封面磁盘缓存**：`%APPDATA%\MusicOne\covers`，按 `md5("cover:<id>")` 缓存 128px 缩略图；最多 4 并发后台下载，失败不重试；歌曲行、搜索结果、专辑 / 艺术家列表与详情头、播放条均已接入。
- **歌词**：通过 Navidrome `getLyricsBySongId` 获取结构化歌词（LRC），解析 LRC 写入 `%APPDATA%\MusicOne\lyrics` 本地缓存；右侧 320px 歌词面板支持当前行高亮、自动居中滚动与点击歌词行跳转；`Ctrl+L` 或播放条「歌词」按钮切换。
- **浅色主题 / 跟随系统**：运行时深浅色板；设置页主题三按钮立即生效并同步原生标题栏颜色；跟随系统时响应 Windows 外观变化。
- **全局快捷键**：`Ctrl+K` 搜索、`Ctrl+L` 歌词、`Ctrl+Shift+M` 迷你模式、`Space` 播放 / 暂停、`Ctrl+←/→` 上一首 / 下一首、`Ctrl+↑/↓` 音量 ±5%、`M` 静音；点击歌曲后自动退出输入状态。
- **系统托盘与媒体键**：托盘图标（嵌入应用图标）、右键菜单（显示主窗口 / 播放暂停 / 上一首 / 下一首 / 退出）、左键双击恢复主窗口；注册全局媒体键播放暂停 / 上一首 / 下一首。
- **迷你模式**：420×150 紧凑播放器，封面、歌曲信息、收藏、控制按钮、可点击进度条、歌词按钮与退出；窗口置顶，可一键恢复普通窗口。
- **验证**：`cargo build` 0 警告、`cargo test` 58 项全部通过；真实曲库（4991 首）实机验证深 / 浅色标题栏、封面加载、歌词面板（《遥远的你》52 行同步歌词）与空歌词状态、快捷键、媒体键、迷你模式，详见 [docs/BATCH5_REPORT.md](docs/BATCH5_REPORT.md)。

## 功能打磨 F1 已实现：播放模式与队列

- **循环三态**：播放条循环按钮切换 关 / 列表循环（默认）/ 单曲循环；单曲循环图标带“1”角标，中文悬停提示。
- **随机播放**：播放条随机按钮开关；双队列 `PlayQueue` 同时保留原序与随机序，关闭随机后按当前曲恢复原序，不打断当前播放。
- **随机播放全部**：设置页「外观与播放」新增开关（默认关闭）；打开后在「全部歌曲」页顶栏显示“随机播放全部”按钮。
- **队列页操作**：每行支持上移 / 下移 / 移除（不拖拽）；顶部显示循环、随机状态与清空队列（二次确认后停止播放）。
- **持久化恢复**：`queue.json` 保存原序、随机序、当前曲、进度秒数、循环与随机状态；重启定位到上次曲目并暂停在上一进度，点播放继续；兼容旧版队列文件；播放中每 10 秒保存、关闭窗口时保存。
- **内核能力**：`insert_next`（下一首播放）、`append`（加入队尾）已提供，右键菜单入口在 F2 接入。
- **验证**：`cargo build` 0 警告、`cargo test` 67 项全部通过；真实曲库实机验证循环三态、随机还原、队列移动 / 移除 / 清空、重启恢复暂停与继续播放、设置开关与随机播放全部，详见 [docs/F1_REPORT.md](docs/F1_REPORT.md) 与 [docs/F1_QUEUE_PLAYBACK_SCOPE.md](docs/F1_QUEUE_PLAYBACK_SCOPE.md)。

## 说明

- 封面缓存、歌词、浅色主题、快捷键、托盘、媒体键、迷你模式已在 Batch 5 完成。
- 队列页支持上移 / 下移 / 移除单首 / 清空与循环 / 随机模式；拖拽排序、多选批量操作与队列云端同步不在当前阶段。
- 无缓存时的 128 首预览歌曲没有真实音频，点击会在播放条提示先连接 Navidrome 同步曲库。
- `vendor/mpv/libmpv-2.dll`（约 117 MB）超出 GitHub 单文件限制，不纳入 Git；本地保留在 `vendor/mpv/`，后续可在 Release 或文档中提供下载方式。
- 远端仓库：`https://github.com/zflgm/music-one`（公开，`main` 分支）。
- 第一阶段功能打磨的参考项目源码级盘点与差距报告见 [docs/REFERENCE_FEATURE_ANALYSIS.md](docs/REFERENCE_FEATURE_ANALYSIS.md)。
