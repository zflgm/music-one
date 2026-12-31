# Music One · Batch 2 自测报告

> 日期：2026-12-31
> 范围：设置页连接信息编辑 + Navidrome 认证/测试连接 + 全量同步 + SQLite 本地缓存 + 全部歌曲页展示真实曲库
> 状态：代码完成并通过本地构建、单元测试与 mock Navidrome 实机 GUI 自测；真实 NAS 曲库需用户在设置页输入自己的 Navidrome 密码后做一次真机同步确认。

## 1. 本批目标与边界

- 只接入 **Navidrome（Subsonic / OpenSubsonic API）**；本地曲库放到 Batch 2.5，LX Music 兼容自定义音源放到 Batch 5.5。
- 主界面**不新增空状态和连接提示**；连接入口和说明全部放在设置页。
- 密码采用 Windows DPAPI 加密保存，不写入配置、日志、源码或文档；真实密码由用户在设置页输入。
- 按用户要求拆分 UI 模块，避免单文件堆积。
- 播放仍是 `MockEngine` 模拟进度，真实出声在 Batch 3。

## 2. 新增与改动模块

| 模块 | 职责 |
| --- | --- |
| `src/core/credential.rs` | Windows DPAPI（`CryptProtectData` / `CryptUnprotectData`）加密保存密码，密文位于 `%APPDATA%\MusicOne\credential.dat`，绑定当前 Windows 用户；支持保存、读取、清除 |
| `src/core/navidrome.rs` | 服务器地址规范化与校验；salt + MD5 token 认证；`ping` / `getAlbumList2` / `getAlbum`；超时与中文错误信息；容错 JSON 解析 |
| `src/core/library.rs` | SQLite（WAL、bundled）缓存：`meta` / `artists` / `albums` / `tracks` 表；事务化快照替换；按艺术家/专辑/碟号/曲目号排序读取；缓存统计 |
| `src/core/sync.rs` | 同步编排：ping → 分页拉取专辑列表（每页 500，上限 100000 张）→ 逐张拉取专辑详情聚合艺术家/专辑/歌曲 → 写入 SQLite；带阶段与进度回调；网络阶段失败不破坏旧缓存 |
| `src/core/clock.rs` | 同步时间格式化（Unix 秒 → 本地 `YYYY-MM-DD HH:MM`） |
| `src/ui/app.rs` | 精简为协调层：应用状态、启动加载、后台任务通道、200ms ticker 驱动模拟播放与进度轮询 |
| `src/ui/app/sidebar.rs` | 左侧导航与底部状态卡（预览数据 / Navidrome 曲库与上次同步时间） |
| `src/ui/app/views.rs` | 顶部栏副标题、歌曲虚拟列表、占位页文案 |
| `src/ui/app/player_bar.rs` | 底部播放条 |
| `src/ui/app/settings_form.rs` | 设置表单纯数据模型：三字段焦点/光标/选区/IME 预编辑状态、编辑与剪贴板操作、密码掩码、已保存密码回退，含 7 个单元测试 |
| `src/ui/app/text_input.rs` | 基于 GPUI `EntityInputHandler` 的文本输入接入、输入框单行渲染（光标/选区/预编辑/横向滚动）与点击坐标换算 |
| `src/ui/app/settings.rs` | 设置页渲染与交互：测试连接、保存并同步、后台线程、状态与进度展示、只读信息卡、文件位置卡、自动后台同步 |

其他改动：`models.rs` 扩展 `artist_id` / `disc_number` / `cover_art_id` / `SourceKind`；`config.rs` 增加凭据与曲库缓存路径；`theme.rs` 增加成功/失败/警告色；`Cargo.toml` 新增 `md-5 = "=0.10.6"`、`rusqlite = "=0.37.0"`（bundled）、`ureq = "=2.12.1"`（json）、`url = "2"`。

## 3. 关键实现说明

### 3.1 连接与认证

- 服务器地址自动补全 `http://` 并校验协议、主机，拒绝带 query/fragment 的地址。
- 认证使用 Subsonic `u`、`t = md5(password + salt)`、`s`、`v=1.16.1`、`c=MusicOne`、`f=json`。
- HTTP 使用 `ureq`，20 秒超时；常见错误码映射为中文提示（如 40 → “用户名或密码错误”）。

### 3.2 同步与缓存

