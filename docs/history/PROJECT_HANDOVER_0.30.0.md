# MITM 开工前项目交接基线

记录日期：2026-11-10（Asia/Shanghai）。此文档先于 MITM 生产代码修改落盘。

后续状态：同日晚已开始 MITM 实现，本文仍是开工前快照，不代表当前进度；当前能力与缺口见 `docs/mitm/MITM_PLAN.md`。

## 1. 当前状态与文档使用顺序

当前已验收版本 **0.30.0**；Rust + Slint 软件渲染原生 GUI，无 Flutter / Electron / WebView。界面重写并不代表全部功能等价。主入口 `启动.cmd` → `scripts/run.ps1` → `dist/current.json` → 版本化 EXE。当前项目根目录未使用 Git 版本管理，不能把编译目录当作源码历史。

先读本文了解全局；逐项状态读 ../../FUNCTIONAL_PARITY.md；配置管线读 ../../CONFIGURATION_PARITY.md；请求与代理分别读 ../../REQUEST_PARITY.md、../../PROXY_PARITY.md；来源读 ../../UPSTREAM_SYNC.md；测试证据读 VALIDATION.md。旧版本记录保留用于追溯，不代表当前缺口仍完全相同。本文是 0.30.0 基线快照，后续变更须追加日期和结果。

用户最新决定：**MITM 也需要实现**，撤销此前暂缓决定。现阶段状态是“已授权、待实现”，不是已经可用。不得为了显示入口就声称内核可用。

## 2. 已完成的能力（仅指以下具体范围）

| 范围 | 已有行为 | 主要入口 / 验证 |
| --- | --- | --- |
| 独立启动与内核 | 从原版复制配置初始化、独立端口与数据、DPAPI 密钥、本地控制器、启动自有内核、托盘退出清理自有子进程、单实例 | bootstrap / platform / credentials / event_core；真实内核与后台自检 |
| 策略组 | 原版列表和标签页、用户授权折叠组；菜单风格 / 排序 / 布局 / 尺寸 / 图标 / 超时过滤；搜索、全量节点、选路防抖、计算组首选和取消、按配置恢复 | proxies / selection / delay / worker；三布局共用行为 |
| 测速 | 按最终节点与 URL 存结果；最多 32 后台并发、排队 / 运行阶段、超时 / 失败区分、选择期间保持界面响应 | delay / api；不能以 HTTP 无 URL 历史冒充相同结果 |
| 国旗与图标 | Twemoji 国旗、独立 SVG 功能图标、节点右键加入共享本地池、实际选路与首选分开显示 | flags / ui/icons / ProxyNode |
| 仪表盘记录 | 实时 / 最近请求 / DNS 卡片内切换，三态排序、列宽与恢复、响应式列、累计计数、渐隐；摘要组网格和桌面代理弹层 | dashboard / dashboard_ui |
| 请求 | 原事件内核 request / requestTraffic；卡片 / 表格响应式、组合搜索 / 筛选、分组、稳定排序、列宽、详情、复制、关闭与跟随 | requests / request_view / request_ui / history |
| DNS | 真实 DNS 事件、查询表格、搜索 / 类型筛选、暂停 / 清空 / 详情；内核缓存清理与本地历史清空分离 | event_core / history / api |
| 日志 | 默认关闭、开关控制订阅、隐藏 / 切页继续收集；5000 条、消息与级别搜索、级别多选、导出 / 复制、跟随 / 暂停、浮动滚动条 | logs / log_ui / log-scrollbar |
| 普通配置 | 文件 / URL 导入、单项 / 全部后台更新、配额日期、自动更新、编辑名称 / URL、排序 / 应用 / 删除、二维码 / 导出 / 原文 / 运行配置查看 | subscriptions / profile_ops / worker |
| 配置文件编辑 | UTF-8 文件载入、未保存确认、编辑冲突检测、4 MiB 边界；生成候选并用真实内核校验，保存 / 热加载失败恢复 | profile_ops / Store / worker |
| 标准扩展 | 每配置附加规则、共享全局规则、独立启停全局规则、排序、MATCH 目标回退 | configuration |
| 脚本扩展 | 直接复用原 Rust QuickJS；Promise / 同步、异常 / 超时、空结果保留配置；共享脚本 CRUD / 同步 / 排序，防迟到下载覆盖 | config_script / resource_downloads |
| 自定义配置基础 | 策略组基础表单与 YAML 切换；节点 / 规则 / 集合 / 子规则 YAML 编辑；共享节点池与每配置 dialer；use 引用订阅、改名跟随及刷新 | custom_profiles / configuration_ui |
| 保存与恢复 | 多文件事务、候选校验、自有内核热加载失败联合回退；备份资源 ID / 节点冲突重映射与失败文件清理 | Store / tools / configuration_tests |
| Windows 与设置 | 关闭到托盘、静默 / 自动运行、当前用户登录启动、LAN / IPv6 / TCP / 进程识别 / 日志级别、代理连接处理偏好 | platform / worker / tools |
| 主题基础 | 跟随系统 / 深浅色、只读检测系统主题、运行中刷新与保存 | Settings.theme_mode / tick_theme |
| 快捷键 | 12 个动作、物理按键录制、有效性、冲突转移、取消 / 移除、注册暂停恢复和清理 | hotkeys；未向桌面注入按键 |
| 本项目备份 | 本地 ZIP、WebDAV PUT/GET、保留目标机器密钥和连接信息、追加恢复资源 / 配置 | tools；不是原版数据库全量备份 |

