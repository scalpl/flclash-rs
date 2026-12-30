# 上游跟进约定

本文依次为源码映射表、跟进步骤、v0.9.6 与 v0.9.7 的跟进记录、MITM 改用 Concord 和页面层级。0.23.0 至 0.38 发布线（对照 v0.9.5 及以前）的记录在 [docs/history/UPSTREAM_SYNC_TO_0.9.5.md](docs/history/UPSTREAM_SYNC_TO_0.9.5.md)。

目标：功能、交互与原项目保持对应，优先保证完整性和可维护性，在此前提下适度节省内存。原项目没有的功能先与用户确认。已确认的额外功能为策略组“折叠分组”样式。

参考仓库：https://github.com/chen08209/FlClash

当前源码基线：0.38 发布线（`port/mitm-live-capture`）为 v0.9.5 `deba70d`；`port/upstream-096` 跟进 v0.9.7 `d488ab6`（Prism `c661c80`、Concord `75f4014`），见文末“v0.9.7 跟进计划”。2026-12-30 核对：原版在 v0.9.7 之后只有两个官网提交（`b8869626`、`3bd22c49`），没有需要跟进的改动。本地只读参考目录 `.dev/flclash-reference`。更早的基线依次为 v0.9.4 `89791d7`（2026-11-23 起）与 `be84736`，下文早期条目写的 be84736 指当时的基线，各版本差异分别列在[早期跟进记录](docs/history/UPSTREAM_SYNC_TO_0.9.5.md)的“v0.9.4 跟进”“v0.9.5 跟进”两节。界面框架不同，不能直接合并 Flutter 页面；协议与业务规则需要逐项对照迁移。

| 功能 | 上游源码入口 | Rust 适配入口 |
| --- | --- | --- |
| 策略组菜单、默认设置 | `lib/views/proxies/proxies.dart`、`lib/models/config.dart`、`lib/common/l10n_labels.dart` | `ui/app.slint`、`src/store.rs`、`src/worker.rs` |
| 策略组布局、节点排序和过滤 | `lib/views/proxies/list.dart`、`lib/views/proxies/group_tabs.dart`、`lib/views/proxies/card.dart`、`lib/views/proxies/common.dart`、`lib/common/layout.dart`、`lib/common/compute.dart`、`lib/providers/state/proxies.dart` | `src/proxies.rs`；三种显示共用数据、选择和测速逻辑 |
| 按 URL 测速、测试并发和阶段 | `lib/common/compute.dart`、`lib/providers/actions/proxies.dart`、`core/delay.go`、`core/hooks.go` | `src/delay.rs`、`src/api.rs:probe`、`src/event_core.rs`、`src/worker.rs`；完整映射与边界见 PROXY_PARITY.md |
| 按配置当前组 / 展开 / 选择状态 | `lib/models/profile.dart`、`providers/actions/proxies.dart`、`common/task.dart`、`core/proxy.go:patchSelectGroup`、`core/hub_test.go` | `src/store.rs`、`src/worker.rs`、`src/api.rs`、`src/event_core.rs`；旧格式兼容、备份、provider 加载前恢复与失败回滚，HTTP 兼容边界见 PROXY_PARITY.md |
| 选择防抖、连接处理、测速超时 | `lib/common/function.dart`、`lib/providers/actions/proxies.dart`、`lib/views/config/general.dart`、`lib/common/constant.dart`、`core/connection.go`、`core/config.go` | `src/selection.rs`、`src/delay.rs`、`src/worker.rs`、`src/api.rs`、`src/event_core.rs`、`src/store.rs`、`src/tools.rs`、`ui/app.slint`；边界见 PROXY_PARITY.md |
| 节点选择与计算组覆盖 | `core/proxy.go`、`lib/views/proxies/card.dart` 的 `selectGroupProxy` | `src/api.rs`、`src/worker.rs` |
| 仪表盘表格与配置卡片 | `lib/views/dashboard/widgets/connections_table.dart`、`lib/views/profiles/profiles.dart`、`lib/common/layout.dart` | `src/dashboard.rs`、`src/history.rs`、`src/store.rs`、`ui/app.slint`；仪表盘各数据投影、配置卡片信息及排序保存分别适配，不拼接表格字符串 |
| 活动连接、最近请求 | `lib/views/connection/requests.dart`、`core/hooks.go`、`core/request_traffic.go` | `src/requests.rs`、`src/history.rs`、`src/worker.rs`、`src/request_view.rs`、`src/request_ui.rs`；断点 / 筛选 / 列宽 / 跟随 / MITM 缺口逐项见 REQUEST_PARITY.md |
| DNS 事件 | `core/dns_query.go`、`core/hooks.go` | `src/event_core.rs`、`src/history.rs` |
| 配置更多菜单与删除 | `lib/views/profiles/profiles.dart`、`preview.dart`、`lib/providers/actions/profiles.dart`、`lib/providers/actions/setup.dart:getProfileWithId`、`core/provider.go:handleClearEffect` | `src/profile_ops.rs`、`src/store.rs:remove_profile`、`src/worker.rs:delete_profile`、`src/platform.rs`、`ui/app.slint`；导出原始文件，预览本项目生成配置。外部控制器适配保持不自动停止 / 切换 |
| 分享二维码 | `lib/ui/qr_code.dart`、`lib/ui/qr_matrix.dart`、`lib/common/dialog.dart:showQrCode` | `src/profile_ops.rs:qr` / `qr_image`；复用 qrcode 编码器，明确设置原版 byte / UTF-8 ECI / M 纠错 / 版本 1–40，黑白与四模块 quiet zone，不手写编码算法 |
| 同步、圆圈加号 | `lib/ui/icons/app_glyphs.dart` 的 `AppGlyphs.sync` / `addCircle`，Prism `Glyph.strokeWidth` | `ui/icons/refresh.svg` / `add.svg`；按原版圆弧起点、扫角、箭头、圆半径与线宽迁移，按钮布局集中由 IconAction 按实际宽高居中 |
| 国家图形 | `assets/fonts/Twemoji.Mozilla.ttf`、`lib/ui/fonts.dart` | `scripts/extract_flags.py`、`src/flags.rs`、`ui/flags`；导出原版 COLR/CPAL 图形并缓存 SVG，不改节点原始键名 |
| Slint 模型生命周期 | 上游 Provider 按状态更新；框架适配 | `src/ui_models.rs`、`src/main.rs`；复用模型，仅通知变化行，避免把整组模型重建当刷新 |
| 原版内核 IPC | `core` 中消息、管道与事件协议 | `src/event_core.rs`；HTTP 兼容接口集中在 `src/api.rs` |
| 订阅调度与编辑 | `lib/models/profile.dart`、`lib/providers/actions/profiles.dart`、`lib/views/profiles/edit.dart`、`lib/application.dart`、`lib/common/request.dart` | `src/subscriptions.rs`（20 分钟扫描 / 后台下载 / 解压 / 取消）、`src/store.rs`（持久化和事务回退）、`src/worker.rs`（最新编辑与运行内核协调）、`ui/app.slint`；默认与重试规则随上游核对，不另加退避算法 |
| 配置、备份、资源 | `lib/providers/actions/backup.dart`、`lib/views/config`、`lib/views/resources.dart` | `src/store.rs`、`src/tools.rs`、`src/bootstrap.rs` |
| MITM 模块解析 / 管理 / 备份 | `lib/common/mitm_module.dart`、`lib/providers/actions/mitm_modules.dart`、`lib/common/backup.dart:BackupEntries` | `src/mitm/module.rs`、`src/mitm/modules.rs`、`src/mitm/manager.rs`、`src/mitm/backup.rs`、`src/mitm_ui.rs`、`ui/mitm-modules.slint`；具体映射和剩余项见 docs/mitm/MITM_MODULE_PORT.md |
| MITM 设置（进阶配置分组、选项、抓包、证书） | `lib/views/config/advanced.dart`（MITM 分组）、`lib/views/config/mitm.dart`、`lib/common/mitm_trust.dart` | `ui/app.slint`（进阶配置 MITM 标签、第 18 / 22 / 23 页及确认弹窗）、`src/worker.rs:apply_mitm`、`src/mitm/ca.rs:read_info / remove`；各选项由 Concord 执行；主机名列表 `src/mitm_hosts_ui.rs`（ListEditorPage、list_edit_view.dart showListEntryDialog、quick_edit.dart、input_entries.dart parseListInput、search.dart SearchQuery） |
| 模块普通路由规则 | `lib/providers/state/profile.dart:setupState / mitmModuleSources`、`lib/common/task.dart:makeRealProfileTask` | `src/mitm/runtime.rs`、`src/store.rs:runtime_with_profiles`、`src/worker.rs:apply_module_rules`；自有内核校验 / 应用 / 失败恢复，外部控制器不修改，见 docs/mitm/MITM_MODULE_ROUTING.md |
| MITM 交换导出及生成规则 | `lib/features/connection/mitm_exchange_menu.dart`、`lib/features/mitm/module_editor.dart`、`lib/common/mitm_export.dart` | `src/mitm/export.rs`、`src/mitm/exchange_rule.rs`、`src/mitm/manager.rs:rule`、`ui/app.slint`；详情菜单、规则草稿与附件保存见 docs/mitm/MITM_EXCHANGE_RULES.md，重写执行仍未完成 |
| MITM 交换列表 | `lib/features/connection/mitm_exchanges.dart:_pathOf / _millis / _MitmExchangeItem / MitmExchangesView` | `src/mitm/list.rs`、`src/mitm_ui.rs:exchange_row`、`src/worker.rs:mitm_rows`、`ui/mitm-exchange-item.slint`；列表规则 / 空态已接，桌面详情侧栏见 docs/mitm/MITM_DETAIL_SHEET.md；连接级请求标签见[早期跟进记录](docs/history/UPSTREAM_SYNC_TO_0.9.5.md)“解密连接的 HTTP 请求（2026-12-12）” |
| MITM 桌面详情弹层 | `mitm_exchanges.dart:showInSheet / MitmExchangeView`；Prism 63450c0 的 `paged_sheet.dart / sheet.dart / side_sheet.dart`；`test/widgets/side_sheet_width_test.dart` | `ui/app.slint:desktop-sheet-width / mitm-detail-sheet`、`src/main.rs`、`src/worker.rs`、`src/mitm/hex.rs:ticket`；宽度 / 返回 / 取消、独立 popup parent 与剩余差异见 docs/mitm/MITM_DETAIL_SHEET.md |
| MITM 交换详情标签 | `lib/features/connection/mitm_exchanges.dart:_MitmExchangeDetail / _MitmSideView`、`detail_tabs.dart` | `src/mitm/detail.rs`、`src/worker.rs:load_mitm_detail`、`src/main.rs`、`ui/app.slint`；概览 / 请求 / 响应、重复头与 pending 状态，原生文本控件适配范围和缺口见 docs/mitm/MITM_DETAIL_TABS.md |
| MITM 正文十六进制 | `lib/features/connection/mitm_body.dart:_MitmHexView`、`lib/common/mitm_body.dart` | `src/mitm/hex.rs`、`src/mitm_ui.rs:HexRows / body`、`src/worker.rs:mitm-body / mitm-body-copy64`、`ui/app.slint`；全量已捕获字节、字体宽度自适应列数及冻结快照 Base64，见 docs/mitm/MITM_HEX_VIEW.md |
| MITM 正文图片 / 全文 | `lib/features/connection/mitm_body.dart:MitmBodySection`、`lib/pages/editor.dart` | `src/mitm/hex.rs:View / preview_image`、`src/mitm_ui.rs:body`、`ui/app.slint`；静态图片 240px、完整文本只读查看、原始字节导出不受显示影响；保留缺口及 codec 许可见 docs/mitm/MITM_BODY_CONTENT.md |
| MITM 正文查找 | `lib/pages/editor.dart:FindPanel`、`plugins/code_forge/lib/code_forge/find_controller.dart / keyboard_shortcuts.dart / controller.dart` | `src/mitm/find.rs`、`src/mitm_find_ui.rs`、`ui/body-text.slint`；后台 ECMAScript 查询、原生字节偏移选择、大小写 / 正则 / 快捷键、440px 换行；高亮及光标差异见 docs/mitm/MITM_BODY_FIND.md |

