# 配置引用重命名

参考 FlClash `be84736605527034689c95bf27828ff27d912c5e`：

- `lib/models/references.dart`：`RuleReferences.renamedRuleSets`、`ProfileOverrides.renamedRuleSets` 及 matcher 解析。
- `lib/database/rules.dart:renameRuleProvider`：直接规则与 AND / OR / NOT / SUB-RULE 条件分别处理。
- `lib/providers/database.dart:ClashProviders.put`：修改定义和引用的事务边界。
- `test/models/references_test.dart`：精确名称匹配、DNS policy 冒号语义、fake-IP 规则及反向改名。

## 当前实现

`src/config_references.rs` 负责引用转换，独立于 Slint 界面。`src/custom_profiles.rs:edit_named` 在规则集合定义改名时调用；仍使用既有候选内核校验、应用、文件事务与失败回退。

覆盖直接 RULE-SET、AND / OR / NOT / SUB-RULE 条件中的嵌套 RULE-SET；DNS 的 nameserver-policy 与 proxy-server-nameserver-policy 键、fake-ip-filter 各种形式；sniffer 的 force-domain、skip-domain、skip-src-address、skip-dst-address。

按原版精确匹配名称，不做任意 YAML 字符串替换。保留规则字符串的空白、大小写和额外参数，保留 matcher 前缀与后缀、DNS 服务器值及未知字段。名称带冒号时，单个 DNS policy key 与逗号列表按原版分别解析；替换内容按字面写入，规则中的并列引用支持名称互换。YAML 序列化仍可能改变文件排版与注释，这不是原始字节编辑器。

## 存储适配边界与未完成项

2026-12-05 更新：规则集合已迁为应用级共享集合（见 ../../CONFIGURATION_PARITY.md “全局共享规则集合”），改名按 v0.9.5 `ClashProviders.put` / `renameRuleProvider` 改写全部自定义配置的直接 / 嵌套规则、DNS 与 sniffer 引用；原版同样不改全局规则与订阅配置。本节以下为当时（be84736，单配置存储）的历史记录：规则集合定义曾在单个自定义配置内，改名只更新该配置。

后续已补节点 DNS 参数、NTP dialer、group default-selected / empty-fallback 与 renamedPicks，含同名策略组保护和备份冲突改名，详见 PROXY_REFERENCE_RENAMES.md；仍不能视为全局资源模型全部对齐。子规则自身名称及目标重命名也未完整迁移；原版 references 测试明确注明自定义表单不写 sub-rules，本版原始 YAML 入口不能据此声称已有同等上游流程。SUB-RULE 条件内部的 RULE-SET 则属于本次已覆盖范围。

## 验证

`config_references::tests` 采用原版测试语义，另验证替换字面量、交换名称、不修改未知字段。`configuration_tests::reference_tests` 在隔离自有事件内核中检查保存、真实应用、陈旧编辑拒绝、同名拒绝、Windows 文件锁失败回退及备份恢复。最终执行结果记录在 `../history/PROGRESS_2026-11-18.md`，测试入口不代表测试已通过。
