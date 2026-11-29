# FlClash 原版事件内核（源码构建）

`FlClashCore.exe` 由 `scripts/build-core.ps1` 从上游源码构建（2026-11-23 起），不再从本机安装的 FlClash 复制：

- FlClash `core`（Go 外壳）：chen08209/FlClash v0.9.5 `deba70d80d2af509171f9c6465de9d14719f0399`（2026-11-29 起；此前为 v0.9.4 `89791d7`）；
- 定制 mihomo：https://github.com/chen08209/Clash.Meta （FlClash 分支），即该提交固定的子模块 `fea29264f541cba170bb8b7dda84697aa1dbcc3b`（v0.9.4 时为 `5b453f80`）；
- 构建方式同上游 `plugins/setup/setup_hooks/lib/src/go_builder.dart` 与 `build_config.yaml`：`CGO_ENABLED=0 go build -trimpath -ldflags="-w -s -X github.com/metacubex/mihomo/constant.Version=v1.19.34" -tags=with_gvisor ./cmd/core`，Go 1.27.4（windows/amd64），源码按提交原样导出（不做 CRLF 转换）。

当前二进制 SHA-256：`e2583a6a370c9f799cf5ac53fdcd09060842348f0d4eeee4088cbb002bf81351`（v0.9.4 构建为 `bf188f96…`）。同一环境重复构建得到相同哈希；与官方安装包的二进制不逐字节相同。

此前使用过的副本（只读取，未改动原版安装）：本机安装的 FlClash 0.9.4+2026111907 内核（`866ee89a…`，mihomo v1.19.34），以及更早安装版本的内核（`d5097d4e…`，mihomo v1.19.33）；备份在 `.dev/core-backup/`。

已验证 `core.init`、`config.setup`、`config.update`、`listener.start`、`shareLink.*`、`proxy.validate` 与 `request` / `requestTraffic` / `dns` 事件协议（完整回归含真实内核测试）。

上游与 Clash.Meta 均为 GPL-3.0；若对外发布，应同时提供上述提交的对应源码与本构建脚本。当前项目没有执行对外发布。

本地事件客户端通过随机命名的、拒绝远程连接且限制为当前所有者 / SYSTEM 的管道启动自己的内核进程。配置、缓存和控制器使用本项目数据目录；退出时仅停止自己的子进程。

通用 `mihomo.exe` 保留用于 YAML 配置校验与不支持事件的通用模式，其来源另见 `NOTICE.md`。