自有 MITM 传输适配：固定上游 core/common_test.go 明确无 MITM handler，HTTP/1.1 Connection 头转发按 RFC 9110 §7.6.1 实现，统一入口 src/mitm/proxy.rs:forwarded_headers，内存 wire 回归位于 src/mitm/proxy_header_tests.rs；不是复用上游 MITM 核心。证据与限制见 docs/mitm/MITM_HOP_HEADERS.md。（2026-12-24 起自写代理已删除，由 Concord 内核提供，见“MITM 改用 Concord”。）

## 跟进步骤

1. 保留现有基线，获取目标版本到单独的参考目录；记录目标提交和子模块提交。先阅读上述入口的差异，再扩展检查其调用方和数据模型。
2. 区分上游业务变更、Rust 平台适配和用户已授权的样式扩展。业务与协议优先迁入共用模块，显示组件不各自复制选择、测速或过滤逻辑。
3. 在 `FUNCTIONAL_PARITY.md` 更新逐项状态及未覆盖行为。不能因为接口能调用，就把整项标为完全迁移。
4. 对协议、过滤排序、配置回滚及备份兼容执行相应回归；界面用离屏预览检查，再用短暂后台会话验证真实内核。弹出菜单需验证分类展开、具体选项、返回、关闭和设置保存，不能只确认能渲染；`--render-layout-preview` 包含这些点击回归。不要自动切换用户窗口或修改原版数据。
5. 记录实际采用的上游提交、内核源码版本和验证结果后，再更新程序版本及 `dist/current.json`。内核发布边界见 `core/EVENT-CORE-NOTICE.md`。

这是一份更新流程与源码映射，不是自动更新器；尚未宣称能自动合并上游代码。

主题模式：原版 lib/views/theme.dart:_ThemeModeItem 与 models/config.dart（默认 system），对应 store.rs:theme_mode、platform.rs:system_dark、worker.rs:tick_theme、ui/app.slint；旧配置无模式时保留 dark，旧备份恢复为固定深浅色。系统检测只读，不改 Windows 注册表。

仅统计代理流量：lib/providers/actions/common.dart:updateTraffic、lib/views/config/general.dart:_connectionItems、models/config.dart、core/connection.go / protocol.go → api.rs:traffic、worker.rs:poll、store.rs、tools.rs、ui/app.slint。原版 RPC only-proxy 保留已关闭连接累计量，HTTP 模式不做推算替代。

订阅显示名称：common/request.dart:getFileNameForDisposition、models/profile.dart:update / defaultLabel、providers/actions/profiles.dart:updateProfile → subscriptions.rs:disposition_name / Download.suggested_name、worker.rs:finish_update。filename* 优先，已有或下载期间编辑的名称不覆盖；无效扩展编码会安全回退普通 filename，名称不作为磁盘路径。

启动行为：lib/bootstrap.dart:silentLaunch、providers/actions/setup.dart:initStatus、views/config/general.dart:_startupItems、models/config.dart → main.rs:background、worker.rs:启动连接流程、store.rs、tools.rs、ui/app.slint。旧版本缺少 auto_run 字段保留此前自动启动行为，新配置默认 false；不写开机启动注册表。

开机启动：common/launch.dart、manager/window_manager.dart、config/general.dart 的 autoLaunch → platform.rs:auto_launch_value / set_auto_launch_value、worker.rs:auto-launch、ui/app.slint。Winreg 仅使用 HKCU Run 的 FlClashRS 独立值；保存失败恢复，启用后新版本修复自身路径。此机器设置不从备份导入。

DNS 缓存清理：views/dns_queries.dart:_clearDnsCache、core/connection.go:handleClearDnsCache、protocol.go:dnsClearCacheMethod → api.rs:clear_dns_cache、worker.rs:clear-dns-cache、app.slint 与 icons/broom.svg（按 AppGlyphs.broom 坐标适配）。仅事件内核支持，与本机历史清空完全独立。

仪表盘连接列：views/dashboard/widgets/connections_table.dart:_connectionColumns（620 / 880 断点、字段顺序、固定列宽与目标 / 规则 1.3:1 比例）、features/connection/tracker_info_table.dart:trackerDurationText → dashboard.rs:live、request_view.rs:rule / duration、app.slint:DashboardTable。沿用窄表格比例分配，避免原生中文字体下固定列挤压目标；新增字段不改变历史 / DNS 表格。底部渐隐已补齐，见下方溢出与协议计数映射。

仪表盘表头：connections_table.dart:_Table / _connectionColumns / _requestColumns / _dnsColumns、widgets/record_table.dart:nextRecordSort / RecordSorter / TableColumnWidthsMixin → dashboard_ui.rs（三态、稳定排序、原始计数 / 时间键、每标签列宽）、request_view.rs:layout / resize 共用适配、app.slint:DashboardTable。完整输入先排序再截取 100 行，历史仍有界；独立 DNS 页不复用仪表盘的排序和列宽偏好。列宽写入 dashboard_view 并纳入 tools.rs ZIP，排序不持久化、重建标签后恢复默认。

仪表盘溢出与协议计数：widgets/card.dart:DashboardFadeOut（height=44）、connections_table.dart:overflows / TCP / UDP、proxy_groups.dart:_GroupGrid.overflows → app.slint:DashboardFade / ProtocolChip / 摘要滚动区域、dashboard_ui.rs:accept。原生软件渲染在统一卡片背景上叠加透明到卡片色的渐变，保持视觉渐隐与事件穿透；仅按总内容是否溢出启用，不随滚动到底而取消。摘要已升级为下方单 / 双列网格，溢出按当前密度的行高、间距和底部留白计算。

策略组摘要：proxy_groups.dart:ProxyGroupsCard / _GroupTiles.columnsFor / _TimeoutChip、dashboard/layout.dart:DashboardDensity.of、widgets/icon.dart:GroupMonogram、providers/state/proxies.dart:delay → app.slint:DashboardGroups（172px 每列最小宽度、52/60px 高度、6/8px 间距、16/20px 底部）、dashboard.rs:group_summary / monogram、worker.rs:emit。桌面密度使用当前正文可用宽高，缩放仍为 1；网格按行复用原生 ListView。超时沿用 delay.rs 按当前选路 / URL 解析的状态，每组分别计数；未知值不算超时。SummaryGroup 模型独立、增量更新，不再将摘要限制在前 1000 组。（后续：图标资源已补；全局缩放与低高度 / 两列摘要见[早期跟进记录](docs/history/UPSTREAM_SYNC_TO_0.9.5.md)“仪表盘布局”；移动端布局不适用于桌面。）桌面弹层见下方映射。

桌面代理选择弹层：proxy_groups.dart:showProxiesSheet、proxies/proxies.dart:ProxiesView(picker:true)、test/widgets/side_sheet_width_test.dart → app.slint:ProxyPane / proxy-picker、worker.rs:Command::ProxyPicker / proxy_query、main.rs 的弹层快照分发。桌面宽度 clamp(window*0.4,360,560)，满高且随窗口变化；统一模态遮罩拦截底层点击。列表 / 标签页 / 折叠组只保留一份视图实现，复用现有节点选择、测速与保存。打开不改变 Worker.page；搜索暂时独立，统一关闭处理恢复查询、搜索框状态与滚动，跨页关闭保护新页查询。原版移动底部抽屉与路由转场未迁移；原生额外提供关闭按钮。

## v0.9.6 跟进计划（分支 port/upstream-096，2026-12-16）

参照：原版 v0.9.6（`dc3f620`，相对 v0.9.5 改动 1187 个文件）；新内核 Concord 为子模块 `concord`（`1a5fa60`，本地 `.dev/concord-ref`）。

- 内核：Go 内核与 Go 事件内核被删除，改为 Concord（Rust，GPL-3.0）。嵌入方式与现有事件内核同构：本程序开管道，按 `concord <address>` 启动内核，会话令牌经 stdin 交给它，帧为长度前缀；Concord 另有令牌握手。控制接口为 JSON-RPC 2.0（`schema/api.json`，81 个方法），同时保留 Clash REST 接口。
- 适配层：现用事件内核方法需改名或改形，例如 `shareLink.decode/encode` → `convert.decodeLinks/encodeLinks`、`proxy.validate` → `validate.proxies`、`filter.validate` → `validate.filters`、`core.gc` → `core.releaseMemory`、`config.update` → `config.apply / config.patch`；新增 `connection.watch`、`events.watch`、`usage.*`、`mesh.*`、`mitm.*`。映射集中放在一个适配模块，与业务规则、界面分开。
- 编译：原版在 windows-2022（MSVC）上用 Rust 1.100、NASM、Go（Tailscale 的 tsnet）编译 `concord-desktop`。本程序本机是 windows-gnu 工具链，内核按原版方式在 GitHub Actions 编译最稳妥。
- 不兼容处：relay 组须改用 `dialer-proxy`；部分 Shadowsocks 加密方式、智能组 LightGBM 选项被跳过；外部面板不能 `/restart`、`/upgrade`。

阶段（每段结束都能单独运行）：
1. 内核接入：取得 Concord 内核，打包；改写启动、握手与方法映射；请求、日志、测速、代理选择、TUN 改用 Concord。Go 事件内核在这一段结束前保留作对照。
2. 原版 v0.9.6 已有行为的对齐：配置下发、订阅更新不覆盖未保存修改、配置模板、测速逐个显示、大策略组搜索。
3. 新功能：用量统计、MITM 模块（取代本程序自写的 MITM 代理，补上 v0.9.5 遗留的 HTTP/2、脚本、重写、map-local）、Tailscale、请求路由与时间线、出口质量与内存历史。
4. 界面：按 Prism 外壳调整。

