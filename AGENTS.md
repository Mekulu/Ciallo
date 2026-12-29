# Ciallo 开发约定

## 动手前

1. **以当前 Ciallo 为准。** 先确认用户要改的场景，找到最接近的现有实现、数据来源和测试。历史工程及外部产品只供参考。发现旧文档与现版不符，核对当前代码、预览和用户要求，别搬回旧接口或旧参数。
2. **凡改界面，先通读[美学设计规范](docs/美学设计规范.md)、[控件资产清单](assets/控件资产清单.md)和[动画资产清单](assets/动画资产清单.md)。** 包括新功能、插件、图标、文案、通知、交互、动效、玻璃及着色器。先找到要复用的资产及一个真实调用点。分派子代理时一并交代阅读要求、影响范围和验证方式。
3. **先找状态归属，再找显示入口。** 列出本次影响的主岛、侧岛、工作区、通知卡、设置、任务栏和菜单。各入口读取同一份业务状态。只改显示时保留原有设置、数据含义和点击行为。

## 新增或修改 UI

**每个新界面、控件和状态都必须适配纯黑、深色玻璃、液态玻璃。** 三种材质共享布局逻辑和交互，由设计系统决定实际颜色、表面和控件表现。禁止只按一张深色截图调色。

- **材质与区域。** 看 [配置](src/config.rs) 和 [UiCtx](src/design/context.rs)。三种材质是 `Plain`、`DarkGlass`、`LiquidGlass`，`Legacy` 仅供兼容。**只有全局液态玻璃启用独立区域配置。** 全局纯黑、深色玻璃统一使用全局材质与参数，暂停独立项并保留开关与调参，切回液态玻璃自动恢复。设置存取保留原始配置，渲染只读解析后的值。新区域从宿主取得实际上下文，先 `in_region` 再按需 `in_slot`，通过 `scope` 或 `enter` 覆盖测量和绘制。切区域会清除旧槽位。
- **样式。** 全局材质改 [material](src/design/material/)，区域和槽位差异改 [region.rs](src/design/region.rs)。使用 [字阶](src/design/text.rs)、[颜色](src/design/colors.rs)、[控件角色](src/design/control.rs) 和 [theme](src/graphics/theme.rs)。同一份 `TextSpec` 用于测量、换行和绘制。额度图标与读数按实际位置和背景调用 [quota_icon_at / quota_text_at](src/graphics/theme/quota.rs)。业务视图不硬编码 RGBA、字重、阴影或按材质复制三套绘制。
- **整洁、克制、统一。** 外壳提供边界，层级靠字阶、留白和对齐。静止列表无逐行底框，分组内不套子卡，悬停、按压和选中才给反馈。图标裸绘，禁加黑底、色块或装饰圈。复制链接的网站图标保留 `draw_favicon_badge` 可读性衬底。进度环只表达真实数据。
- **胶囊看两端，贴角看同心。** 独立胶囊半径取短边一半。相邻两边等距内缩的反馈面用 [concentric_radius](src/assets/tokens.rs) 由外半径减内缩量，受内层尺寸约束。整行沿用 [shape::outline](src/graphics/shape.rs)，滚动后裁原轮廓，禁止给截断边重画圆角。中间内容按基线和可见重心对齐，保住读数、单位与操作。示例见[胶囊布局](docs/美学设计规范.md#胶囊里的布局与同心圆角)。
- **检查控件是否有用。** 写清每个开关、分段或按钮改变了什么，用相同比例、空数据和零值确认结果。只读数据不用按钮外观。移除控件连同状态、命中、键盘入口与预览一起检查。今日 Token 用量卡与完整统计分开验收。
- **通知统一外框，内容按用途排版。** 对照 [QQ、微信](src/island_view/notifications.rs) 的外壳尺寸、圆角、材质和过渡。额度横幅单行，左侧图标、名称与周期或状态，右侧读数纵向居中。重置时间留到展开后。额度通知不画进度条，不把百分比放在时间戳位置。邮件保留验证码操作，回执保留结果与耗时。隐私模式同时检查横幅、侧岛、展开卡和历史记录。

## 控件、图标、动画和效果必须复用资产库

清单用于找实现，具体行为和参数看当前源码。先调用共享组件，不能在页面里另画一套相似控件、另写弹簧或复制着色器。资产缺失时，先在对应共享模块扩展，补齐三材质、交互和减少动画路径，新增测试与清单条目，再接入业务页面。

| 要做什么 | 优先复用 |
| --- | --- |
| 按钮、开关、分段、滑杆、弹层 | [Controls](src/controls/ciallo.rs) 的 `button_with`、`switch`、`tabs`、`range`，主程序模块名为 `control_widgets`。通用绘制看 [ui.rs](src/ui.rs)，设置页看 [draw_switch_row / draw_seg_control](src/settings_view.rs) |
| 勾选、滚动条、图标、读数 | [checklist](crates/checklist/src/lib.rs)、[scrollbar](crates/scrollbar/src/lib.rs)、[图标资产](assets/icons/)、[图标加载](src/assets/icons.rs)、`PluginIconKind`、`draw_plugin_icon`、[primitives](src/primitives.rs) |
| 外壳开合、内容切换、侧岛进退、切页、读数更新 | [动效库](src/motion/mod.rs) 中的 `ShellMotion`、`ContentMorph`、`LiquidFlow`、`Peek`、`FlightMotion`、`TabSlider`、`PagePush`、`LabelSwap`。时长与减少动画走 [MotionRole](src/design/motion.rs)，手感沿用 [控件物理](src/controls/motion.rs) |
| 玻璃外壳、折射、光学遮罩 | [surface](src/graphics/surface.rs)、[liquidglass](src/graphics/liquidglass.rs)、[光学管线](src/graphics/liquid_optics/)。背景参与折射，前景文字和图标保持清晰。不要在内容层补画黑底或二次模拟玻璃 |

## 按任务核对

### 新功能与插件

- **分别判断启用、放置、数据可用和是否提醒。** 查 `plugin_on`、`mode_of`，主岛和任务栏偏好分开保存。隐藏入口仅影响该入口。停用插件应停止相关采集、忽略迟到的返回并保留原有排序与放置。新增配置给旧配置可用的默认值，保留用户自定义值。
- **数据刷新。** 采集、网络、磁盘和大图处理放到后台。由 [AppHost](src/main.rs) 消费快照，[FrameData](src/frame_data.rs) 的 `capture` 与 `changed` 区分共享和单窗口变化。核对 `island_dirty`、`tasklet_dirty`。无鼠标输入也要刷新，静止后停止无用重绘。未读到数据显示 `—` 或隐藏，不伪造零值。
- **按需要接入。** 核对 [主岛和详情](src/island_view.rs)、[概览排序](src/island_view/overview_sort.rs)、[设置](src/settings_view.rs) 和 [任务栏](src/tasklet_view.rs) 的常驻、轮播和空间不足行为。用户插件按[现行协议](distribution/USER_PLUGINS.md)接入。新增随包读取器时检查 [打包脚本](build-public.ps1) 和启停、失败恢复。
- **固定与轮播。** 新小工具核对[收起布局](src/island_view/compact.rs)中的可用条件、单项和并排读数、预留宽度、外观预览和点击。验证多固定项叠加轮播、滚轮切换、空间不足、通知退出和双计时器。外观页保留三张分类卡片，共享页签手势。账号额度条复用 [draw_quota_bar](src/account_quota_view.rs)，额度通知仍不画条。

### 通知、任务和 Agent

- **通知先展开，再点回来源。** 对有来源的通知，点横幅或侧岛展开，再点卡内标题、图标、正文、非操作留白跳到原对象。分组点对应行。独立操作优先，禁用区、拖动、选字和滚动不穿透。无需双击。不要重复放「打开」「交回终端」、跳转箭头或「点击查看」小字。新控件必须有现有点击路径无法完成的独立用途。按[通知交互规范](docs/美学设计规范.md#通知先展开再点回来源)验收。
- **侧岛按内容定宽。** 额度预览与绘制用同一读数字阶，图标锚定靠主岛的一端，向外按实测宽度展开。不要把不同读数撑到同一宽度。检查左右镜像、相邻避让、放不下完整读数和减少动画。
- **额度提醒看过即清。** 低额度与重置共用已读规则。只悬停不算已读。详情看完收起、主动查看对应账号、切回匹配的客户端后，清理本轮提醒。保留二次点击回来源，核对多账号、同一窗口切回、同档轮询和新一轮通知，见[回归测试](src/island_view/quota_view_tests.rs)。
- **审批的卡面回终端，决策只留拒绝和允许执行。** 核对当前 `ask_id` 和会话。切到正确来源与释放阻塞 Hook 是两件事。仅确认跳转成功且请求仍匹配时，按客户端协议无决定地交还仍在等待的请求。跳转失败保留请求。禁止用跳过、拒绝或默认允许代替跳转。点卡外、Esc、失焦、关闭都只收起。修改前检查客户端支持和回归用例。
- 先查 [来源桥接](src/activity_sources.rs) 的 `sync_*`，再查 [活动引擎](src/activity_engine.rs)、[席位与抽屉](src/archipelago/) 和绘制。对象用 `id`，一轮事件用 `epoch`。同轮更新用 `upsert`，历史存量按需 `mark_baseline`。验证重复到达、已隐藏后刷新、旧卡操作、新一轮和真正结束。
- 区分收起、空间收纳、手动隐藏、确认提醒和业务操作。关闭界面不能替用户批准、拒绝或取消。未知总量只显示已知进度，取消或未确认完成不报成功。
- 改 Hook 时核对 [安装规则](src/agent_install.rs)、[转发](src/agent_hook_cli.rs)、[本机服务](src/local_server.rs)、[会话状态](src/agent_hub.rs) 和对应客户端协议。区分提问、权限审批与单向通知。测试客户端继续显示、重复记录、超时、取消和迟到回调，说明哪些仅做了模拟。

### 输入、动效与液态玻璃

- 核对 [区域材质](src/config.rs) 的实际解析结果。连体轮廓沿用主岛，分离后各自取材质。用模拟配置做「液态玻璃独立调参 → 深色玻璃 → 纯黑 → 重启 → 液态玻璃」回归。覆盖主岛收起、侧岛分离合并、展开和返回，确认中途没有残留折射，恢复后开关和原参数完整。勿改本机偏好。
- 统一 DIP 与同一帧的轮廓。滚动、翻页时同步裁剪 Skia、`liquidglass::clip_rect / clip_path` 和 [HitShape::within](src/graphics/shape.rs)。参照通知的 `notice_list` 和 `register_visible_row`。旧位置即使被新卡覆盖，旧操作也必须失效。
- 行主体打开详情，开关仅启停，独立操作不触发行点击。长按排序、拖动和点击互斥。Esc 优先处理输入法与当前控件，再逐层返回，保留列表位置。失焦或丢失捕获时取消未提交动作。
- 动效从当前状态和锚点衔接，可打断、可反向、能收敛。减少动画时直接到可操作终态。切窗停帧先查 [采集](src/graphics/liquid_optics/desktop.rs)、[合成与跳帧](src/graphics/liquid_optics/shell.rs) 和 [窗口](src/window.rs)。区分无新帧、无效空帧、合法黑色桌面。验证跨屏、缩放、唤醒和恢复。

## 交付前

1. 运行改动模块的测试。UI 改动另跑 `cargo test --locked --test design_guard`。不抬高 `tests/design_baseline.tsv` 预算，不绕过角色检查。跨模块改动跑 `cargo test --workspace --locked`。
2. 用 `cargo run --locked --bin Ciallo -- --design-baseline-preview target/design-review` 检查基础材质。再用 [main.rs](src/main.rs) 中对应的 `--notifications-preview`、`--agent-preview`、`--foundation-preview` 等导出实际场景。若现有预览没有覆盖新界面，补模拟样例或绘制测试。基准图不能代替改动页面。
3. **看实际输出。** 检查纯黑、深色玻璃、液态玻璃明暗背景和增强对比。再核对区域独立设置及恢复跟随、长文本、缺失与零值、常用及高 DPI、悬停按压、快速反向、减少动画。按任务选择相关场景。具体命令见[美学设计规范](docs/美学设计规范.md)。
4. 使用模拟数据，保护账号、消息、剪贴板、令牌与真实桌面。不要把本机配置、日志或个人数据打包提交。交付说明验证过的材质、行为、测试结果及未覆盖的实机环境。离屏截图不能证明真实采集、点击穿透或外部客户端正常。
