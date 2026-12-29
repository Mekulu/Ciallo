<div align="center">
  <img src="assets/icons/ciallo.svg" width="100" height="100" alt="Ciallo">
  <h1>Ciallo</h1>
  <p><strong>Windows 多岛桌面交互与 AI Agent 控制台</strong></p>
  <p>主岛、多侧岛与任务栏胶囊协同工作——实时接管 AI Agent 审批与进度，聚合消息与工作流，原生液态玻璃渲染。</p>
  <p>
    <a href="https://github.com/Mekulu/Ciallo/releases/latest"><strong>下载 Windows x64 版</strong></a> ·
    <a href="#多岛系统archipelago">多岛系统</a> ·
    <a href="#ai-agent-全链路协同">AI Agent 协同</a> ·
    <a href="#界面材质与桌面工作台">界面与工作台</a> ·
    <a href="#上手指南">上手指南</a> ·
    <a href="https://github.com/Mekulu/Ciallo/issues">反馈问题</a>
  </p>
  <img src="docs/images/archipelago-islands.png" width="860" alt="Ciallo 多岛系统：中央主岛与左右独立侧岛（微信、Agent 聚合、邮件、QQ）并行协作">
</div>

> Ciallo 基于 **[Pengjie Zhou 的 Wakuwaku](https://github.com/zhoupengjie/wakuwaku)** 开发，是独立维护的衍生项目。感谢原作者以 MIT 许可开源 Windows 桌面交互与 AI 会话管理的基础实现。[原项目许可](LICENSE-WAKUWAKU)

---

## 多岛系统（Archipelago）

Ciallo 的核心不是单一的顶部胶囊，而是一套 **“主岛 + 动态侧岛 + 任务栏胶囊”** 分工协作的桌面多岛系统：

- **中央主岛（Main Island）**：常驻屏幕顶部，支持固定核心小工具或自动轮播；点击或按 `Alt + W` 顺滑展开完整面板。支持窗口避让与全屏应用自动隐藏，手动隐藏后绝不误弹打扰。
- **动态侧岛（Side Islands）**：在主岛左右两侧按需生长与收拢，将 **AI Agent 状态聚合、微信/QQ 消息、新邮件、文件暂存、充电与外设提醒** 拆分为互不干扰的独立圆岛，不再挤占主岛视野。
- **悬停轻展开（Peek）**：鼠标移过任意侧岛即可原地轻量展开摘要（如新邮件数、暂存文件数、充电电量），点击直达详情卡片，划走自动收回。
- **任务栏胶囊（Taskbar Capsule）**：把高频关注的系统监控、Agent 实时进度与账号额度下沉到任务栏，与顶部多岛形成上下协同，保持桌面干净克制。

<p align="center">
  <img src="docs/images/archipelago-peek.png" width="860" alt="侧岛悬停轻展开：左侧微信与文件暂存（1 项），右侧邮件展开显示 1 封新邮件及 72% 充电侧岛">
</p>

---

## 下载与文件操作进度

浏览器、IDM 下载和资源管理器中的复制、移动、删除任务可以显示在侧岛。悬停查看进度，点击可按来源筛选。浏览器还没有提供总大小时，侧岛显示已下载量，获取到总大小后再显示百分比。

<p align="center">
  <img src="docs/images/transfer-tasks.png" width="760" alt="任务列表同时显示资源管理器复制、Edge 和 IDM 下载的进度">
</p>

约 1.2 秒内完成的任务只在主岛提示，短时间内收到的多个结果会合并。绿色对勾表示已确认完成。如果资源管理器在最后一次进度更新前关窗，已显示的长任务会提示结果未确认。系统没有显示进度窗口的瞬时操作可能无法识别。

可在 **设置 → 通知 → 任务进度** 分别关闭两类追踪。默认由本机读取器采集。如需更早看到浏览器下载百分比，可手动启用随包提供的 Edge / Chrome 扩展。详见[使用说明与数据范围](builtin-plugins/download-activity/使用说明.txt)。

## AI Agent 全链路协同

面向日常重度使用 AI 编程助手的开发者，Ciallo 将审批、进度、多账号额度与 Token 成本统一收口到桌面多岛与任务栏：

### 1. 岛上即时审批与完成反馈

Antigravity 的提问会保留在原客户端，岛上同步提醒。单题仅在能唯一匹配原生问题时支持从岛上提交。多题或无法匹配时，请回到原客户端回答。升级后，在「设置 → Agent → 这台电脑上的 Agent」展开 Antigravity。若显示「可连接」，点击「连接」更新提问匹配规则。显示「已配置连接」时无需操作。

- 接入 **Claude Code、Codex、OpenCode** 等支持审批的客户端后，可在岛上预览工具调用，选择 **允许执行 / 拒绝 / 交回终端**，也可用 `Alt + Y` / `Alt + N` 快捷键批准或拒绝。
- **精准状态追踪**：自动过滤委托自动审核等无感事件；实时检测宿主进程存活与异常中止，杜绝任务异常中断后“卡在进行中”；任务完成后在岛上呈现耗时、摘要、改动文件与本次 Token / 费用消耗，前台停留自动收起已读通知。

<p align="center">
  <img src="docs/images/agent-approval.png" width="420" alt="Claude Code 运行命令审批卡片，支持拒绝、交回终端与允许执行">
  &nbsp;
  <img src="docs/images/agent-done.png" width="420" alt="Codex 任务完成卡片，展示耗时、改动文件标签与本次 Token 及费用估算">
</p>

### 2. 任务栏联动与多账号额度追踪

- **多服务多账号总览**：支持追踪 **Codex、Claude、Antigravity（支持本机 Hub 直连）、DeepSeek** 等多个账号的 5 小时与每周额度及重置进度，与任务栏胶囊无缝联动。
- **额度过低与重置提醒**：额度跌破阈值（可在 **设置 → 通知 → Agent 额度通知** 自定义 10% / 20% / 30%）或周期重置刷新时在灵动岛及时提醒，点击直达对应 Agent 应用，右键可查看额度详情。
- **今日 / 本月费用速览**：在任务栏或顶部弹层一眼掌握当前消耗，点击即可切换账号与查看明细。

<p align="center">
  <img src="docs/images/agent-taskbar-quota.png" width="840" alt="任务栏胶囊、多 Agent 额度浮窗与 Codex 多账号 5 小时/每周额度详情联动界面">
</p>

### 3. Token 用量统计与在线模型价目

- **多维可视化面板**：提供日 / 月 / 年维度的用量热力图、模型 **Token 分布** 与 **费用分布** 环形图、近 14 天费用 K 线趋势以及完整历史会话检索。
- **自动同步模型单价**：每 24 小时自动在线同步最新模型价目（支持手动立即刷新与用户自定义单价覆盖），本地缓存并自动重算历史费用。

<p align="center">
  <img src="docs/images/agent-token-stats.png" width="760" alt="用量统计面板：年度热力图、Token 与费用分布环形图、近 14 天趋势与历史会话">
</p>

---

## 界面、材质与桌面工作台

Ciallo 基于 **Rust + Skia + Direct3D 11 / DirectComposition** 原生构建，展开与收起采用局部脏区上传与动画文本排版缓存优化，兼顾流畅度与低资源占用：

- **三种界面材质**　可选纯黑、深色玻璃和液态玻璃。全局选择液态玻璃时，可以给主胶囊、侧岛、工作区等区域单独设置材质和光学参数。切到深色玻璃或纯黑，所有区域自动跟随全局。切回液态玻璃，就会恢复之前保存的独立设置。
- **随手桌面工作台**：展开主岛即可一站式处理高频事务，无需频繁切换窗口。

| 模块 | 核心能力 |
| --- | --- |
| **待办与番茄专注** | 随时记下任务、优先级与到期时间，到期时在侧岛提醒；内置自定义时长的番茄专注与倒计时。 |
| **文件暂存与剪贴板** | 跨窗口拖入文件到岛上暂存再拖出；剪贴板历史支持文字、图片、链接回溯与一键转待办；选中文字拖到主岛即可翻译。 |
| **邮件与消息通知** | 多邮箱聚合收件、侧岛轻提醒、主岛一键复制识别到的验证码；统一汇集微信、QQ 与系统通知，支持分场景勿扰。 |
| **音乐歌词与本地字幕** | 支持网易云音乐、QQ 音乐及 PotPlayer 等本地播放器，读取 LRC/SRT/ASS/SSA/VTT 字幕并支持双语与偏移微调。 |
| **性能监控、外设与天气** | 任务栏实时监控 CPU/GPU/内存/网络与应用占用；查看蓝牙与部分 2.4 GHz 外设电量；内置离线区县天气查询。 |

<details>
<summary>查看更多工作台界面（待办清单 / 外设电量）</summary>

<p align="center">
  <img src="docs/images/todo.png" width="760" alt="待办清单界面，支持优先级、到期时间与已完成分组">
</p>
<p align="center">
  <img src="docs/images/devices.png" width="760" alt="外设电量面板，展示鼠标、耳机、键盘与手柄的连接及充电状态">
</p>

</details>

### 全局快捷键

在 **设置 → 通用 → 全局快捷键** 开启后可使用（均支持自定义重绑）：

| 快捷键 | 操作 |
| --- | --- |
| `Alt + W` | 展开或收起主岛 |
| `Alt + V` | 打开剪贴板历史 |
| `Alt + S` | 切换主岛窗口避让 |
| `Alt + Y` / `Alt + N` | 允许 / 拒绝当前 Agent 审批 |

---

## 上手指南

1. 前往 [Releases](https://github.com/Mekulu/Ciallo/releases/latest) 下载文件名包含 **`Windows-x64`** 的 ZIP 压缩包（系统要求 Windows 10 / 11 x64，需已安装 Microsoft Visual C++ x64 运行库）。
2. 将压缩包完整解压至任意目录，双击 **`Ciallo.exe`** 启动（请保留同目录的 `runtime`、`builtin-plugins` 与 `reader_runtime.py`）。首次运行无需登录。
3. 右键系统托盘图标进入设置：
   - 在 **Agent** 中接入 Codex / Claude Code / Antigravity 等客户端并开启审批与额度追踪；
   - 在 **外观** 中自由编排主岛、侧岛与任务栏胶囊的内容布局；
   - 在 **材质** 中切换纯黑、深色玻璃或液态玻璃。
   - 后续可在 **设置 → 通用** 底部直接点击检查更新，自动校验 SHA-256 并平滑升级重启（保留全部个人数据，启动异常时自动回滚）。

## 常见问题

**为什么同一时间只能打开一个 Ciallo？**<br>
同一 Windows 登录会话仅运行一个实例。手动切换版本前，请先从系统托盘退出当前实例，再启动新目录中的程序。

**下载后找不到 `Ciallo.exe`？**<br>
GitHub 自动生成的 `Source code` 是源码归档。请在发布页的 **Assets** 中下载 `Ciallo-x.y.z-Windows-x64.zip`。公开程序尚未签名，可用发布页提供的 SHA-256 校验文件完整性。

**本地播放器（如 PotPlayer）播放时为什么岛上没有字幕？**<br>
默认仅显示当前有内容的字幕（将同名字幕文件与媒体放在同一目录即可）。如需纯音乐也显示曲名，请在 **设置 → 插件 → 本地播放器** 中开启“无字幕时显示标题”。

---

## 从源码构建（Windows x64）

准备 Windows 10/11、Rust stable（`x86_64-pc-windows-msvc`）、Visual Studio C++ 桌面开发工具和 Windows SDK（建议使用 PowerShell 7）。首次构建需访问 Cargo、GitHub 上的 Skia 预编译依赖与 Python 官网。

```powershell
git clone https://github.com/Mekulu/Ciallo.git
cd Ciallo
./build-public.ps1
```

脚本会编译主程序及内置 Rust 读取器，下载并校验 Python 3.13.13 x64 嵌入包，最终在 `target/Ciallo` 输出完整可运行目录。如已有本地缓存，可通过 `-PythonZip` 指定官方嵌入包，并在 Cargo 与 Skia 依赖就绪后加 `-Offline`（Skia 离线缓存可通过 `SKIA_BINARIES_URL` 指定）。

## 开发与测试

```powershell
cargo test --release --locked --bin Ciallo
cargo test --release --locked --test design_guard
python -B test_local_lyrics.py
```

部分渲染测试需要交互式 Windows 桌面。公开仓库不分发第三方桌宠图集，相关测试默认跳过。内嵌文本字幕提取需自行将兼容的 `ffmpeg.exe` 与 `ffprobe.exe` 放入运行目录的 `runtime/` 下（外挂字幕无需此依赖）。

## 可选的账号授权

使用 Antigravity OAuth 登录前，请在本机配置环境变量 `ANTIGRAVITY_OAUTH_CLIENT_ID` 与 `ANTIGRAVITY_OAUTH_CLIENT_SECRET` 并重启应用（本机已运行 Antigravity Hub 时可直接读取当前账号额度，无需额外配置）。公开版不包含任何 OAuth 客户端凭据。

## 数据与网络

公开构建默认将配置与本地数据保存于 `%LOCALAPPDATA%\Ciallo\Data`，用户插件位于 `%LOCALAPPDATA%\Ciallo\Plugins`（开发模式读写程序旁的 `native-data/`）。请勿将包含个人数据的目录提交到仓库。

在线模型价目、应用更新检查、邮件、在线歌词、账号额度与天气预报会访问对应的公开接口或所配置的代理服务。运行第三方插件前请核验来源与权限，插件扩展规范见 [用户插件说明](distribution/USER_PLUGINS.md)。

## 设计与许可

- [控件资产清单](assets/控件资产清单.md) · [动画资产清单](assets/动画资产清单.md)
- 公开版使用 Inter、Noto Sans SC、Noto Sans JP 假名子集和 JetBrains Mono，字体文件及 SIL OFL 许可见 [assets/fonts](assets/fonts/)。
- 原项目 [Wakuwaku](https://github.com/zhoupengjie/wakuwaku) © 2026 Pengjie Zhou，保留 [MIT 原文](LICENSE-WAKUWAKU)。国内地点索引整理自 [ChinaGeoJson](https://github.com/zhChuXiao/ChinaGeoJson)，见 [数据许可](assets/weather/LICENSE.txt)。
- Ciallo 原创代码使用 [MIT License](LICENSE)。第三方代码、字体、标识及辅助程序保留各自许可与权利，见 [第三方说明](THIRD_PARTY_NOTICES.md) 和各插件目录。
