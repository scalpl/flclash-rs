# MITM 实现工作记录

> 2026-12-24 起自写的本地代理、重写与脚本引擎已删除，解密改由 Concord 内核完成，见 [UPSTREAM_SYNC.md](../../UPSTREAM_SYNC.md) 的“MITM 改用 Concord”。以下为历史记录。

2026-11-10：用户要求 MITM 也要实现，撤销旧的“暂缓”。开始生产实现前已保存 ../history/PROJECT_HANDOVER_0.30.0.md 与 ../history/BASELINE_0.30.0.json；发布入口仍为已验收 0.30.0。

## 当前核对结果

固定参考提交 be84736605527034689c95bf27828ff27d912c5e 中，`core/protocol.go` 与 `lib/core/method.dart` 有以下 8 个方法；`core/common_test.go:153` 的 mitmAbsent 以及 TestEveryCoreMethodConstantIsDispatchable 明确说明未注册核心处理器。不能只解除 FEATURE_MITM 开关。

| 方法 | 所需能力 | 当前本项目状态 |
| --- | --- | --- |
| mitm.certificate | 查询 CA 元信息与指纹 | 未实现 |
| mitm.generateCertificate | 生成并持久化 CA | 未实现 |
| mitm.validate | 验证 MITM 配置 / 模块 | 未实现 |
| mitm.issueCertificate | 签发主机证书 / 信任检测配套 | 未实现 |
| mitm.runScript | 按 MITM 脚本上下文执行 | 未实现；已有配置 JS 引擎不能直接冒充相同 API |
| mitm.exchanges | 交换记录分页 / 查询 | 未实现 |
| mitm.exchange | 交换详情和命中动作 | 未实现 |
| mitm.body | 有界 body 读取 | 未实现 |

目前只核对本地固定参考源，尚未查证上游其他分支或后续提交是否已有完整核心。不得据此断言所有版本都没有。

## 可以依据的原版源码

- `lib/models/clash_config.dart:Mitm / MitmRules`：开关、捕获、主机列表、规则和信任指纹模型。
- `lib/models/core.dart:MitmCertificate / MitmScriptOutput / MitmExchangeSummary / MitmExchangeList / MitmAction / MitmExchange / MitmBody`：RPC 数据契约。
- `lib/core/interface.dart`：8 个方法参数与返回值处理；`core/protocol.go`：方法常量。
- `lib/providers/mitm.dart`：CA 查询 / 生成、信任状态、交换记录获取；刷新间隔 2 秒。
- `lib/common/mitm_trust.dart`：平台证书信任检查与操作。
- `lib/views/config/mitm.dart`、`mitm_modules.dart`：设置和模块页。
- `lib/features/mitm/module_editor.dart`、`providers/actions/mitm_modules.dart`、`database/mitm_modules.dart`：模块解析、更新、持久化和编辑。
- `lib/features/connection/mitm_exchanges.dart`、`mitm_body.dart`、`mitm_exchange_menu.dart`：请求 / 响应、body、菜单操作。
- `lib/common/mitm_body.dart`、`mitm_protobuf.dart`、`mitm_export.dart`、`mitm_module.dart`：解码、导出与模块处理。

## 实施顺序与完成条件

