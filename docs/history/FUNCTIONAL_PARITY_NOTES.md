# 功能迁移清单的历史补充

原在 FUNCTIONAL_PARITY.md 末尾的逐版本验证与状态补充，按原样保留；其中的状态都指写成时，现状以 [FUNCTIONAL_PARITY.md](../../FUNCTIONAL_PARITY.md) 为准。

0.28.0：测试服务器关闭方式修正后，完整串行回归 92/92 通过；并行真实内核测试仍有一次超时，未宣称解决所有环境性连接错误。最终 183 个离屏状态通过，详细失败与通过记录见 VALIDATION.md。

0.27.0 本轮新增的配置文件编辑测试通过；完整串行回归 90 通过、1 项策略组缓存 / 测速测试失败，单独复核仍失败，根因未确认。不能把已迁移或能渲染等同于所有行为均已验证通过，具体记录见 VALIDATION.md。

0.13.0：常规设置增加 onlyStatisticsProxy（默认 false），对应 actions/common.dart、config/general.dart、core/connection.go；worker / api 直接读取事件内核实时率及累计量，偏好保存与备份。HTTP 无此累计口径时显示不可用；连接列表保持完整，统计范围不充当请求筛选。
0.30.0：116 项完整串行测试、最终发布 EXE 的 201 个离屏状态 / 操作断言及隔离后台会话通过。配置管线范围和缺口见 CONFIGURATION_PARITY.md，详细记录见 VALIDATION.md。

2026-11-10 状态更新：用户已要求实现 MITM，撤销此前暂缓。现有自有 HTTP/1.1 本地代理、本地 CA 和设置页；HTTP/2、脚本 / 重写、证书自动安装和交换详情 UI 仍未完成。旧记录保留为历史依据，详见 ../mitm/MITM_PLAN.md；此后脚本 / 重写、证书安装和交换详情已接入，当前范围以上表 MITM 各行为准，HTTP/2 / WebSocket 仍不在范围内。

0.31 开发分支补充：规则集合改名已接入原版直接 / 嵌套规则、DNS 与 sniffer 引用转换；（历史记录：2026-12-05 已按 v0.9.5 改为全局共享规则集合，与原版 clash_providers 表一致，见 CONFIGURATION_PARITY.md。）源码映射、保留字段与剩余引用缺口见 ../design/CONFIGURATION_REFERENCES.md。

0.31 开发分支续补：共享节点 / 策略组改名同步 DNS / NTP、默认节点 / 空组回退和每配置选择状态；保留原版同名策略组与 provider 选择语义，备份重名也复用引用映射。仍是自定义 YAML 存储适配，范围与剩余缺口见 ../design/PROXY_REFERENCE_RENAMES.md。

0.31 开发分支续补：节点 / 策略组逐项删除前由后台查询最新依赖并显示原版确认文案，防止迟到结果误弹；仍保留内核校验和回退，不自动改写引用。2026-12-04 补上节点 / 策略组多选删除（右键开始选择，代替长按）与策略组复制；共享规则集合删除已按 providerInUse 列出引用它的自定义配置，见 ../design/CONFIGURATION_DELETE_DEPENDENCIES.md。

0.31 开发分支续补：本地代理集合 / 规则集合删除前依赖提示，读取 use、直接 / 嵌套 RULE-SET、DNS / sniffer，区分 fake-IP 规则模式；集合仍按单配置存储，尚非共享 provider SQLite 资源模型，见 ../design/CONFIGURATION_DELETE_DEPENDENCIES.md。

2026-11-19 验证更新：用户关闭 AdGuard 后，1320299 同一源码完整串行 **245/245**、默认回环 32/32 与单探针 1/1；无生产传输补丁，证据见 NETWORK_ADGUARD_COMPARISON_2026-11-19.md。此结果不表示未完成的 MITM / 配置功能已完成，也不保证开启过滤后的兼容性。
