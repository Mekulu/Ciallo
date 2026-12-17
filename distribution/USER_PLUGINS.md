# Ciallo 用户插件

在「设置 → 插件 → 用户插件」打开目录。分发版的目录是 `%LOCALAPPDATA%\Ciallo\Plugins`。每个插件使用一个独立子目录，程序更新时保留整个目录。

以 `my-clock` 为例，在目录中创建以下文件。

```text
my-clock/
  plugin.json
  snapshot.json
  data/
```

`plugin.json` 是必需的。文件夹名与 `id` 必须一致。ID 最长 64 个字符，可使用小写字母、数字和连字符。

```json
{
  "id": "my-clock",
  "name": "我的时钟",
  "description": "显示最近一次同步时间"
}
```

`snapshot.json` 可选。插件自己的工具可以写入状态，应用刷新列表时优先显示该状态。请使用 UTF-8，单个 JSON 文件不超过 16 KiB。更新文件时建议先写临时文件，再替换旧文件。

```json
{"status": "上次同步 16:30"}
```

插件的配置和数据可放在自有的 `data/` 子目录。Ciallo 读取清单和状态。若插件需要脚本或采集程序，请自行运行。

程序自带资源位于安装目录。个人偏好、邮箱缓存和自装宠物位于 `%LOCALAPPDATA%\Ciallo\Data`。安装更新时只替换程序目录。
