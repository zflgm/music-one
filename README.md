# Music One

纯听歌的 Windows 桌面音乐客户端，基于 **Rust + GPUI + libmpv**，界面风格简洁，默认深色主题。

![Music One 全部歌曲页](docs/screenshots/batch2-songs.png)

## 当前进度

| 批次 | 内容 | 状态 |
| --- | --- | --- |
| Batch 0 | 技术验证（GPUI + libmpv） | ✅ 已完成 |
| Batch 1 | 正式工程骨架 + 深色界面壳（模拟数据） | ✅ 已完成 |
| Batch 2 | 连接 Navidrome（Subsonic API / SQLite 缓存 / 凭据存储） | ✅ 已完成（mock 全流程验证；真实凭据待用户设置页输入确认） |
| Batch 2.5 | 本地曲库（本地文件夹扫描与浏览） | 计划中 |
| Batch 3 | 真正听歌（libmpv 播放、队列、自动下一首、seek、音量） | 下一步 |
| Batch 4 | 曲库功能（搜索、专辑/艺术家页、歌单、收藏、scrobble） | 计划中 |
| Batch 5 | 听歌体验（封面缓存、本地歌词、浅色主题、快捷键、托盘、媒体键、迷你模式） | 计划中 |
| Batch 5.5 | LX Music 兼容自定义音源（独立模式，需单独评估） | 计划中 |
| Batch 6 | 打包交付（安装包或绿色版 + `libmpv-2.dll`、图标、README） | 计划中 |

详细自测记录见 [docs/BATCH1_REPORT.md](docs/BATCH1_REPORT.md)、[docs/BATCH2_REPORT.md](docs/BATCH2_REPORT.md)。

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
│  ├─ player/      PlaybackEngine trait 与 MockEngine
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
- 自动化测试 28 项全部通过，编译 0 警告；mock Navidrome 全流程实机验证通过，详见 [docs/BATCH2_REPORT.md](docs/BATCH2_REPORT.md)。

## 说明

- 当前播放是 `MockEngine` 模拟进度，不加载真实音频；Batch 3 接入 libmpv 播放并加载 Subsonic `stream` 音频链接。
- 顶部搜索框目前只是样式，不接收输入；Batch 4 实现真实搜索。
- 专辑 / 艺术家 / 歌单 / 收藏 / 队列页在 Batch 2 仍是占位页；歌单、收藏、搜索等在 Batch 4 实现。
- `vendor/mpv/libmpv-2.dll`（约 117 MB）超出 GitHub 单文件限制，不纳入 Git；本地保留在 `vendor/mpv/`，后续可在 Release 或文档中提供下载方式。
- 当前没有 Git 远端仓库；等正式发版时再建 GitHub 仓库并推送。