## 3. 未做与部分完成（不能作为完成项）

1. **MITM 全链路**：证书 / 信任状态、选择解密主机、模块 / 脚本、交换记录 / body / 重放等尚无本项目实现；详见 ../mitm/MITM_PLAN.md。
2. 自定义配置整份导入、拆分共享资源、原版完整账号 / 协议 / provider 表单、关联删除提示、嵌套集合引用改名、标签自动消歧的所有场景。现有 YAML 能编辑字段，不等于表单已移植。
3. 代码编辑器高亮、行号、查找替换、原版统一暂存再提交生命周期。
4. 主题主色与颜色风格、纯黑、字体 / 缩放、侧栏模糊、玻璃和导航 / 标签动画；当前只有主题模式。
5. 多语言；目前中文。
6. 图标集资源、资源全量导入导出、原版 SQLite 备份兼容，provider / Geo 缓存全量迁移。
7. 原版更新检查、自动更新程序、常规 / 进阶设置的完整表单。
8. 请求和日志全部转场、日志原版 reverse 视觉轴与逐字选择；仪表盘全部形态 / 移动抽屉和全局缩放。
9. DNS 独立页全部列排序和自定义列宽；不能与仪表盘 DNS 卡片已有排序混淆。
10. HTTP 兼容模式没有原事件历史，也没有晚到 provider 的同等选路恢复；不得轮询活动连接制造历史。
11. 对外可复现发布：当前事件内核为本机原版副本，尚未从固定源码重建并建立完整发布链。

以上大多数在上游有界面 / 业务源码；MITM 的实际核心实现缺失是单独边界。不能将“未做”解释为“上游没有”。

## 4. 目录用途与保留策略

