# 自定义资源删除前依赖提示

基线：FlClash `be84736605527034689c95bf27828ff27d912c5e`。

来源为 `lib/providers/actions/profiles.dart:proxyUsers / groupsInUse`、`lib/models/references.dart:proxyNamesInUse / dnsServerProxies`、`lib/views/profiles/custom/groups.dart:_handleDelete`、`custom_proxies.dart:_deleteMessage`；集合部分另对照 `providers/actions/clash_providers.dart:profilesReferencing`、`views/config/providers.dart:_handleDelete` 与 `models/references.dart:ruleSets`；中文提示沿用 `arb/intl_zh_CN.arb:providerInUse / proxyGroupInUse`。

## 已接入

- 本地节点：点击删除后查询所有自定义配置，列出仍使用该节点的配置名称。配置内有同名策略组时按原版排除，不把普通订阅原文当作共享节点引用。
- 策略组：只检查所属配置，忽略准备删除的组自身的成员 / 默认值，检查其它组的显式成员和默认节点、规则最终目标、每配置节点拨号目标、DNS 与 NTP。
- DNS：检查五种服务器列表与两种 policy 值，兼容本版原始 YAML 中的 policy 数组；按内核解码完整 fragment 后，最后一个无等号部分才是有效拨号代理，ts / et 等服务器主机也是引用。URL 主机、查询参数和非最终 fragment 不按字符串包含误报。
- 代理集合：读取策略组 use；规则集合：读取直接 / AND / OR / NOT / SUB-RULE 条件中的 RULE-SET、DNS policy 的键、按 fake-ip-filter-mode 分支读取的过滤项以及四种 sniffer matcher。DNS policy 值不是规则集合引用，普通节点成员也不是代理集合引用。
- 后台查询不保存文件、不重载内核。结果携带配置、分类、项目键、文件版本和界面请求序号；只有仍等待该结果的界面才弹出确认框。切换分类、重新打开、保存和关闭会取消等待；重复 / 迟到 / 其它项目结果被忽略。
- 多选（2026-12-04，groups.dart / custom_proxies.dart `_selected`）：节点与策略组行右键开始选择（原版长按），选择中点击行切换，顶栏换成“已选择 N 项”与删除、全选（已全选时清空）、取消选择；切换分类、打开、保存后清空。策略组按 groupsInUse 把所有待删组都排除在引用检查之外，只列出仍被保留项引用的组名（proxyGroupInUse），否则为“确定删除选中的策略组吗？”，单个为“确定要删除当前策略组吗？”；节点按 proxyUsers 合并所有选中节点，提示列出全部选中名称与使用它们的配置（providerInUse），否则为“确定删除选中的代理吗？”，单个为“确定删除当前代理吗？”。批量删除一次写入，仍经内核校验，失败时文件不变。
- 规则与本地节点的搜索（2026-12-04，ListEditorPage / custom_proxies.dart）：全选与删除只作用于当前显示的行；规则删除提示为“确定删除选中的规则吗？”或“确定删除当前规则吗？”。
- 复制策略组（groups.dart `_handleDuplicate`）：在原组后插入副本，名称按 copiedProxyName 去掉 `-NN` 后缀取第一个未占用的 `名称-01`、`名称-02`…（避开保留名、节点与策略组名）。
- 用户确认后走原有删除命令，仍验证当前文件版本、候选内核和文件事务；取消只关闭弹框。本版既有内核验证失败回退保留，没有自动清空引用、改成 DIRECT 或连带删除其它资源。

## 范围与差异

沿用上游读取范围：empty-fallback 会跟随改名，但当前上游 proxyNamesInUse 没有把它纳入删除依赖，本次没有自行扩展。SUB-RULE 的最终字段是子规则名称，不能当作代理目标。

已补节点、策略组、代理集合与规则集合的逐项删除提示。原生 provider 定义仍在单个配置内，因此集合提示只针对当前配置，不把其它配置的同名独立定义当成同一资源；（历史记录；共享规则集合、整份自定义导入此后已迁移，删除共享规则集合按 providerInUse 列出所有引用它的自定义配置；原版 SQLite 备份格式此后也已支持。）规则仍使用普通删除确认（子规则分类已按原版移除）；原始 YAML 中不受支持的规则类型可能需要先修正，查询错误不会默默跳过引用。

## 验证

`selected_groups_are_checked_and_deleted_together`（隔离事件内核）检查多项提示的三种文案、内核拒绝时文件不变、批量删除与复制命名；`--render-configuration-preview` 增加右键选择、常用 / 窄窗选择栏、批量删除请求与确认、取消选择各帧。

`config_dependencies::tests` 检查引用读取语义。隔离事件内核测试 `configuration_tests::reference_tests::dependency_delete_preview_is_fresh_read_only_and_keeps_validation` 检查跨配置查询、新增同名组后重新查询、只读、不存在 / 陈旧项目拒绝和删除失败保留原配置。`--render-configuration-preview` 增加待查询、错误配置结果、确认、深色 / 窄窗、取消、重复回调、确认动作及关闭后迟到结果等断言；实际结果见 `../history/PROGRESS_2026-11-18.md`。

后续规则集合集成复用 provider_references_survive_apply_rejected_edits_and_backup：删除前给出当前配置依赖提示，内核拒绝缺失集合后，原文件与 runtime.yaml 保持不变；之后仍可继续改名与备份往返。最新结果见进度文档。
