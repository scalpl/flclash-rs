# FlClash 原版事件内核（本机副本）

`FlClashCore.exe` 来自本机已经安装的 `C:\Program Files\FlClash\FlClashCore.exe`，仅复制到此项目独立运行，没有改动或附加到正在运行的原版进程。

SHA-256：`d5097d4ea34f2975a7a7188dac9554d6b309c2abbf21a94c0a4111aca23bb8d0`。

接口报告的 mihomo 版本：`v1.19.33`。已验证其 `core.init`、`config.setup`、`config.update`、`listener.start` 与 `request` / `requestTraffic` / `dns` 事件协议。

上游开源项目：https://github.com/chen08209/FlClash ，内核包装代码在 `core`，定制 mihomo 子模块为 https://github.com/chen08209/Clash.Meta （FlClash 分支）。本轮协议实现参考 FlClash 提交 `be84736605527034689c95bf27828ff27d912c5e`，不声称该提交是本机二进制的确切构建提交。

这是本机开发和验证使用的副本。若要对外发布，应从明确固定的上游提交重新构建并提供对应源码与构建信息，依 GPL 许可处理；当前项目没有执行对外发布。

本地事件客户端通过随机命名的、拒绝远程连接且限制为当前所有者 / SYSTEM 的管道启动自己的内核进程。配置、缓存和控制器使用本项目数据目录；退出时仅停止自己的子进程。

通用 `mihomo.exe` 保留用于 YAML 配置校验与不支持事件的通用模式，其来源另见 `NOTICE.md`。