| 目录 | 用途 | 维护 / 数据边界 |
| --- | --- | --- |
| src/ | Rust 生产业务、平台适配、模型和内嵌测试 | 必须保留，修改后运行相关测试 |
| src/config_script/ | 原版 Rust 脚本模块、console 与来源说明 | 更新上游先比较原文件；勿另写 JS 子集 |
| src/hotkeys/ | 快捷键规则、Windows 注册线程、物理按键和 UI 录制 | 分离平台动作和界面草稿 |
| ui/ | 主 Slint 页面、配置组件、日志滚动条 | 不应复制业务规则到各布局 |
| ui/icons/ | 原生 SVG 图标 | 沿用既有图标体系 |
| ui/flags/ | 国旗图形和 Twemoji 许可说明 | 分发须保留 NOTICE |
| tests/fixtures/ | 从上游复制的脚本和配置测试输入 | 是测试数据，不是用户配置 |
| scripts/ | 环境、安装工具链、构建、启动、图标资源处理 | 构建不应永久修改全局工具链 |
| core/ | mihomo 校验内核、原事件内核 EXE 与来源说明 | 不改外部正在运行的核心；不是完整可重建核心源码 |
| data/ | 本机实际独立运行数据 | 含敏感信息，不能当测试临时目录或上传；不要自动清理 |
| data/profiles/ | 导入的原始配置 YAML | 可能含节点凭据和订阅信息；更新会替换原文件 |
| data/updates/ | 下载 / 校验过程暂存 | 可能含秘密，不能整目录打包作调试资料 |
| dist/ | 当前和历史版本 EXE、分发核心、许可、文档、预览 | current.json 指定当前入口；旧程序被占用时并排生成 |
| previews/ | 人工检查 / 分享的页面 PNG | 有些为旧版本，不能单独作为新版本验收依据 |
| target/ | Cargo debug / release / deps / build 增量输出 | 可再生成；不是交接源码或运行数据 |
| licenses/ | 第三方许可副本与索引 | 分发保留；包含 QuickJS / rquickjs 等 |
| docs/ | 交接快照、开发说明与 MITM 工作计划 | 后续更新保留基线日期和结果 |
| .dev/ | 本地工具链、参考源、试验脚本、日志、截图、测试目录 | 混合内容，不可整体删除 / 上传；细分见下 |

### .dev 分类

- flclash-reference/：固定上游参考源码；prism-reference/：对应 UI 依赖源码。只读对照，不能直接当本项目生产源码修改。
- cargo/、rustup/：项目内 Rust 工具链 / 缓存；mingw-tools/：GNU 工具；zig/：编译 QuickJS 的便携 C 编译器；zig-cache/、zig-local-cache/：编译缓存。
- downloads/、crate-parts/、probe-deps/、mihomo-package/：工具 / 依赖下载和解包中间产物。可能影响离线重建，清理前确认可重新下载。
- package-preview-v*/、configuration-*-preview/、logs-*、dashboard-*、picker-*、request-preview-*、visual-*、layout-*、perf-* 等：按版本或专题保存的离屏结果 / 测量。0.30.0 最终结果是 package-preview-v0300-final/；同版本无 final 的目录可能包含失败状态。
- session-v0300/、package-check-*-data/、native-core-probe/：隔离运行 / 协议探测目录；与 data/ 不同，测试仍须只停止其自有子进程。
- *.log、*.stderr、package-verification-*.json：构建 / 测试 / 自检证据，保留失败记录；分享前检查是否含敏感信息。
- *.py、*.ps1：历史一次性编辑 / 探测 / 验证脚本；多数不是幂等迁移，**不要批量重跑**。特别是 wire/refine/document 类脚本可能重复插入或将版本倒退。

本文附录列出开工时实际目录清单，未逐个推断历史截图的业务有效性。

## 5. 数据文件与运行架构

`settings.json` 保存本项目偏好与共享配置资源；`profiles.json` 保存配置元数据、扩展、选路状态和 dialer；`profiles/<id>.yaml` 是原始文件；`runtime.yaml` 是生成后运行文件，不应拿来当长期人工编辑入口；`overrides.yaml` 为独立覆写（未保存覆写时可不存在）；`secret.dpapi` 使用当前 Windows 用户保护控制器密钥。Geo 数据、provider 缓存、core.log / core-validation.log 均属于运行数据。备份 ZIP 含脚本和节点配置，依旧敏感；不导出控制器密钥。

