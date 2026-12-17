# Ciallo

**Windows 桌面灵动岛** · Rust · Skia · Windows x64

Ciallo 把媒体、设备电量、天气和计时器放在屏幕顶部。收起时查看当前状态，展开后可以切歌、查看预报或处理通知。插件中心可以按需开关各项功能。

## 常用设置

| 功能 | 从哪里开始 |
| --- | --- |
| 本地播放器 | 设置 → 插件 → 本地播放器。默认只在有字幕时占用主岛。可改为无字幕时显示标题，开启双语字幕，选择暂停后立即、3 秒或 10 秒隐藏。 |
| 字幕校准 | 支持 LRC、SRT、ASS、SSA、VTT。将同名字幕放在媒体文件旁，在本地播放器设置中调整时间偏移。双语显示需要字幕本身包含译文。 |
| 天气 | 设置 → 插件 → 天气。可搜索城市和区县，例如“昆明呈贡区”或“北京市海淀区”。呈贡区有内置坐标，其他地点取决于地理编码服务的覆盖。预报使用坐标对应的气象网格。 |
| 设备电量 | 显示支持的蓝牙与部分 2.4 GHz 外设。设备只提供电量百分比时仍可显示低电量提醒。硬件严重警告与电池提醒分别处理。 |
| 主岛布局 | 在设置中选择固定、轮播或仅展开显示。插件中心隐藏后台读取器诊断面板，读取器仍随相关功能运行。 |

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

天气查询使用 [Open-Meteo](https://open-meteo.com/)，会向服务发送地点搜索词或坐标。邮件、在线歌词、账号额度等功能会访问相应服务。运行第三方插件前请检查来源和权限。插件目录结构见 [用户插件说明](distribution/USER_PLUGINS.md)。

## 设计与许可

- [控件资产清单](assets/控件资产清单.md) · [动画资产清单](assets/动画资产清单.md)
- 公开版使用 Inter、Noto Sans SC、Noto Sans JP 假名子集和 JetBrains Mono。字体文件及 SIL OFL 许可见 [assets/fonts](assets/fonts/)。
- Ciallo 原创代码使用 [MIT License](LICENSE)。第三方代码、字体、标识及辅助程序保留各自的许可与权利，见 [第三方说明](THIRD_PARTY_NOTICES.md) 和各插件目录。
