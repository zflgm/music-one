# Music One

纯听歌的 Windows 桌面音乐客户端，基于 **Rust + GPUI + libmpv**，界面风格简洁，默认深色主题。

![Music One 主界面](docs/screenshots/batch1-main.png)

## 当前进度

| 批次 | 内容 | 状态 |
| --- | --- | --- |
| Batch 0 | 技术验证（GPUI + libmpv） | ✅ 已完成 |
| Batch 1 | 正式工程骨架 + 深色界面壳（模拟数据） | ✅ 已完成 |
| Batch 2 | 连接 Navidrome（Subsonic API / SQLite 缓存 / 凭据存储） | ⏳ 待开始 |
| Batch 3 | 真正听歌（libmpv 播放、队列、自动下一首、seek、音量） | 计划中 |
| Batch 4 | 曲库功能（搜索、专辑/艺术家页、歌单、收藏、scrobble） | 计划中 |
| Batch 5 | 听歌体验（封面缓存、本地歌词、浅色主题、快捷键、托盘、媒体键、迷你模式） | 计划中 |
| Batch 5.5 | LX Music 兼容自定义音源（独立模式，需单独评估） | 计划中 |
| Batch 6 | 打包交付（安装包或绿色版 + `libmpv-2.dll`、图标、README） | 计划中 |

详细自测记录见 [docs/BATCH1_REPORT.md](docs/BATCH1_REPORT.md)。

## 曲库与音源

- **本地曲库**：本地文件夹里的音频文件。
- **Navidrome**：家用 NAS 上的 Navidrome（Subsonic / OpenSubsonic API），曲库真相源。
- **自定义音源（LX Music 兼容）**：类似洛雪音乐的自定义音源脚本，后续作为独立音源模式接入，不混入曲库模型。

> 客户端 SQLite 只是缓存与状态持久化，不是曲库真相源；密码不会写入配置文件或日志。

## 技术栈

- Rust 1.101.0（`x86_64-pc-windows-msvc`，edition 2024）
- UI：`gpui = "=0.3.0"`、`gpui_platform = "=0.3.0"`（纯 GPUI 自绘，不引入组件库）
- 音频内核：`libmpv2 = "=7.0.1"` + `vendor/mpv/libmpv-2.dll`
- 配置：JSON（`%APPDATA%\MusicOne\config.json`，可用 `MUSIC_ONE_HOME` 覆盖）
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
│  ├─ player/      PlaybackEngine trait 与 MockEngine
│  └─ ui/          主题、图标、GPUI 界面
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

## 说明

- Batch 1 的播放是 `MockEngine` 模拟进度，不加载真实音频；Batch 3 接入 libmpv 播放。
- 顶部搜索框目前只是样式，不接收输入；Batch 4 实现真实搜索。
- `vendor/mpv/libmpv-2.dll`（约 117 MB）超出 GitHub 单文件限制，不纳入 Git；本地保留在 `vendor/mpv/`，后续可在 Release 或文档中提供下载方式。
- 当前没有 Git 远端仓库；等正式发版时再建 GitHub 仓库并推送。