UI 回调 → Command → Worker 独立线程 → API / 原版事件 RPC；Worker 发布 Snapshot，main 增量更新 Slint 模型。事件接收与窗口是否显示分离；历史有界且仅在内存。资源下载后台运行，提交前检查源 URL / 内容标记。配置保存先构建候选、核心 -t，再热加载自有核心并提交磁盘，失败恢复；已有外部核心不随资源编辑自动改写。

用户机器原版 `%APPDATA%/com.follow/clash/` 与本项目 data/ 分离。不得打印订阅链接、密钥、节点密码或整份配置。不得为测试开启系统代理 / TUN 或停止外部核心。

## 6. 上游、许可与更新

- FlClash 固定提交：be84736605527034689c95bf27828ff27d912c5e。
- Prism：63450c0ac0e8e1b2c0f3ed4ad7926dc94e083185。
- 核心二进制来源见 ../../core/EVENT-CORE-NOTICE.md、../../core/NOTICE.md。接口 v1.19.33 不代表二进制恰好由上述参考提交构建。
- 本项目 GPL-3.0-or-later；脚本引擎底层 QuickJS / rquickjs 为 MIT，Twemoji / 其他组件按各 NOTICE / licenses 文件处理。
- 上游更新先比较业务与协议 / 默认值 / 测试，再更新独立适配层；Slint 不能直接合并 Flutter 页面。记录新提交、功能差异及验证结果，不宣称自动合并完成。

## 7. 可复现验证和当前发布

在项目根目录运行：

```powershell
. .\scripts\env.ps1
cargo test --offline --locked -- --include-ignored --test-threads=1
cargo build --release --offline --locked
# 仅离屏，不启动工作线程 / 代理流量
.\target\release\flclash-rs.exe --render-configuration-preview .dev/config-check
.\target\release\flclash-rs.exe --render-layout-preview .dev/layout-check .dev/layout-source-v0300.json
```

完整首次环境准备见 scripts/setup.ps1；QuickJS C 编译器由 setup-c.ps1 下载官方 Zig 0.13.0 并检查 SHA。受限环境的本地回环 / 编译器子进程可能需要沙箱提升。离线缺依赖时应显式补依赖，不删除 lock。

后台会话用 `.dev/verify-package-v0300.ps1 -DataHome .dev/session-v0300`，仅在该隔离目录已正确准备时执行；不要省略 DataHome 后无意使用生产 data。不会自动操作桌面。版本打包用 scripts/build.ps1，验收后更新 current.json。

已验收：116/116 完整串行测试；最终 EXE 201 个离屏状态及操作断言；打包程序后台连接事件核心成功、测试核心残留 0，原配置和系统代理未变。证据 tests-v0300-final.log / layout-v0300-verified.log / package-verification-v0300.json。首次整套离屏因前一组窄窗残留坐标失败，已修复测试初始化并重建；失败证据仍保留。

0.30.0 EXE：25,905,152 字节，SHA-256 `9c36761cf3aa97a84ab042bb8a8f5c8fb9e93b653e14672f6fde0ebab9a213b6`。后台无窗口 / 无代理流量 GUI 工作集采样 28.9 MiB、私有字节 4.6 MiB，不代表前台满历史内存。旧并行真实核心测试曾有本地 TCP 超时，串行通过不代表所有并发 / 生产网络错误已解决。

## 8. MITM 开工规则

先保留本文与机器可读基线，再开始 MITM 分支工作。先逐项查协议 / models / 页面 / 核心注册与测试，不用仅有 UI 的声明冒充核心能力。用户已要求 MITM，因此不再以“此前暂缓”停止研究和实现；实际核心缺失的实现路径和新增行为需清楚记录。证书信任安装、系统代理 / TUN 与真实流量实验不在一般代码编辑中自动执行。

## 9. Rust 文件职责

