<div align="center">
  <img src="assets/icons/ciallo.svg" width="100" height="100" alt="Ciallo">
  <h1>Ciallo</h1>
  <p><strong>Windows 桌面灵动岛</strong></p>
  <p>看一眼下一件待办，跟着音乐读一句歌词，或在 Agent 等你批准时接手。</p>
  <p>
    <a href="https://github.com/Mekulu/Ciallo/releases/latest"><strong>下载 Windows x64 版</strong></a> ·
    <a href="#上手指南">上手指南</a> ·
    <a href="#功能一览">功能一览</a> ·
    <a href="https://github.com/Mekulu/Ciallo/issues">反馈问题</a>
  </p>
  <img src="docs/images/islands.png" width="820" alt="主岛显示待办总数，右侧小岛展开显示到期事项">
</div>

> Ciallo 基于 **[Pengjie Zhou 的 Wakuwaku](https://github.com/zhoupengjie/wakuwaku)** 开发，是独立维护的衍生项目。感谢原作者开源 Windows 桌面交互和 AI 会话管理的实现。[原项目许可](LICENSE-WAKUWAKU)

Ciallo 在屏幕顶部留出一小块空间，放你随时想看的信息。主岛可以固定一项内容，也可以在多个小工具之间轮播。计时、充电、下载等活动可以留在两侧，展开主岛就能处理待办、文件和消息。

如果你喜欢干净的桌面，可以把天气和性能读数放进任务栏胶囊，主岛只在需要时展开。看电影或玩游戏时，还可以让它们随全屏应用自动隐藏。

## 上手指南

1. 从 [Releases](https://github.com/Mekulu/Ciallo/releases/latest) 下载文件名含 **Windows-x64** 的 ZIP。系统要求为 Windows 10 或 11 x64，需安装 Microsoft Visual C++ x64 运行库。
2. 将整个压缩包解压到一个文件夹，双击 **Ciallo.exe**。请保留同目录的 `runtime` 和 `builtin-plugins`。首次运行无需登录。
3. 从系统托盘打开设置。在 **插件** 里开启常用功能，在 **外观** 里决定它们放在哪里，在 **材质** 里调节玻璃效果。

> **推荐先试试这组布局**<br>
> 固定本地播放器歌词，让天气和待办轮播，把性能监控放在任务栏。播放带歌词的歌时，主岛跟着进度走。切到没有字幕的音频时，主岛会把位置让给天气和待办。

## 功能一览

### 把手边的事放到岛上

| 功能 | 可以做什么 |
| --- | --- |
| 待办清单 | 随手记下任务、设置优先级与到期时间，在全部、今日和已完成之间切换。到期时直接从侧岛查看。 |
| 番茄专注与倒计时 | 自定义专注和休息时长，查看剩余时间，暂停或继续计时。 |
| 文件暂存 | 把分散在不同窗口里的文件拖到岛上暂存，切换到目标应用后再拖出去。 |
| 剪贴板历史 | 找回之前复制的文字、图片和链接，识别常用内容，把需要跟进的文字加入待办。 |
| 拖入翻译 | 将选中的文字拖到主岛，松开后查看在线译文。 |

<p align="center"><img src="docs/images/todo.png" width="760" alt="待办清单的优先级、截止时间和已完成分组"></p>

### 听歌、看天气、留意设备

| 功能 | 可以做什么 |
| --- | --- |
| 音乐与桌面歌词 | 支持网易云音乐、QQ 音乐和兼容的本地播放器。切歌、暂停、查看同步歌词和专辑封面配色。逐字高亮取决于歌词时间信息。 |
| 本地字幕 | 支持 LRC、SRT、ASS、SSA、VTT。可调时间偏移，显示双语字幕，选择无字幕时隐藏或显示标题，以及暂停后立即、3 秒或 10 秒隐藏。 |
| 天气 | 搜索城市或区县，查看体感温度、湿度、风速、逐小时降雨概率和多日趋势。试试搜索“昆明呈贡区”。 |
| 外设电量 | 集中查看支持的蓝牙和部分 2.4 GHz 设备，接收连接、断开、低电量与充电提醒。支持程度取决于设备提供的读数。 |
| 性能监控 | 查看 CPU、显卡、内存、网络和应用资源占用，把最关心的读数固定到任务栏。 |

<p align="center"><img src="docs/images/weather.png" width="760" alt="天气详情展示逐小时气温、降水概率和未来几天的温度范围"></p>

<details>
<summary>查看设备电量面板</summary>

![不同连接和充电状态的鼠标、耳机、键盘与手柄](docs/images/devices.png)

</details>

### 在工作中接收消息和处理审批

- **Agent 会话** · 接入 Codex、Claude Code 等工具，查看任务进度、等待审批和完成结果。支持的客户端可以直接在岛上允许或拒绝请求。
- **额度与用量** · 按账号查看支持服务的额度和重置时间，查看今日 Token、历史用量以及模型和项目分布。各服务提供的数据不同。
- **邮件** · 管理多个邮箱，查看未读邮件和会话，在主岛一键复制识别到的验证码。
- **通知** · 汇集微信、QQ、下载进度和系统状态提示。可按场景设置勿扰、提示音和消息详情。

### 让它适合你的桌面

**主岛、侧岛与任务栏胶囊** 可以分工使用。设置小工具的顺序和轮播时间，把偶尔才看的内容设为“仅展开”。材质页提供玻璃、模糊和控件外观设置。还可以导入自有桌宠或按 [插件指南](distribution/USER_PLUGINS.md) 扩展功能。

在 **设置 → 通用 → 全局快捷键** 开启后，可使用以下默认组合，也可以重新绑定。

| 快捷键 | 操作 |
| --- | --- |
| `Alt + W` | 展开或收起主岛 |
| `Alt + V` | 打开剪贴板历史 |
| `Alt + S` | 切换主岛窗口避让 |
| `Alt + Y` / `Alt + N` | 允许 / 拒绝当前 Agent 审批 |

## 常见问题

**怎样选择具体的区县？**<br>
打开 **设置 → 插件 → 天气**，搜索城市名。点城市名称选用市级坐标，点右边的箭头展开下辖地区，再点区县名称。也可以直接输入“昆明呈贡区”或“北京市海淀区”。重名时查看名称下方的所属地区。

国内地点索引保存在本地，有下级数据的结果才显示箭头。索引外的地点使用在线搜索。实况和预报仍需联网，获取失败时点当前天气卡片重试。

<details>
<summary>查看区县展开效果</summary>

<img src="docs/images/districts.png" width="580" alt="昆明市展开后可以选择五华区、盘龙区、官渡区等下辖地区">

</details>

**PotPlayer 正在播放，为什么岛上没有文字？**<br>
本地播放器默认只显示当前有内容的字幕。把同名字幕和媒体放在一起，例如 `夜航.flac` 与 `夜航.lrc`。想让纯音乐也显示曲名，可以在 **插件 → 本地播放器** 开启“无字幕时显示标题”。双语模式需要字幕自带译文。

**为什么同一时间只能打开一个 Ciallo？**<br>
同一 Windows 登录会话只运行一个实例。切换版本前，请先从系统托盘退出当前实例，再启动新目录中的程序。

**下载后找不到可执行文件？**<br>
GitHub 自动生成的 Source code 是源码。请在发布页的 Assets 中选择 Windows x64 压缩包。公开程序尚未签名，可用发布页给出的 SHA-256 校验下载文件。

---

## 构建 Windows x64 版

准备 Windows 10/11、Rust stable 的 x86_64-pc-windows-msvc 工具链、Visual Studio C++ 桌面开发工具和 Windows SDK。建议使用 PowerShell 7。首次构建需要访问 Cargo、GitHub 上的 Skia 预编译依赖和 Python 官网。

~~~powershell
git clone https://github.com/Mekulu/Ciallo.git
cd Ciallo
./build-public.ps1
~~~

脚本编译主程序与两个 Rust 读取器，下载并校验 Python 3.13.13 x64 嵌入包，最后输出可运行目录。首次构建默认为 `target/Ciallo`，再次构建会创建独立目录。保留整个目录，运行其中的 `Ciallo.exe`。切换版本前，请先从系统托盘退出旧实例。

如已有本地缓存，可通过 `-PythonZip` 指向同版本的官方嵌入包，并在 Cargo 和 Skia 依赖就绪后加 `-Offline`。Skia 下载失败时可设置 `SKIA_BINARIES_URL` 指向匹配的二进制包。

## 开发与测试

~~~powershell
cargo test --release --locked --bin Ciallo
cargo test --release --locked --test design_guard
python -B test_local_lyrics.py
~~~

部分渲染测试需要交互式 Windows 桌面。公开仓库不分发第三方桌宠图集，依赖该素材的测试默认跳过。内嵌文本字幕提取需要自行提供兼容的 ffmpeg.exe 和 ffprobe.exe，放在构建产物的 runtime 目录下。外挂字幕不需要这些工具。

## 可选的账号授权

使用 Antigravity 额度登录前，请在本机设置环境变量 `ANTIGRAVITY_OAUTH_CLIENT_ID` 和 `ANTIGRAVITY_OAUTH_CLIENT_SECRET`，并重启应用。公开版不提供 Google OAuth 应用凭据，不影响本地播放器、外设和天气功能。

## 数据与网络

公开构建将配置和本地数据保存在 `%LOCALAPPDATA%\Ciallo\Data`，用户插件放在 `%LOCALAPPDATA%\Ciallo\Plugins`。开发模式可在工程旁生成 native-data。请勿把这些目录、邮箱记录、凭据或日志提交到仓库。

天气预报会向 [Open-Meteo](https://open-meteo.com/) 发送所选地点的坐标。未命中本地索引的搜索词会交给在线地理编码服务。邮件、在线歌词、账号额度等功能会访问相应服务。运行第三方插件前请检查来源和权限。插件目录结构见 [用户插件说明](distribution/USER_PLUGINS.md)。

## 设计与许可

- [控件资产清单](assets/控件资产清单.md) · [动画资产清单](assets/动画资产清单.md)
- 公开版使用 Inter、Noto Sans SC、Noto Sans JP 假名子集和 JetBrains Mono。字体文件及 SIL OFL 许可见 [assets/fonts](assets/fonts/)。
- 原项目 [Wakuwaku](https://github.com/zhoupengjie/wakuwaku) © 2026 Pengjie Zhou，保留 [MIT 原文](LICENSE-WAKUWAKU)。国内地点索引整理自 [ChinaGeoJson](https://github.com/zhChuXiao/ChinaGeoJson)，见 [数据许可](assets/weather/LICENSE.txt)。
- Ciallo 原创代码使用 [MIT License](LICENSE)。第三方代码、字体、标识及辅助程序保留各自的许可与权利，见 [第三方说明](THIRD_PARTY_NOTICES.md) 和各插件目录。
