# MITM 模块移植记录（2026-11-17）

参考提交：FlClash `be84736605527034689c95bf27828ff27d912c5e`。

本批是模块解析层，尚未接入模块管理 UI、下载更新和代理执行。不能据此称为“模块已经可用”，也不会仅凭解析结果执行下载的脚本。

## 文件与来源

| 本地文件 | 用途 | 原版来源 |
| --- | --- | --- |
| `src/mitm/module.rs` | 参数声明 / 替换、Surge / Loon / Quantumult X 转换、主机与重写列表合并、规则转换、资源引用、脚本声明范围 | `lib/common/mitm_module.dart` |
| `src/mitm/module/stash.rs` | Stash YAML、参数类型 / JSON 转义、HTTP 各类列表、mock、script-providers、cron | 同文件的 `parseStash`、`_readStash*` |
| `tests/fixtures/mitm-stash.yaml` | 原版 Stash 测试样例副本，仅示例域名 | `test/common/mitm_module_test.dart` 中 `a Stash override` |
| `src/mitm/export.rs` | 已接入交换记录复制 / HAR 文件导出的格式转换 | `lib/common/mitm_export.dart` |

## 本批已实现的解析行为

- 元信息 name / desc / system / arguments-desc；Surge arguments、Loon input / select / switch / 数值参数、Stash 参数和选项。
- Surge 三层花括号、Loon花括号 / `${...}`、Stash `${args.name}` / `|json` / `$$` 转义。Loon 脚本对象参数保留布尔 / 数字 / 字符串 / 缺失 null。
- 用户主机排除在所有模块之前，所有 `%INSERT%` 主机在所有 `%APPEND%` 之前；其余列表保持模块顺序。
- 原生 URL / header / body 重写列表；Loon / QX / Stash 语法转换；map-local 的文本 / 文件 / base64 与资源引用。多行 Stash mock 正文转换为 base64。
- 规则类型别名、DIRECT / REJECT / REJECT-DROP 策略、拒绝型 URL-REGEX、嵌套 AND / OR / NOT、PROTOCOL → NETWORK、CIDR 默认前缀、端口语法。
- Surge / Loon 脚本形式、QX script-* 和五 / 六字段 cron、network 事件、Stash 脚本提供者 / cron。生成原生列表，不执行脚本。
- 保留原版跳过类别：未知节 / 设置、不可转换的规则 / 策略、jq / json-body / raw-header、条件语句、未知脚本类型 / 事件、禁用、相对资源缺失、远程资源未下载和不可解析行。
- 脚本授权范围同时包含原始可执行声明和资源解析后的脚本行，禁用的声明不会被遗漏；资源文件哈希变化能改变范围。实际用户确认由后续模块管理层负责。

原版参数解析中的某些宽松行为也保持一致，例如端口 0、反向端口区间仍通过格式检查；真正运行时的有效性应由规则执行层判断，没有擅自“纠正”为不同语义。

## 尚待完成

1. 模块模型 / ID、顺序、启用状态、参数与资源映射持久化；本地 / 远程模块创建、编辑、更新、删除、备份恢复。
2. 原版导入 URI、附件命名、内容哈希资源存储、16 MiB 资源下载限制与失败回滚。
3. 原版脚本启用 / 代码变化确认，取消时不替换旧模块；定时 / 事件 / 手动任务运行。
4. `MitmRules` 校验及代理执行：URL / 头 / body 重写、map-local、MITM JS 上下文。配置脚本 `main(config)` 引擎不能直接当作同一种 API。
5. 设置与模块编辑 UI，原版交换记录菜单“添加拒绝规则 / 添加 map-local 规则”接线；复制响应 / 正文项目应按原版状态条件显示。
6. 完整上游测试样例逐项迁移与管理层 / 网络集成测试。当前 11 个测试覆盖主要语法与固定样例，未宣称全部上游测试完成。

## 已执行验证

- Surge / Loon 解析测试 8/8：`.dev/mitm-module-scripts-20261117.log`。
- 四类格式解析测试 11/11：`.dev/mitm-module-final-20261117.log`，包括原版 Stash 各列表 / 脚本 / 跳过原因完整断言。
- 中间重构的生命周期声明、测试夹具路径编译错误均已修正，原始日志保留；不能把失败编译误称通过。
- 本轮导出界面 16 张 BMP 已无损转换为 PNG，逐张比对像素后仅删除对应 BMP，节省 54,459,578 字节。证据 `.dev/mitm-export-preview-compression-20261117.json`；用户数据 / 发布文件未删除。

完整串行回归结果见 `docs/PROGRESS_2026-11-17.md`；发布版本入口仍为 0.30.0。
