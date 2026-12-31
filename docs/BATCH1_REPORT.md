# Batch 1 自测报告

- 日期：2026-12-31
- 项目：Music One（`C:\Users\user\Doubao\chats\2026-12-31\new-chat-10\music-one`）
- 阶段：正式工程骨架 + 深色界面壳（模拟数据）

## 完成内容

1. 新建独立正式工程 `music-one`（单 crate 多模块：`core` / `player` / `ui`），继续锁定 `gpui = "=0.3.0"`、`gpui_platform = "=0.3.0"`、`libmpv2 = "=7.0.1"`，复用 `vendor/mpv` 与 `.cargo/config.toml`。
2. 图标：保留 `assets/musicone.svg` 原稿，栅格化生成 `musicone.png`（256×256）和 `musicone.ico`（PNG 封装，供 Batch 6 嵌入 exe）；界面内使用 PNG 显示彩色 Logo。
3. `core` 模块：
   - `config.rs`：JSON 配置读写，默认深色、音量 65%、窗口 1280×820；包含 `NavidromeConfig`（地址/用户名，不含密码）；配置损坏时备份为 `config.json.broken` 并重建。
   - `log.rs`：单一日志文件 `logs/music-one.log`，UTC 时间戳。
   - `models.rs`：`SourceKind`（本地 / Navidrome / LX Music 音源）、`Track`、`Album`、`Artist`、`Playlist`、时长格式化。
   - `source.rs`：`MusicSource` trait（预留本地与 Navidrome 曲库源）。
   - `demo.rs`：128 首模拟歌曲。
4. `player` 模块：`PlaybackEngine` trait + `MockEngine`（模拟进度推进、暂停/继续、切歌、自动下一首）；保留 libmpv 依赖与类型占位，启动时不初始化音频副作用。
5. `ui` 模块：
   - 深色主题色板、单色 SVG 图标（14 个）。
   - 左侧导航：全部歌曲、专辑、艺术家、歌单、收藏、队列、设置；当前项红色强调 + 歌曲数量徽标。
   - 顶部栏：页面标题、副标题、搜索框样式（带 `Ctrl K` 提示，暂不接收输入）。
   - 全部歌曲页：128 行 `uniform_list` 虚拟列表，列展示序号/歌曲/艺术家/专辑/时长；当前播放行高亮并在序号处显示音符图标。
   - 其它导航页：空状态占位说明；设置页只读展示配置、组件版本与文件路径。
   - 底部播放条：Logo 封面位、歌名/歌手·专辑、上一首/播放暂停/下一首、进度条与时间、音量显示。
6. 原生标题栏：通过 Windows 11 DWM 属性把标题栏设为 `#13151B` 深色底 + `#ECF0F6` 标题文字，与应用配色一致。

## 自测结果

### 编译与单元测试

- `cargo build --offline`：通过，无警告。
- `cargo test --offline`：7 个测试全部通过。
  - `core::config`：默认配置、配置往返、密码不落盘、异常数值归一化（3 个）
  - `core::models`：时长格式化（1 个）
  - `core::demo`：模拟曲目数量、ID 唯一、时长有效（1 个）
  - `player::engine`：模拟播放推进/暂停/结束、seek 夹紧与音量范围（2 个）

### 界面与交互（主显示器 1920×1080，窗口 1280×820）

- 启动窗口位于主显示器 `L=312 T=87 R=1608 B=946`，未占用副屏。
- 主界面、底部播放条、深色标题栏渲染正常，中文字体正常（微软雅黑）。
- 点击列表第 2 行（晴天）：底部显示「晴天 / 周杰伦 · 叶惠美」，按钮变为暂停图标，进度从 00:00 开始推进；日志记录 `（模拟）播放：周杰伦 - 晴天`。
- 点击导航「专辑」：切换到空状态占位页；点击「设置」：展示只读配置卡片与路径。
- 在设置页点击「下一首」：底部切到「富士山下 / 陈奕迅 · What's Going On...?」，进度归零并重新推进。
- 列表滚动：滚轮向下滚动到第 21–34 行，虚拟列表渲染正常。
- 缩到最小尺寸（客户区约 1024×660）：侧栏、列、底部播放条布局完整无遮挡。
- 配置生成：`config.json` 包含 theme/volume/window/navidrome/local_library，不含任何 password 字段。
- 测试结束后已关闭 `music-one` 进程。

## 截图

- `docs/screenshots/batch1-main.png`：主界面（深色标题栏）
- `docs/screenshots/batch1-playing.png`：点击歌曲后的播放状态
- `docs/screenshots/batch1-settings.png`：设置页
- `docs/screenshots/batch1-min-size.png`：最小窗口尺寸布局

## 已知限制（按计划留待后续批次）

- 列表为模拟数据，未连接 Navidrome（Batch 2）。
- 播放为 `MockEngine` 模拟，不出声；未接 libmpv（Batch 3）。
- 搜索框仅样式，不响应输入（Batch 4）。
- 音量条只读展示，没有滑块交互（Batch 3 接入真实播放后补全）。
- 专辑/艺术家/歌单/收藏/队列页目前是占位页（Batch 2–4）。
- exe 尚未嵌入应用图标资源，等 Batch 6 打包时通过 Windows 资源脚本嵌入 `assets/musicone.ico`。