- `src/api.rs`：HTTP 控制器与事件 RPC 封装。
- `src/bootstrap.rs`：原版副本初始化、监听隔离与独立核心验证。
- `src/configuration.rs`：规则、脚本转换、共享节点、资源变更。
- `src/configuration_tests.rs`：配置跨功能真实核心与备份 / 网络测试。
- `src/configuration_ui.rs`：配置资源到 Slint 模型映射。
- `src/credentials.rs`：Windows DPAPI。
- `src/custom_profiles.rs`：自定义 YAML 编辑、组表单编解码、引用注入与重命名。
- `src/dashboard.rs`：仪表盘摘要数据。
- `src/dashboard_ui.rs`：仪表盘记录表格与偏好。
- `src/delay.rs`：按 URL 延迟状态与后台测速。
- `src/event_core.rs`：本地命名管道、原版 RPC 和事件接收。
- `src/flag_assets.rs`：国旗资源映射。
- `src/flags.rs`：国旗 / 名称识别。
- `src/history.rs`：请求 / DNS 有界历史。
- `src/log_ui.rs`：日志模型、跟随与滚动交互。
- `src/logs.rs`：日志解析、查询与记录数据。
- `src/main.rs`：启动、CLI、UI 回调与快照应用。
- `src/platform.rs`：Windows 窗口、托盘、单实例、系统代理与启动适配。
- `src/preview.rs`：仅开发用离屏页面和实际事件断言。
- `src/profile_ops.rs`：配置文件草稿、冲突检查、候选校验。
- `src/proxies.rs`：代理节点过滤排序、选中 / 首选和布局计算。
- `src/request_ui.rs`：请求页 UI 控制器。
- `src/request_view.rs`：请求表格列、排序、筛选与分组规则。
- `src/requests.rs`：连接记录与平滑速率。
- `src/resource_downloads.rs`：脚本后台下载与自动更新排队。
- `src/selection.rs`：按组选择防抖和连接处理偏好。
- `src/store.rs`：设置 / 配置持久化、运行配置生成与多文件事务。
- `src/subscriptions.rs`：后台订阅下载、配额 / 文件名、自动更新任务。
- `src/tools.rs`：覆写、备份恢复、WebDAV 和资源工具。
- `src/ui_models.rs`：增量 Slint 模型同步。
- `src/worker.rs`：工作线程命令、核心生命周期、事务编排、订阅和配置应用。

## 10. 开工时实际目录附录

### src/

- `api.rs`
- `bootstrap.rs`
- `config_script/`
- `configuration.rs`
- `configuration_tests.rs`
- `configuration_ui.rs`
- `credentials.rs`
- `custom_profiles.rs`
- `dashboard.rs`
- `dashboard_ui.rs`
- `delay.rs`
- `event_core.rs`
- `flag_assets.rs`
- `flags.rs`
- `history.rs`
- `hotkeys/`
- `log_ui.rs`
- `logs.rs`
- `main.rs`
- `platform.rs`
- `preview.rs`
- `profile_ops.rs`
- `proxies.rs`
- `request_ui.rs`
- `request_view.rs`
- `requests.rs`
- `resource_downloads.rs`
- `selection.rs`
- `store.rs`
- `subscriptions.rs`
- `tools.rs`
- `ui_models.rs`
- `worker.rs`

### ui/

- `app.slint`
- `configuration.slint`
- `flags/`
- `icons/`
- `log-scrollbar.slint`

### tests/

- `fixtures/`

### scripts/

- `build.ps1`
- `env.ps1`
- `extract_flags.py`
- `run.ps1`
- `setup-c.ps1`
- `setup.ps1`
- `zig-cc.cmd`

### core/

- `../../core/EVENT-CORE-NOTICE.md`
- `FlClashCore.exe`
- `mihomo.exe`
- `NOTICE.md`

### licenses/