当时状态（2026-12-18；此后并入下文“v0.9.7 跟进计划”，现状以那一节为准）：
- 阶段 1：已完成；真实系统服务下开 TUN、Tailscale 登录与出口节点仍未实测。Go 事件内核与 mihomo 仍随包保留。
- 阶段 2：配置下发、订阅更新保护、测速、节点表单、整份导入、内核能力已对齐，见下文“阶段 2 进展”。配置模板与大策略组搜索的界面差异未逐项核对。
- 阶段 3：已移植流量统计、Tailscale（设置、状态页、设备、仪表盘实时状态）、出站 IP 纯净度评分、内存卡趋势样式。状态卡样式与出口地址开关、两列仪表盘（2026-12-18）也已移植，`c7b27778` 已全部跟进。请求时间线的计时与结束原因、请求页抓包概览（`11a31709`，2026-12-18）已移植。`11a31709` 中 HTTP 分段的右侧详情窗格于 2026-12-25 移植，见“MITM 改用 Concord”第四步。
- 阶段 4：进行中（2026-12-18）。`0fd5a454` 的日志页已按 Prism 外壳移植（`views/logs.dart`、prism `table_layout.dart:tableColumnWidths / resizedTableColumns`、`features/connection/connection_filter_row.dart:_StatusTabs / _StatusMenuButton`、`widgets/record.dart:RecordSelectedRow` → `ui/logs.slint`、`src/logs.rs:STATUSES / COLUMNS / column_widths / resize_columns`、`src/log_ui.rs`）；主题页与工具行进展见下。导航入口见下，其余列表行 / 弹层组件与图标仍需跟进，扫描页仅适用于移动端。

阶段 1 进展（2026-12-16）：
- 内核：`.github/workflows/concord.yml` 按原版方式编译 `1a5fa60`，产物 `concord.exe` 与 `concord_tsnet.dll`，校验和记在其 `dist.json`；发布工作流把它们打进程序包。
- 传输：`src/concord_ipc.rs`（令牌握手，HMAC-SHA256 用 Windows BCrypt）、`src/concord_core.rs`（管道、JSON-RPC、流与 credit）；真实内核测试通过。
- 适配：`src/concord_host.rs` 以 Go 事件内核的 `Host` / `Client` 接口驱动 Concord，`event_core::Client` 分为 Go 与 Concord 两种。配置写入数据目录 `config.yaml` 后以 `config.apply`（不带 profile，整份生效）下发，控制器与密钥作为 host 设置；`engine.start` 启动监听。`connection.watch` / `dns.watch` / `route.watch` / `events.watch` / `log.watch` / `traffic.watch` 转成原有的 request、requestTraffic、dns、routeChanged、delay、geoUpdate、dialerLoop 事件与日志行；`config.update` 转 `config.patch`（TUN 只能经它开关），`core.gc` / `core.memory` 转 `core.releaseMemory` / `core.stats`。
- 开关：环境变量 `FLCLASH_RS_CONCORD` 指向 `concord.exe` 时用它（设为空则强制用 Go 事件内核）；未设时用程序包 `core\concord.exe`（2026-12-16 起 `release.yml` 调用 `concord.yml` 编译，按 `dist.json` 校验后与 `concord_tsnet.dll` 一并打包，见 `core/CONCORD-NOTICE.md`）。cargo 编译的开发版没有它，仍用 Go 事件内核。均需使用事件内核；Go 事件内核与 mihomo 在阶段 1 结束前仍随包保留。
- 助手服务（2026-12-16）：助手协议升到 9，按 v0.9.6 `hand_over_session` 把会话号作为 IPC 令牌写到内核标准输入，管道名沿用 `FlClashRS-<会话号>`；Concord 的启动按 HelperLauncher / FallbackCoreLauncher，助手就绪时经它启动，启动前被拒才直接启动。开启 TUN 时的授权与重启改为针对 Concord（启用开关时助手登记的就是 `concord.exe`）。旧版助手（协议 8）会被判为未就绪，开 TUN 时重新授权安装一次。
- 服务检测（2026-12-16）：`probe.services` / `probe.outboundIp` 按 v0.9.6 `service_probe.dart` 映射（`proxy` 参数，`epoch` / `version` 转成原有路由戳）。Concord 不返回路由命中（hits），也没有 `route.check`，路由变化后结果按重测处理，不再核验沿用。
- 短时调用（2026-12-16）：`shareLink.encode` / `decode`、`proxy.validate`、`filter.validate`、`ruleSet.dump`、`ruleSet.compile`、`config.decrypt`、`proxy.convert` 按 v0.9.6 改名为 `convert.encodeLinks` / `decodeLinks`、`validate.proxies` / `filters`、`ruleSet.*`、`config.decrypt`、`convert.subscription`（文件读取用 profile 引用与内联输出），回复转回原有形状；运行中的 Concord 直接应答，未运行时由短时 Concord 内核（`concord_host::OneShot`）应答。切换节点的 `proxy.select`、其后的 `connection.close` / `network.reset`（proxies.dart changeProxy）与 `delay.test` 一并接入。
- Geo 与 Tailscale（2026-12-16）：v0.9.6 的 GeoResource 去掉了 GEOIP（GEOIP.dat），使用 Concord 时资源页与“全部更新”只列 MMDB / ASN / GEOSITE（`resources::files`）；Go 内核下仍有 GEOIP。助手安装时按 v0.9.6 install_copy_of_helper 把内核旁的 `concord_tsnet.dll` 一并复制，卸载时删除；Go 内核没有该库，旧副本会被清掉。
- 尚未接入：真实系统服务下开 TUN、Tailscale 登录与出口节点未实测。
- Tailscale 设置（`503bd173` models/config.dart Tailscale / TailscaleExt.coreJson、common/task_mesh.dart _applyMesh / tailnetProxiesOf、task.dart _applyRulesAndGroups、providers/tailnet.dart、views/config/tailscale.dart、setup_apply.dart updateTailnet，2026-12-17）：`src/tailscale.rs` 与设置页（第 29 页）；设置按原版字段名保存在 settings.json（认证密钥用 DPAPI），配置的前置代理存为 profile 的 `tailscale-dialer-proxy`；运行配置在规则之后写 `mesh.tailscale`，前置代理不在配置中时直连，设备名默认取本机主机名的 DNS 标签；指向 TAILSCALE 的附加规则只在开启时保留。状态改为每秒调用 `mesh.status`（原版用 `mesh.watch`），登录调用 `mesh.login` 后等 30 秒内的新链接再打开浏览器。单独的状态页、设备列表、出口节点选择与仪表盘卡片见下一条；原版改动前比较已应用配置与本机节点的细节（_unaffected）简化为“在线时先确认”。真实内核测试用本机关闭端口作控制服务器，验证 Concord 接受配置并进入 needsLogin。
- Tailscale 状态页与设备（`503bd173` views/config/tailscale_status.dart TailnetView / _ConnectionPrompt / _Summary / _ExitNodeItem、tailscale_devices.dart、tailnet_hero.dart TailnetScene / TailnetHero、providers/tailnet.dart TailnetExit、setup_apply.dart selectTailnetExit，2026-12-17）：第 30 页，从设置页的状态行进入；先前内嵌在设置页的提示移到这里，与原版一致。出口节点经 `mesh.setExitNode` 切换，内核接受后才保存；设备详情的 Ping 调用 `mesh.ping`（5 秒），都在后台线程进行。场景图用形状绘制、不做动画（原版连接中与有流量时动画）；收发流量取每秒的 `mesh.status`（原版另以 2 秒轮询）。原版备份导出补上 `tailscale` 与 profile overrides 的 `tailscale-dialer-proxy`（认证密钥按原版明文）；恢复原版备份时 Tailscale 设置此前读入后未生效，已一并修正。本程序自己的备份也带上 Tailscale 设置，但不含认证密钥（DPAPI 只在本机可解），恢复时保留当前的密钥。仪表盘实时状态的 Tailscale 卡片（`tailnet_status.dart` TailnetLiveStatus、`live_status.dart` liveStatusSources、tailnet_hero.dart TailnetBadge）：`tailnetLive`（开启、不为 idle、内核未停止）时排在模块同意之后、运行中的核心之前；按钮为主色加电脑图标、不显示数字，角上叠状态角标；卡片的场景图下按状态显示要点（本机地址与在线数、尚未登录、网络名、错误、控制服务器），正文与操作按原版（登录、查看），点击场景图或“查看”打开状态页，此时返回按钮回到仪表盘。开发者页“实时状态卡片测试”加入原版五张 Tailscale 预览。

