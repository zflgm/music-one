# Music One · Batch 5 报告（听歌体验）

日期：2026-12-31
范围：封面磁盘缓存、歌词（Navidrome 接口 + 本地 LRC 缓存）、浅色主题与跟随系统、全局快捷键、系统托盘与媒体键、迷你模式。

## 1. 本轮实现

### 封面缓存

- 新增 `core/covers.rs`：封面磁盘缓存目录 `%APPDATA%\MusicOne\covers`，缓存键为 `md5("cover:<id>")`，按魔数 / Content-Type 保存为 jpg / png / webp / gif，单张上限 8 MiB；含 2 项单测。
- `core/navidrome.rs` 新增 `get_cover_art(cover_id, size)`。
- `ui/app/cover_ui.rs` 新增 `cover_thumbnail(cover_id, size, fallback_icon)`：未命中缓存时入队，最多 4 个并发后台下载 128px 缩略图；`WorkerEvent::CoverReady` 回填并刷新界面；失败记入 `failed` 不再重试。
- 已接入全部歌曲行、搜索结果行、专辑 / 搜索专辑行（36px）、专辑详情头（64px）与底部播放条当前歌曲封面（54px）。

### 歌词

- 新增 `core/lyrics.rs`：LRC 解析、按播放位置取当前行、序列化为 LRC；含 3 项单测。
- `core/navidrome.rs` 新增 `get_lyrics_text(song_id)`，调用 OpenSubsonic `getLyricsBySongId`，解析 `lyricsList.structuredLyrics[].line[{start, value}]`，优先选择带时间轴的歌词。
- `ui/app.rs`：播放时先读 `%APPDATA%\MusicOne\lyrics\<md5>.lrc` 本地缓存，无缓存则后台请求并写回缓存；`WorkerEvent::LyricsLoaded` 回填界面。
- `ui/app/lyrics_panel.rs`：右侧 320px 歌词面板，`uniform_list` 虚拟列表 + 当前行自动居中滚动；同步歌词当前行高亮、点击歌词行跳转播放进度；支持纯文本歌词、加载中、无歌词三种状态。
- `Ctrl+L` 或播放条「歌词」按钮切换显示 / 收起。

### 主题（浅色 / 深色 / 跟随系统）

- 重写 `ui/theme.rs`：由编译期常量改为运行时全局色板（`AtomicBool LIGHT` + `pick(dark, light)`），补全浅色色板与 `titlebar_colors()`。
- 设置页新增「主题」三个按钮（深色 / 浅色 / 跟随系统），切换后立即保存配置并刷新界面与系统标题栏。
- `attach_window` 注册窗口外观观察器：跟随系统时响应 Windows 深浅色变化。
- 原生标题栏通过 `platform::main_window_handle()`（按进程 ID 枚举可见窗口）定位主窗口，使用 DWM `DWMWA_USE_IMMERSIVE_DARK_MODE` + 标题栏 / 文字颜色并重设窗口位置强制重绘；深色标题栏 `#13151B`、浅色 `#F8F3F4`。

### 全局快捷键

- `handle_global_shortcut`（`App::intercept_keystrokes`）：
  - `Ctrl+K` 任意状态聚焦搜索框；
  - `Ctrl+L` 歌词面板、`Ctrl+Shift+M` 迷你模式（输入框聚焦时也生效）；
  - 非输入状态：`Space` 播放 / 暂停、`Ctrl+←/→` 上一首 / 下一首、`Ctrl+↑/↓` 音量 ±5%、`M` 静音；
  - 点击歌曲开始播放后会退出搜索 / 设置输入状态，避免后续单键快捷键被输入框吞掉。
- 设置页新增「快捷键」说明卡片，列出全部快捷键与全局媒体键。

### 系统托盘与媒体键（Windows）

- 新增 `platform.rs`（`windows-sys 0.61`）：独立消息线程创建隐藏消息窗口 `MusicOneTrayHost`，嵌入 `assets/musicone.ico` 作为托盘图标（`CreateIconFromResourceEx`，失败回退系统默认图标）+ `Shell_NotifyIconW`；
- 托盘右键菜单：显示主窗口 / 播放暂停 / 上一首 / 下一首 / 退出；左键双击恢复主窗口；
- `RegisterHotKey` 注册全局媒体键 `VK_MEDIA_PLAY_PAUSE` / `VK_MEDIA_NEXT_TRACK` / `VK_MEDIA_PREV_TRACK`，经 `TrayCommand` channel 由界面 ticker 轮询处理；退出前先保存队列。

