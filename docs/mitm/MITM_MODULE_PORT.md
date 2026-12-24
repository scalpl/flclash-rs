# MITM 模块移植记录（2026-11-17）

> 2026-12-24 起自写的本地代理、重写与脚本引擎已删除，解密改由 Concord 内核完成，见 [UPSTREAM_SYNC.md](../../UPSTREAM_SYNC.md) 的“MITM 改用 Concord”。以下为历史记录。

参考提交：FlClash `be84736605527034689c95bf27828ff27d912c5e`。

当前已接入模块管理 UI、worker 后台更新、主机列表在线应用，以及普通 `[Rule]` 规则前置和自有内核更新。模块重写 / map-local / 脚本执行仍未接入，不能把管理界面称为完整模块运行支持，也不会仅凭解析结果执行下载的脚本。

## 文件与来源

| 本地文件 | 用途 | 原版来源 |
| --- | --- | --- |
| `src/mitm/module.rs` | 参数声明 / 替换、Surge / Loon / Quantumult X 转换、主机与重写列表合并、规则转换、资源引用、脚本声明范围 | `lib/common/mitm_module.dart` |
| `src/mitm/module/stash.rs` | Stash YAML、参数类型 / JSON 转义、HTTP 各类列表、mock、script-providers、cron | 同文件的 `parseStash`、`_readStash*` |
| `src/mitm/modules.rs` | 模块索引 / 正文保存、更新、参数、顺序、附件、启用确认、资源缓存 / 下载 / 清理 | `lib/models/common.dart:MitmModule`、`database/mitm_modules.dart`、`providers/actions/mitm_modules.dart` |
| `src/mitm/manager.rs` | worker 动作、后台导入 / 更新 / 修复、编辑冲突与脚本确认状态 | `providers/actions/mitm_modules.dart`、`features/mitm/module_editor.dart` |
| `src/mitm/backup.rs` | 本地模块正文 / 附件备份、索引追加恢复、失败文件回滚 | `common/backup.dart:BackupEntries`、`providers/actions/backup.dart` |
| `src/mitm/runtime.rs`、`src/store.rs`、`src/worker.rs` | 普通模块规则前置到最终配置、自有内核校验 / 更新 / 回滚 | `providers/state/profile.dart`、`common/task.dart:makeRealProfileTask` |
| `src/mitm_ui.rs`、`ui/mitm-modules.slint` | 工具 → MITM → 模块：列表、详情、参数、附件、解析内容、编辑与确认弹窗 | `views/config/mitm_modules.dart`、`features/mitm/module_editor.dart` |
| `src/mitm/module/links.rs` | 安装链接解析、附件命名、向 INI 节追加交换记录规则的辅助 | `common/mitm_module.dart` |
| `tests/fixtures/mitm-stash.yaml` | 原版 Stash 测试样例副本，仅示例域名 | `test/common/mitm_module_test.dart` 中 `a Stash override` |
| `src/mitm/export.rs` | 已接入交换记录复制 / HAR 文件导出的格式转换 | `lib/common/mitm_export.dart` |
| `src/mitm/exchange_rule.rs`、`src/mitm/manager.rs:rule` | 交换记录生成拒绝 / map-local 草稿、完整响应附件、Stash 复制回退 | `features/connection/mitm_exchange_menu.dart`、`features/mitm/module_editor.dart` |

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

1. 完整拖放排序和原版富文本代码编辑器；当前已有上移 / 下移排序及保留草稿的原生文本编辑器。模块已接 RS 本地 / WebDAV 备份恢复，尚不支持原版 SQLite 备份，边界见 `MITM_MODULE_BACKUP.md`。
2. 交换菜单的触摸 / 键盘上下文手势完整对齐；当前 Windows 列表行右键和详情菜单共用复制 / 导出及添加拒绝 / map-local 草稿，目标选择及附件保存见 `MITM_EXCHANGE_RULES.md`。
3. 定时 / 事件 / 手动脚本任务运行。启用和代码变化后的确认已接 UI；取消保持关闭，不代表运行引擎已经可用。
4. `MitmRules` 校验及代理执行：URL / 头 / body 重写、map-local、MITM JS 上下文。配置脚本 `main(config)` 引擎不能直接当作同一种 API。
5. 完整执行前校验 / 无效行反馈；目前详情页显示解析结果和各类跳过原因，未冒充缺失核心的验证结果。交换记录复制响应 / 正文及 map-local 项目已按原版状态条件显示，并在后端复核。
6. 完整上游测试样例逐项迁移与管理层 / 网络集成测试。当前 11 个测试覆盖主要语法与固定样例，未宣称全部上游测试完成。

普通 `[Rule]` 注入及自有内核应用已完成，来源、测试和失败边界见 `MITM_MODULE_ROUTING.md`；附加外部控制器不会被本地模块变更更新。

## 本地仓库与资源适配层

- 用户数据目录内 `mitm/modules.json` 保存原模型对应字段，`mitm/modules/<id>.txt` 保存正文，`mitm/resources/<sha256前32位>[.扩展名]` 保存资源。CA 仍由原 `mitm/ca.*` 管理，不进入模块索引。
- 采用 Rust 版本本地 JSON 索引，不直接读写原版 SQLite；未改动原版数据库。模块正文和索引各自通过临时文件替换；索引保存失败会恢复旧正文。这是普通错误回滚，尚非多文件断电事务。
- 新增脚本模块默认关闭；启用需调用端明确接受脚本。远程更新比较原始声明与解析后资源路径，有新脚本 / 代码或脚本数增加时关闭。更新保留当前参数和用户关闭状态，旧下载结果不能复活已删除模块或覆盖已变化的同步地址。
- 内容哈希资源缓存不可被同名不同内容覆盖；远程下载失败保留之前仍存在的文件。传输不继承系统代理，需调用端显式传入管理路由；gzip / deflate 解码与线数据均限制 16 MiB。HTTP 错误保留状态码，不将 URL 查询参数写入错误消息。
- 清理仅枚举两个自有子目录的受管理文件，不递归删除；保留索引引用、调用端正在保存的 held 文件和非管理文件，并核对规范化后的目录边界。调用端必须在 worker 空闲边界进行清理，不能与后台未登记的保存并行。
- 存储与下载 API 已接模块 UI；导入 / 保存 / 更新由用户操作触发，启用 MITM 后按原版 geo 更新设置进行自动更新和缺失资源修复。解析 / 保存 / 确认均不执行脚本；不操作系统证书信任或代理 / TUN 开关。

## 已执行验证

- Surge / Loon 解析测试 8/8：`.dev/mitm-module-scripts-20261117.log`。
- 四类格式解析测试 11/11：`.dev/mitm-module-final-20261117.log`，包括原版 Stash 各列表 / 脚本 / 跳过原因完整断言。
- 仓库 / 资源下载 5 项测试已包含在最终完整串行回归 **174/174** 中：`.dev/mitm-modules-repository-checked-20261117.log`。中间 SHA256 测试常量多写两位已纠正，未修改正确的生产哈希逻辑。
- 中间重构的生命周期声明、测试夹具路径编译错误均已修正，原始日志保留；不能把失败编译误称通过。
- 本轮导出界面 16 张 BMP 已无损转换为 PNG，逐张比对像素后仅删除对应 BMP，节省 54,459,578 字节。证据 `.dev/mitm-export-preview-compression-20261117.json`；用户数据 / 发布文件未删除。

完整串行回归结果见 `docs/history/PROGRESS_2026-11-17.md`；发布版本入口仍为 0.30.0。