阶段 2 进展（2026-12-16）：
- 订阅更新保护（`7e648b0c` profiles.dart saveContent / updateProfiles）：下载期间保存配置文件不再被拒绝，保存后结束该配置正在进行或等待的更新（`subscriptions::Jobs::supersede`），迟到的下载被丢弃、不覆盖新内容；“全部更新”同时启动（上限沿用 maxConcurrentImports 4，原版不设上限），运行中再按无效，失败项全部结束后一并提示。
- 测速（`bf11949a` proxies.dart proxyDelayTest / _runDelayTests）：点单个节点测速不再排在已排队的测试之后（`delay::State::start_now`），该节点已在排队或测试中时保持原位；同一节点与地址在各次请求间只测一次、并发上限 32、结果逐个到达，此前已与原版一致。大策略组的名称索引与排序键（`proxy_index.dart`）、组列表偏移与边缘渐隐绘制属 Flutter 渲染优化，本程序按需刷新原生列表，不移植。
- 节点表单字段（`7e648b0c` enum.dart ProxyField / ProxyFieldKind、clash_config.dart CustomProxyExt、custom_proxy_fields.dart、custom_proxy_edit.dart）：`src/proxy_schema.rs` 字段表按 v0.9.6 重建为 251 项（`.extra` → `on_demand`），可选项拆分规则、选项值、_withPluginMode、_judgesKey 同步；类型加 naive、去掉 tailscale；`src/proxy_form.rs` 标签、认证字段与分区按新版；共用同一键的字段（如 ssh 与 TLS 的 `private-key`）行键附带字段名。适配：证书 / 私钥行内编辑而非推入页面；原版保存在数据库的 emptyOptions 仍不保留。
- 自定义整份导入（`7e648b0c` models/custom_profile_import.dart、profiles.dart readCustomImport / importCustomProfile、custom.dart _import）：`src/custom_import.rs` 只导入可编辑的节点、集合、策略组与规则，dialer、SUB-RULE 与其余顶层段计入 skipped，空结果拒绝；被跳过节点的名称不绑定同名应用节点（invalidProxy），被跳过的集合名不绑定同名集合（invalidProxyProvider）；空回退 / 规则目标 / 规则集名按 CustomProfileData 校验；条目错误带文件位置；导入清空覆写段与 dialer，提示改为“已跳过 N 项界面不支持的设置”。适配：未读 core.capabilities（按支持全部判断）；smart 策略组 2026-12-23 已接入（`group_form::TYPES` 对应 `GroupType.selectableValues`，不再提供 relay）。
- 辅助服务安装与 PAC（`e64db21b` services/helper install_copy.rs、acl.rs、owner.rs is_valid_owner_sid，rust_api proxy/pac.rs）：安装时先读入全部文件再写，逐个经 `.new` 暂存改名、相同内容不重写、移除目录里未列出的文件，内核摘要取自写入的字节（`helper/install.rs`）；复制前后检查安装目录和服务程序只有 SYSTEM、Administrators、TrustedInstaller 与所属用户能写，否则拒绝注册；服务只接受交互用户 SID（S-1-5-21-… / S-1-12-1-…）。PAC 服务同时最多处理 16 个请求。适配：程序、内核与库来自各自目录，内核摘要仍记在服务命令行而非编入辅助程序。该提交其余部分是 macOS 托盘策略组菜单、Flutter 标题栏 / 窗口边缘与 Linux 代理命令，Windows 不适用；内核管道本就只允许 SYSTEM 与所属用户。
- 请求页排序与筛选记忆（`11a31709` connection_filters.dart ConnectionFilterController.orders / shownOrder、connection_rows.dart _compare、connection_rows_rank.dart _bucketOf、requests_memory.dart rememberFilters / _changed、config.dart RequestsViewProps / RecordFilterProps、requests.dart _pickSegment）：连接分段在状态旁加“时间 / 总流量 / 速度”排序，全部只有时间与总流量，失败没有排序；按流量或速度排时不分分钟、从高到低，平局新者在前，速度按平滑后的对数桶排列并在桶内保留上次位置，滚动提示显示所排的值。连接、DNS、HTTP 各自的状态、排序、条件与已选值按上游字段名存入请求显示偏好（搜索词不存），列表样式还记住上次的分段；从仪表盘进入时按入口的状态打开且不覆盖已存的筛选，之后从侧栏重新进入请求页时恢复已存的筛选。抓包概览（capture_overview / capture_hosts，含 `6a35ac0e` 去掉的提示）依赖 MITM 抓包，暂不移植；其余为 Flutter 列表增量与 Concord 整数 ID 的内部改动。
- 内核能力（`lib/models/capabilities.dart` CoreCapabilities、`providers/actions/core.dart` _loadCapabilities、custom_profile_import.dart _editableProxy、custom_proxy_edit.dart _handleSelectType / _handleSelectChoice、tun.dart tunCongestionAvailable）：Concord 启动后读一次 `core.capabilities`（`src/core_capabilities.rs`，全进程共享），其他内核视为支持全部。节点表单的类型只列内核支持的，传输层与 ss 插件只列内核有的；整份导入跳过内核不能运行的节点；虚拟网卡覆写的 TCP 拥塞控制只列内核有的（已设的值保留）。
- 流量统计（`58bf395f` database/usage.dart、providers/usage.dart、actions/usage.dart、views/usage/*；`2cc4f111` 页面调整，2026-12-18）：`src/usage.rs`（SQLite：usage_hours / usage_records / usage_marks，批次标记去重、隔天按名称收拢小主机、排行把未知放最后、搜索按词匹配）、`src/usage_ui.rs`（区间标题、柱名、坐标轴、日期按语言格式化）、`ui/usage.slint`（第 31 页统计、第 32 页全部列表、详情浮层）；worker 每分钟 take / ack，关闭时 end，停止内核前 collectLast，打开页面立即收一次。设置 `trafficStatistics` / `usagePeriod` 同名保存并进出原版备份。只在 Concord 下收集与强制 find-process-mode；仪表盘卡片见下文“仪表盘流量统计卡与宽窗口替换”。
- 请求时间线与抓包概览（`11a31709` / `5e1d1d5c` features/connection/tracker_timeline.dart trackerTimelineEvents / _timeLabels、models/common.dart ConnectionTiming / ConnectionEnd / endedAt、common/l10n_labels.dart ConnectionEndReasonL10n、core/api/connection_book.dart ended、views/connection/capture_overview.dart CaptureOverview / _Summary / _Throughput / _Routing、capture_stats.dart dnsQuality / httpQuality / HostTraffic / RecentConnections、capture_hosts.dart HostFilter / CaptureHosts / _HostRow、requests_detail_pane.dart RequestsDetailPane，2026-12-18）：`src/connection_log.rs` Timing / End / EndReason（`connection.watch` 的 `timing` 与 `ended` 经 `concord_host::connection_events` 转到关闭项的 `end`）；`src/connection_detail.rs` timeline 的 `at` 与 time_labels；`src/capture_overview.rs` 与 `ui/capture.slint`，worker 在请求页按连接 / DNS / HTTP 变化收集。适配：吞吐取仪表盘的 60 个采样，峰值沿用仪表盘的；HTTP 分段自 2026-12-25 起也显示概览；HTTP 状态没有“尚未读取”的情况（本程序始终读取自有代理的记录），“抓包中”的绿色状态只在 HTTP 分段出现。
- 两列仪表盘（`c7b27778` views/dashboard/dashboard.dart _Layout / _FlowDashboard、flow.dart DashboardFlow / _follow / _coverOf / _aimAt / _makeWayDelay / _wideCardSway / _addable、flow_layout.dart RenderDashboardFlow、grid.dart fillsRow / gridRowHeight / gridCard / dashboardFlowRows / dashboardFlowLayout，2026-12-18）：`src/dashboard_list.rs` fills_row / flow_rows / flow_layout / aim 与 CardSort 的 flow / aim / order 编辑；`ui/app.slint` FlowCard / FlowDashboard。两列窗口不再显示固定卡片与 dashboardSlots，改排 dashboardWidgets。
- 状态卡样式与出口地址开关（`c7b27778` views/dashboard/widgets/status_card.dart StatusCard / _buttonOf、status_backdrop.dart GlowBackdrop / _GlowPainter、current_outbound_toggle.dart BloomStartToggle / _BloomPainter / _layerAt、run_status.dart RunTimeStatusContent / _Cells、status_settings.dart StatusSettingsBadge / StatusSettingsSheet、config.dart statusCardStyle / statusCardExitAddress、migration.dart _adoptBloomStatusCard，2026-12-18）：`src/dashboard_cards.rs` glow / bloom_layer / cubic / morph；`src/probes.rs` watch 的 exit 参数；`ui/dashboard.slint` OutboundCard classic / exit / preview、StatusPick；`ui/app.slint` status-settings 弹层与两处角标。设置存为 status_classic / status_no_exit（默认盛开、开启出口检测）。
- 内存卡趋势样式（`c7b27778` views/dashboard/widgets/memory_trend.dart _MemoryHistory / _Cadence、memory_trend_graph.dart _buildPlotted / _rangeForPoints / _MemoryTrend、status_settings.dart MemorySettingsBadge / _MemorySettingsSheet、config.dart memoryTrend，2026-12-18）：`src/memory_trend.rs` History / plot / monotone；`src/worker.rs` tick_memory / memory_trending 按节奏采样；`src/dashboard_cards.rs` trend-*；`ui/dashboard.slint` MemoryPlot / MemoryGraph / MemoryCard trend / preview；`ui/app.slint` memory-settings 弹层与两处设置角标。读数间的平移动画见 2026-12-20 仪表盘更新。
- 出站 IP 纯净度评分（`c7b27778` models/ip_quality.dart IpSourceReport / tallyOf / deductions / score、common/ip_quality.dart _scoring / _fallbacks / _merge、features/ip_quality/ip_score.dart IpScoreDial / IpScoreBreakdown、ip_quality_sheet.dart，2026-12-18）：`src/ip_quality.rs` Report / Flag / score / merge，评分来源三家全部等待后合并，类型仍未知才问其余三家；`src/dashboard_cards.rs` apply_quality / waiting_rows；`ui/dashboard.slint` ScoreDial / DialArc / ScoreLine / IpSheet。没有来源同时报告 VPN、代理和 Tor 时不评分、不显示等级；v0.9.5 格式的 ip-quality.json 缓存读不出，下次重新查询。
- 仪表盘流量统计卡与宽窗口替换（`58bf395f` views/dashboard/widgets/usage_today.dart、providers/usage.dart usageRecentProvider；`7e648b0c` config.dart dashboardSlots / dashboardSlotsFromJson、dashboard.dart _DesktopDashboard / _Dimmed、slot_sheet.dart、edit.dart DashboardEditBadge，2026-12-18）：`ui/usage.slint` UsageTodayCard、`src/usage_ui.rs` Recent / apply_recent（仪表盘显示该卡且开启统计时读近七天）；`src/dashboard_list.rs` Slots 与 `dashboard-slot`；`ui/app.slint` SlotCard / EditBadge / Dimmed / slot-sheet。dashboardWidgets 加入 usageToday；dashboardSlots 随原版备份导入导出。内存卡与状态卡的设置角标见各自条目；两列流式编辑见“两列仪表盘”。
- 仪表盘配置卡计数（`0bc7400a` widgets/profiles.dart _ConfigStats）：策略组靠左、规则靠右、代理居中，每个数字居中于其标签之上，间距 8。`6abb849e`（宽屏编辑时内存卡“设置 / 替换”两个角标间距 8）：已随内存卡设置角标照此排列，两个 26 px 圆钮相距 8。

### 2026-12-19 工具页图标和主题预览

- FlClash v0.9.6 的 `lib/views/theme.dart` 在同页组合 `theme_color.dart` 和 `theme_text_scale.dart`。拆分发生在源码层面。`ui/app.slint` 保持同页，缩放草稿只影响 Aa、示例和百分比，松开时走已有 `appearance` 保存路径。
- `lib/views/tools.dart`、`lib/ui/icons/{app_glyphs,glyph_tones}.dart` → `ui/icons/*.svg` 和 `MenuRow`。`lib/models/config.dart:ThemeProps.filledPrefixIcons` 默认 false，`src/appearance.rs` 管理，`src/upstream_{backup,export}.rs` 与原版字段双向映射。
- Prism `be311026` 的 `lib/{list_leading_style,glyph_badge,metrics,color}.dart` → `src/theme_color.rs:glyph_fills`、`src/main.rs:apply_appearance`、`ui/appearance.slint`。按连接、数据、设置、系统顺序传递底色和前景色，底板 30，字形 20，标题间距 12。当前只覆盖工具页，部分曲线简化为折线，填充态仍用线形图标。内核连接是本程序已有的独立入口。

### 2026-12-19 导航与工具入口

- `lib/views/navigation.dart:getItems`、`lib/providers/state/navigation.dart:navigationItemsState / currentNavigationItemsState / moreToolsSelectorState`、`lib/views/tools.dart` → `ui/app.slint:entry-at / tab-of / tools-child`。600 及以下用底栏。开启解密并抓取 HTTP 时请求排第二，否则桌面端在配置后，窄窗口从工具打开。日志开启时仅在桌面侧栏或窄窗口工具页显示。流量统计关闭时仍可从工具进入。资源常驻工具页。
- `src/worker.rs:Snapshot.groups_ready` 区分首份代理响应和空策略组。`src/proxies.rs:show_in_navigation` 加载期间参考是否有配置，加载后参考按模式过滤的组数，直连始终隐藏。`src/main.rs` 从全页快照更新入口，已打开的代理页失去入口时回仪表盘。
- 桌面适配保留原有规则和 DNS 查询快捷入口。窄窗口子页用返回按钮或 Esc 退一级，沿用现有页面模型；返回与各项保留的子页见“页面层级与字形”。`--render-navigation-preview` 覆盖两个宽度下的 32 种入口组合、选中与拖动、工具子页往返、抓包切换。

### 2026-12-19 工具页分组列表与语言菜单

- 常规页对照 v0.9.6 的 lib/views/config/general.dart 和 lib/ui/list_item.dart。ui/grouped-list.slint 的 ListRow 支持无图标、双行摘要及开关，ListFooter 随窗口宽度换行。ui/app.slint 保留外部编辑器入口。src/preview.rs 的 render_general 覆盖开关、超时菜单和条件设置行。
- v0.9.6 的 lib/core/api/mapping.dart 对应 src/concord_host.rs 的 cors_arg。自管 Concord 1a5fa60 在 config.apply 的 host 和 config.patch 中都显式传 externalControllerCors，关闭时传空来源列表和 false，剥离配置文件同名字段。src/worker.rs 管理本机偏好，外部控制器停用时私有端口始终关闭跨域。指定 FLCLASH_RS_CONCORD 后执行 cargo test --offline --locked controller_cors_follows -- --ignored 可验证真实回环预检与重载。
- FlClash `v0.9.6:lib/views/tools.dart`、`lib/ui/list_item.dart` 和 Prism `be311026:lib/{list,list_row,list_row_separator,list_leading_style,list_leading_space,metrics,typography,shape}.dart` 对应 `ui/grouped-list.slint` 的 `ListSection` 和 `ListRow`。入口和回调在 `ui/app.slint`。普通行使用 22px 图标，按图标留白对齐；填充模式为 30px 底板和 20px 图标。行高按正文高度加 31px，最小 44px。组间距 35px，标题下 6px。
- `ListItem.options` 的语言选择以行右侧为锚点，`icons/picker.svg` 来自 Prism `lib/icons/glyphs.dart:picker`。保留既有 locale 的保存和翻译逻辑。菜单使用 Slint PopupWindow 与 ScrollView，未移植原版弹出动画。工具页保留规则、DNS 查询、内核连接入口，去掉额外行尾说明和迁移提示。
- 验证入口为 `--render-theme-preview`、`--render-navigation-preview` 和 `--render-language-preview`。其他设置页仍有旧式行组件。

### 2026-12-19 资源刷新与远程模块

- v0.9.6 的 lib/bootstrap.dart 和 lib/application.dart 对应 src/worker.rs 的首次资源扫描和 20 分钟检查周期。lib/providers/actions/resources.dart 的 _due、_isDue 对应 src/resource_downloads.rs 的 AutoUpdates。只排入 ID，前一项结束后重读下一项，按当前设置和更新时间选取。规则集检查 src/rule_sets.rs 的 updated 源文件时间，继续使用原有编译、重载和缺文件修复逻辑。
- lib/common/input_limits.dart 的 geoUpdateInterval 对应 src/resources.rs 的间隔校验。src/tools.rs 的 geo_update 统一处理缺省或越界的小时数，回退到 24 小时。src/mitm/manager.rs 沿用独立扫描，缺失文件的修复不受刷新间隔影响。
- lib/views/resources.dart 的 _ModuleItem 和 ResourcesAction.updateAll 对应 src/resources.rs 的模块分组、src/worker.rs 的 update-resource / update-resources 和 Manager::sync_resources。仅列远程来源。单项更新走既有确认流程，批量更新的待确认项由原有入口逐个处理。
- 定向测试名为 auto_refresh_rechecks_each_resource_before_dispatch、rule_refresh_requires_connection_and_checks_the_source_file_age、resources_only_queue_remote_modules_once_and_show_progress、an_active_sync_is_not_queued_again_by_update_all。

### 2026-12-21 侧栏模糊与敏感输入

- `lib/views/theme.dart:_SidebarBlurItem`、`lib/models/config.dart:ThemeProps.sidebarBlur`（默认 false）→ `ui/app.slint` 主题页“侧边栏 / 背景模糊”、`src/appearance.rs`，`src/upstream_{backup,export}.rs` 双向映射 `themeProps.sidebarBlur`。
- `lib/common/window.dart:_resolveBlurEffect / setBlur`、`plugins/rust_api/rust/src/window/windows/style.rs` → `src/backdrop.rs`：22621 起 `DWMWA_SYSTEMBACKDROP_TYPE`，22000 系列 `DWMWA_MICA_EFFECT`，其余用 `SetWindowCompositionAttribute` 强调色模糊；窗口显示、主题与外观变化后重新应用，失败时 `backdrop-active` 为假、侧栏保持不透明。适配：原版整窗透明，本程序只让侧栏半透明（侧栏色 50%），主区保持页面底色；软件绘制下的实际合成未在实机验收。
- 常规页外部控制器密钥、认证密码与 Tailscale 认证密钥的输入改为密码框（`sensitive-input`）；Tailscale 密钥回填已保存值，未改动时不重新提交。
- `src/proxies.rs:SearchCache.filter` 同一次查询内对多组共享的节点只匹配一次；`shared_members_keep_per_group_positions_during_typing_and_refresh` 用 20 组 × 2,000 节点核对组内位置与刷新后不沿用旧结果。

### 2026-12-21 备份与恢复页、关于页分组列表

- FlClash `v0.9.6:lib/views/backup_and_restore.dart`（generateSection、ListItem、ListItem.input、ConfigOptionsItem、_DavConnectionIndicator）→ `ui/app.slint` 第 10 页的 `ListSection` / `ListRow`。账号行用 `icons/account.svg`，右侧按钮与连通性指示放在行内；`ui/grouped-list.slint:ListRow` 增加 `accessory`（为行尾控件留宽）、`passive`（没有 onTap 的行不高亮、不可点）及 `inset` / `subtitle-end` / `subtitle-middle`。
- 恢复策略按 `ListItem.options` 在当前值旁弹出菜单，与延迟测试超时一致；“使用原版 FlClash 格式”开关为用户 2026-12-05 授权的扩展，保留在选项节。
- `--render-backup-preview` 覆盖未绑定、检查中、已连接、失败、窄窗口与各弹层；其更新卡片一段改为点击状态胶囊打开，修复 `564d677` 加入 Tailscale 卡片后预览从上次的卡片位置打开而断言失败的问题。
- FlClash `v0.9.6:lib/views/about.dart`（buildLeading、_buildLinkItem、_buildMoreSection、_contributors，ConfigToggleItem / ConfigOptionsItem）→ `ui/app.slint` 第 13 页。`ListRow.leading-style` 的 "tile" 为 40px 底块（Theme.side，圆角 12px 近似 AppShape.md 的超椭圆）加 20px 字形，填充图标时改用字形底板；"avatar" 为 40px 圆形头像；`trailing-glyph` 放 AppGlyphs.openExternal（`icons/link-out.svg`）。字形 autoCheckUpdate、updateChannel、code、layers、openExternal 按 `lib/ui/icons/app_glyphs.dart` 写成 `ui/icons/*.svg`，忽略顶点圆角；色调按 `glyph_tones.dart`。图标底块行的最小高度取 listTwoLineRowHeight。
- 更多：本程序仓库、原版与内核 Concord（`src/worker.rs` open-link "core"）；原版列出的 prism_ui（本程序用 Slint）与 Telegram 群不列。

### 2026-12-20 Windows 托盘和字体

按 v0.9.6 dc3f620 的 plugins/rust_api/rust/src/tray/windows.rs 和 fonts/windows.rs 跟进 e64db21b。托盘 show 返回 Result，调用端对应 lib/manager/tray_manager.dart 的 _reportFailure，Windows 不启用 lib/common/tray.dart 的 macOS 专属菜单。保留本项目图标和本地容错，详见 src/tray/UPSTREAM.md。字体保留 windows_sys_061 路径，dwrite.dll 按 LOAD_LIBRARY_SEARCH_SYSTEM32 加载。

### 2026-12-20 旧网络字段与视图导出

v0.9.6 lib/models/config.dart 的 Config.strictFromJson 先调用 _withLegacyRouteMode 和 _withLegacyTestUrl，再由 lib/models/clash_config.dart 推断缺失的覆写键。对应 src/upstream_backup.rs 的 migrate_network_fields、apply_config。跟进时同步检查 _legacyForcedGeneralKeys 与 _withLegacyTunOverride。

src/upstream_export.rs 的 requests_view 依据 lib/models/generated/config.g.dart 和 lib/enum/enum.dart 写出 RequestsViewProps。新增 RecordFacetKind 时更新允许列表。导入导出共用 RECORD_TABLES，列名沿用原版。

### 2026-12-20 原版备份的视图设置

v0.9.6 lib/models/config.dart 的 RequestsViewProps、RecordFilterProps、_readSidebarExpanded 和 _readTabAnimation 对应 src/upstream_backup.rs 的 restore_record_views 与 apply_config。升级时对照 lib/widgets/record_table.dart、lib/views/dashboard/widgets/connections_table.dart 和 lib/views/logs.dart 检查表名及列 ID。日志控制器在 src/main.rs 的 settings_revision 分支读取更新，src/log_ui.rs 避免在拖动期间覆盖列宽。

### 2026-12-20 用户代理与筛选预设

升级时核对目标标签的 lib/models/config.dart 中 defaultUserAgents、defaultFilters、_readUserAgents 和 AppSettingProps。对应 src/http_prefs.rs、src/filters.rs 和 src/upstream_backup.rs。Dart 相邻的原始字符串要拼接，保留地区旗帜、前后查找和大小写标记。由内核验证表达式，构建不依赖参考仓库。

### 2026-12-20 仪表盘

- 对照 v0.9.6 的 lib/views/dashboard/widgets/memory_trend_graph.dart 中 _TrendAnimator，src/memory_trend.rs 使用采样时刻区分同值读数，空闲时跳过重绘。src/worker.rs 传递采样帧，src/main.rs 复用 33 毫秒界面时钟，src/dashboard_cards.rs 将插值后的路径、圆点、透明度送至 ui/dashboard.slint。
- 对照 lib/views/dashboard/edit.dart 中 DashboardEditLift 与 flow.dart 的 _liftDuration。ui/app.slint 的 FlowDashboard 和窄屏编辑浮层分别按 min(10%, 32px / 卡宽) 放大。命中、让位和保存沿用放大前的几何数据。Slint 1.18.1 软件渲染器的 rotate 和 scale 尚未实现，未依赖这两个变换。验证命令为 --render-cards-preview 和 --render-dashboard-preview。

### 2026-12-19 日志来源和时间提示

v0.9.6 的 lib/common/log_payload.dart 将本机来源改为 concord。src/logs.rs 的 ENDPOINT 同时支持旧来源 mihomo，普通路由和 dial 错误使用相同的捕获组。lib/views/logs.dart 的 FloatingScrollbar.hintBuilder 读取 dateTime，_timeOf 只用于列表。src/log_ui.rs 从可见行 ID 找回保留记录，详情、复制和拖动提示共用查询。src/preview.rs 的 --render-preview 覆盖带进程的 Concord 错误、滚动条拖动及窄屏。输入按 worker 接收 ID 递增保存，展示时倒序。

### 2026-12-19 配置脚本

- v0.9.6 的 lib/views/config/scripts.dart、lib/common/constant.dart 对应 ui/configuration.slint 的 new-script、添加菜单和 URL 弹窗。脚本和规则集合共用菜单，后者保留批量导入、可选名称。
- lib/models/common.dart 的 hasLabel 和 lib/common/string.dart 的 uniqueLabelFor 分别对应 src/configuration.rs 手动保存校验、src/custom_import.rs 的 unique_label。src/worker.rs 在后台任务完成时取最新名称集合。
- src/main.rs 和 src/platform.rs 处理 Windows 选择文件。src/resource_downloads.rs 区分新导入和已有脚本更新。回归入口为 src/configuration_tests.rs 的 script_imports_use_unique_names、script_updates_do_not_block 以及 --render-configuration-preview。

### 2026-12-19 搜索跟进

对照 v0.9.6 的 lib/common/proxy_index.dart、lib/providers/state/proxies.dart 和 lib/providers/actions/proxies.dart。src/proxies.rs 缓存最近 16 层查询前缀对应的组内序号。src/worker.rs 每次替换代理数据都要丢弃旧缓存，即使组名相同，节点顺序和类型也可能变化。维护时同时核对代理页、仪表盘选组和测速范围。

## v0.9.7 跟进计划（2026-12-21）

状态（2026-12-30）：以下各项随 0.39.0 发布，剩余偏差见各条说明与 [FUNCTIONAL_PARITY.md](FUNCTIONAL_PARITY.md)。

用户 2026-12-21 决定：`port/upstream-096` 的跟进目标由 v0.9.6 改为 v0.9.7（`d488ab6`，2026-12-21 发布，相对 v0.9.6 共 124 个提交）。v0.9.7 固定 Concord `75f4014`（v0.9.6 为 `1a5fa60`，其间 100 个提交）与 Prism `c661c80`（v0.9.6 为 `be311026`）。v0.9.6 未完成的条目并入以下各段，按 v0.9.7 源码核对。

内核接口变化（`schema/api.json`，版本号仍为 1）：
- `config.apply` 改为必填 `source`，取 `whole`（整份文件，带 selection / options / host / tailscaleInbound）、`compose`（配方：source 路径、script、providers、patch 操作，由内核组装、执行脚本并检查）、`fallback`（内置默认，附原因）或 `replay`（重放上次接受并保存的 apply）之一；结果新增 `compose` 报告与已保存配置的 `digest`。原先不带 profile 的整份下发对应 `whole`。
- 新增 `config.compose`、`profile.preview`；移除 `config.read`、`profile.build`、`profile.outbounds`（本程序未使用）。
- `probe.outboundIp` 新增 `reuse` 参数与结果的 `route` / `reused`：路由未变时内核直接答复沿用，对应原版 aa3ad92 / 682a15d。
- 内核侧：配置应用失败时拒绝所有连接（不再直连）；规则或映射出口指向不存在的节点时拒绝配置；脚本执行后按来源权限移除不受信任的入站；Tailscale 入站端口（`tailscaleInbound`）。

顺序：
1. 内核（2026-12-21 完成）：`.github/workflows/concord.yml` 编译 `75f4014`（运行 50745296956，`dist.json` 校验和与下载的文件一致）。`src/concord_host.rs:apply` 把配置写到内核数据目录的 `pending.yaml`，以 `source.whole`（selection / options / host 随附）下发后删除；主机下发的配置由内核记在 `accepted/`，不再写 `config.yaml`，因此重载回滚改用本程序记下的上次被接受的配置文本（`Session.accepted`）。新内核拒绝指向缺失节点的配置、拒绝后不再直连，回滚因此必须成功：真实内核测试 `a_real_core_serves_the_worker` 覆盖。出口 IP 按 `aa3ad92` 传 `reuse`：`src/routed_probe.rs` 为每个目标记下带 `route` 令牌的最后一次有效答复，下次查询附上令牌，内核答复 `reused` 时沿用该值（`a_reused_answer_keeps_the_value_its_token_came_with`）；Go 内核不返回令牌，行为不变。`core/CONCORD-NOTICE.md` 已改为 `75f4014`。
2. 配置配方（`beb879f` lib/common/recipe.dart、core_api.dart ComposeProfile / FallbackProfile，`ad05e2a` 保存并重放，`16ffb0a` 脚本后的来源权限）：2026-12-22 核对后决定保留本程序在 Rust 侧组装配置（`store.rs runtime_with_profiles`），不改为向内核提交配方：本程序仍要支持 Go 内核与自定义 mihomo 内核，它们没有 `config.compose`；配方里的应用补丁（端口、DNS、TUN、规则、MITM、mesh）本程序已逐项在主机侧对齐。配方带来的可见行为已在主机侧补齐：
   - 来源权限（`recipe.dart` sourceRecipeOf、Concord `crates/config/src/compose/restrict.rs`，v0.9.6 起原版就有的 `task.dart` sanitizeSubscriptionConfig 本程序此前漏迁）：新增 `src/source_restrict.rs`，照搬 restrict.rs 的规则表与测试。订阅未被信任时移除 listeners / tunnels / ss-config / vmess-config / tuic-server / Tailscale 入站端口；订阅一律移除 iptables、ntp write-to-system 与 tls 自定义证书；本地文件与自定义配置不受限。按 `16ffb0a` 在覆写脚本之后、应用设置之前执行，代理端口与 dns.listen 仍由主机决定。
   - “信任此订阅”（`Profile.trustInbounds`，edit.dart trustSubscription）：订阅编辑框新增开关与说明，保存在 `profiles.json` 的 `trust-inbounds`；原版备份导入 / 导出随 `trust_inbounds` 列。
   - 忽略入站提示（setup_apply.dart _reportIgnoredInbounds、app_manager.dart _showIgnoredInbounds）：应用活动配置时若忽略了入站，显示警告横幅“已忽略此订阅的 N 个入站，可在订阅设置中信任”，同一配置同一数量只提示一次，点按打开该订阅的编辑框。原版英文等为复数形式，本程序的翻译不支持复数，取 other 形式。
   - 不迁移：`ad05e2a` 由内核保存并在启动时重放所接受的配置（安卓启动用，桌面仍由主机每次下发）；`config.compose` / `profile.preview` 预览接口（本程序的运行配置预览由主机生成）。
3. 原版行为修复：TUN / 系统代理开启失败的原因与开关保留（`8817fa5`、`1d506f1`、`4b96085`）、助手的防火墙放行（`289548f`）、追加系统 DNS 与 nameserver 覆写（`38c1140`、`f3cf8dc`）、默认用户代理（`4324c74`）、规则目标从配置中选择并拒绝缺失目标（`ed78bb8`、`66b7bab`、`0431d73`）、网络变化检测（`250ac34`、`eebd621`）。
   - 2026-12-21 已对齐：追加系统 DNS（`38c1140`、`f3cf8dc`）。`src/hosts_ui.rs:append_system_dns` 只在配置的 DNS 开启时追加；配置省略 nameserver 时先补 Concord 的默认上游（`keys.rs` dns_defaults：`https://doh.pub/dns-query`、`tls://223.5.5.5:853`），显式 null 或空列表保持为空；已有 `system://` 时仍追加；追加在本程序的 nameserver 覆写之后、MITM 模块之前（`src/store.rs`），模块给出的列表因此整体替换。同时按 `f3cf8dc` 删去 Tailscale 页“绕过私有路由地址”下的子网路由提示。2026-12-23 已对齐：DNS 未开启的配置整体替换为 ClashMetaForAndroid 的默认 DNS 段（`defaultDnsSection`，v0.9.6 起），`src/dns_section.rs` 按 `_dnsAndNtpEntries` 的次序处理追加、默认段与覆写（列表和映射整体替换，只有 fallback-filter 逐项合并；清空的 nameserver 不下发），自定义配置的 DNS 键叠加在默认段上（`customDnsEnabled`）；尚未对齐：Concord `c334499` 让模块的 nameserver 一律整体替换，本程序模块仍可前后追加，属 MITM，暂缓。
   - 默认用户代理（`4324c74`）不适用：原版修的是 Windows / Linux 上应用名被解析成包名、UA 不再以 `FlClash/` 开头；本程序的 UA 本就固定为自己的名字 `flclash-rs/v…`（`src/http_prefs.rs:default_ua`），格式与原版一致，不冒用原版名称。
   - 2026-12-21 已对齐：规则目标从配置中选择并拒绝缺失目标（`ed78bb8`、`66b7bab`、`0431d73`）。附加规则编辑框的“分流策略”改为按原版 `_OutboundSheet` 分段选择：基础策略（加上 Tailscale 开启时的 `TAILSCALE`）、配置的策略组、节点、全局规则的已有出口（当前规则自己的出口仅作为当前值显示），不再能在这里新建出口；全局规则编辑框不变。附加规则列表中目标在配置里不存在的规则显示“{} 是一个无效的策略”（`outbound_defined`，含 Surge / Loon 的 REJECT 变体）。下发时，出口已指定目标就原样下发，目标不存在时由内核拒绝（以前静默回落到 MATCH 目标）；映射到 `TAILSCALE` 的出口在 Tailscale 关闭时与直接指向它的规则一样暂不下发。`0431d73` 只是原版更新日志，对应改动在 `ed78bb8` 中。
   - 2026-12-21 已对齐：TUN / 系统代理开启失败（`8817fa5`、`1d506f1`、`4b96085` 的主机侧行为）。启动时虚拟网卡授权失败不再把保存的开关改为关闭，只在本次运行中不使用虚拟网卡（`Worker.tun_denied`，生成运行配置时去掉 TUN），并提示“虚拟网卡授权失败，本次运行不使用虚拟网卡。”；再次打开开关会重新请求授权，失败仍只影响本次运行。系统代理开关打开失败时保留用户的选择并提示“系统代理设置失败：…”。托盘图标本就按运行中的 TUN 状态显示。2026-12-22 补齐 `8817fa5` 的开关显示：仪表盘、网络页、Tailscale 页和托盘菜单的 TUN 开关显示并写入保存的设置（`Snapshot.tun`），开启时授权失败开关保持打开、本次运行不用 TUN；托盘图标按运行中的 TUN（`Snapshot.tun_active`，对应 `tunActive`）。`4b96085` 中旧版助手服务的识别属于助手安装逻辑，本程序的助手是自己的服务，不适用。
   - 2026-12-21 已对齐：助手的防火墙放行（`289548f`）。`helper/firewall.rs` 照搬原版：安装助手服务时为 Program Files 中助手运行的内核添加入站放行规则（规则名为本程序的服务名 `FlClashRSHelperService`，先按名称 + 方向 + 程序路径删除旧规则再添加，不会删掉其他程序的同名规则），卸载时只删这一条；添加失败只记录，不影响安装。`netsh.exe` 从系统目录（已知文件夹 System32）调用，不走 PATH。已安装的助手需重新安装一次才会添加规则，与原版相同。
   - 2026-12-22 已对齐：网络变化检测（`250ac34`、`eebd621`）。新增 `src/network_watch/`：`facts.rs`、`windows.rs` 照搬原版 `plugins/native/rust/src/network/`（Teredo 地址不计入；按默认路由的最低跃点读出口网卡、网关与网段，同跃点时保留先列出的一条，排除回环与 wintun 等虚拟网卡），`mod.rs` 移植 `network/mod.rs`（回调读完后仅在读数变化时通知、300 ms 静默 / 1 s 上限合并、`Wakes` 以 QueryUnbiasedInterruptTime 识别睡眠），结果交给回调而不是 Dart 流。`src/on_demand.rs` 原有的简化监视器与 `NetworkState` 改用它。worker 的 `report_network_change` 对应 `application.dart` 的连接处理与 `CoreAction.reportNetworkChange`：每次读数变化都通知运行中的内核，只有出口与上次报告不同（且两次都有出口）时 `interfaceChanged` 为真；Concord 发 `network.update`，Go 内核按 v0.9.5 桌面发 `network.changed`（以前本程序从未通知内核）。差异：原版 `routeTrackerProvider.bumpHostEpoch` 与 `updateLocalIp`，本程序的出口 IP 查询按内核的路由令牌判断（`aa3ad92`），没有单独的主机纪元；Linux / macOS 读取器不适用。
4. Tailscale：入站端口（`e143ebd`）、按需运行挂起时显示已暂停（`49bab1c`）、MagicDNS 设备名（`02daac7`、`9bccdbd`、`15f367d`）、规则中的 TAILSCALE 策略（`2aafd4b`）。
   - 2026-12-21 已对齐：入站端口（`e143ebd`）。Tailscale 设置页“路由”与“登录”之间新增“入站端口”分组（TCP / UDP 两行，空格、逗号或顿号分隔，去重，1–65535，TCP 不得含 1），改动不经确认框，保存后随配置重新应用。端口保存在 `Tailscale.inbound`，每次 `config.apply` 以 `source.whole.tailscaleInbound` 随附（`Tailscale.openInbound`：Tailscale 关闭时不发送）。导出原版备份时带上，恢复时保留本机自己的端口。差异：原版的安全模式与 Android 共享状态（`saveSharedInbound`、`acceptedInbound`）本程序没有，不移植。
   - 2026-12-21 已对齐：规则中的 TAILSCALE 策略（`2aafd4b`）随 `861786c` 已具备：附加规则的有效性按 `outbound_defined` 判断，Tailscale 开启时 `mesh_outbounds` 含 `TAILSCALE`，不会被标为无效；关闭时这类规则不下发。原版另给它与 GLOBAL 相同的颜色，本程序规则行不按目标着色，不涉及。
   - 2026-12-21 已对齐：按需运行挂起时显示已挂起（`49bab1c`）。`tailscale::phase` 新增 `Suspended`：服务已启动、按需运行规则挂起，且 Tailscale 尚无状态或处于 starting / stopped 时，不再显示“连接中…”，而是“挂起中…”与“FlClash 挂起结束后，Tailscale 会自动连接。”；场景与角标按未运行绘制，挂起时不出现 Tailscale 实时状态卡片。
   - 2026-12-21 已对齐：MagicDNS 设备名（`02daac7`、`9bccdbd`、`15f367d`）。`src/tailscale.rs:Status::display_name` 按原版 `MeshStatus.nameOf`：有 DNS 名时去掉本机所在 tailnet 的后缀（取本机 DNS 名第一段之后的部分，只有一段时取整段，区分大小写），后缀不符（如共享进来的其他 tailnet 设备）保留完整 DNS 名，没有 DNS 名才用主机名。设备列表的排序与标题、设备详情、出口节点选项与当前出口、仪表盘出口与本机设备名都改用它。
5. 界面（Prism `c661c80`）：分组页与弹层统一节容器、首节位置与节标题按钮（`023c271`、`26ac39c`、`3206c68`）（2026-12-22 已跟进列表节：首节不留间距、无标题节同样留 35px、节标题按钮改为无底色的主题色图标；2026-12-23 已跟进弹层加载角标，见下；2026-12-23 已跟进请求详情的节容器，见下；MITM 证书与 HTTP 请求详情已于 2026-12-24 按原版分节，见“MITM 改用 Concord”第四步）、工具页按内核 / MITM / 设置分组（`be46fcc`，2026-12-22 已跟进）、主题页字体与样式说明及预设调整（`98b200b`、`d7b30a4`、`3c28939`，2026-12-22 已跟进；应用图标沿用本项目自己的）、仪表盘出口国旗翻转与配置卡对齐（`1f42f39`、`e5e810b`、`f00ba23`；2026-12-22 已跟进出口国旗：随包 circle_flags 7.0.0 圆形国旗（`ui/circle-flags/`，MIT），国家变化时由 `src/exit_flag.rs` 逐帧用 CPU 绘制原版 flag_globe.frag 的球面翻转，预览模式下直接切换；`f00ba23` 两侧计数靠边已跟进，英文短标签“Groups”未改）、流量统计切换动画（`3346d4c`、`bf5610b`、`be88ed1`；2026-12-22 已按 v0.9.7 的最终版本跟进：`src/usage_bars.rs` 移植 usage_bars_motion.dart 的弹簧与“每组一根柱子”的匹配、拆分、淡出，峰值标签随比例变化，代理圆环延迟 65 ms 后弹到新占比，Slint 只按 Rust 给出的位置画矩形；空的小时 / 天画 3 px 灰条；系统“减少动画”未接入，预览模式下直接切换）、顶栏打开配置资源（`8fbbe3a`，2026-12-22 已跟进：进阶配置页拆散，YAML 覆写编辑器保留在常规页，MITM 证书弹层 2026-12-24 已迁移）。下拉刷新、液态玻璃、Android / macOS / Linux / 电视端改动不适用；MITM 模块相关（`b3bab92`、`4ef1b1e`）见“MITM 改用 Concord”。
6. 其余 v0.9.7 小修复（2026-12-22 逐条核对 v0.9.6..v0.9.7 中前文未列出的提交）：
   - 已跟进：EasyTier 节点表单的“网络名称”必填、“初始节点”在节点未设 listeners 时必填（`2d8b3b0`，`src/proxy_schema.rs` required_keys）；排序模式中的排序按钮改为“排序完成”图标（`435faa4`，`ui/icons/sort-done-filled.svg`，用于用户代理、主机、MITM 主机、按需运行与 MITM 模块列表；配置排序是弹层，没有该状态）。
   - 无需改动：`f3c0d26` 让 Tailscale 页的 TUN 提示按本次运行判断，随后 `8817fa5` 改回按保存的设置，本程序与 v0.9.7 一致；`303b5ff` 让订阅保存时只检查内核能否读取，以免扩展脚本补上的策略组被提前拒绝，本程序保存时校验的是经脚本与覆写之后的运行配置，不会出现该问题（差异：运行配置被拒绝时本程序不保存文件，原版保存后由应用失败提示）；`c6364f2` 规则表单内选择分流策略，本程序的选择弹层叠在规则编辑框之上，关闭后回到编辑框；`dcda299` 只涉及原版代码编辑器的键支持表，本程序不移植该编辑器。
   - 已跟进 `26ac39c` 的页面加载线（2026-12-22）：Prism `LoadingBar` 移植为 `ui/loading.slint`（两段位置由 `src/loading.rs` 按原版三次曲线求出），页面标题栏下方 3px、浮在内容之上，240ms 长出、200ms 收起，1.8s 一轮的前后两段（原版两条三次贝塞尔曲线）。按 v0.9.7 各页 `Scaffold isLoading` 接入：代理页（切换配置应用中或内核启动中，对应 `LoadingTag.proxies` / `!isInit`）、配置页（新增配置导入中或“更新全部”进行中，对应 `LoadingTag.profiles` / `profilesRefresh`）、备份与恢复页（备份或恢复中）、关于页（检查更新中）、流量统计页（首次读取前）。规则集、图标集、脚本在本程序中位于配置弹层，改用下一条的角标。
   - 已跟进 `26ac39c` 的弹层加载角标（2026-12-23，scaffold_actions.dart `_markBusy` / `_BusySlot`）：弹层不显示加载线，改在顶栏末端转圈。规则集（同步、编译中）、图标集（下载中）、脚本（从 URL 导入中）和自定义配置（导入中）在末端多出一个转圈位；代理选择弹层在应用配置或启动内核时让顶栏最后一个按钮转圈（标签页布局为测速，列表布局为搜索）；筛选编辑框校验时“保存”按钮转圈（`FormPage.saving`）。仪表盘的配置详情、内存信息、服务状态、出站 IP 弹层此前已有按钮转圈，无需改动。偏差：规则集与图标集的定时自动更新也会显示角标（原版只在手动操作时显示）；MITM 相关弹层尚未接入角标（2026-12-30 核对）。
   - 已跟进请求详情的节容器（`023c271`，2026-12-23）：`ui/connections.slint` 的 `ConnDetail` / `DnsDetail` 改用 Prism 紧凑列表（`ListTextScale.compact`：标题与节标题 15px、副标题 13px）——首节不留间距，其后各节间隔 35px，节标题缩进 16 / 20px，20px 圆角，行间细线；轨道圆点对齐标题；信息页在详情宽 760px 起分两列；页签在并排详情中每个最宽 140px。地址、主机、上游、响应码与错误信息点按即复制（`DetailRow.copyable`），没有应答时不再显示空的“应答 0”，相关的连接按 `RelatedConnectionRow` 显示进程、地址、节点与时长。同时改正所有分组列表的节标题颜色（原版为 `onSurfaceVariant`，此前误用正文色）。
     - 已跟进详情头部（2026-12-23，`record.dart:DetailHeader` / `tracker_app_well.dart` / `_DnsQueryHeader`）：`ui/connections.slint:DetailHeader` 显示应用图标或首字母（DNS 为记录类型）、名称与一行标签，活动连接带“关闭连接”，并排详情的菜单也在此处，弹层的菜单留在顶栏；DNS 详情补上“复制域名 / 复制应答”；相关的连接显示 24px 应用图标，没有进程名时用主机首字母。DNS 页因此也取应用图标（`connection_context`）。
     - 偏差：记录类型未用等宽字体。信息页的“HTTPS 解密”节（`tracker_mitm_host.dart`）已于 2026-12-24 补上。
   - 已跟进键盘与方向键焦点（2026-12-23）：`ui/focus.slint` 提供 `KeyTarget`（可获焦点、焦点环、回车 / 空格）和 `Press`（带焦点的点击区），`ui/motion.slint:ElasticTouch` 与各页按钮、行、卡片、开关、底部导航项都接入；`src/key_focus.rs` 按 Prism `focus_traversal.dart` 选择目标：Tab / Shift+Tab 依次循环，方向键取同一方向、同一行列中最近的控件，优先当前滚动列表（屏外的会滚入），左右可跨到侧边栏。候选取自最上层弹层或窗口，被后绘制的点击区完全盖住的控件（遮罩之下）不参与。焦点环 2px 主题色，主题色填充的按钮用文字色（`14a4a5b`）；只在焦点由按键移动时显示，鼠标按下即隐藏（`FocusMovedByKey`）；菜单行用底色代替环。实时状态卡片（`3556939`）：方向键留在卡片内，上下越过卡片控件时翻到上 / 下一张并落到其按钮，没有按钮的卡片焦点留在卡片组。按住 Escape 的重复按键在分发前丢弃，一次只关一层（`a34a90e` / `f394f80` / `117c1bc` 中的 Escape 部分；编辑器部分不适用）。主题滑块左右键每次一成（`slider.dart`）。
     - 无需改动：`2755446`——本程序的实时状态按钮在仪表盘上常驻，不会随最后一条状态消失。
     - 已跟进卡片内的操作（2026-12-23，Prism `card.dart` `enterActionsOnRight` / `SkipTraversalFocusNode`）：节点卡片的单独测速与原版一样不在 Tab 次序里，在卡片上按 → 进入、回车测试、← 返回；包含其他控件的行（策略组标题、请求表格行）按 → 进入第一个控件。请求表格的规则 / 出口单元格筛选进入 Tab 次序（该表格为本程序保留的旧样式）。
     - 已跟进配置卡片的菜单（2026-12-30，Prism `context_menu.dart` `ContextMenuRegion._handleKey`、`profiles.dart` `enterActionsOnRight`）：卡片上按菜单键或 Shift+F10 打开右键菜单；键盘焦点在卡片上时显示“⋯”（该按钮为本程序所有，原版只有右键菜单），按 → 进入、回车打开。其他有右键操作的控件同日接入（`ui/focus.slint` 的 `has-menu` / `menu`）：节点、连接 / DNS / 请求记录、表头、日志、资源、用户代理、主题色、交换记录、模块脚本行、最近图标；右键用于开始多选的列表（主机、按需运行、规则、筛选等），菜单键同样开始多选。菜单打开时由 `MenuKeys` 接住焦点，方向键可直接选择；模块脚本行的菜单改为独立弹出菜单。
     - 偏差：焦点在文本框、下拉框、复选框时方向键由控件自己处理，用 Tab 离开；系统控件（文本框等）沿用 Slint 自带的焦点样式。为判断遮挡与滚动容器，直接引用了 Slint 的内部包 `i-slint-core`（与 slint 同版本锁定，升级 Slint 时需一并核对）。
     - 验证：`--render-focus-preview` 对九个页面逐个 Tab 走完一圈并反向，检查方向键、回车、卡片组和免责声明遮罩。按键经真实窗口的部分（Tab 拦截、按住 Escape、鼠标按下隐藏焦点环）未在真实窗口里试过。
   - 不适用：`7c1e41e`、`f1192cd`、`a1c22fc` 为原版日志 / FFI 诊断，本程序的日志与内核启动失败原因自有实现；液态玻璃、Android、图标重绘不适用。

## MITM 改用 Concord（2026-12-23 起，用户已确认方案）

参照 v0.9.7 `common/recipe.dart:_mitmEntries`、`models/clash_config.dart:MitmExt.coreJson`、`providers/mitm.dart`、`features/connection/http_requests.dart`；内核 `75f4014` 的 `crates/mitm`、`crates/config/src/mitm`。分五步，均已完成；mihomo / Go 内核不再有 HTTPS 解密。

第一步（已完成）：
- 配置：`src/mitm/runtime.rs:core_section` 生成 `mitm` 段，`src/store.rs` 在使用 Concord 时写入运行配置并覆盖订阅自带的同名段；设置变化经 `src/worker.rs:mitm_live_key` 触发重新下发。抓包开关走 `Options.mitmCapture`；每次改 options 都要带上它，漏带即关闭。
- 证书：本程序的 CA 仍是唯一来源，`src/mitm/ca.rs:share_with_core` 在解密开启时写出内核读取的 `ca.crt` / `ca.key`，关闭后删除。`trusted-fingerprint` 由信任检查记录（`MitmTrustState._record`）。
- 抓包：`src/mitm/feed.rs` 按版本跟随 `mitm.query`，详情用 `mitm.exchange` / `mitm.body`，连接按 `connection-id` 对应；手动运行脚本用 `mitm.runScript`。
- 本程序自己的请求带 `hostCredential` 经混合端口，内核不解密它们。
- 偏差：原版由内核生成 CA 并只存明文私钥，本程序仍自行生成并保留 DPAPI 副本；未信任证书仍解密时，原版不发送指纹，本程序发送当前 CA 的指纹，使更换证书后内核重新读取。
- 验证：`concord_host::tests::a_real_core_decrypts_with_the_apps_ca` 与 `configuration_tests::decrypted_connections_are_matched_in_the_real_core`（真实内核、回环 TLS）。HTTP/2、虚拟网卡流量、经系统服务启动的内核和真实窗口未测。

第二步，模块（已完成）：
- 读取：`src/mitm/reader.rs` 把 `mitm.readModule` 的回答转成模块页所需内容（对应 `models/mitm_module.dart`、`common/mitm_texts.dart`），`src/module_reader.rs` 决定由哪个内核回答：运行中的，否则临时启动一个，空闲 120 秒后退出。读取失败按 1–60 秒退避重试。
- 下发：`core_section` 改发 `modules`（启用的带正文，停用的只给路径）、`module-policy`、`module-language`；规则、规则集、DNS、Hosts 由内核应用，本程序只处理虚拟网卡路由和系统代理绕过（`_mitmTunEntries`）。
- 状态：`mitm.moduleStatus` 在内核事件 `mitmModule`、切换模块、配置下发后重读；“重新下载”调用 `mitm.fetchModule`。
- 脚本通知：`scriptNotification` 事件，仅窗口在前台时显示，每秒至多一条。
- 偏差：非 Concord 内核和外接控制器仍用本程序的解析器读取模块，只应用规则、DNS 与 Hosts；使用 Concord 时远程文件由内核保存，换回旧内核需重新更新模块。模块行与主机名校验于 2026-12-24 补齐：`src/mitm/line_view.rs` 对应 `mitm_module_lines.dart` 的 `_MitmLineParts`，`Reader::hostname_issues` 对应 `mitmHostnameIssues`（`mitm.validate`），主机名页下方按模块列出主机名；旧内核没有行视图，仍显示整行。模块出口见第四步。
- 验证：`concord_host::tests::a_real_core_reads_and_applies_the_modules`（真实内核、回环 HTTP：Loon / Stash / Surge 读取、规则与重写生效、远程文件成功与 404、脚本通知）、`mitm::reader::tests`、`mitm::runtime::tests::concord_is_named_the_modules_and_applies_them_itself`。真实窗口、真实网站的模块未测。

第三步，抓包记录（已完成）：
- 查询条件：`src/http_ui.rs` 的条件补齐到 `HttpField` 六项（新增 `kind`）；失败与已改写按内核的 `status-class`、`rewritten` 判断。原版只用 `mitm.query` 的 `before` / `since` / `limit` 跟随，条件在本地筛选；`MitmFilter`、`facets`、`rate` 在 v0.9.7 界面中没有使用，因此不接。
- 空列表：`httpCaptureHasNoHost` 时附说明（`HttpSegmentList.emptyDescription`）。
- 导出：`src/mitm/export.rs` 与 `common/mitm_export.dart` 逐项对照，格式已一致；对齐了默认文件名、菜单与隐私提示文字、确认按钮（以动作命名）、记录已清除的提示。文件名里 IPv6 地址的冒号改为连字符（Windows 不允许），HAR 的 creator 为本程序名。
- 详情数据：`mitm.exchange` 的 `reason`、`route` 与动作的 `module` 已显示；详情的分节样式见第四步。
- 验证：全部测试通过（含真实内核：主机、路径、类型、状态类别、改写标记、命中规则与 HAR 正文取自 `mitm.query` / `mitm.exchange` / `mitm.body`）；宽、窄窗口的条件对话框、空列表和隐私提示已看过离屏渲染。真实窗口、另存为对话框和真实网站未测。
- 偏差：复制时正文被截断会附带提示，复制 Base64 也先确认隐私提示，原版都没有。

第四步，界面（已完成，2026-12-24）：
- 请求详情：`lib/features/connection/mitm_exchange_detail.dart` → `src/mitm/detail.rs`（分节模型）、`src/mitm_detail_ui.rs`、`ui/exchange-detail.slint`；已结束的请求只读取和解码一次正文。所属连接只在 HTTP 分段和交换记录页显示。
- 连接信息：`tracker_mitm_host.dart` → `src/mitm/host_change.rs`（加入 / 排除主机，先确认）；`mitmRefused` 在时间线显示“客户端拒绝了证书”（`src/connection_detail.rs`）。
- HTTP 详情窗格（2026-12-25）：`views/connection/requests.dart` _settleDetail / _selectHttp、`requests_detail_pane.dart` RequestsDetailPane、`http_capture.dart` HttpSegmentController → `ui/app.slint`（http-split、http-pick、第 24 页）、`ui/exchange-detail.slint` 的 menu / raised、`src/http_ui.rs` 的 host_picked 与 overview-host。`--render-connections-preview` 检查窗格、菜单、与弹层互换、查看正文和切换分段后返回、再点取消。
- 证书：`lib/views/config/mitm_certificate.dart` → `ui/mitm-certificate.slint`，打开时重新检查信任状态。
- 模块出口：`ExitsSection.module` → `configuration_ui::accept_module_exits`，写入当前配置并立即应用；出口选项补上 tailnet 的策略。
- 验证：全部测试通过（含真实内核；模块出口经真实内核写入运行规则）；详情、证书、模块出口、加入主机与选项页的宽、窄、深色离屏渲染已看过。真实窗口、真实网站，以及安装和移除系统根证书未测。

第五步，删除自写代理（已完成，2026-12-24）：
- 删除 `src/mitm/proxy.rs`、`rewrite.rs`、`script.rs`、`owner.rs` 与 `tasks.rs` 的调度部分及其测试，CA 不再签发站点证书；去掉依赖 rustls-native-certs、fancy-regex、brotli、jaq-core / jaq-std / jaq-json，rustls 只用于测试。`src/mitm/feed.rs` 只剩内核一个来源，系统代理始终指向内核端口。
- 非 Concord 内核与外接控制器：`src/worker.rs:mitm_by_core` 为假，工具页不能开启“HTTPS 解密”（已开启的可关闭），工具页与选项页说明原因；原版只有 Concord，没有这种状态，说明文字为本程序所加。解密开启时，模块的规则、规则集、DNS 与 Hosts 仍写入本程序启动的旧内核。
- 验证：全部测试通过（含真实 Concord 内核）；不提供 Concord 时另跑了 MITM、模块与配置测试（真实 mihomo / Go 内核），也全部通过；工具页与选项页在两种内核下的宽、窄窗口离屏渲染已看过。真实窗口、真实网站未测。

## 页面层级与字形（2026-12-25，v0.9.7）

- 层级：`lib/pages/home.dart`（_usesRootNavigator、_toPage、HomeBackScopeContainer）、`lib/ui/scaffold/scaffold_actions.dart`（_buildPopButton）、prism_ui `glyphs.dart` backFor / `animated_visibility.dart` → `ui/app.slint` 的 at-root、dock-shown、keep-page、open-tab、step-back。Windows 上返回用 arrowBack，不是 chevronBack。
- 偏差：每项只保留最后打开的一页，再往上退按固定的上级页走；正文页（21）离开即释放，保留的是打开它的页面。没有 CardPageRoute 的滑入与拖动返回。
- 字形：`scripts/make-glyphs.py` 按标签读取 `app_glyphs.dart`（v0.9.7）和 prism_ui `glyphs.dart`（c661c80），线条版对应 GlyphPainter 的 fill 0，`-filled` 对应 fill 1（主体填实、细节镂空、线条 2.2）；只写出程序用到的文件。实心用在 `TonalButtonTheme` 下的按钮、`GlyphBadge`、选中标记和悬浮底栏；侧栏与停靠底栏按 `AnimatedGlyph` 切换，只做淡入淡出。
- 检查：`--render-navigation-preview` 覆盖各项保留的页面、当前项再次点按、窄窗口子页无底栏与返回箭头。