1. 核对上述模型默认值、JSON 字段、RPC 参数、失败类别以及上游相关测试；建立本项目独立 MITM 模块，不能塞进通用请求历史后声称完成。
2. 查证可用核心来源。优先可复用的公开实现和可复现构建；若没有，补充自有核心实现并记录与上游契约的对应和差异。不能向不支持的方法发送请求后将 not_implemented 当作成功。
3. 实现 CA 存储、签发及只读信任检测；安装 / 删除证书为单独明确用户操作，不在构建、测试、打开窗口时自动进行。CA 私钥不进入日志、截图或普通备份。
4. 实现主机匹配、排除和默认关闭状态，再以隔离回环 TLS 服务验证实际解密 / 转发、异常回退与非匹配主机直通。真实外部用户流量不作为自动测试输入。
5. 实现有界交换索引 / body 存储、分页 / 清理 / 详情；对压缩、二进制、超大 body、流式与敏感信息边界建立测试。不沿用无限全量驻留。
6. 根据原模型实现模块、MITM 脚本 API、匹配动作与导出；不能把配置 main(config) API 当作请求 / 响应脚本环境。
7. 接入设置、资源与请求详情 UI，能力不足时明确显示原因；离屏验证常用 / 窄窗、深浅色、菜单、空 / 加载 / 错误和并发更新。
8. 更新备份范围、许可与来源映射，完整串行回归和最终发布文件隔离验收后才能更新版本入口。0.30.0 基线保留。

## 尚待确定的问题

实际核心集成层、HTTP/2 / WebSocket / QUIC 和证书固定的支持范围，脚本运行时完整 API 与限制，body 的磁盘 / 内存配额和清理策略。以上属于待核对 / 实施范围，不是已实现承诺；无法从原源码得到的行为必须单独标明，不能悄悄缩减为仅 HTTP 明文抓包。

## 当前进度