### 迷你模式

- 新增 `ui/app/mini_player.rs`：420×150 紧凑播放器，包含封面 52px、歌名 / 歌手·专辑、爱心、上一首 / 播放暂停 / 下一首、退出、可点击进度条与歌词按钮（点击歌词会退出迷你并显示歌词面板）。
- `toggle_mini_mode` 保存 / 恢复普通窗口尺寸、调用 `set_always_on_top` 置顶并 `window.resize(420, 150)`；普通模式窗口仍保持 ≥1024×660。

## 2. 自动化验证

- `cargo build`：0 警告。
- `cargo test`：58 项全部通过（Batch 4 的 53 项 + 封面缓存 2 项 + LRC 解析 3 项）。

## 3. 实机验证（真实 Navidrome 0.66.0，4991 首曲库）

测试窗口放在主显示器（1920×1080），验证完成后已关闭测试进程、清理临时截图目录与测试产生的 `queue.json`。

| 项目 | 结果 |
| --- | --- |
| 深色主题与标题栏 | 启动后界面与原生标题栏均为深色（标题栏像素 `19,21,27` = `#13151B`）；截图 `docs/screenshots/batch5-start.png` |
| 浅色主题 | 设置页点击「浅色」后整个界面变浅，标题栏像素 `248,243,244` = `#F8F3F4`；切回深色恢复；截图 `batch5-light-settings.png`、`batch5-dark-settings.png` |
| 封面缓存 | 全部歌曲列表、搜索结果、专辑 / 艺术家列表、播放条当前歌曲封面均正常显示；封面文件写入 `%APPDATA%\MusicOne\covers` |
| 歌词面板 | `Ctrl+L` 与播放条「歌词」按钮可切换右侧歌词面板；《真爱》《晴天》接口返回 `structuredLyrics 数量 0` 时显示「暂无歌词」；播放《遥远的你》时返回 1 段同步歌词并解析 52 行，面板正常滚动高亮当前行；截图 `batch5-lyrics-empty.png`、`batch5-lyrics.png` |
| 歌词接口与缓存 | 歌曲开始播放后请求 `getLyricsBySongId`；有歌词时写回 `lyrics/<md5>.lrc`，再次播放直接读本地缓存 |
| 全局快捷键 | `Space` 暂停 / 继续、`Ctrl+→` 下一首、`Ctrl+↓` 音量 73%→68%、`M` 静音 / 取消静音、`Ctrl+L` 歌词、`Ctrl+Shift+M` 进出迷你模式均通过日志与界面确认 |
| 媒体键 | 模拟 `VK_MEDIA_PLAY_PAUSE` 触发暂停 / 继续，`VK_MEDIA_NEXT_TRACK` 切到下一首，日志确认 |
| 系统托盘 | 日志确认托盘图标添加成功；右键菜单与托盘命令使用与媒体键相同的处理函数（Quit 先保存队列），菜单项人工点击未自动化覆盖 |
| 迷你模式 | `Ctrl+Shift+M` 进入后窗口外框 436×189（内容 420×150），置顶、封面 / 标题 / 控制按钮 / 进度条 / 退出正常，内容垂直居中；`Ctrl+Shift+M` 恢复 1296×859 普通窗口；截图 `batch5-mini.png` |

## 4. 已知限制 / 留待后续

- 服务器歌词依赖 Navidrome 曲库内已有的歌词（内嵌标签或外置 `.lrc`）；当前测试曲库多数歌曲没有歌词，接口正常返回空列表，界面显示「暂无歌词」。在线歌词搜索仍按既定计划不做。
- 托盘菜单项（显示主窗口 / 播放暂停 / 上一首 / 下一首 / 退出）已通过代码共用处理函数，尚未做真实鼠标点击托盘的自动化验证。
- 部分笔记本键盘媒体键需要配合 `Fn` 才能发出标准媒体键码。
- 随机 / 循环播放模式尚未实现，未包含在 Batch 5 清单内，留待后续打磨。
- 设置页 Navidrome 连接区的折叠 / 分区整理属于界面打磨项，按用户要求放在最后统一打磨。
