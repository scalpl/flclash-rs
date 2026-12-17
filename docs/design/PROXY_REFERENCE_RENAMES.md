# 节点与策略组引用改名

基线仍为 FlClash `be84736605527034689c95bf27828ff27d912c5e`。

| 上游源码 | 原生适配 |
| --- | --- |
| `lib/models/references.dart:renamedDnsServer / ProfileOverrides.renamedProxies` | `src/config_proxy_references.rs`：五种 DNS 服务器列表、两种 policy 值、NTP dialer |
| `ProxyGroupReferences.renamedProxies` | 既有组成员更新，以及 default-selected / empty-fallback |
| `ProfileReferences.renamedPicks` | 显式成员对应的选择、策略组键、当前组和展开状态 |
| `lib/providers/database.dart:_renameProxyIn` | 共享节点在每个自定义配置中的同名策略组判定；策略组改名只在所属配置处理 |
| `test/models/references_test.dart` | DNS 转义、策略值分隔、精确引用与 provider 同名节点选择保护 |

## 行为

DNS 按原版处理 `ts / tailscale / et / easytier` 主机名与 `#` 后不带等号的代理参数。保留普通 URL 主机、路径、查询、带等号的参数；转义替换名称中的百分号、空格、逗号及分号。解码采用严格 UTF-8，错误转义按原文本处理，`+` 不变为空格。直接依赖锁定缓存中已有的 percent-encoding 2.3.2，没有新增另一套 URL 解析器。

上游 policy 模型使用字符串；原生原始 YAML 还允许服务器数组，数组逐项更新并保留非字符串值。字符串 policy 只在引用实际改变后按原版以逗号加空格重新连接，未变化的值保持原样。未识别字段不递归替换。

节点池是共享资源；如果某配置的组名等于旧名或新名，该配置内的引用按原版保留，因为它们指向本地策略组。节点的每配置 dialer 关联键仍跟随共享资源改名，dialer 目标则遵循上述组名判定。

选择值仅在改名前策略组的显式 proxies 列表确实包含该名称时修改；不能把 provider 带来的同名节点选择改掉。策略组改名同步修改选择映射的键、当前组及展开集合，保留组内选中节点。备份碰到本地节点重名时复用同一逻辑。

保存前先完成排队中的选路操作。候选配置与选择映射一起提交给自有内核，持久化成功后才更新客户端内存状态。磁盘失败恢复旧内核与原选择、文件、元数据。外部内核仍不自动重载，测试只启动隔离的自有事件内核。

## 边界

当前实现针对自定义配置原始 YAML 与每配置元数据，不把单个配置的名称替换写进全局 overrides.yaml，也不处理标准订阅的任意原始文件改名。原版完整共享 provider 数据库、自定义整份导入、依赖删除提示、子规则名称 / 目标等仍未完整迁移。

验证入口：`config_proxy_references::tests` 与 `configuration_tests::reference_tests::proxy_renames_keep_dns_picks_shadowed_groups_and_rollback_consistent`。实际测试结果与日志见 `../history/PROGRESS_2026-11-18.md`。