- [x] MITM 开始前保存完整交接文档、目录用途和基线哈希。
- [x] 核对固定参考提交中的协议声明与缺失核心处理器证据。
- [x] 定位模型、页面、信任、模块、交换记录与 body 相关源文件。
- [x] 完整模型 / 参数测试：8 个方法常量、`Mitm` / `MitmRules` 默认值与键、桌面 / Android 限额、证书 / 交换 / body / 脚本输出解析、参数构造、CA 指纹选择、主机提升、验证结果分列表。
- [x] body 本地解码与展示：标准 base64、字符集声明保留、控制字符判定、JSON 缩进、预览行 / 字符上限、十六进制行、Protobuf / gRPC / gRPC-Web 正文格式解码。
- [x] 事件内核错误保留 `code`：`not_implemented` 与管道故障分开，`call` 对外文本不变。
- [x] `Settings.mitm` 持久化（不写入控制器密钥）；模块已注册进构建。
- [x] 可用核心来源核实：固定参考提交与当前上游 `main` 均无 8 个方法处理器；没有可直接复用的核心实现，改由本项目实现本地 MITM 代理。
- [x] 本地 CA：首次启动生成，PKCS#8 私钥用 DPAPI 保护，证书 / 指纹 / 有效期持久化，主机证书按上限缓存；未破坏已有信任时不会静默重建。
- [x] 最小全链路：HTTP/1.1 CONNECT、按主机表解密、上游经 mihomo mixed 端口 CONNECT、非解密主机字节透传、普通 HTTP 绝对 URL 转发、TLS close_notify、有界交换 / body 捕获。
- [x] 原生 MITM 设置页（工具 → MITM）：开关、主机列表、抓包开关、状态、监听地址、CA 指纹与文件路径；离屏深浅色截图已检查。
- [x] 证书信任：用 crypt32 读取当前用户 Root 库中的 SHA-1 指纹；设置页显示“已信任 / 未信任”，安装 / 移除按钮分别调用 `certutil -addstore -user Root` 和 `certutil -user -delstore Root`，安装需 Windows 系统确认，不自动执行。
- [ ] HTTP/2、WebSocket 升级、QUIC；当前固定 HTTP/1.1，`h2` 设置尚未生效。
- [x] HTTP/1.1 流式 body：固定长度、chunked、EOF 响应及固定长度 / chunked 上传边转发边捕获有界前缀，超出抓包上限标记截断；支持 Expect: 100-continue。仍未完成上传时上游提前拒绝 / 全双工。
- [ ] URL / 头 / body 重写、map-local、MITM 脚本与完整模块执行；模块管理、安装链接导入及 RS 备份已接入。
- [x] 模块解析层：Surge / Loon / Quantumult X / Stash 主体语法、参数、资源引用、规则和脚本列表转换；普通规则已接自有内核，重写 / map-local / 脚本执行仍未完成，来源和缺口见 `docs/mitm/MITM_MODULE_PORT.md`。
- [x] 本地模块仓库 / 资源适配层：模型持久化、更新时保留用户修改、脚本变更重新确认、附件、排序、内容哈希缓存、16 MiB 下载限制、失败旧资源保留和有界目录清理；已接 worker / 模块 UI / 后台调度及 RS 本地 / WebDAV 备份恢复，原版 SQLite 互通仍未完成。
- [x] 工具 → MITM → 模块管理：新建 / 编辑、URL / 文件导入、更新 / 删除、参数 / 附件、上移下移、解析与跳过原因、草稿返回与脚本确认；模块主机列表在线应用。运行层重写 / map-local / 脚本未完成，页面明确说明。
- [x] 普通模块规则前置到最终配置，遵循总开关、模块启用状态 / 顺序 / 参数；变更校验后更新自有内核，提交失败恢复旧配置，附加外部控制器不更新。详见 `docs/mitm/MITM_MODULE_ROUTING.md`。
- [x] 交换记录导出：链接、POSIX cURL、原始请求 / 响应、响应正文复制和 HAR 1.2 文件；首次敏感数据导出按原版要求确认，截断正文保留标记，HAR 写入失败保留原文件。
- [x] 交换记录：工具 → MITM → “交换记录”列表，显示方法 / 路径 / 状态 / 耗时 / 上下行大小 / 时间，点击查看请求与响应头、body 预览；仅保留本机内存，1 秒刷新。
- [x] 交换详情及列表行右键菜单：按原版状态条件显示复制响应 / 正文及 map-local；生成拒绝 / map-local 草稿到新建或已有本地模块，完整响应作为保存时写入的附件，Stash 只复制规则。触摸 / 键盘上下文手势及重写执行仍待完成。
- [ ] 交换记录分页 / 手动清理 / 重放；详情已拆为概览 / 请求 / 响应三个标签；仍用原生只读文本显示，静态图片、全文只读查看、Hex / Base64 和基础正文查找已迁移；全部匹配高亮、任意光标起点、代码高亮 / 行号 / 折叠及完整正文编辑器仍未完成，见 docs/mitm/MITM_DETAIL_TABS.md、MITM_BODY_CONTENT.md 和 MITM_BODY_FIND.md。Protobuf / gRPC 解码已接入，但 HTTP/2 gRPC 传输仍待实现。
- [ ] 系统代理自动指向 MITM 端口之外的生命周期细化；当前由用户点击“系统代理”，启用 MITM 时该按钮指向 MITM 端口。
- [ ] 完整串行回归和最终发布验收。

2026-11-10：协议 / 模型层、body 解码、CA 与 HTTP/1.1 本地代理已进入构建；MITM / CA / body / 代理共 30 项单元测试通过。仍未完成 h2 / 脚本 / 重写和交换详情 UI；不能把设置页或 HTTP/1.1 子集称为完整 MITM。

2026-11-11：补充 CA 信任检测与当前用户证书库安装 / 移除，版本号提升到 0.31.0；新增工具 → MITM → 交换记录列表 / 详情（请求与响应头、文本或十六进制 body 预览，1 秒刷新）。MITM 相关测试 31 项。证书安装仍只由用户点击触发，测试只读证书库，不写入系统信任。

本轮没有执行证书安装 / 移除、系统代理 / TUN、原版数据或现有运行核心的修改。

2026-11-17：对照 lib/common/mitm_export.dart 与原测试移植六种交换记录复制 / 导出；抓包开关在线更新，不再重启代理丢失已有历史。记录页自动刷新修正为同时覆盖设置页和交换页，取消额外 500 条 UI 截断（仍受抓包总配额控制）。完整串行回归 157/158：大上传回环测试在读取最终响应头时出现 Windows 10054，证据已保留；未达到稳定发布验收。