- `qrcode-MIT.txt`
- `quickjs-MIT.txt`
- `../../README.md`
- `regex-MIT.txt`
- `rquickjs-MIT.txt`
- `unicode-segmentation-MIT.txt`

### .dev/

- `cargo/`
- `configuration-click-preview/`
- `configuration-final-preview/`
- `configuration-preview/`
- `controls-v0110/`
- `controls-v0110-clicks/`
- `crate-parts/`
- `dashboard-fade-v0200/`
- `dashboard-interactions-v0190/`
- `dashboard-preview-v0180/`
- `dns-cache-preview-v0170/`
- `downloads/`
- `file-editor-preview-initial/`
- `file-editor-preview-v0270/`
- `flclash-reference/`
- `layout-v090/`
- `layout-v090-final/`
- `logs-follow-clamped-v0250/`
- `logs-follow-clear-v0250/`
- `logs-follow-fixed-v0250/`
- `logs-follow-preview-v0250/`
- `logs-follow-settled-v0250/`
- `logs-interactions-v0240/`
- `logs-preview-v0230/`
- `logs-preview-v0240/`
- `menu-regression/`
- `mihomo-package/`
- `mingw-tools/`
- `native-core-probe/`
- `package-check-v051-data/`
- `package-check-v052-data/`
- `package-check-v053-data/`
- `package-check-v060-data/`
- `package-preview-v0100/`
- `package-preview-v0110/`
- `package-preview-v0120/`
- `package-preview-v0130/`
- `package-preview-v0140/`
- `package-preview-v0150/`
- `package-preview-v0160/`
- `package-preview-v0170/`
- `package-preview-v0180/`
- `package-preview-v0190/`
- `package-preview-v0200/`
- `package-preview-v0210/`
- `package-preview-v0220/`
- `package-preview-v0230/`
- `package-preview-v0240/`
- `package-preview-v0250/`
- `package-preview-v0260/`
- `package-preview-v0270/`
- `package-preview-v0280/`
- `package-preview-v0300/`
- `package-preview-v0300-final/`
- `package-preview-v080/`
- `package-preview-v090/`
- `package-proxy-v0100/`
- `package-proxy-v0110/`
- `package-proxy-v090/`
- `perf-after/`
- `perf-before/`
- `perf-v052/`
- `picker-refined-v0220/`
- `picker-v0220/`
- `preview-v060/`
- `preview-v061/`
- `preview-v061-final/`
- `preview-v070/`
- `preview-v070-actions/`
- `preview-v070-complete/`
- `preview-v070-final/`
- `preview-v070-fixed/`
- `preview-v070-menus/`
- `previews/`
- `previews-v030/`
- `previews-v040/`
- `previews-v050/`
- `previews-v2/`
- `prism-reference/`
- `probe-deps/`
- `proxy-large-v090/`
- `proxy-large-v090-final/`
- `proxy-large-v090-trace/`
- `proxy-large-v090b/`
- `proxy-large-v090c/`
- `proxy-large-v090d/`
- `proxy-review/`
- `qr-decoder/`
- `release-menu-v051/`
- `release-previews-v050/`
- `release-v052/`
- `release-v053/`
- `release-v060/`
- `release-v060-verified/`
- `release-v061-verified/`
- `release-v062-verified/`
- `release-v070-verified/`
- `request-preview-release-candidate/`
- `request-preview-v080/`
- `request-preview-v080b/`
- `request-preview-v080c/`
- `request-preview-v080d/`
- `request-preview-v080e/`
- `rustup/`
- `scrollbar-preview-v0260/`
- `session-v0300/`
- `summary-final-v0210/`
- `summary-grid-v0210/`
- `traffic-ui-v0130/`
- `upload-preview-v0280/`
- `visual-checked/`
- `visual-delivery/`
- `visual-final/`
- `visual-fix/`
- `visual-polished/`
- `visual-refined/`
- `visual-v053/`
- `zig/`
- `zig-cache/`
- `zig-local-cache/`