- 缓存表：`artists`、`albums`、`tracks`（`tracks` 以 `(source, id)` 为复合主键），`meta` 记录 `last_sync_at`、`server_url`、`server_version`。
- 所有写入在单个 SQLite 事务中完成，失败回滚，旧缓存保留。
- 同步过程中 UI 不停顿：阶段文案包括“正在连接服务器…”“正在获取专辑列表…”“正在同步专辑 x/y…”“正在写入本地缓存…”，期间“测试连接 / 保存并同步”按钮禁用。
- 同步完成后主界面刷新为真实缓存歌曲；左侧状态卡显示“Navidrome 曲库 / N 首歌曲 / 上次同步 …”。
- 没有本地缓存时主界面继续展示 128 首预览歌曲（不出现空状态）。

### 3.3 凭据与配置

- 密码经 DPAPI 加密写入 `credential.dat`（先写临时文件再替换），配置文件 `config.json` 只保存服务器地址、用户名等非敏感信息。
- 设置页密码框留空表示沿已保存密码；输入新密码并保存时重新加密覆盖。
- 启动时若已有保存的连接和密码但本地缓存为空，会自动在后台同步一次。

## 4. 验证结果

### 4.1 自动化测试与构建

- `cargo build`：通过，0 警告。
- `cargo test`：34 个测试全部通过，覆盖配置、时钟、模拟数据、数据模型、Navidrome（含 token 已知向量、mock HTTP、JSON 解析与错误映射）、SQLite 缓存、DPAPI 往返与落盘、同步全流程与失败保留旧缓存、MockEngine、设置表单编辑/选区/剪贴板/IME/掩码/回退密码。
- 额外验证：设置 `MUSIC_ONE_TEST_NAVIDROME_URL` 时针对真实 `http://navidrome.example.com:4533` 使用错误凭据返回“用户名或密码错误”（未接触真实账号密码）。

### 4.2 实机 GUI 自测（主显示器，测试数据隔离在临时 `.run-home`）

使用本地 Node mock Navidrome（4 张专辑 / 8 首歌 / 3 位艺术家）完成全链路验证：

| 检查项 | 结果 |
| --- | --- |
| 打开设置页：服务器地址默认回填、输入框/按钮/提示/只读信息/文件位置卡渲染正常 | 通过（`batch2-settings.png`） |
| 输入 URL/用户名/密码，密码显示为掩码，输入框聚焦有描边，支持粘贴、Tab 切换、Enter 提交 | 通过 |
| 点击“测试连接”（正确凭据）：绿色提示“连接成功：navidrome 0.66.0-mock（API 1.16.1）” | 通过（`batch2-test-ok.png`） |
| 点击“测试连接”（错误密码）：红色提示“连接测试失败：用户名或密码错误” | 通过（`batch2-test-fail.png`） |
| 点击“保存并同步”：按钮变“同步中…”并禁用，状态行显示“正在同步专辑 x/y …” | 通过（`batch2-syncing.png`） |
| 同步完成：提示“同步完成：8 首歌曲 · 4 张专辑 · 3 位艺术家”，缓存概况与上次同步时间更新，密码状态“已保存（Windows DPAPI 加密）” | 通过（`batch2-synced.png`） |
| 全部歌曲页展示真实缓存歌曲（Beyond / 周杰伦 / 陈奕迅，8 首），副标题“共 8 首歌曲 · 来源：Navidrome · 上次同步 …”，状态卡更新 | 通过（`batch2-songs.png`） |
| 退出重启：设置页回显服务器地址/用户名，密码框占位“已保存密码，留空保持不变”，离线直接读取缓存曲库 | 通过 |
| 删除缓存后重启：检测到已保存连接，后台自动同步，期间界面不卡死；完成后主界面/状态卡自动切到真实曲库 | 通过 |
| 最小窗口约 1024×660：设置页表单不折行、不溢出，内容区可滚轮滚动到“外观与播放 / 文件位置”卡片 | 通过（`batch2-min-size.png`） |
| 真实缓存歌曲行点击：底部播放条显示对应歌曲并开始模拟播放 | 通过 |
| 配置文件检查：`config.json` 不含密码；日志不出现密码；`credential.dat` 为 DPAPI 密文 | 通过 |

测试结束后已关闭 `music-one.exe` 与 mock 服务，删除临时 `.run-home`、截图草稿与日志文件。

## 4.1 设置页输入框修复（用户反馈后补充）

- **问题核实**：旧版只用 `on_key_down` 手写了输入逻辑，没有接入 GPUI 文本输入通道（`EntityInputHandler` + `window.handle_input`），也没有光标/选区/IME 状态；实测删除键 `Delete`、`Ctrl+A`、`Ctrl+C`、`Ctrl+X` 均无效，`Ctrl+V` 只会追加到末尾，`Backspace` 只能删末尾字符、无法定点删除。用户反馈基本属实。
- **框架调研结论**：GPUI 0.3.0 不提供内置输入框控件，标准文本输入需要应用实现 `EntityInputHandler` 并在绘制时 `window.handle_input(...)` 注册；此前是把这层能力漏掉了。
- **修复内容**：
  - 设置表单新增光标、选区与 IME 预编辑状态，支持 `Backspace/Delete`（含 Ctrl 按词删除）、方向键/`Home/End` 移动光标、`Shift` 选区、全选/复制/剪切/粘贴、点击定位光标、双击全选、按字符宽度横向滚动、密码掩码与中文粘贴。
  - 实现 `EntityInputHandler` 并通过 `window.handle_input` 接入系统字符输入。
  - 地址/用户名/密码是纯 ASCII 字段，这三个字段关闭平台 IME 组合（中文仍可粘贴），避免中文输入法开启时吞掉 `Ctrl+A/C/V`、方向键和 `Delete`。
- **验证**：34 个单测通过；在隔离数据目录实机验证直接输入、`Backspace/Delete`、`Home/End`、`Ctrl+A`、替换选区、`Ctrl+C/X/V`、`Shift` 选区、双击全选、长文本滚动、密码掩码与 Tab 切换。
- **光标闪烁**：主界面 200ms ticker 中按约 530ms 翻转输入框光标可见性；聚焦、点击、按键、粘贴与文本变化时重置为可见。
- **真实 Navidrome 同步修复**：Navidrome 0.66.0 的 `getAlbumList2` 不接受 `type=alphabetical`（返回 `type 'alphabetical' not implemented`，该值只属于旧版 `getAlbumList`），已改为合法值 `alphabeticalByName`；实机同步成功（4991 首歌曲、2986 张专辑、1097 位艺术家，服务器 0.66.0）。

## 5. 已知限制与待办

- **真实 Navidrome 同步尚未用真实凭据验证**：mock 响应按 Navidrome 0.66.0 的 Subsonic 字段构造，代码对可选字段做了容错；下一步由用户在设置页填入 `http://navidrome.example.com:4533` 与自己的账号密码，点击“测试连接 / 保存并同步”，再检查全部歌曲页是否出现完整曲库（约 5010 首）。若字段有差异，日志中只会出现错误信息，不会记录密码。
- 播放仍为 `MockEngine` 模拟进度，不加载音频（Batch 3 接入 libmpv 与 Subsonic `stream` URL）。
- 专辑 / 艺术家 / 歌单 / 收藏 / 队列页面仍是占位页（Batch 4）；顶部搜索框仅样式（Batch 4）。
- 当前设置页未提供“清除已保存密码”按钮（`CredentialStore::clear_password` 已实现备用）。
- 密码输入框允许 Ctrl+C/Ctrl+X 复制剪切明文（与常见密码框的禁止复制惯例不一致，后续可加保护）；暂未实现撤销/重做、鼠标拖拽选区、右键菜单；点击定位光标使用近似字宽，约有 1 个字符误差。
- 曲库同步目前是全量拉取所有专辑详情，真实 5000 首曲库首次同步耗时会比 mock 长，已通过进度文案反馈；如过慢可在后续批次改为更高效的接口组合或增量同步。

## 6. 下一步建议

1. 用户在本机用真实 Navidrome 账号验证同步（只需在设置页输入，密码不进入聊天或文件）。
2. 确认后进入 **Batch 3：真正听歌** —— `MpvEngine` 替换 `MockEngine`，用 Subsonic `stream` 带认证 URL 加载音频，接播放/暂停、切歌、seek、音量、队列与自动下一首。
3. Batch 2.5（本地曲库）与 Batch 4（搜索/专辑/艺术家/歌单/收藏/scrobble）按路线图推进。
