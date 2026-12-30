# 上游跟进约定

目标：功能、交互与原项目保持对应，优先保证完整性和可维护性，在此前提下适度节省内存。原项目没有的功能先与用户确认。已确认的额外功能为策略组“折叠分组”样式。

参考仓库：https://github.com/chen08209/FlClash

当前源码基线：0.38 发布线（`port/mitm-live-capture`）为 v0.9.5 `deba70d`；`port/upstream-096` 跟进 v0.9.7 `d488ab6`（Prism `c661c80`、Concord `75f4014`），见文末“v0.9.7 跟进计划”。2026-12-30 核对：原版在 v0.9.7 之后只有两个官网提交（`b8869626`、`3bd22c49`），没有需要跟进的改动。本地只读参考目录 `.dev/flclash-reference`。更早的基线依次为 v0.9.4 `89791d7`（2026-11-23 起）与 `be84736`，下文早期条目写的 be84736 指当时的基线，各版本差异分别列在“v0.9.4 跟进”“v0.9.5 跟进”两节。界面框架不同，不能直接合并 Flutter 页面；协议与业务规则需要逐项对照迁移。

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
| MITM 交换列表 | `lib/features/connection/mitm_exchanges.dart:_pathOf / _millis / _MitmExchangeItem / MitmExchangesView` | `src/mitm/list.rs`、`src/mitm_ui.rs:exchange_row`、`src/worker.rs:mitm_rows`、`ui/mitm-exchange-item.slint`；列表规则 / 空态已接，桌面详情侧栏见 docs/mitm/MITM_DETAIL_SHEET.md；连接级请求标签见下文“解密连接的 HTTP 请求（2026-12-12）” |
| MITM 桌面详情弹层 | `mitm_exchanges.dart:showInSheet / MitmExchangeView`；Prism 63450c0 的 `paged_sheet.dart / sheet.dart / side_sheet.dart`；`test/widgets/side_sheet_width_test.dart` | `ui/app.slint:desktop-sheet-width / mitm-detail-sheet`、`src/main.rs`、`src/worker.rs`、`src/mitm/hex.rs:ticket`；宽度 / 返回 / 取消、独立 popup parent 与剩余差异见 docs/mitm/MITM_DETAIL_SHEET.md |
| MITM 交换详情标签 | `lib/features/connection/mitm_exchanges.dart:_MitmExchangeDetail / _MitmSideView`、`detail_tabs.dart` | `src/mitm/detail.rs`、`src/worker.rs:load_mitm_detail`、`src/main.rs`、`ui/app.slint`；概览 / 请求 / 响应、重复头与 pending 状态，原生文本控件适配范围和缺口见 docs/mitm/MITM_DETAIL_TABS.md |
| MITM 正文十六进制 | `lib/features/connection/mitm_body.dart:_MitmHexView`、`lib/common/mitm_body.dart` | `src/mitm/hex.rs`、`src/mitm_ui.rs:HexRows / body`、`src/worker.rs:mitm-body / mitm-body-copy64`、`ui/app.slint`；全量已捕获字节、字体宽度自适应列数及冻结快照 Base64，见 docs/mitm/MITM_HEX_VIEW.md |
| MITM 正文图片 / 全文 | `lib/features/connection/mitm_body.dart:MitmBodySection`、`lib/pages/editor.dart` | `src/mitm/hex.rs:View / preview_image`、`src/mitm_ui.rs:body`、`ui/app.slint`；静态图片 240px、完整文本只读查看、原始字节导出不受显示影响；保留缺口及 codec 许可见 docs/mitm/MITM_BODY_CONTENT.md |
| MITM 正文查找 | `lib/pages/editor.dart:FindPanel`、`plugins/code_forge/lib/code_forge/find_controller.dart / keyboard_shortcuts.dart / controller.dart` | `src/mitm/find.rs`、`src/mitm_find_ui.rs`、`ui/body-text.slint`；后台 ECMAScript 查询、原生字节偏移选择、大小写 / 正则 / 快捷键、440px 换行；高亮及光标差异见 docs/mitm/MITM_BODY_FIND.md |

自有 MITM 传输适配：固定上游 core/common_test.go 明确无 MITM handler，HTTP/1.1 Connection 头转发按 RFC 9110 §7.6.1 实现，统一入口 src/mitm/proxy.rs:forwarded_headers，内存 wire 回归位于 src/mitm/proxy_header_tests.rs；不是复用上游 MITM 核心。证据与限制见 docs/mitm/MITM_HOP_HEADERS.md。（2026-12-24 起自写代理已删除，由 Concord 内核提供，见“MITM 改用 Concord”。）

## 2026-12-20 Windows 托盘和字体

按 v0.9.6 dc3f620 的 plugins/rust_api/rust/src/tray/windows.rs 和 fonts/windows.rs 跟进 e64db21b。托盘 show 返回 Result，调用端对应 lib/manager/tray_manager.dart 的 _reportFailure，Windows 不启用 lib/common/tray.dart 的 macOS 专属菜单。保留本项目图标和本地容错，详见 src/tray/UPSTREAM.md。字体保留 windows_sys_061 路径，dwrite.dll 按 LOAD_LIBRARY_SEARCH_SYSTEM32 加载。

## 2026-12-20 旧网络字段与视图导出

v0.9.6 lib/models/config.dart 的 Config.strictFromJson 先调用 _withLegacyRouteMode 和 _withLegacyTestUrl，再由 lib/models/clash_config.dart 推断缺失的覆写键。对应 src/upstream_backup.rs 的 migrate_network_fields、apply_config。跟进时同步检查 _legacyForcedGeneralKeys 与 _withLegacyTunOverride。

src/upstream_export.rs 的 requests_view 依据 lib/models/generated/config.g.dart 和 lib/enum/enum.dart 写出 RequestsViewProps。新增 RecordFacetKind 时更新允许列表。导入导出共用 RECORD_TABLES，列名沿用原版。

## 2026-12-20 原版备份的视图设置

v0.9.6 lib/models/config.dart 的 RequestsViewProps、RecordFilterProps、_readSidebarExpanded 和 _readTabAnimation 对应 src/upstream_backup.rs 的 restore_record_views 与 apply_config。升级时对照 lib/widgets/record_table.dart、lib/views/dashboard/widgets/connections_table.dart 和 lib/views/logs.dart 检查表名及列 ID。日志控制器在 src/main.rs 的 settings_revision 分支读取更新，src/log_ui.rs 避免在拖动期间覆盖列宽。

## 2026-12-20 用户代理与筛选预设

升级时核对目标标签的 lib/models/config.dart 中 defaultUserAgents、defaultFilters、_readUserAgents 和 AppSettingProps。对应 src/http_prefs.rs、src/filters.rs 和 src/upstream_backup.rs。Dart 相邻的原始字符串要拼接，保留地区旗帜、前后查找和大小写标记。由内核验证表达式，构建不依赖参考仓库。

## 2026-12-20 仪表盘

- 对照 v0.9.6 的 lib/views/dashboard/widgets/memory_trend_graph.dart 中 _TrendAnimator，src/memory_trend.rs 使用采样时刻区分同值读数，空闲时跳过重绘。src/worker.rs 传递采样帧，src/main.rs 复用 33 毫秒界面时钟，src/dashboard_cards.rs 将插值后的路径、圆点、透明度送至 ui/dashboard.slint。
- 对照 lib/views/dashboard/edit.dart 中 DashboardEditLift 与 flow.dart 的 _liftDuration。ui/app.slint 的 FlowDashboard 和窄屏编辑浮层分别按 min(10%, 32px / 卡宽) 放大。命中、让位和保存沿用放大前的几何数据。Slint 1.18.1 软件渲染器的 rotate 和 scale 尚未实现，未依赖这两个变换。验证命令为 --render-cards-preview 和 --render-dashboard-preview。

## 2026-12-19 日志来源和时间提示

v0.9.6 的 lib/common/log_payload.dart 将本机来源改为 concord。src/logs.rs 的 ENDPOINT 同时支持旧来源 mihomo，普通路由和 dial 错误使用相同的捕获组。lib/views/logs.dart 的 FloatingScrollbar.hintBuilder 读取 dateTime，_timeOf 只用于列表。src/log_ui.rs 从可见行 ID 找回保留记录，详情、复制和拖动提示共用查询。src/preview.rs 的 --render-preview 覆盖带进程的 Concord 错误、滚动条拖动及窄屏。输入按 worker 接收 ID 递增保存，展示时倒序。

## 2026-12-19 配置脚本

- v0.9.6 的 lib/views/config/scripts.dart、lib/common/constant.dart 对应 ui/configuration.slint 的 new-script、添加菜单和 URL 弹窗。脚本和规则集合共用菜单，后者保留批量导入、可选名称。
- lib/models/common.dart 的 hasLabel 和 lib/common/string.dart 的 uniqueLabelFor 分别对应 src/configuration.rs 手动保存校验、src/custom_import.rs 的 unique_label。src/worker.rs 在后台任务完成时取最新名称集合。
- src/main.rs 和 src/platform.rs 处理 Windows 选择文件。src/resource_downloads.rs 区分新导入和已有脚本更新。回归入口为 src/configuration_tests.rs 的 script_imports_use_unique_names、script_updates_do_not_block 以及 --render-configuration-preview。

## 2026-12-19 搜索跟进

对照 v0.9.6 的 lib/common/proxy_index.dart、lib/providers/state/proxies.dart 和 lib/providers/actions/proxies.dart。src/proxies.rs 缓存最近 16 层查询前缀对应的组内序号。src/worker.rs 每次替换代理数据都要丢弃旧缓存，即使组名相同，节点顺序和类型也可能变化。维护时同时核对代理页、仪表盘选组和测速范围。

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

策略组摘要：proxy_groups.dart:ProxyGroupsCard / _GroupTiles.columnsFor / _TimeoutChip、dashboard/layout.dart:DashboardDensity.of、widgets/icon.dart:GroupMonogram、providers/state/proxies.dart:delay → app.slint:DashboardGroups（172px 每列最小宽度、52/60px 高度、6/8px 间距、16/20px 底部）、dashboard.rs:group_summary / monogram、worker.rs:emit。桌面密度使用当前正文可用宽高，缩放仍为 1；网格按行复用原生 ListView。超时沿用 delay.rs 按当前选路 / URL 解析的状态，每组分别计数；未知值不算超时。SummaryGroup 模型独立、增量更新，不再将摘要限制在前 1000 组。（后续：图标资源已补；全局缩放与低高度 / 两列摘要见“仪表盘布局”；移动端布局不适用于桌面。）桌面弹层见下方映射。

桌面代理选择弹层：proxy_groups.dart:showProxiesSheet、proxies/proxies.dart:ProxiesView(picker:true)、test/widgets/side_sheet_width_test.dart → app.slint:ProxyPane / proxy-picker、worker.rs:Command::ProxyPicker / proxy_query、main.rs 的弹层快照分发。桌面宽度 clamp(window*0.4,360,560)，满高且随窗口变化；统一模态遮罩拦截底层点击。列表 / 标签页 / 折叠组只保留一份视图实现，复用现有节点选择、测速与保存。打开不改变 Worker.page；搜索暂时独立，统一关闭处理恢复查询、搜索框状态与滚动，跨页关闭保护新页查询。原版移动底部抽屉与路由转场未迁移；原生额外提供关闭按钮。

## 0.23.0 日志输出生命周期

来源仍为固定参考提交。`lib/models/config.dart` 的 `openLogs=false`、`lib/views/config/general.dart:_logItems`、`lib/manager/core_manager.dart:_syncLogStream`、`lib/views/navigation.dart` 对应本项目 `Settings.open_logs`、常规开关和条件日志入口、worker 日志生命周期。

事件内核直接复用 `core/protocol.go` 的 `log.start` / `log.stop` 和 `core/log.go`；`event_core::LogInbox` 独立容纳最近 256 条、每条最多 2048 字符，不与 request / DNS 历史共享容量。worker 继续保留最近 500 条，开关不清历史；切页和后台不再停止订阅或截断到 50 条。HTTP 兼容模式保留独立读取线程，断流及失败均退避重连；停止开关取消接收，阻塞读取由现有 HTTP 超时退出。日志入口 SVG 根据原版 `app_glyphs.dart:logs` 几何适配。

ZIP 清单采用可选 `open_logs`，新备份包含值，旧备份缺字段时保留目标机器值。此轮未声称完成 `LogsView` 的搜索 / 分面筛选、导出及滚动跟随。

## 0.24.0 日志消息模型、路由和导出

固定基线 `lib/models/common.dart:Log / logFacets / LogsStateExt`、`lib/common/log_payload.dart`、`lib/common/search.dart`、`lib/views/logs.dart`、`lib/providers/app.dart:Logs.exportLogs`、`lib/common/task.dart:_encodeLogsTask`、生成模型 `Log.toString()` 映射到 `src/logs.rs`；`src/log_ui.rs` 负责 Slint 模型适配，worker 保管全量有界日志和导出 I/O。解析消息时独立缓存路由结构和搜索文本，业务不依赖卡片样式。

`maxLogsLength=5000` 已对齐；IPC / HTTP 的既有有界队列和每行 2048 字符边界仍在（长行可能截断，不能声称所有原始字节都保留）。当前主界面仅在日志页接收结构化日志快照，其余页面 / 后台仍持续收集；旧的拼接文本已从生产 UI 去除，仅测试诊断投影最近 50 条。日志导航先发布缓存，延后元数据轮询，不以联网成功作为显示已收集消息的条件。

导出沿用原版对全部已收集 Log.toString 按换行连接的格式，含接收时本地时间、LogLevel 和已保存消息，默认 `FlClash_yyyy-MM-dd.log`。文件选择器自带覆盖确认，取消不发送导出命令；文件 I/O 在 worker；操作失败保留日志。导出不受 UI 查询或级别过滤影响。regex 为缓存中已有依赖，锁定 1.13.1 直接使用，许可见 licenses/regex-MIT.txt。

未迁移：`retainTrimmedHead` 的 10,000 条暂停视图、自动跟随到底部、浮动滚动时间提示及行转场；这些不以普通 ListView 的当前位置声称等价。（2026-12-06 起改为最新在上、跟随停在顶部，见 6c77ece；浮动时间提示已于 0.26.0 补齐；v0.9.5 的 RecordFeedList 没有行转场。）

## 0.25.0 日志暂停保留与滚动跟随

`lib/views/logs.dart:LogListController`、`lib/common/fixed.dart:retainTrimmedHead`、`pausedMaxLogsLength` → `src/logs.rs:View.accept / resume`。实时最新快照与暂停阅读列表分别保存，按稳定接收 ID 找到重叠前缀；无重叠时保留整个当前列表，合并后 take(10000)，与原版保留旧头部 / 丢弃新尾部的方向一致。恢复只替换日志和 following，查询与多选级别保持；空最新快照清空暂停列表。导出仍仅取 worker 最近 5,000 条，不导出暂停阅读副本。

`lib/features/connection/dns_queries.dart:DnsQueryFeed.offer`、`maxDnsQueriesLength` / `pausedMaxDnsQueriesLength` → `src/history.rs:DNS_LIMIT`（3,000）、`src/dns_ui.rs:Controller.offer`。与日志同一 retainTrimmedHead 规则，按查询 id 找重叠，合并后 take(6000)；重新跟随（含改状态 / 搜索）时换回最新快照。

原版 `plugins/prism_ui` 子模块提交 `63450c0ac0e8e1b2c0f3ed4ad7926dc94e083185`，与本地 `.dev/prism-reference` HEAD 一致。`scroll.dart:ScrollToEndBox`、`scroll_behavior.dart:FollowEndScrollPhysics / NextClampingScrollPhysics` → `app.slint` 原生 ListView 高度 / 偏移监听、`src/log_ui.rs` 的滚动结束检测。保留原生列表构建，仅适配输入和定位：滚轮直接钳制偏移，避免 Slint 1.18.1 的 180ms 平滑滚轮目标在动态高度估算变化后提前停下；向上滚动暂停，明确滚至尾部时维持尾部目标。原生滚动条与最后位置变更静止 200ms 后判定尾部并恢复实时缓存。离开页时停止计时器。

原版也通过 post-frame jump 完成初次尾部定位。Slint 虚拟列表会在布局中修正范围并调整偏移，所以初次定位和尾部追加在必要时以 16ms 布局完成步骤收敛到真实尾部；仅跟随状态或用户明确滚至尾部且仍有偏差时运行，空闲 / 暂停时不轮询。内部范围修正不作为用户暂停输入；用户滚动回调与程序定位分开。暂停时不主动改写阅读位置；不引入手动可见区域裁剪。

隐藏窗口不再丢弃原生日志行模型，避免相同快照被去重后无法恢复及暂停行几何丢失；仍保留有界实时 / 阅读列表。（后续：浮动时间提示见 0.26.0，文字选择见“日志正文选择”。）

清空是本项目异步 worker 的独立重置边界：`clear-logs` 递增日志 reset 标记，UI 清空后在确认到达前忽略旧快照；确认到达时先清除暂停前缀，再接收同轮新日志。更旧的 reset 快照也被忽略。该标记只存在于本机状态，不改变上游内核协议，避免把“清空后刚收到新消息”的非空快照误当作普通队列裁剪而复活旧记录。

## 0.26.0 浮动滚动条

`plugins/prism_ui/lib/scroll.dart:Scrollbar / FloatingScrollbar / _ScrollbarHintPill`（子模块 63450c0ac0e8e1b2c0f3ed4ad7926dc94e083185）和 `lib/views/logs.dart:hintBuilder` → `ui/log-scrollbar.slint`、app.slint 日志页覆盖层、`src/log_ui.rs` 单次显示 / 隐藏计时器、`src/logs.rs:hint_index`。按过滤后的记录数组 round(fraction*(length-1)) 取日期；空列表无提示。几何随真实滚动范围和可视高度更新，拖动使用当前比例增量，避免惰性列表估算改变后的跳动。

使用桌面常量：rest/active 6/10px、crossAxisMargin 2px、minThumb 48px、hintGap 20px、bottomGap 8px；bar emphasis 120ms、bar idle/fade 1200/250ms、hint linger/fade 500/150ms。每次拖动重置单次计时器，按住时停止恢复跟随计时；释放后再判定尾部。没有空闲轮询，不改变原生列表构建 / 历史容量。过滤到空或不可滚动时清理提示和手势状态；复用既有清空 reset 边界。

轨道沿上游 RawScrollbar 的 page intent：[handleTrackTapDown](https://api.flutter.dev/flutter/widgets/RawScrollbarState/handleTrackTapDown.html)、[默认页增量 80%](https://api.flutter.dev/flutter/widgets/Scrollable/incrementCalculator.html)。本机采用既有钳制输入，100ms 轨道过渡仍待对齐。触屏专用 scrubRate 分带 / 振动不属于当前 Windows 桌面路径。

尚有明确差异：原版 reverse 轴使最新记录位于反向末端，本版本继续使用既有正向列表、最新在下；提示按本版坐标对应记录，未迁移反向视觉顺序（2026-12-06 已改为原版的最新在上，见 6c77ece）。完整主题调色、逐字选择及其余行过渡也未完成。

## 0.27.0 配置文件编辑

来源仍为 be84736605527034689c95bf27828ff27d912c5e。`lib/views/profiles/edit.dart:_ProfileFileItem / _editProfileFile / _handleSaveEdit`、`providers/actions/profiles.dart:validateConfigWithData` → `ui/app.slint` 配置编辑页的配置文件入口、`src/profile_ops.rs:FileEdit / validate_runtime`、`src/worker.rs:save_profile_file`。编辑原始 UTF-8 YAML，评论与原始字节格式随保存保留，运行文件继续隔离监听器并应用独立覆写。校验错误保留草稿；关闭有未保存修改时提供继续编辑 / 放弃修改。

框架适配边界：当前是原生 TextEdit，支持文本编辑 / 选择 / 复制；语法高亮、行号、搜索替换等 CodeForge 能力未移植。保存是文件编辑器中的独立提交，不是原版暂存到元数据编辑页再统一确认；文件上传替换仍待迁移。（后续：上传替换已补；2026-12-06 起按原版先暂存再统一确认，见 f9ad46e；CodeForge 按用户决定不移植，改用外部编辑器，见 4fd50f5。）不是标准扩展规则或脚本编辑器，未把新增入口当作完整扩展迁移。

保存前比较加载时文件，正在排队 / 下载的订阅拒绝保存；订阅更新完成后文件改变也拒绝覆盖，需重新打开。有效候选先通过随包内核 -t，临时文件无论成功失败均清理；活动自有内核先重载再事务提交，失败恢复旧内核与旧磁盘文件；非活动配置及已有外部内核只存文件。最新配置名称 / URL / 更新时间 / 节点状态从磁盘元数据读取，不用加载文档时的元数据覆盖。保存不修改订阅更新时间或配额；后续正常订阅更新仍会替换手工修改。


## 0.28.0 配置文件上传替换与本地 HTTP 测试服务器

基线仍为 be84736605527034689c95bf27828ff27d912c5e。`lib/views/profiles/edit.dart:_uploadProfileFile / _ProfileFileItem`、`lib/ui/icons/app_glyphs.dart:upload` → `platform.rs:choose_profile_file`、`profile_ops.rs:load_file`、worker 的 LoadProfileFile、main 文档载入适配、app.slint 文件编辑器上传图标。Windows 原生文件选择器取消不发送命令；载入只替换草稿，原始文件 / 订阅元数据 / 自有内核均不改。未保存时先确认，继续编辑 / 取消选择保持原草稿；读取失败保留原文稿，成功后保持最初加载的文件基线，仍可识别订阅更新冲突。文档上传结果只更新相同 ID 的已打开编辑器，迟到结果不会重新打开已关闭弹窗。4 MiB / UTF-8 限制延续本项目文档边界，实际 YAML 与内核校验在保存时执行。

原版上传位于配置编辑页文件项的菜单；当前入口位于配置文件编辑器右上角，名称“上传：从文件替换当前草稿”，不进行网络上传。原版暂存在元数据编辑页再统一保存、CodeForge 高亮 / 搜索替换及完整扩展仍待迁移。（后续：暂存已于 2026-12-06 对齐；CodeForge 不移植。）

0.27.0 失败的策略组缓存 / 测速测试复核时，错误链定位到周期刷新 /version 的本地 TCP 10054。只修改测试服务器：策略组服务器按 Content-Length 处理持续 HTTP/1.1 请求；订阅 / WebDAV 的单次回复不再主动半关闭写端，保留读完客户端关闭的清理。真实生产 Api 的超时、重试、并发和错误分类均未改；1103 节点缓存 / 切组耗时 / 不同 URL 延迟值等原有断言不放宽。最终结果和仍存在的环境性失败以 docs/history/VALIDATION.md 为准，不宣称所有生产连接重置都已修复。

## 0.30.0 配置管线批次

详细逐项映射与边界见 CONFIGURATION_PARITY.md。新增引擎直接保留原版 Rust script 模块与测试，来源记录在 src/config_script/UPSTREAM.md；适配逻辑在 configuration.rs，自定义资源与引用在 custom_profiles.rs，异步脚本下载在 resource_downloads.rs，持久化 / 内核事务在 store.rs / worker.rs，UI 单独在 configuration.slint / configuration_ui.rs。ProfilesNotifier.put 的订阅改名跟随也属于这条管线，候选运行配置使用同一批待提交 Profile 元数据，不从旧磁盘元数据重建。

QuickJS/rquickjs 为 MIT；第三方许可见 licenses/quickjs-MIT.txt、licenses/rquickjs-MIT.txt。C 引擎编译使用项目内便携 Zig，scripts/setup-c.ps1 固定官方版本和 SHA-256；编译器不随桌面程序运行，也不改用户全局工具链。


## 0.31 开发分支：规则集合引用改名

固定 FlClash be84736605527034689c95bf27828ff27d912c5e，`models/references.dart` / `database/rules.dart:renameRuleProvider` / `providers/database.dart:ClashProviders.put` / `test/models/references_test.dart` → `src/config_references.rs` 与 `custom_profiles.rs:edit_named`。覆盖直接和逻辑规则、DNS policy / fake-IP 与 sniffer matcher，复用既有保存事务；当前按单个自定义配置适配，共享 provider 仓库仍待补（2026-12-05 已改为全局共享规则集合）；节点 / 选择状态续补见下节，详见 docs/design/CONFIGURATION_REFERENCES.md。


## 0.31 开发分支：节点与策略组引用

同一固定 FlClash 的 `models/references.dart`（renamedDnsServer / renamedProxies / renamedPicks）、`providers/database.dart:_renameProxyIn` 及 `test/models/references_test.dart` → `src/config_proxy_references.rs`、`custom_profiles.rs`、worker 配置事务及 tools 备份恢复。保留按配置的同名组判定、显式成员选择和严格转义语义，详见 docs/design/PROXY_REFERENCE_RENAMES.md。


## 0.31 开发分支：删除依赖查询

固定 FlClash `providers/actions/profiles.dart:proxyUsers / groupsInUse`、`models/references.dart:proxyNamesInUse / dnsServerProxies`、`views/profiles/custom/groups.dart` / `custom_proxies.dart`、`arb/intl_zh_CN.arb` → config_dependencies.rs、worker 只读预查询及原生确认弹层。依赖读取与 UI 分离，查询上下文和请求序号保护异步结果，范围见 docs/design/CONFIGURATION_DELETE_DEPENDENCIES.md。

集合删除依赖续补：`providers/actions/clash_providers.dart:profilesReferencing`、`views/config/providers.dart:_handleDelete`、`models/references.dart:RuleReferences.ruleSets / ProfileOverrides.ruleSets` → config_references.rs 的 rule_sets 读取与 config_dependencies.rs 的集合提示。与改名共用 matcher 名称范围解析，保留单配置定义的存储适配边界。


## 0.31 开发分支：代理协议字段表

固定 FlClash `lib/models/clash_config.dart`（customProxyTypes、_ssCiphers / _ssrCiphers、`CustomProxyExt`：requiredKeys / fields / credentials / accountKeys / options / _offers / _pluginReads / choicesOf / valueOf / withField / withType / stringMapOf / withEntries / ownedKeysOf）与 `lib/enum/enum.dart`（ProxyField / ProxyFieldKind / IpVersion）→ `src/proxy_schema.rs`，变体顺序与 match 分支保持一一对应。行为测试来自 `test/providers/custom_state_test.dart`；其中扫描 mihomo Go 结构体的测试组依赖 Clash.Meta 子模块，固定参考检出未包含，未移植。上游更新时逐项比对这两处源码。


## 0.31 开发分支：自定义整份导入规划层

固定 FlClash `lib/providers/state/custom_import.dart`（readCustomProfileImport / _importProviders / _importProxies / importProxy / _importGroup / _importRule / _knownKeys / _importOverrides / _proxyProviderOptions）及其调用的 `common/string.dart:uniqueLabelFor`、`providers/state/custom.dart:linkProxyName / freeProxyName`、`models/clash_config.dart` 的 ProxyGroup 解码与 definition、ProxyProviderOptions.definition、`enum/enum.dart` 四组覆写键 → `src/custom_import.rs`；测试来自 `test/providers/custom_import_test.dart` 纯规划部分 → `src/custom_import_tests.rs`。`configuration::import_local` 改为调用移植后的 importProxy（按协议账户键判断同一节点）。


## 0.31 开发分支：age 加密配置

固定 FlClash `lib/core/controller.dart:validateProfile`、`lib/core/interface.dart:decryptConfig`、`core/config.go:handleDecryptConfig`（方法名 `config.decrypt`）、`lib/common/file.dart:isAgeEncrypted / _ageArmorHeader`、`lib/common/exception.dart:AgeSecretKeyRequiredException`、`lib/providers/actions/profiles.dart:_withAgeSecretKey`、`lib/common/dialog.dart:showAgeSecretKeyInput`、`lib/views/profiles/edit.dart:_AgeSecretKeyField` 及 `models/profile.dart:ageSecretKey` → `src/event_core.rs:decrypt_config`（拆出 spawn，复用随包事件内核）、`src/subscriptions.rs:AGE_ARMOR_HEADER / AgeSecretKeyRequired / decrypt_age`、`src/store.rs:Profile.age_secret_key`（DPAPI，适配层）、worker `Command::AgeKey` 与 `ui/app.slint` 的加密提示 / 编辑字段。测试夹具 `tests/fixtures/age` 由 `scripts/diagnostics/age_fixture.py`（RFC 向量自检的纯标准库 age v1 加密器）生成，并经随包内核实际解密验证。


## 0.31 开发分支：自定义整份导入应用与入口

固定 FlClash `lib/views/profiles/custom/custom.dart`（导入菜单、_handleImportFromUrl / _handleImportFromFile / _import / _isEmpty、替换确认、丢弃 SUB-RULE 提示）、`lib/providers/actions/profiles.dart:readCustomImport / importCustomProfile`、`lib/common/request.dart:getFileResponseForUrl` → worker `custom_import_command / custom_import_app / custom_import_read / apply_custom_import / tick_custom_import`、`src/subscriptions.rs:download_import`、`src/custom_import.rs:apply / is_empty / rule_provider_definition`（规则集合存储适配）、`src/platform.rs:choose_custom_import`、`ui/configuration.slint` 导入菜单与对话框。测试：`src/custom_import_apply_tests.rs`（真实内核）与 `custom_import_tests.rs` 的 apply 单元测试。


## 0.31 开发分支：分享链接列表转换

固定 FlClash `lib/core/controller.dart:validateProfile`（validateConfig 失败后 convertProxies，非空则写 `{proxies}` 再校验）、`lib/core/interface.dart:convertProxies`、`core/proxy.go:handleConvertProxies`（`proxy.convert`）→ `src/event_core.rs:call_once / convert_proxies`（与 decrypt_config 共用短暂会话）、`src/subscriptions.rs:convert_links / plaintext_config`（下载与编辑页上传共用，对应 views/profiles/edit.dart:_uploadProfileFile → saveFile）。适配：以结构校验失败作为转换触发点，再走真实内核校验。


## 0.31 开发分支：原生节点表单

固定 FlClash `lib/views/profiles/custom/custom_proxies.dart`（ProxyFieldLabel / isCredential / _OptionSection / hintText、_EditCustomProxyView 的 _shown / _untouched / _syncShown / _updateOption / _handleAddedOption / _handleRemoveOption / build）、`lib/providers/state/custom.dart:customProxyIssues`、中文文案 `lib/l10n/intl/messages_zh_CN.dart` → `src/proxy_form.rs`（模型）、`src/configuration_ui.rs:install_proxy_form`（UI 线程适配）、`ui/configuration.slint:ProxyFormRowView`。


节点表单列表 / 键值字段子页（2026-12-04）：`custom_proxies.dart` _buildListItem / _buildMapItem、_ProxyValuesView、_ProxyEntriesView、ProxyField.maxLength，`features/form/list_edit_view.dart:showListEntryDialog`、`map_edit_view.dart:_MapEntryForm`、`quick_edit.dart:showListQuickEdit / showMapQuickEdit`、`list_editor_page.dart` → `src/field_list.rs`（FieldList 全局）、`ui/configuration.slint` field-page、ProxyFormRowView `subpages`。自定义配置的覆写页（dns / tun / sniffer / ntp）随后改用同一页面的副本模式：`features/form/list_edit_view.dart` EditViewState（保存 / 重置 / showSaveChanges）、`ConfigListEditItem`、`map_edit_view.dart` MapEditView、`widgets/config_item.dart` validateCidr / validateIpMatcher / validatePortRange 与 dns.dart / tun.dart / sniffer.dart 的 itemMaxLength → `field_list::spec`。页面抽成 `ui/configuration.slint` 的 FieldPage 组件后，进阶配置的应用级覆写页（`ui/app.slint` app-field-popup）也使用它。

## 0.31 开发分支：节点表单内核校验与快速编辑

固定 FlClash `lib/views/profiles/custom/custom_proxies.dart`（_validate / _scheduleValidate 400 ms、_handleQuickEdit、_ShareLinkDialog、_fillFromLink、_handleSaveCustomProxy 的阻止保存）、`lib/providers/state/custom.dart:withUnlinkedFields / importedCustomProxies`、`lib/core/interface.dart:validateProxies / encodeShareLinks / decodeShareLinks / _issues`、`core` 方法 `proxy.validate` / `shareLink.encode` / `shareLink.decode` → `src/proxy_link.rs`、`src/event_core.rs:Helper`、worker `helper_call / proxy_core_command`、`src/configuration_ui.rs:ProxyFormHandle`、`ui/configuration.slint` 快速编辑对话框。

节点表单删除：同一 `custom_proxies.dart` 的 build `action` 分区与 `_handleDelete / _deleteMessage` → `src/proxy_form.rs`（delete 行，仅已有节点）、`ui/configuration.slint`（delete 行、编辑器内嵌确认框，沿用 custom-delete-preview / custom-delete）。


## 0.31 开发分支：全局共享规则集合（第 1 批）

固定 FlClash `lib/models/common.dart:ClashProvider / ClashProviderExt`（fileName、isRemote、isTextContent、isCompiled、path / compiledPath / corePath、withInfo、definition）、`lib/database/clash_providers.dart`、`lib/providers/actions/clash_providers.dart:_compile`、`lib/providers/actions/setup.dart:_resolveInjectedProviders`（规则部分）、`lib/providers/actions/profiles.dart:importCustomProfile`（规则集合部分）、`core/rule_set.go:ruleSetCachePath / handleCompileRuleSet`（`ruleSet.compile`）→ `src/rule_sets.rs`（模型、注入、迁移、Compiles 队列）、`src/event_core.rs:compile_rule_set`、`Resources.rule_providers`、worker `tick_rule_sets`、`tools.rs` 备份字段 `rule_set_contents`。迁移为用户确认的本项目一次性适配。

## 0.31 开发分支：规则集合管理页（第 2 批）

固定 FlClash `lib/views/config/providers.dart`（ClashProvidersView、_ProviderForm、_validateProviderUrl、_RuleSetUpdateTime）、`lib/providers/actions/clash_providers.dart`（putProvider、_compileContent、delProvider、profilesUsing、_clearCache）、`lib/providers/database.dart:ClashProviders.put / order`（改名改写 `rulesDao.renameRuleProvider` 与覆写引用）、`lib/features/form/named_url_form.dart` 与 `lib/common/input_entries.dart:parseUrlInput`、`core/provider.go:handleDumpRuleSet` → `src/rule_sets.rs`（label_issue、url_issue、url_stem、parse_urls、users、renamed_references、compile_content、token、ago）、worker `rule_set_command` / `put_rule_set`、`ui/configuration.slint` 规则集合标签与 rs-* 弹窗、`platform::choose_rule_set_import`。

## 0.31 开发分支：规则集合资源入口（第 3 批）

固定 FlClash `lib/providers/actions/proxies.dart:updateProvider`、`lib/views/proxies/providers.dart:_probeFile / _isSyncable`、`lib/providers/actions/clash_providers.dart:remoteProviderOf / syncRemote / _reloadIfReferenced` → `rule_sets::same_definitions / injected`、`Compiles` 记录起始定义、worker `reload_rule_set`、`load_resources` 的 `app-rules:` 行与 `update-resource` 分支、`configuration::affects_runtime` 忽略更新时间。原版无规则集合定时更新。

## 0.31 开发分支：筛选与外部资源

固定 FlClash `lib/views/config/filters.dart`、`lib/models/config.dart:Filter`、`lib/features/form/filter.dart`（filterParts / joinFilterParts / isAppliedTo / checkFilters）、`core/filter.go:handleValidateFilters`（`filter.validate`）→ `src/filters.rs`、worker `filter_command`、`Resources.filters`、`tools.rs` 恢复合并、“筛选”标签；`lib/views/profiles/custom/providers.dart`（CustomProvidersView、_ProviderOption、_ProxyProviderOptionsView）、`members.dart:_ProviderFilters`、`models/clash_config.dart:ProxyProviderOptions.definition`、`providers/state/custom.dart:customReferencedProviders` → `src/provider_form.rs`、`custom_profiles::provider_rows / save_provider_options`、`configuration_ui::install_provider_form`、自定义配置“外部资源”分类。

筛选页搜索与多选（2026-12-04）：`filters.dart` FiltersView / ListEditorPage（searchFields 为 label、regex；_handleDelete、deleteMultipTip）→ `ui/configuration.slint` 筛选标签（FilterPick 全局、`filter-picks` / `filter-query`）、`configuration_ui.rs` 的 `filter_matches / visible_filters`、worker `filter-delete` 按行接收多个标签。

## 0.31 开发分支：策略组表单

固定 FlClash `lib/views/profiles/custom/groups.dart`（EditProxyGroupView、_GroupOption）、`members.dart`（_GroupMembers、_MemberPicker、_MemberRow）、`providers/state/custom.dart:proxyGroupIssues / proxyGroupLoop / reservedProxyNames`、`enum.dart:GroupType / LoadBalanceStrategy / RuleTarget` → `src/group_form.rs`、`configuration_ui::install_group_form`、worker 策略组上下文（`configuration_group_context`）、表单行 `member` 类型。

## 0.31 开发分支：规则表单

固定 FlClash `lib/views/profiles/custom/rules.dart`（CustomRulesView、_AddOrEditRuleView、_ruleSaveError、_handleDuplicate）、`models/clash_config.dart`（Rule.parse / rawValue / payloadError / _parseRanges）、`enum.dart:RuleAction.hasParams / hasCommaPayload`、`providers/state/custom.dart:customRuleIssues` → `src/rule_form.rs`、`configuration_ui::install_rule_form`、`custom_profiles::duplicate_rule`、worker `custom-duplicate` 与规则列表问题标记。
- 规则预设与快速编辑：`lib/features/form/rule_preset.dart`、`models/clash_config.dart:encodeRuleList / decodeRuleList`、`rules.dart:_handleQuickEdit / _handleQuickActions` → `src/rule_form.rs`。

## 0.31 开发分支：设置页框架（NTP、域名嗅探）

固定 FlClash `lib/views/config/override.dart`（OverrideView、OverrideSpec、各 OverrideField）、`ntp.dart`、`sniffer.dart`（_SniffField）、`enum.dart:NtpOverrideKey / SnifferOverrideKey`、`models/clash_config.dart:Ntp / Sniffer / SnifferConfig` 默认值 → `src/override_form.rs`、`custom_profiles::override_rows / save_section`、`configuration_ui::install_override_form`。
- 设置页补充：`lib/views/config/dns.dart`（DnsOverrideKey、_PolicyField、validateListenAddress / validateCidr）、`tun.dart`（TunOverrideKey、_isRead 的 Windows 键）、`models/clash_config.dart:Dns / FallbackFilter / ProfileTun` 默认值 → `src/override_form.rs` 的 DNS / TUN 规格。
- 应用级覆写：`override.dart:PatchOverrideTarget`、`dns.dart:DnsView()` 与 `enum.dart:DnsOverrideKey.normalProfileKeys`、`tun.dart:appTunOverrideSpec`、`network.dart:TunSection`、`general/overrides.dart:_GeneralOverrideSpec`、`enum.dart:GeneralOverrideKey`、`providers/state/profile.dart:setupState` 与 `models/clash_config.dart:ProfileOverrides.overAppTun` → `override_form.rs` 的 APP_DNS / APP_TUN / GENERAL、`app_section / put_app_section`，worker `save-app-override`，`store.rs:runtime_with_profiles` 的自定义配置合并顺序，`ui/app.slint` 进阶配置标签与常规页“内核”入口。
- 网络页：`lib/views/config/network.dart`（SystemProxySection、BypassDomainItem、NetworkOptionsSection、TunStackItem、InterfaceNameModeItem / InterfaceNameItem、TunSection 的 BypassPrivateRouteItem、outboundItems）、`models/config.dart:NetworkProps / defaultBypassDomain`、`models/clash_config.dart:privateRouteAddress / Tun / TunExt.coreJson` 与 keep-alive 默认值、`common/task.dart` 的 TUN / interface-name / keep-alive 段、`plugins/proxy/lib/src/windows_proxy.dart:windowsBypassList` 与 `windows/proxy_plugin.cpp` 的 PROXY_BYPASS → `src/network.rs`、`store.rs:runtime_with_profiles`、`platform.rs` 的 ProxyOverride、worker `network` / `save_network`、`tools.rs` 备份字段、`ui/app.slint` 网络标签。
- 主题：`lib/views/theme.dart`（_PureBlackItem、_FontFamilyItem、_TextScaleFactorItem）、`lib/views/font_family.dart`、`lib/common/system_fonts.dart`（_directWriteFamilies、sortFontFamilies）、`models/config.dart:ThemeProps / TextScale`、`common/constant.dart:minTextScale / maxTextScale` → `src/appearance.rs`、`platform.rs:system_font_families / system_text_scale`、`ui/appearance.slint`（全部固定字号乘以文本缩放）、`ui/app.slint` 主题页与字体选择器。
- 图标集与图标选择器：`lib/models/common.dart:IconSet / IconSetIcon / parseIconSet / matchIconNames / rankIconMatches`、`lib/providers/actions/icon_sets.dart`、`lib/database/icons.dart`（IconRecordsDao、IconSetsDao）、`lib/views/config/icon_sets.dart`、`lib/views/profiles/custom/icon.dart`、`lib/providers/actions/resources.dart:autoUpdate / updateIconSet`、`views/profiles/custom/groups.dart:_showIconPicker` → `src/icon_sets.rs`（解析、匹配、存储、下载任务、合并）、`src/icon_picker.rs`（选择器 / 预览布局）、`ui/icons.slint`（`IconPicker` 全局）、`ui/configuration.slint`（IconPickerPanel、图标集标签）、worker `icon-set-*` / `icon-record-delete`、`group_form` 图标行。
- 策略组图标：`lib/widgets/icon.dart`（CommonTargetIcon、_decodeIcon、_iconDecodeExtent、ImageCacheWidget）、`lib/common/string.dart:isSvg / getBase64`、`views/proxies/list.dart:_GroupIcon`、`views/dashboard/widgets/proxy_groups.dart` → `src/group_icons.rs`（Fetcher、decode、install）、`GroupIcons` 全局、`proxies::Group.icon`、`SummaryGroup.icon`。

## v0.9.4 跟进（be84736 → 89791d7，125 个提交）

只列与桌面端已迁移功能相关的提交；纯移动端、CI、文档、打包提交不列。

| 提交 | 内容 | 状态 |
| --- | --- | --- |
| 044f5b5 | 查找进程默认 strict，开关改为“始终查找进程”，已保存的 off 读作 strict | 已跟进：常规页改为开关；运行配置总写入 `find-process-mode`（`tools::apply_app_settings`） |
| 1b2ea11 | 地理数据自动更新默认开启 | 已跟进：未设置时视为开启、间隔 24 小时，写入运行配置；资源页加入“自动更新 / 自动更新间隔（小时）”；脚本与图标集的定时更新沿用同一设置 |
| ea458b5 | Windows 新配置把 `<local>` 列为普通默认排除项，列表按原样写入 | 已跟进：`network::default_bypass_domain`，`windows_bypass` 不再自动追加 `<local>` |
| 609dfc3 | 不保留 0 混合端口 | 已跟进：读取设置时 0 端口视为未设置，启动时重新选空闲端口并保存 |
| e1669a6 | 选中的覆写键按原样写入（含空值） | 已一致：覆写表单本来就按原样写入，无需改动 |
| ca2693a | DNS 覆写增加 respect-rules、use-hosts、use-system-hosts、cache-algorithm | 已跟进：APP_DNS 增至 15 项 |
| 79a6f91 | 配置的脚本与附加规则同时生效（脚本先运行，附加规则排在前面；schema 24 迁移） | 已跟进：扩展页以“扩展脚本”下拉（无 / 各脚本）取代标准 / 脚本模式；`configuration::script` / `rules` 不再按模式跳过；`Extension::merge_modes` + `migrate_extend_modes` 在启动时对旧配置做一次 schema 24 迁移（`merged` 标记），备份恢复按备份自身的全局规则映射；`mode` 仍按是否选了脚本写入，便于降级；删除脚本时从所有配置移除 |
| c8b34f2 | 附加规则可指向命名的自定义出口 | 已跟进：`Rule.custom_exit`、`Extension.exit_targets`、`configuration::resolve_exit` / `ExitContext`；规则表单分流策略 + 出口名称字段；扩展页出口列表与选择弹窗（脚本失败时显示原因，名称取配置文件）；v25 迁移在启动与备份恢复时执行。未迁移：MITM 模块声明的出口（本项目 MITM 模块无出口声明） |
| e409406 / ab9c4c8 / ee2a4c1 / e6fc915 / a2e77cc / ae6eece / 053ab26 | 扩展页行、入口与标题调整 | 已跟进：配置扩展页改为原版单页滚动结构：“脚本”分组（扩展脚本下拉、前往配置脚本行）、“附加规则”标题下常驻说明“在脚本之后插入，排在配置规则前面”与快捷操作 / 添加按钮、规则列表、“控制全局附加规则 n/m”行、“出口”分组；全局规则开关页带搜索与“前往配置附加规则”行，进入全局规则编辑；脚本页单独打开。新附加规则与快捷操作按 RuleListMixin.put / putAll 插在最前。适配：子页面在同一弹窗内以“‹ 返回”切换（原版为嵌套页面）；附加规则的多选删除未迁移（后续：2026-12-04 已迁移，见“规则多选删除”） |
| 51d5c72 | 按配置设置 / 清除单个组的选择 | 不适用：v0.9.4 中 `ProfilesAction.setSelection` 无调用方，无可见行为 |
| 7633c3c | 系统代理改由 rust_api 写入，新增 PAC 模式 | 已跟进：`src/system_proxy/` 直接复用上游 proxy 模块源码（mod / pac / windows / wininet，改动见其 UPSTREAM.md），开关、退出、断开、内核停止均走上游 start / stop；关闭时按原版设为直连。旧版 proxy-backup.json 只在启动时恢复一次。未带入：Linux / macOS 写入、`--clear-stale-proxy` 命令行入口（本项目无安装器）。以下为此前的部分实现记录，已被取代：PAC 模式已跟进（`src/system_proxy.rs` 移植 proxy/pac.rs 的回环服务与 `%mixed-port%` 替换、`Network.pac_mode / pac_script`、网络页开关与脚本编辑；`platform.rs` 在 PAC 模式写 AutoConfigURL 并关闭手动代理，手动模式暂时移除原 AutoConfigURL，退出时一并恢复）。未复用：rust_api 的 WinINet 按连接写入（含拨号 / VPN 连接）、WM_ENDSESSION 清理与 --clear-stale-proxy；本项目仍写注册表并以备份记录恢复，仅 Windows |
| 7bbf663 | 只提供内核支持的选项（Go 内核报告全部支持） | 无可见差异：本项目只用 Go 事件内核，上游对其报告全部支持 |
| e57e5ac | mihomo 升到 v1.19.34，编辑器补全 Snell v6 / mode、多用户 shadowsocks 监听、mieru tcp-idle-timeout | 内核已随源码构建升到 v1.19.34；补全部分不适用（只改上游 YAML 编辑器的补全表 clash_schema.dart，本项目未迁移该编辑器；上游节点表单未改） |
| 7dcc471 | 托盘改由 rust_api 显示 | 已跟进：`src/tray/` 复用上游 tray/windows.rs（勾选标记、深色菜单、资源管理器重启与睡眠唤醒后重新添加、失败重试、`&` 原样显示、快捷键列），菜单 / 状态图标按 `lib/common/tray.dart` Windows 部分移植（`tray/menu.rs`），替换 Slint 自带托盘（其 Windows 实现不画勾选、用 message-only 窗口收不到 TaskbarCreated）。见 src/tray/UPSTREAM.md |
| c593a29 / 45df624 | 自启动、字体列表改由 rust_api | 已跟进：`src/launch/`（entries.rs、windows.rs 为上游源码，最后改动 7f50d30）与 `src/fonts/`（windows.rs 为上游源码，mod.rs 去掉其它平台）直接复用。自启动启动项名仍为 FlClashRS（不与原版 FlClash 冲突），按上游写入不带引号的路径并处理任务管理器的 StartupApproved；开关显示以注册表为准，旧版写入的带引号路径或程序移动后的路径在启动时改写且不改动任务管理器的选择。URL 协议与 HKLM 读取未使用 |
| c620dc9 | 窗口、显示器、链接改由 rust_api | 不复用：上游代码接管 Flutter 主窗口的消息循环，本项目窗口由 winit 管理；单实例已有自己的实现；`flclash://` 链接导入见下文 `src/app_links.rs` |
| 95842ba | 桌面内核生命周期重构 | 不适用：在 Dart 层，本项目由 worker 管理 |
| a89b339 / c6d1b4d / 83747cc | 仪表盘实时状态按钮与卡片 | 部分：顶栏按钮按内核阶段显示（已停止红色感叹号、启动中转圈、运行中绿色勾），点击打开带遮罩的核心卡片（应用—核心连线、已停止“重启核心”、运行中“强制重启”就地确认、启动中至少显示 600 ms）；worker `restart-core` 与快照 `core_starting`。只有核心一种状态，所以没有多卡片叠放、切换动画和计数；更新下载 / 就绪卡片缺更新检查，模块同意卡片对应原版 MITM 模块（本项目另有实现）未迁移。（后续：MITM 模块待同意卡片与两卡叠放已迁移；已有更新检查，但按用户 2026-12-05 决定只提示不下载，下载卡片不迁移。）适配：外部内核运行时不提供强制重启并在说明中注明；已停止卡片在控制器有应答时改为连接 |
| aacc062 | 服务状态 / 策略组卡片标题图标 | 已跟进（12-12 重做的卡片；连接表格与策略组标题仍无图标） |
| 408aaa9 | 探测卡片不因路由切换报失败（Go 内核 epoch、确认重试） | 部分：内核侧随事件内核更新到 v0.9.4 带入；界面侧 12-12 起由 `routed_probe.rs` 跟进（路由 epoch、`routeChanged` 事件、失败后确认重试） |
| 47824d4 | HTTPUpgrade 节点分享为 type=httpupgrade | 已跟进：分享链接由事件内核 `shareLink.encode` 生成，`core/FlClashCore.exe` 现由 `scripts/build-core.ps1` 从 v0.9.4 源码（含 Clash.Meta 5b453f8，mihomo v1.19.34）构建，见 core/EVENT-CORE-NOTICE.md；event_core 测试断言 type=httpupgrade 往返 |
| 49becb3 | 请求页分组默认打开最新组 | 已一致：最近请求倒序后按首次出现分组，列表从顶部（最新组）打开 |
| 96b405f | gRPC 帧解压超过上限时注明按压缩数据显示 | 已跟进：`mitm/protobuf.rs` 区分“不是 gzip”与“解压超过 8 MB”，后者在十六进制前加“解压后超过 8 MB，显示压缩数据” |
| 7801976 / 57b9b6c | Linux 证书部分安装失败后刷新信任、NSS 信任标志 | 不适用：仅 Linux |
| 036f462 | 模块文件删除排队执行 | 不适用：本项目模块文件操作都在单个 worker 线程上顺序执行 |
| 3d05b37 | 抓包列表 / 正文读取失败时的标题文案 | 不适用：上游从内核读取抓包，本项目 MITM 在进程内运行，读取失败沿用错误横幅 |
| 5766b05（网络部分）/ 7140e37 / a0eda19 / f29013b / 2d31f10 / 0a55a31 | 模块网络改动与同意模型 | 已跟进（用户选择先迁移网络能力）：`src/mitm/network.rs` 移植 mitm_network.dart；模块读取 [General]（DNS / 加密 DNS / skip-proxy / TUN 路由 / always-real-ip / force-http-engine-hosts）、[Host]、Stash dns:、[MITM] skip-server-cert-verify 与 client-source-address；启用模块的 hosts 与 DNS 改动写入运行配置（盖过配置与覆写），skip-proxy 进入系统代理排除列表，自有 MITM 代理按模块跳过证书校验、只为指定客户端解密；TUN 路由改动只用于询问（上游只用于 Android VPN）。同意模型：asks_consent、三态 accepted、按当前文件判断、读不到也询问、只有“取消”算拒绝、更新只关闭从未同意的模块（已同意的照常更新，取代原来“脚本代码变化即关闭”）、后台更新不弹窗而在仪表盘显示“模块已关闭”卡片（查看 → 打开模块页逐个询问）。适配：旧数据迁移时，已开启但含此前被忽略的网络 / 跳过校验 / 客户端设置的模块改为关闭待同意；同意时若脚本解析结果已变化仍会重新询问；“查看”跳转到 MITM 模块页询问（上游在卡片上方询问）。模块规则（11-24 追加）：非内置策略成为出口（扩展页出口列表注明“来自模块”，按配置的出口映射 / 同名组或节点 / 最后 MATCH 解析），RULE-SET / DOMAIN-SET 支持 URL、Surge 内置 LAN / SYSTEM、[Ruleset 名称] 段、附件文件与 Loon [Remote Rule]，生成 `mitm-` 前缀的规则集合写入运行配置；FINAL / MATCH 与设备类规则按原版跳过。使用条件（11-24 追加）：`src/mitm/requirement.rs` 移植 mitm_requirement.dart 的表达式（CORE_VERSION 6010000、SYSTEM 为空、LANGUAGE 取系统区域），行首 `#!REQUIREMENT`、行尾 `#!REQUIREMENT` / `//!MACOS-ONLY` 等不满足的行以“这一行的使用条件在本设备上不满足”跳过，模块级 `#!requirement` 不满足时在关于区提示。USER-AGENT 规则（11-24 追加）：_userAgentHead，`USER-AGENT,通配,REJECT 类` 转为 `^https?:// "\r\nUser-Agent: …\r\n" url-and-header 动作`，与 URL-REGEX 一起计入 requestRules，非拒绝策略以“只能用 REJECT 类策略”跳过；Quantumult X 的 user-agent / geoip / ip-asn 过滤按 _qxFilterTypes 读取，final 以兜底规则跳过。模块详情“规则”分组按原版：列表名（主机名 / Header 重写 / Body 重写…）、只列有内容的列表、加入客户端地址与不校验证书的主机、分流规则、忽略的行，页脚“分流规则排在配置自身的规则之前。”及请求规则说明；网络设置加原版页脚。规则类型（11-25 追加）：_translateRule / _ruleTypes 增加 GEOIP、IP-ASN（须为数字）、GEOSITE、DOMAIN-REGEX、NETWORK（TCP / UDP）、PROCESS-PATH，PROTOCOL,TCP|UDP 在顶层也转为 NETWORK（QUIC 仍只在逻辑规则内），端口支持 `>=8000` 等比较写法（_portRange），no-resolve 也保留给 GEOIP / IP-ASN。客户端地址一行按原版在数量下注明 mitmClientSourceTunTip（11-25 追加）。Loon 重写（11-24 追加）：`src/mitm/module/loon.rs` 移植 loon_rewrite.dart，`request|response if 条件 then 动作` 按原版转成 URL / 头 / 正文重写、本地映射、请求体替换与脚本（url、方法、状态、请求 / 响应头条件以 request-head / response-head 前瞻表达，url-and-header 拒绝与重定向，批量参数，`with` 选项）；无法表达的条件以“不支持条件重写”跳过；旧式 Loon 行补 header-add 成对拆分、reject-video、mock-request-body、`*-body-json-jq` 与 JSON 增删改（转为 jq）；`cron` / `network-changed` / `generic then script(...)` 触发脚本；Surge [Body Rewrite] 与 Stash 的 jq / JSON 编辑不再跳过（Stash 编辑保留 null / false）；新增“请求体替换”列表（request-body-mock）；argument-json 按名称顺序输出。Quantumult X 重写（11-25 追加）：_readQxRewrite 的 `模式 头部 url-and-header 类型` 以 request-head 表达头部条件，拒绝 / 302 / 307、正文、原始头（header-text-replace）、jsonjq（http-request-jq / http-response-jq）、echo-response 与脚本均按原版输出；原先的“不支持 jq 重写”“不支持原始头重写”原因随之删除（原版无此类原因）。重写执行（11-25 追加，经用户确认的自有实现）：原版在未公开的内核中执行，本程序 `src/mitm/rewrite.rs` 按 Surge 语义执行启用模块的 URL / 头部 / 正文重写、本地映射与请求体替换，命中写入交换记录的 actions 与原始 URL；http-request / http-response 脚本由 `src/mitm/script.rs` 按 Surge 脚本 API 执行（11-25 追加）；cron / event / generic 脚本由 `src/mitm/tasks.rs` 调度（自有实现，对应私有内核的 mitm.runScript），mitmRunScriptItem / MitmTaskRunning / _runOutput 已迁移到模块详情的脚本行（11-25）。Stash 覆写的规则集合（11-24 追加）：_readStashRuleProviders，http / inline 提供者去掉 path、展开参数后以 `mitm-` + SHA-1 命名成为模块规则集合，`RULE-SET` 按原名引用；file 类型以“相对数据”跳过。自定义配置页的模块出口（11-24 追加）：custom.dart `ExitsSection(modulesOnly: true)`，自定义配置编辑页底部列出启用模块的出口，可映射到目标，运行配置同样按出口映射解析。网络改动标注（11-24 追加）：模块详情页“网络设置”逐项列出改动，后面启用的模块替换时注明“已被模块 X 覆盖”，否则盖过用户设置时注明“会盖过你的设置”（同意弹窗同样注明）；进阶配置 DNS / 虚拟网卡页与自定义配置的同名页按 notesOf 列出被模块替换的已添加项，网络页排除域名注明替换它的模块。适配：用户设置取应用覆写（`dns`、`tun`、顶层 `hosts`），已写入的键视为原版已添加的覆写项；本程序没有原版通用页的 Hosts 编辑器，因此没有 Hosts 列表内的标注；提示位于页面说明下方而非分组页脚 |
| 396f2b5 / 8298573 / 65de33a / 26747be | 内核断开 / 停止原因显示、无配置时开启混合端口 | 8298573 已跟进：worker `core_stop_reason`（连接丢失、自有内核退出、启动 / 重启 / 连接失败时记录，手动断开清除），已停止卡片显示“应用与核心的连接已断开：原因”。396f2b5 / 65de33a 已一致：断开结束本次运行并以错误横幅说明原因。26747be 不适用：桌面端无配置时启动会先初始化配置 |

## v0.9.5 跟进（89791d7 → deba70d，29 个提交，2026-11-29 记录）

本地参考 `.dev/flclash-reference` 已切到 deba70d。

| 提交 | 内容 | 状态 |
| --- | --- | --- |
| 9b01010 / da96bd0 | 规则类型按规则名（DOMAIN-KEYWORD）显示、选择与搜索 | 已一致：本项目规则行、表单与搜索一直使用配置写法的规则名 |
| 8736f48 / 243c76c / 9c931f7 / 76e0ac4 / 3a1c050 | 请求页改为一条打开 / 关闭连接共存的列表（ConnectionLog，保留最近 2,000 条已关闭、失败拨号及原因）、状态段（全部 / 活动 / 失败）与条件筛选、DNS / HTTP 分段、详情时间线 | **迁移中**（用户 11-29 确认按新版重做）：第 1 步 `src/connection_log.rs` 移植 connection_log.dart（打开 / 关闭共存、最近 2,000 条已关闭、失败拨号与原因、按开始时间放置迟到记录、快照 1 秒宽限关闭、内核断开全部关闭），worker 由 request / requestTraffic（closed）事件与 /connections 快照驱动；事件内核改由 deba70d 构建（含 dial_failure / dns_link / rule_index）。第 2 步 `src/connection_filter.rs` 移植 connection_query.dart / connection_filters.dart（状态全部 / 活动 / 失败与计数、host / app / exit / rule / net / ip 条件及 `-` 排除、`=` 等于、引号值、同字段放宽 / 跨字段收窄、应用 / 出口 / 规则 / 协议分面计数与“仅此项”、搜索字段、失败重复合并键）。第 3 步（11-30）页面换成连接分段：`ui/connections.slint`、`src/connections_ui.rs`（状态菜单、条件块与对话框、按分钟分组的行、行菜单、详情卡片 / 弹层），旧表格及其预览移除，仪表盘按“活动 / 全部”打开；第 4 步（11-30）详情时间线 / 信息标签：`src/connection_detail.rs` 移植 trackerTimelineEvents、TrackerPathSection、TrackerTrafficSummary 与 _buildAddress，worker 随日志快照附带关联 DNS 查询（history 记录查询 id）和链路各跳的类型 / 延迟；第 5 步（11-30）DNS 分段按 dns_queries.dart / dns_query_detail.dart 重做（`src/dns_ui.rs`，与连接分段共用框架，查询解析通用化为 parse_fields）；第 6 步（11-30）HTTP 分段按 http_requests.dart 迁移（`src/http_ui.rs`，页面 24；交换摘要新增 action-kinds），点击打开既有 MITM 详情侧栏；随后补齐页面菜单抓包段、本地应答标记与状态码着色、条件对话框取值建议与计数、悬停暂缓新行；应用图标复用 rust_api app_icon（888a1df，见 `src/app_icon/UPSTREAM.md`），规则序号按 _standingRuleIndex 核对 |
| 2d1126f / 617223a / 8682368 / bfa6a03 | 状态菜单带计数、记录单行标签、状态为空时的专用空态、仪表盘实时连接打开“活动” | 已跟进连接分段部分（11-30）：状态菜单计数、状态专用空态（暂无活动连接 / 暂无失败的连接，搜索或条件时为“没有匹配的结果”）、仪表盘实时连接打开“活动”、单行标签；DNS / HTTP 分段的对应改动待做 |
| 94288d7 | 策略组展开动画（iOS outline 弹簧） | 部分（11-30）：“列表”风格的展开按钮按原版收起时指向标题（旋转 90°）、展开时向下，并以 250ms 缓动转动；行整体滑出的弹簧动画未迁移（本项目列表按需绘制，整块位移需改为逐帧布局） |
| 1951468 / 0105a4f | 关于页更新行图标与行高、测速图标 | 不适用于更新行（本项目无更新检查）；测速图标已跟进（11-30）：`ui/icons/bolt.svg` 按新 AppGlyphs.bolt 顶点重画（平顶、圆角），卡片中按 footnote 行高 16px 显示 |
| 0981835 | 屏幕休眠 / 锁屏时视为窗口不可见 | 不适用：上游仅实现 macOS / Linux |
| 73a0182 / 7f5972c | macOS 应用内更新 | 不适用 |
| 其余 perf / test / docs 提交 | Flutter 渲染与测试 | 不适用：框架相关 |


## 主题色彩（2026-11-30）

来源：上游子模块 `plugins/prism_ui`（chen08209/prism_ui，v0.9.5 固定于 `cae9a43`，GPL-3；其 `lib/hct` 源自 Google material_color_utilities，Apache-2.0），本地只读副本在 `.dev/prism-ui-reference`。

- `lib/hct/{color_math,viewing_conditions,hct,hct_solver,tonal_palette}.dart` → `src/theme_color.rs`（逐函数移植，含 255 个临界平面表）；`dynamic_scheme.dart` 只取 content / tonalSpot / monochrome 的主色调色板，`dynamic_color.dart` / `material_dynamic_colors.dart` 只取 primary、onPrimary、primaryContainer 的色调规则（ToneDeltaPair、对比度）。content 的第三色（温度类比色）与中性色未移植，因为本程序表面颜色不随主题变化。
- `lib/color.dart:seededColorScheme`、`_accent` → `theme_color::seeded`：鲜明 / 氛围在色调 35–60（深色 +3，50–75）内直接用种子色，onPrimary 白或色调 10；primaryContainer 取色度 ≤48 的 90 / 30 色调。
- FlClash `lib/views/theme.dart:_PrimaryColorItem / _ColorSwatches / _ColorSwatch / _AddColorButton / _ResetButton`、`models/config.dart:ThemeProps / _readColorStyle`、`common/constant.dart:defaultPrimaryColor(s)`、`common/migration.dart:_resetThemeColors` → `src/appearance.rs`（primary-color / -add / -edit / -delete、color-style、colors-reset）与 `ui/app.slint` 主题页“主题色彩”节。
- `plugins/dynamic_color/windows/dynamic_color_plugin.cpp:getAccentColor` → `platform::system_accent_color`（AccentColorMenu，其次 DWM ColorizationColor；未调用未公开的 DwmGetColorizationParameters），与 bootstrap.dart 一样启动时读取一次。
- `lib/widgets/palette.dart`（_ColorGrid、_Spectrum、_HsvSliders、_GradientSlider、HexColorField）→ `theme_color::{palette_grid, hsv_of, from_hsv, hsl_of, from_hsl, spectrum_color}` 与 `ui/app.slint` 的 ThemeSlider / 自定义颜色对话框；HSV / HSL 换算按 Flutter HSVColor / HSLColor。Slint 软件渲染下渐变不带圆角，滑块两端以纯色圆帽补齐；网格与光谱的 8px 圆角同理未显示。
- `theme_preview.dart` 与表面配色后来已迁移，见“主题预览（2026-12-12）”与“主题表面色（2026-12-03）”。

## 请求页 HTTP 分段“应用”字段（2026-11-30）

`lib/models/core.dart:MitmApp`、`lib/models/connection_query.dart:HttpField.app`、`lib/features/connection/http_requests.dart`（searchFields、suggestedValuesOf）→ `src/mitm.rs:MitmApp`、`src/mitm/owner.rs`、`src/http_ui.rs:Field::App`。原版由私有内核填写；本程序的 MITM 代理直接接受浏览器的回环连接，按客户端套接字在 `GetExtendedTcpTable(TCP_TABLE_OWNER_PID_CONNECTIONS)` 中找到所属进程，再以 `QueryFullProcessImageNameW` 取路径，仅在抓包开启时查询。非回环客户端（局域网设备）没有应用。HttpField.kind 仍未迁移。（2026-12-24 起自写代理已删除，由 Concord 内核提供，见“MITM 改用 Concord”。）

## 常规页（2026-11-30）

`lib/views/config/general.dart`（GeneralView 的六个 generateSection、UaItem、DelayTestTimeoutItem）、`lib/views/config/user_agents.dart`、`lib/state.dart:ua`、`lib/common/package.dart:ua`、`lib/common/request.dart:_clashDio`、`lib/common/http.dart:allowBadCertificate`、`lib/common/task.dart`（global-ua）、`lib/views/logs.dart:_buildMenuItems` → `ui/app.slint`（page 9、page 25、日志页菜单）、`src/http_prefs.rs`、`src/store.rs`。适配：原版 globalState.ua 为全局读取，这里由设置加载 / 保存时安装到 `http_prefs`，各下载客户端读取；拖动排序以上移 / 下移代替；ListItem.options 为窗口居中的选项弹层。入站的外部控制器尚未迁移：本程序的控制器与代理端口由自身管理，需要另行设计适配后再接入。

内核分区（同日）：`general.dart:HostsItem`、`features/form/map_edit_view.dart`、`features/form/quick_edit.dart:showMapQuickEdit`、`common/input_entries.dart:parseMapInput`、`common/string.dart:splitByMultipleSeparators`、`common/task.dart`（hosts、appendSystemDns）→ `src/hosts_ui.rs`、`src/store.rs`、`src/worker.rs:save_runtime_settings`。适配：长按多选改为右键，拖动排序改为上移 / 下移；hosts 存于本程序设置（原版 patchClashConfig）。

入站认证（同日）：`general.dart:AuthenticationItem / AuthenticationAccountItem / AuthenticationPasswordItem`、`models/config.dart:AuthenticationProps`、`common/string.dart:generateRandomSecret`、`common/task.dart:inboundConfigOf`、`common/http.dart:findProxyForReader` → `src/network.rs:Authentication`、`src/credentials.rs:random_text`、`src/mitm/proxy.rs:connect_target`、`src/worker.rs:proxy_credentials`。适配：MITM 代理是本程序自有的，向内核发 CONNECT 时带 Basic 凭据；Windows 系统代理不能携带凭据，与原版相同，浏览器会自行询问。（2026-12-24 起自写代理已删除，由 Concord 内核提供，见“MITM 改用 Concord”。）

入站端口（同日）：`general.dart:PortItem`、`general/port_form.dart`（validatePort、_handleReset）、`common/task.dart:inboundConfigOf` → `src/ports.rs`、`src/store.rs`（inbound_ports）、`src/worker.rs`（ports / ports-reset）。适配见 FUNCTIONAL_PARITY 常规行：混合端口映射到托管端口，额外检查控制器端口与占用。

按需运行：`lib/views/config/on_demand.dart`、`lib/manager/connectivity_manager.dart`、`lib/providers/on_demand.dart:LocationPermissions`、`lib/providers/state/system.dart:suspend`、`lib/providers/actions/setup.dart:syncSuspend`、`lib/common/tray.dart`、`lib/views/dashboard/widgets/current_outbound.dart`、`plugins/rust_api/rust/src/wifi/windows.rs`、`src/network/windows.rs`、`src/network/mod.rs` → `src/on_demand.rs`、`src/on_demand_ui.rs`、`src/worker.rs`（refresh_on_demand、sync_suspend、tick_on_demand）、`src/tray/menu.rs`。适配：网络变化经命令通道唤醒工作线程；挂起以撤系统代理、关虚拟网卡、入站端口置 0 代替私有内核的 setCoreRunning(false)，内核重载或启动后若端口被重新打开会再次挂起；新增直接依赖 windows 0.62（Devices_WiFi、AppCapabilityAccess），与 slint 已锁定的版本相同。

## 请求页样式切换（2026-12-02，用户授权的额外样式）

非原版功能。连接分段默认保持 v0.9.5 列表；切换为“表格”时恢复 v0.9.4 的 `requests.dart` / `record_table.dart` 视图（`src/request_ui.rs`、`src/request_view.rs`，偏好 `request_view.style`）。跟进上游请求页改动时，两种样式分别比对：列表对应 v0.9.5 及以后，表格冻结在 v0.9.4 语义。

## 主题表面色（2026-12-03）

prism_ui `lib/color.dart:seededColorScheme`（neutral 角色、_surfaceChroma / _paperChroma、tinted 的 _tintDivisor / _maxTintChroma、深色 15 / 21 / 27 色调）、`ColorSchemeExtension.toPureBlack`、`lib/surface.dart:SurfaceLevel` → `src/theme_color.rs:surfaces`，经 `ui/appearance.slint` 的 page / card / side / border / text / muted 驱动 Theme 与各页 Colors。DynamicScheme 中性色板：content 为种子色度 / 8（变体 +4），tonalSpot 为 6 / 8，monochrome 为 0。

## 虚拟网卡助手服务（2026-12-03）

- `services/helper/src/service/hub.rs` → `helper/hub.rs`：`/ping`、`/start`、`/stop`、`/logs`，协议 8，状态码与错误码相同（invalidRequest、coreSha256Mismatch、coreVerificationFailed、processLaunchFailed、coreStopFailed、sessionMismatch / notRunning），Origin / Host 拒绝、4096 字节请求体上限、核验后保持内核文件句柄、作业对象随助手结束内核。warp 换成 std 上的 HTTP/1.1 小读写器（离线构建缓存没有 warp / windows-service / sha2），摘要用 ring。
- `owner.rs`、`peer.rs`、`windows.rs` → `helper/owner.rs`、`helper/service.rs`：所有者 SID、TCP 表定位客户端进程、易失注册表发布端口、失败自动重启，均在 windows-sys 上实现。
- `lib/core/desktop/helper_client.dart`、`launcher.dart`、`process_probe.dart`，`lib/common/system.dart` registerHelperService / Windows.runas，`setup.dart` requestAdmin → `src/helper_client.rs`、`src/event_core.rs:CoreChild`、`src/worker.rs` 的 `tun` / `start`。
- 适配：服务名 `FlClashRSHelperService`、管道前缀 `\\.\pipe\FlClashRS-`；安装把助手与内核复制到 `%ProgramFiles%\FlClash-RS\Helper` 并以服务参数 `--core-sha256` 登记摘要（原版 CORE_SHA256 编译时写入）；ping 比对的助手路径为该安装路径；额外 `serve` 控制台模式供测试；连接套接字设为不可继承（std 套接字会被内核继承，导致客户端等不到响应结束）。跟进上游时比对上述文件的协议字段与错误码。

## UWP 回环解锁（2026-12-03）

`lib/views/config/network.dart:LoopbackItem`（SystemProxySection 的 Windows 行）、`windows/CMakeLists.txt` 安装 `EnableLoopback.exe` → `ui/app.slint` 网络页“系统”卡片末行、`src/worker.rs` 的 `loopback`、`src/platform.rs:open_elevated`（runas，显示窗口且不等待）；`scripts/build.ps1` 从本地参考的 `windows/EnableLoopback.exe` 复制到发布目录。

## 程序图标（2026-12-03）

`windows/runner/resources/app_icon.ico`（Runner.rc 的 IDI_APP_ICON 101）→ `ui/icons/app_icon.ico`，由根目录 `build.rs` 写成 .res 并链接进 flclash-rs.exe（GNU 工具链经 windres 转成 COFF 对象）；`assets/images/icon.png` → `ui/icons/app_icon.png`，作为 AppWindow 的窗口 / 任务栏图标。上游更换图标时替换这两个文件。

## 自定义配置多选删除与复制策略组（2026-12-04）

`lib/views/profiles/custom/groups.dart`（`_selected`、`_handleDelete`、`_handleDuplicate`、`_buildActions`）、`custom_proxies.dart`（`_handleDelete`、`_deleteMessage`）、`providers/actions/profiles.dart:groupsInUse / proxyUsers`、`providers/state/custom.dart:copiedProxyName / reservedProxyNames` → `ui/configuration.slint`（`CustomPick`、选择栏、行勾选）、`src/configuration_ui.rs`（选择集合）、`src/config_dependencies.rs:delete_message`（多项）、`src/custom_profiles.rs:delete_all / duplicate_group`、`src/worker.rs` 的 `custom-delete(-preview)` / `custom-duplicate`。文案取 `intl_zh.arb` 的 deleteMultipTip / deleteTip / confirmDeleteProxyGroup / proxyGroupInUse / providerInUse。

## 规则多选删除（2026-12-04）

`lib/views/config/rules.dart`、`lib/views/profiles/extend/added_rules.dart`（`_handleSelected`、`_handleSelectAll`、`_handleDelete`、选择时的 ListHeader / selectionActions）→ `ui/configuration.slint`（`rule-picks` / `rule-pick-scope`，复用 `CustomPick`）、`src/configuration.rs` 的 `rule-delete`（逗号分隔的多个规则 ID）。文案取 deleteMultipTip(rule)。全局规则编辑页的搜索（`_visibleRules`、`Rule.searchFields`、`common/search.dart:SearchQuery`）→ `rules-query` 与 `configuration_ui.rs:rule_matches / visible_rule_ids`。

## 自定义规则与节点的搜索（2026-12-04）

`lib/features/form/list_editor_page.dart`（`_visibleItems`、`_liveSelection`、`_handleSelectAll`、`_handleDelete`）、`views/profiles/custom/rules.dart`、`custom_proxies.dart` 的搜索、`models/clash_config.dart` 中 `CustomProxy.searchFields` / `Rule.searchFields` → `custom_profiles.rs:view` 的 `search` 字段、`configuration_ui.rs:visible_row_keys`、`ui/configuration.slint` 的 `custom-query`。

## 拨号代理（2026-12-05）

`lib/views/profiles/custom/dialers.dart`（CustomProxyDialersView、_ProxyDialerItem、_handleSelect 的 SelectionSheet）、`lib/views/profiles/custom/custom.dart`（_dialerCount、“更多”入口）、`lib/providers/state/custom.dart`（_DialerGraph.loopsOf、_takesInEveryProxy、proxyDialerIssues、appProxiesPayload）、`models/clash_config.dart:CustomProfileData.namedProxies / isRuleTarget`、`arb/intl_zh.arb` 的 dialerProxy / customIssueMissingDialer / customIssueDialerLoop → `src/proxy_dialers.rs`（图与问题、选项打包）、worker `custom-dialer` 与“dialers”分类、`store.rs` 运行配置的 `drop_loops`、`ui/configuration.slint`（`DialerOptions`、`dialer-popup`）。原版 _DialLoops 的位集批量计算换成逐项可达性搜索，结果相同；跟进时比较 loopsOf 的规则（自身拨号不算回路、include-all 组收进本节点）。

## 外部控制器（2026-12-05）

`lib/views/config/general.dart`（_inboundItems 的 externalController 开关、ExternalControllerSecretItem、externalControllerDesc 脚注）、`lib/models/clash_config.dart:PatchClashConfig.ensureControllerSecret`、`lib/enum/enum.dart:ExternalControllerStatus`、`lib/common/task.dart`（secret 为空时 external-controller 置空，tls / unix / pipe 一律置空）、`lib/common/string.dart:generateRandomSecret`、`lib/common/input_limits.dart:password` → `store.rs:Settings.external_controller`、worker `controller` 工具操作（`external_controller`）、`network.rs:EXTERNAL_CONTROLLER_PORT`、`ui/app.slint` 入站分区与 general-input 对话框。tls / unix / pipe 控制器早已在运行配置中移除。

## 原版备份读入（2026-12-05）

`lib/common/backup.dart`（readBackupArchive、BackupEntries、_readSchemaVersion）、`lib/providers/actions/backup.dart:applyRestore`、`lib/database/database.dart`（schemaVersion 26 与各表列名）、`lib/database/rules.dart`（停用规则）、`lib/models/clash_config.dart:Rule.rawValue`、`lib/database/profiles.dart`（overrides 及 *-override-keys）、`lib/models/clash_config.dart:ProxyGroupExt.definition`、`lib/common/path.dart`（profiles / scripts / providers/rules 的 md5 路径） → `src/upstream_backup.rs`（rusqlite 只读临时副本）、`src/tools.rs:restore_backup_with_notes / apply_backup`、worker `restore` / `dav-restore` 的提示文字。适配：转换为本程序的 Backup 后按恢复策略（见下方备份页）更新或替换，脚本 / 规则 / 规则集合 ID 带前缀保留；数据库版本只接受 26，更旧或更新的版本拒绝并提示。第二期：`lib/models/config.dart`（Config 各 Props 及 _readUserAgents / _readColorStyle / proxiesIconStyleSafeFromJson / proxyCardTypeSafeFromJson）、`lib/models/clash_config.dart:PatchClashConfig`（_withLegacyGeneralOverrideKeys / _withLegacyDnsOverrideKeys / _withLegacyTunOverride）、`lib/database/mitm_modules.dart`、`lib/common/backup.dart:BackupEntries.mitmModule / mitmResource`、`lib/providers/actions/mitm_modules.dart:recheckConsent` → `upstream_backup.rs:apply_config / mitm_modules`、`src/mitm/backup.rs:Saved::install`（按正文重判 asks_consent，读不到的远程模块视为需要确认）。适配：各节单独校验，无效时沿用当前值并提示；DNS 只写 normalProfileKeys；本机状态（语言、窗口、DAV、端口、出站模式、外部控制器、MITM 开关）不覆盖。导出（同日）：`lib/database/generated/database.g.dart`（v26 全部表、约束与索引）、`lib/common/indexing.dart`（order 键）、`providers/actions/backup.dart:_createArchive`、`common/backup.dart:writeBackupArchive / BackupEntries`、`lib/database/groups.dart:ProxyGroupsCompanionExt`（definition 为列外的全部键）、`textEnum<RuleAction>` → `src/upstream_export.rs`、worker `backup-upstream` / `dav-backup-upstream`、`ui/app.slint` 备份页开关。适配：各表 ID 重新编号；原版没有的本程序状态不导出并提示；上游更新 schema 时需同时更新 SCHEMA 与 upstream_backup.rs 的 SCHEMA_VERSION。读入时脚本 / 规则 / 规则集合 ID 分用 us / u / up 前缀，避免同号互相覆盖。

备份页（同日）：`lib/views/backup_and_restore.dart`（远程 / 本地 / 选项、_DavConnectionIndicator、RestoreOptionsDialog、WebDAVForm）、`lib/common/dav_client.dart`（DAVConnectionController、FlClash 目录、MKCOL / PUT / GET / OPTIONS）、`lib/models/config.dart:DAVProps / defaultDavFileName`、`lib/enum/enum.dart:RestoreOption / RestoreStrategy`、`lib/database/database.dart:restore`（isOverride 的 setAll / putAll）、`lib/common/path.dart:getBackupFileName` → `src/webdav.rs`、`src/store.rs:Settings.dav / restore_strategy`、`src/tools.rs:RestoreMode / apply_backup`、worker `dav-save` / `dav-delete` / `dav-file` / `dav-ping` / `restore-strategy`、`ui/app.slint` 第 10 页。适配：HTTP 客户端为 reqwest 手写 WebDAV 请求（Basic 后 Digest MD5）；“兼容”下 MITM 模块和共享节点沿用本程序的名称去重；“使用原版 FlClash 格式”为用户授权的额外开关。

## 检查更新（2026-12-05）

`lib/views/about.dart`（_AboutHero、更新与更多分节）、`lib/common/request.dart`（checkForUpdate、latestRelease、newestOfAllReleases、releaseTagsOfFeed）、`lib/common/release_version.dart`、`lib/common/app_update.dart:installedReleaseVersion`、`lib/common/package.dart:parseReleaseBody`、`lib/common/changelog.dart`（schema 2）、`lib/providers/actions/common.dart`（autoCheckUpdate、checkUpdateResultHandle）、`lib/models/config.dart`（autoCheckUpdate 默认 true、updateChannel） → `src/app_update.rs`、`src/store.rs:Settings.auto_check_update / update_channel`、worker `update-check` / `update-auto` / `update-channel` / `update-open` / `open-link`、`ui/app.slint` 第 13 页与 update-dialog、备份两种格式。适配：仓库为 git.eula.uk 的 scalp/flclash-rs（Gitea API `/api/v1/repos/.../releases`，每页 50 条），发布标签按原版格式（如 v0.34.0、v0.35.0-pre.1）；只提示并打开发布页，不下载、不校验校验和、不安装；RELEASE_TAG 编译环境变量可覆盖安装版本。

## 语言（2026-12-06，第一阶段）

`lib/views/tools.dart:_LocaleItem`、`lib/common/l10n_labels.dart:LocaleL10n`、`lib/common/app_localizations.dart:getLocaleForString`、`lib/l10n/l10n.dart:supportedLocales`、`arb/intl_*.arb`、`lib/models/config.dart:AppSettingProps.locale`、`lib/providers/actions/backup.dart:applyRestore`（writeConfig 整体替换 appSetting） → `src/i18n.rs`、`ui/i18n.slint`、`ui/translations/<lang>/LC_MESSAGES/flclash-ui.po`、`src/store.rs:Settings.locale`、worker `locale`、工具页“语言”项与 locale-popup、备份两种格式。适配：中文为源语言，Slint `@tr` 按中文原文查表（关闭默认翻译上下文），运行时才知道的文字（以中文作键的选项、Rust 设置的状态）经 `I18n.t` 走同一份 .po；`scripts/i18n-extract.py` 汇总 `@tr` 与 `scripts/i18n-runtime.txt`，保留已有译文，并以原版 arb 中文逐字相同的条目补入原版译文。跟进原版时：arb 新增或改动的中文若与界面一致，重跑脚本即可带入；`I18n.t` 的键须登记在 runtime 列表。

第二阶段（2026-12-06）：Rust 源码中的中文字面量（测试与预览除外，`scripts/i18n-ignore.txt` 排除数据性文本）一并收入目录，格式串的占位符统一为 `{}`。Rust 内部始终保存中文原文，翻译只在显示处进行：`I18n.t` 先查整句，再按 `{}` 模板匹配（值递归翻译，译文可用 `{0}` 调序），最后按换行、`: `、`；`、` · `、`，` 拆分逐段翻译；结果有界缓存。显示 Rust 文字的 Slint 绑定（错误、提示、表单标题、列表说明等）包上 `I18n.t`，名称、主机、日志与正文等数据不包。托盘菜单与文件对话框在 Rust 侧调用 `i18n::t`。

第三阶段（2026-12-06）：按 `lib/l10n/l10n.dart:supportedLocales` 加入 es / fr / ja / ko / ru，选项名取 `LocaleL10n.label` 对应的 arb 键（en、es、fr、ja、ko、ru、zhCN）。`i18n-extract.py` 对每种语言先用原版 arb 中文逐字匹配，再用本项目英文译文匹配原版 `intl_en.arb` 的值取同键译文（中文措辞与原版不同的条目），其余由本项目翻译。新增界面文字后须为全部六种语言补译，脚本会报告未译条数。

## 请求页浮动滚动条（2026-12-06）

`lib/features/connection/record_feed.dart:RecordFeedView`（FloatingScrollbar，hintBuilder 取 `timeAt(fraction)?.showFull`）、`lib/views/connection/requests.dart:_rows.atFraction`、`lib/common/datetime.dart:showFull` → `ui/connections.slint` 列表覆盖层复用 `ui/log-scrollbar.slint`，计时器（显示 1200ms、提示 500ms）放在 Slint `Timer` 中；`ConnRow.time` 由 `src/connections_ui.rs:full_time`、`src/dns_ui.rs`、`src/http_ui.rs` 填入（本地时间 `%Y-%m-%d %H:%M:%S`）。适配：原版按记录数组取比例位置，本程序的行模型含分钟标题行，标题行取该组第一条记录的时间。拖动或轨道翻页后按是否在顶部发送 follow / unfollow，与原生滚动一致。

## 配置文件暂存后统一确认（2026-12-06）

`lib/views/profiles/edit.dart`（`_handleSaveEdit`、`_editProfileFile`、`_handleConfirm`、`_handleBack`、PopGuard）→ `ui/app.slint`（`file-staged-id / text`、`profile-editor-confirm`、`submit-profile`、`confirm-profile`、`leave-profile`、`profile-file-staged / closed`）、`src/worker.rs`（`Command::StageProfileFile` 调 `check_profile_file`；`Command::SaveProfile` 带暂存文件时先 `save_profile_file` 再写设置，不再排队重新下载）、`src/main.rs`（重开编辑页显示暂存文本）。文案取原版 hasCacheChange / profileHasUpdate / fileIsUpdate。适配：编辑页是表单上方的弹窗，关闭后回到表单；表单改为不随外部点击关闭（对应 PopGuard）；上传仍在编辑页内替换草稿。

## 外部编辑器（2026-12-06，用户授权的新增功能）

代替移植 `lib/pages/editor.dart`（code_forge + re_highlight）。原版没有对应功能，跟进上游编辑器改动时无需同步，只需确认各 EditorPage 入口仍有对应编辑页：配置文件（profiles/edit.dart）、覆写（config/override.dart）、脚本（config/scripts.dart）、MITM 模块（mitm/module_editor.dart）。实现：`ui/external-edit.slint`（ExternalEdit 全局）、`src/external_editor.rs`（写入 `editing/`、400ms 轮询修改时间、最多 8 个草稿、关闭编辑页停止监视、启动时清空）、`platform::open_with_default / choose_editor`、`Settings.external_editor`（常规页“编辑器”节）。其余 EditorPage 入口（provider、快速编辑、MITM 正文、预览）未加按钮。

## 日志列表方向（2026-12-06）

`lib/views/logs.dart:_buildList`（RecordFeedList `reverse: true`，FixedList 追加在尾部）、prism_ui `scroll.dart:ScrollToEndBox`（跟随即 maxScrollExtent，反向轴上是顶部）→ `src/log_ui.rs`（行按最新在前，`at_end` 判断顶部；暂停时 `render_counts` 只更新计数）、`ui/app.slint`（跟随定位到 content-y 0，提示“滚动到顶部继续”；该提示行在 2026-12-18 按 v0.9.6 去掉，原版 ScrollToEndBox 本身不显示）。适配：Slint 的 content-y 从顶部计算，新行插在上方会推动正在阅读的位置，因此暂停期间不插入新行；原版在反向轴上可以直接向上滚到这些记录。

## 备份“兼容”恢复的 MITM 模块（2026-12-06）

`lib/providers/actions/backup.dart`（RestoreStrategy.compatible 以 insertOnConflictUpdate 写入）、`lib/providers/state/profile.dart:profileOverrides`（非自定义配置只用应用级覆写）→ `src/mitm/backup.rs:Saved::install`（同 ID 模块就地更新并保留位置，失败时还原被覆盖的文件；新模块在 ID 空闲时沿用备份 ID）、`src/upstream_backup.rs`（不再提示订阅 / 文件配置自带覆写未恢复）。共享节点因本程序无 ID 仍按定义 / 名称处理。

## 关于页其他贡献者（2026-12-08）

`lib/views/about.dart:_contributors`（`assets/images/avatar/june2.jpg`、`arue.jpg`，otherContributors / appIconDesign）→ `ui/app.slint` 关于页“其他贡献者”与 `ui/icons/avatar_*.png`。本程序图标与原版 `assets/images/icon.png` 相同，因此沿用署名；头像按 BoxFit.cover 居中裁切后预先做成 80px 圆形 PNG，以免运行时缩放和裁剪。原版“更多”里的核心与 Telegram 链接未加入（指向原版发行渠道）。开发者模式见下节。

## 开发者模式（2026-12-08）

- `about.dart:_DeveloperModeDetector`（1 秒内 5 次）/ `onEnterDeveloperMode` → `ui/app.slint` 关于页图标的 TouchArea 与 `developer-tap-timer`，worker `developer-mode`（来源 `about` 时状态栏显示 developerModeEnableTip，代替 showBanner）。
- `models/config.dart:AppSettingProps.developerMode` → `Settings.developer_mode`，本地 ZIP 与原版 SQLite 备份（`appSettingProps.developerMode`）双向往返。
- `tools.dart:_getOtherList` / `_DeveloperItem` → 工具页“其他”在免责声明与关于之间。
- `views/developer.dart:DeveloperView` → 页面 28：开关与“选项”。
  - 日志测试：`src/developer.rs:test_logs`（`[$i]` 加 20–200 个汉字 / 字母数字）。
  - 实时状态卡片测试：`showLiveStatusPreview`，复用实时状态弹层的 `live-preview` 示例卡片（停止 / 启动中 / 更新就绪 / 正在下载 / 模块同意 / 运行中），操作无效。原版的更新就绪 / 下载卡片因本程序不下载更新而省略。
  - 修剪缓存：`StoreAction.shakingStore` / `task.dart:shakeOrphanFiles` → `developer::orphan_files / prune`。扫描 `profiles/` 与共享规则集合 `providers/rules/` 中不属于现存配置 / 集合的文件，不动文件夹。
  - 清除数据：`StoreAction.handleClear` / `app_data.dart:clearAppData` / 内核 `profile.clearEffect` → `developer::CLEARED / clear`。确认后关闭窗口，等 worker 与自有内核停止后删除设置、密钥、配置索引与文件、运行配置、应用覆写、图标集、MITM 模块索引、各配置的 provider 缓存和外部编辑草稿；Geo 数据、内核缓存、MITM 模块文件与证书、日志和规则集合文件保留（对应原版保留的 home 目录）。失败时弹出 clearDataFailed。
- 未迁移（消息测试已于 2026-12-14 随横幅补上）：崩溃测试（原版仅 debug / dev 构建）。更新下载测试已于 2026-12-15 补上。

## 解密连接的 HTTP 请求（2026-12-12）

- `tracker_info_detail.dart:TrackerInfoDetailView` 的“HTTP 请求 N”标签（`rsFeature && metadata.mitm && mitm.enable && mitm.capture`）与 `mitm_exchanges.dart:MitmExchangesView / _MitmExchangeItem` → `src/connection_detail.rs:requests / exchange_row`、`ui/connections.slint:ConnDetail / ExchangeRow`；标签按 时间线 / HTTP 请求 / 信息 排列，点击请求打开现有请求详情弹层。
- `tracker_timeline.dart:trackerTimelineEvents` 的解密与 HTTP 步骤 → `connection_detail::timeline`（`RailRow` 的 `action` 为 `requests` 时可点击）。`mitmCertificateRefused` 依赖原版内核的 MITM，未提供；`timing.decrypted` 等各步计时使用 Concord 时已显示（见阶段 3 的“请求时间线与抓包概览”）。
- `providers/mitm.dart:mitmExchanges`（连接关闭且无进行中请求前每 2 秒刷新）→ `worker.rs:tick_mitm` 在请求页按 `connection_mitm_unsettled` 每 2 秒更新，`connection_exchanges` 生成每条连接的 `MitmExchangeList`。
- `models/core.dart:MitmExchangeList.capturing / since / closed` → `Proxy::capturing`、`Capture::since`（开启抓包时为当前时间，淘汰记录后移到被淘汰请求的开始时间）与连接是否已关闭；`trackerInfo.start < since` 时显示 httpRequestsMissing。
- 适配层：原版内核直接按连接记录；本程序代理在发出 CONNECT 前记下到 mihomo 的本地端口（`proxy::Link`，最多 4096 条），worker 在 `request` 事件与连接快照中按回环来源端口、目标主机 / 端口和拨号时间（前 1 秒、后 15 秒）匹配并写入 `metadata.mitm`，快照不会抹去该标记（`ConnectionLog::sync`）。`src/configuration_tests.rs:decrypted_connections_are_matched_in_the_real_core` 用自有事件内核与回环源站验证 IP、域名两种目标。（2026-12-24 起自写代理已删除，由 Concord 内核提供，见“MITM 改用 Concord”。）

## 仪表盘布局（2026-12-12）

- `lib/views/dashboard/layout.dart:DashboardDensity.of / dashboardColumnsOf`（除以文字缩放后 860 / 1040 宽、824 高的断点）→ `ui/app.slint` 的 `dashboard-room / dashboard-columns / dashboard-compact`。
- `dashboard.dart:_DesktopDashboard`（行高 208 / 64 / 176，紧凑 176 / 56 / 152；列宽上限 440 并居中；`tablesFit / fills`）→ 仪表盘页 `page` 矩形按坐标排四列卡片，每张卡片只有一份；两列窗口自 v0.9.6 起改为 _FlowDashboard，见“两列仪表盘”。
- `connections_table.dart:connectionsTableMinHeight` → `dashboard-tables-min`；`connection_stats.dart` → `DashboardStat`；`proxy_groups.dart:_GroupsHeader / _GroupsFigure / _IconStack / _GroupsEmpty / _GroupsEmptySummary` → `DashboardGroupsHeader / DashboardGroupsFigure / GroupBadge / DashboardGroupsEmpty`。
- 差异：卡片间距沿用 14（原版桌面 16）、圆角 28（原版 32），紧凑中间行 154。小于 640 的移动布局见“窄窗口仪表盘与卡片编辑”。

## 日志正文选择（2026-12-12，2026-12-18 起由 Prism 日志页取代）

2026-12-18 跟进 v0.9.6 后，列表行不再就地选择正文（`LogText` 已删除），改为点行打开“日志详情”，在“内容”中选择；下列记录保留作历史。

- `lib/views/logs.dart:_LogBody`（桌面 `SelectableText`）→ `ui/app.slint:LogText`（只读 TextInput）。规则与代理分开显示，代理用主题色加粗；错误文字按 `RecordTone.accentColor` 区分 error / warning。
- `lib/widgets/record_feed_list.dart:RecordFeedList`（行随 key 移动）→ `src/ui_models.rs:sync_feed`：新记录从顶部插入，已有行连同选区下移。
- 差异：原版一条路由日志是一段 `SelectableText.rich`，可跨行选择；Slint 的可选文本不支持多种样式，因此目的地、错误、规则、代理、来源各自选择，右键“复制完整消息”仍可用。移动端点按打开的详情（`_showLogDetail`）不适用于桌面。

## 日志页 Prism 外壳（2026-12-18）

- `views/logs.dart:_LogStatus / _logFilters`、`features/connection/connection_filter_row.dart:ConditionFilterRow(statusTabs, addsConditions: false) / _StatusTabs / _StatusMenuButton` → `src/logs.rs:STATUSES / View.status / counts / pick`、`ui/logs.slint:LogStatusTabs / LogStatusButton`。计数按已保留记录，不受搜索影响；宽窗口分段标签（每段至多 104），窄窗口状态菜单。
- `views/logs.dart:_logColumns / LogTable / _LogTableHeader`、prism `table_layout.dart:tableColumnWidths / resizedTableColumns / TableColumnResizer`、`widgets/record_table.dart:TableColumnWidthsMixin` → `src/logs.rs:COLUMNS / column_widths / resize_columns`、`src/log_ui.rs:render_columns`、`ui/logs.slint:LogTableHeader`；宽度经 worker `log-column-widths` 存入 `dashboard_view.widths["logs"]`（对应 `appSetting.tableColumnWidths["logs"]`），`dashboard-preferences` 保存时保留该项。
- `views/logs.dart:LogItem._buildCells / _buildLines / _LevelChip / _LogContent / _timeOf / _sourceOf`、`widgets/record.dart:RecordSelectedRow`、`enum.dart:RecordToneExt` → `ui/logs.slint:LogRow / LogContent / Tone`、`src/logs.rs:Entry::time_of_day / source`。
- `views/logs.dart:_showLogDetail / _LogDetailView / _copyText`、`ContextMenuRegion(copyMenuItem)` → `ui/logs.slint:LogDetailView`、`ui/app.slint:log-detail-popup`、`src/logs.rs:Entry::copy_text`。
- 差异：表头与首行之间沿用页面 12px 间距（原版 2）；顶部“清空日志”按钮为本程序原有。

## 模块自带的脚本（2026-12-12）

- `lib/common/mitm_module.dart:_inline / inlineResources`（Stash `script-providers` 有 `payload` 而无 `url` 时，以 `inline:` + 正文 SHA-256 前 16 位 + `.js` 为键）→ `src/mitm/module.rs:Content::inline / inline_resources`、`src/mitm/module/stash.rs:script`。正文先展开 `${args.*}`。
- `lib/providers/actions/mitm_modules.dart:_writeInline`（保存、更新、改参数时写出）→ `src/mitm/manager.rs:download`、`src/mitm/modules.rs:set_arguments`。
- `mitmAttachments`（不算用户附件，不进备份）→ `Module::attachments`；恢复后由 `autoUpdate` 对应的 `Manager::tick` 发现文件缺失并重新写出。和原版一样，这一步需要开启 HTTPS 解密。
- 在此之前添加的这类模块，需更新一次（远程）或重新保存（本地）才会写出脚本。

## 主题预览与 ICO 图标（2026-12-12）

- `lib/views/theme_preview.dart:_MiniGeometry / _MiniScreenPainter / _PageSketch / MiniScreenThumb / MiniSplitScreen` → `src/theme_sketch.rs`，按原版的单位（屏宽 / 20）与颜色层级输出 SVG；圆角按 `shape.dart:AppCorner.fit`。`theme_color::Surfaces` 为此增加 `inset`（surfaceContainerHighest）与 `on_variant`（onSurfaceVariant）。
- `ThemeLivePreview` → `ui/app.slint` 主题页首卡：168 × 9:17，底栏四项可点，300ms 缓出滑动。`PreviewChoiceGroup` → `PreviewChoice` 行，取代原来的下拉框与按钮；“跟随系统”按原版改为“自动”。
- `theme.dart:_CustomColorPreview` → 自定义颜色对话框的两张 `screen-*` 图。
- 差异：没有液态玻璃设置，悬浮底栏画成实色（底栏样式与选项卡动画自 2026-12-13 起跟随设置）（换色渐变自 2026-12-15 起已有）。软件渲染只能按直边裁剪，手机圆角由 `ui/icons/phone-corners.svg` 盖出。
- ICO：`image` 库开启 `ico`（复用已启用的 PNG / BMP 解码，锁文件不变），取文件中最大的一张，用于策略组图标与图标集。

## 仪表盘卡片（2026-12-12）

- `providers/routed_probe.dart`（RoutedProbe：路由 epoch、有效期、失败确认、并发上限）→ `src/routed_probe.rs`；`common/service_probe.dart` 与服务清单 → `src/service_probe.rs`；`common/ip_quality.dart` 与 `models/ip_quality.dart`（v0.9.6 两轮查询合并、各来源报告、纯净度评分与等级、失败原因）→ `src/ip_quality.rs`；内核调用、可见性与刷新 → `src/probes.rs`，由 `worker.rs:tick_probes` 驱动。
- 内核事件 `routeChanged` → `event_core.rs:take_route`；内存明细与累计流量 → `api.rs:memory_stats / traffic`。
- `widgets/card.dart`、`current_outbound.dart`、`traffic.dart`、`outbound_mode.dart`、`network_takeover.dart`、`intranet_ip.dart`、`profiles.dart`、`service_status.dart`、`memory_info.dart` → `ui/dashboard.slint` 的 `OutboundCard / SpeedCard / ModeBar / TakeoverTile / LanCard / ProfileCard / ServiceCard / MemoryCard`；各详情与管理页 → `DashboardSheet`。文字、单位与数量 → `src/dashboard_cards.rs`。
- 曲线、波浪进度与背景形状在 Rust 生成 SVG（软件渲染只能按直边裁剪，圆角直接画进图形）；图标与形状由 `scripts/make-glyphs.py` 生成，服务图标取自原版 `assets/images/services`（许可见同目录）。
- 设置 `serviceOrder / disabledServices / hideIp` 随原版格式备份导入导出。
- 内核运行后策略组 / 代理 / 规则数量取自运行时配置文件；外部控制器取自 API。
- 检查：`--render-dashboard-preview <目录>`。

## 错误说明、规则类型说明与首次确认（2026-12-13）

- `common/network_error.dart` → `src/network_error.rs`：超时、域名解析、连接、TLS 与 HTTP 状态各有说明，用于订阅、资源、图标、更新检查与 WebDAV；说明里不出现链接（可能带令牌）。MITM 模块下载沿用原有文字。
- `enum.dart:RuleAction.getDesc`、`views/profiles/custom/rules.dart:_handleSelectedType` → `configuration.rs:describe` 与 `ui/configuration.slint:RuleTypePicker`，附加规则与原版一样用下拉列表；自定义规则的选择页见“窗口置顶、选择页与弹窗按键”。
- `views/disclaimer.dart`、`bootstrap.dart:_handlerDisclaimer` → `ui/disclaimer.slint`、`src/disclaimer.rs`；设置 `accepted_disclaimer` 对应 `acceptedDisclaimerVersion`，不随备份往返。旧版本升级后首次启动也会询问一次，`--smoke-test` 与 `--verify-session` 不询问。
- `features/connection/tracker_menu.dart:trackerDetailMenuItems`、`tracker_texts.dart:trackerSummaryText` → 连接详情右上角菜单（复制主机 / 目标地址 / 摘要）与 `connections_ui.rs:summary_text`。
- 快捷键缺少修饰键与重复占用的提示改用原版措辞。

## 批量链接、本地代理整表编辑与说明文字（2026-12-13）

- `views/profiles/add.dart:_toAdd`、`features/form/named_url_form.dart`、`input_entries.dart:parseUrlInput` → 添加配置对话框的“批量导入”、`src/link_import.rs`；`providers/actions/profiles.dart:addProfilesFromLinks / _fromShareLinks` → `worker.rs` 的 `ImportLinks`：分享链接合成一个配置，单条失败不影响其余，最后一起列出。差异：下载仍逐个进行（原版并发）；失败项只显示主机名，不显示可能带令牌的完整链接；同一行只提示一次；本地文件仍与链接共用一个输入框。
- `views/profiles/custom/custom_proxies.dart:_handleQuickEdit / _confirmReplaced`、`providers/state/custom.dart:ShareLinkEdit` → `src/proxy_link.rs:ListEdit`、`worker.rs:quick_proxies` 与编辑页“快速编辑”；会删除代理时先列出增减并确认。
- `core/desktop/launch_policy.dart`、`app_localizations.dart:coreLaunchBlockedMessage` → `src/launch_policy.rs`，也用于配置检查所用的 mihomo。未在真实的智能应用控制环境中验证。
- 请求页未选中时的提示（`requests_detail_pane.dart`）、覆写页与若干设置项的说明改用 v0.9.5 文字。HTTP 分段的对应提示属于 MITM，暂未处理。
- 不适用：`boot_guard.dart`（检测到崩溃 / 启动未完成）只在安卓启用；`_toSendFromPhone`（从手机发送）只在电视端显示。

## 资源页、内核提示与并发导入（2026-12-13）

- `views/resources.dart`、`providers/actions/geo_resource.dart`、`providers/actions/resources.dart:updateAll` → `src/resources.rs`、worker `update_geo / update_all_resources / resource_rows`：MMDB、ASN、GEOIP、GEOSITE 各自显示更新时间与大小、各自同步（`geo.update`，结果来自 `geoUpdate` 事件）并可编辑下载地址；图标集、规则集、脚本只列远程项；“更新”一次全部更新并把失败合并显示。`common/task.dart` 的 `geox-url` 由应用写入运行配置，原版格式备份一并带上。
- 差异：MITM 模块未列入资源页；连接外部内核时不提供地理数据库更新；内核自身的代理集合 / 规则集合与原版一样只在配置详情里同步。
- `views/config/advanced.dart:customItems` → 进阶配置“自定义”标签（附加规则、脚本、规则集、筛选、图标集），替代资源页原来的“规则与脚本”按钮。应用级“代理”见下一节。
- `manager/core_manager.dart:onLog / onDialerLoop` → worker `core_banner`：内核错误日志（需开启日志捕获）与拨号回环以提示显示，3 秒内至多一条，6 秒后消失，不覆盖本程序自己的错误。
- `providers/actions/proxies.dart:changeProxy`、`views/proxies/card.dart:selectGroupProxy` → 切换失败说明已恢复上次选择，不可选的策略组点击后有提示。
- `views/profiles/custom/groups.dart:_handleSaveProxyGroup` → 保存策略组前由内核校验筛选与排除筛选的正则。打开和修改筛选后 400ms 也会检查并提示（`_scheduleFilterCheck` → `group-filters-validate`）。
- `constant.dart:maxConcurrentImports` → `subscriptions.rs:Jobs`：新配置至多 4 个同时导入，列表保持链接顺序；更新仍逐个进行（同原版 `updateProfiles`）。取代上一节“下载仍逐个进行”的差异。

## 共用代理页、窗口快捷键与启动失败页（2026-12-13）

- `views/config/advanced.dart:customItems` 的 `CustomProxiesView` → 进阶配置“自定义”的“代理”：不打开任何配置即可添加、快速编辑、搜索、多选删除、排序共用代理。worker 以空的配置编号表示此状态（`shared_configuration`），只放行代理相关操作；改名与删除仍检查所有自定义配置的引用。`database.dart:customGroupNames` → `custom_group_names`，快速编辑的重名判断改为涵盖所有自定义配置的策略组。
- `manager/hotkey_manager.dart:_buildCloseShortcuts`、`ui/scaffold/scaffold.dart:_handleSearchShortcut` → `src/hotkeys/ui.rs:shortcut / run_shortcut` 与 `ui/app.slint:escape-back / find-shortcut`：Ctrl+W 关闭窗口（按“退出时最小化”处理），Esc 依次退出选择、搜索、排序和子页面，Ctrl+F 打开或重新聚焦代理、请求、日志、Hosts、主机名页的搜索。有弹窗时 Esc 等同于最上层对话框的“取消”（`escape-dialog`、`configuration.slint:escape`）：有改动的草稿先询问，询问中再按则继续编辑。快速编辑、字段子页与配置编辑弹窗内的 Ctrl+F 见“窗口置顶、选择页与弹窗按键”。判断弹窗使用 Slint 的非公开接口 `WindowInner::active_popups`，升级 Slint 时需核对。Slint 通过调用 `show()` 的元素回写 `is-open`，从菜单或列表行打开的对话框关闭后会一直算作打开，所以这些对话框都从根组件的 `open-*` / `present-*` 函数打开；编译器会把只用一次的私有函数并入调用处，因此 `open-*` 必须是 `public`。
- `pages/error.dart`、`main.dart:initFailureApp` → `src/startup_error.rs`、`ui/startup-error.slint`：启动失败显示原因，可复制、清除数据或退出；窗口建不起来时仍用系统消息框。差异：列出错误的各层原因，没有堆栈跟踪；另一个客户端占用数据目录时拒绝清除。
- 验证：共用代理用真实内核测试；Esc / Ctrl+F 的页面动作由预览断言，按键识别由单元测试覆盖。未在真实窗口里按键验证。

## 列表拖动排序（2026-12-13）

- prism_ui `sortable.dart:SortHandle / ReorderDragStartListener / SortModeScope` → `ui/sort.slint`（`DragSort` 共享状态、`SortHandle` 手柄）：拖动的行跟随鼠标，其余行让位，Esc 放回原处；手柄有焦点时空格或回车提起，上下方向键移动，焦点跟随该行。
- 使用处：策略组成员与筛选、代理集筛选（整行可拖）；规则集合、筛选、图标集、全局 / 附加规则、脚本、自定义配置各段、字段列表、配置排序（拖手柄）；用户代理、Hosts、主机名、按需运行 SSID 与 MITM 模块在排序模式下整行可拖，取代原来的上移 / 下移按钮。按需运行页的 Esc 先退出选择与排序。
- `EdgeDraggingAutoScroller`、`_SortHandleState.didUpdateWidget` → `ui/sort.slint:SortScroll`（每个列表上盖一层）：被拖的行伸出列表边缘时自动滚动，伸出越多越快；其余行以 250ms 动画让位；键盘移动时该行保持可见。长列表只保留可见的行，起拖的行滚出后由 `SortScroll` 接手指针，并以一张只含名称的卡片代替原行。
- 差异：行高不一的列表（Hosts、用户代理）按被拖行的高度换算目标位置；策略组成员只在同一段内移动。
- 验证：60 条规则的长列表在离屏画面里拖出边缘滚动、起拖行被卸载后继续拖动并提交、拒绝后归位、Esc 取消、键盘移动后滚入可见（`--render-configuration-preview`）。未在真实窗口里用鼠标试过。

## 添加配置菜单、二维码与一键导入链接（2026-12-13）

此前这些功能没有移植，也没有列为缺口，属于漏记。

- `views/profiles/add.dart:AddProfileMenu` → `ui/app.slint:profile-add-menu`：二维码、文件、链接、自定义四项，取代原来合在一起的“添加配置”对话框。文件直接打开选择器；“从链接导入”（`NamedUrlForm`）提交前检查链接（`link_import.rs:link_issue`），回车提交，提交后清空。
- `common/picker.dart:pickerConfigQRCode`、`common/link.dart:profileUrlFromQrCodes` → `src/app_links.rs:read_picture / profile_link`：从图片识别二维码，接受订阅链接、分享链接与 `clash://install-config`。原版桌面端同样只支持图片，不用摄像头；识别改用 `rqrr`（原版为 mobile_scanner），另支持深底浅码和透明底。
- `common/protocol.dart`、`common/link.dart:LinkManager`、`application.dart:_initLink`、rust_api `launch` 与 `window/link.rs` → `src/app_links.rs`：注册 `clash` / `clashmeta` / `flclash`，收到链接后显示窗口、列出完整地址并询问，确认后才下载。已在运行时，第二次启动把链接写入数据目录 `links/` 交给前者，读出即删（原版用 WM_COPYDATA）。
- 与原版一样，每次启动都重新登记这三个协议（2026-12-14 起）。差异：链接地址只接受 http / https。
- 不适用：`link_receiver.dart`（从手机发送）只在电视端显示，`pages/scan.dart`（摄像头扫描）只在移动端使用。

## 窗口置顶、选择页与弹窗按键（2026-12-13）

窗口置顶此前没有移植，也没有列为缺口，属于漏记。

- `manager/window_manager.dart:WindowHeaderActions / togglePin` → `ui/app.slint:window-pinned`：侧栏顶部右侧的“窗口置顶 / 取消置顶”按钮，与原版一样不保存，重启后恢复普通窗口。最小化、最大化和关闭仍用系统标题栏。
- `features/form/selection_sheet.dart:SelectionSheet` → `ui/configuration.slint:SelectionPanel` 与 `configuration_ui.rs:choice_rows`：自定义规则的类型、分流策略与规则集，节点、策略组、代理集和覆写表单的选项，以及“添加设置项 / 添加覆写项”改为选择页。选项分段并带说明，满 10 项出现搜索，打开时滚到当前项；添加项时选过的从列表移走，可以连续添加，选完自动关闭。网络覆写里的选项和附加规则表单在原版就是下拉菜单，保持不变。
- `NestedFormSheet`、`quick_edit.dart:showQuickEdit` → 规则 / 代理、Hosts、MITM 主机名与字段的快速编辑、字段子页的 Esc：有改动先问是否放弃，再按一次继续编辑；字段子页依次退出对话框、多选、搜索，最后询问是否保存。“关闭全部连接”确认框也响应 Esc。“取消”按钮仍直接关闭。
- `scaffold.dart:_handleSearchShortcut` → `app.slint:find-dialog`、`configuration.slint:FindField`：Ctrl+F 在配置编辑弹窗内聚焦最上层页面的搜索框（选择页、字段页、图标选择或当前列表）；没有搜索框的对话框不响应。
- 修正：几个从菜单或列表行打开的对话框关闭后仍可能被当作打开，使随后的 Esc 没有反应。
- 验证：选择页的分段、搜索、连续添加，各级 Esc 与 Ctrl+F，置顶按钮状态均由 `--render-configuration-preview` 断言。未在真实窗口里验证置顶和按键。

## 窄窗口、侧栏收起与底栏（2026-12-13）

此前窗口不能窄于 1000（个别页面 500 / 720），侧栏顶部的图标只是图片，均未列为缺口，属于漏记。

- `common/layout.dart`（600 / 840 两档）、`common/window.dart`（最小 380 × 400）→ `ui/app.slint:narrow / wide / side-width`；各页面按侧栏的目标宽度排版，动画期间不逐帧重排。
- prism_ui `sidebar.dart:NavigationSidebar` → `SidePane`：48 ↔ 220、250ms；大于 840 时切换 `sidebarExpanded` 并保存，601–840 时展开的侧栏浮在页面上，选择目的地、点击外侧或 Esc 收起，不改设置。子页面现在都归到所属的导航项。
- prism_ui `navigation_dock.dart:FloatingNavigationBar`、`navigation_bar.dart:NavigationBar` → `NavDock`：悬浮底栏的选中块可拖动，松手时切到最近的一项；固定底栏为 80 高的整行。
- `pages/home.dart:_toPage`、`TabAnimation` → `app.slint:go-to`：仅窄窗口切换导航项时，用旧页面的快照与新页面滑动（300ms）或淡入（220ms）。
- `views/theme.dart` 的底栏与选项卡动画两项 → 主题页；`theme_sketch.rs` 的缩略图与实时预览跟随。`sidebarExpanded / floatingNavigationBar / tabAnimation` 持久化，并随原版备份导入、导出。
- 顺带修正：自定义页的分类按钮、自定义配置的工具行与表单输入框在窄窗口里超出边界；菜单行的说明过长时把名称挤没。
- 差异：收起状态的置顶按钮在侧栏底部，窄窗口在右上角。页面滚动与底部弹层见“底部抽屉与底栏滚动（2026-12-14）”。
- 验证：`--render-navigation-preview` 断言三档宽度、收起 / 浮层 / Esc、拖动底栏与两种动画；其余离屏预览的窄窗口一律改为 380 宽逐页检查。未在真实窗口里拖动边框或观察动画流畅度。

## 窄窗口仪表盘与卡片编辑（2026-12-13）

- `views/dashboard/layout.dart:DashboardDensity.mobile`、`dashboard.dart:_MobileDashboard` → `ui/app.slint:dashboard-mobile / MobileDashboard / MobileCard`：内容区不足 640（含页边距，按文字缩放折算）时改为单列，最宽 560 居中；卡片按内容定高。
- `widgets/*.dart` 的移动分支 → `ui/dashboard.slint` 各卡片的 `mobile` 属性，以及移动端独有的 `NetworkSpeedCard`（上传、下载并排）、`ModeCard`、`TakeoverCard`；策略组与连接统计卡片在 `MobileCard` 内。服务状态只显示并检测前两项，移除该卡片后不再为它检测。
- `models/config.dart:dashboardWidgetsFromJson / defaultDashboardWidgets` → `src/dashboard_list.rs:Cards`：默认十项（内存信息需自行添加）、旧名称换算、退役名称与去重规则一致；存于仪表盘偏好，并随原版备份的 `dashboardWidgets` 导入、导出。安卓专用的 `vpnButton` 不显示，但保留原来的位置（`_keepingOtherPlatforms`）。
- `views/dashboard/edit.dart:DashboardEditor` → `ui/card_sort.slint` 与 `MobileDashboard`：标题栏铅笔进入、对勾或 Esc 退出；按住卡片任意处拖动排序，到边缘自动滚动；右上角移除，下方“可添加”列表加回，移除与添加先后收放空间和淡入淡出，每次改动立即保存；“状态”卡片不可移除。窗口变宽时自动退出编辑。
- 差异：软件渲染器不能旋转或缩放整张卡片，编辑时只保留 1.25px 的上下浮动，提起的卡片只加阴影；圆角 30（原版 34 的超椭圆）。
- 验证：`--render-cards-preview` 断言 640 分界、拖动换位、Esc 放回、边缘滚动、逐张移除、加回、退出编辑后各卡片的操作，并检查深色、120% 文字与英文、俄文画面。未在真实窗口里用鼠标试过。

## 分级横幅（2026-12-14）

此前操作结果显示在各页页底的状态条或页内提示卡片，错误显示在页顶的卡片，均非原版样式；只在“消息测试”一项提到过没有横幅。

- prism_ui `banner.dart:BannerLevel / BannerHostState / _BannerState` → `src/banners.rs:Level / Host`：信息、成功 3 秒，警告 5 秒，错误 6 秒；宽窗口至多三条，满时最早的一条显示 3.15 秒后让位；窄窗口一次一条；同样的内容只延长时间；排队时错误优先，最多缓存 8 条。落下的弹簧、170ms 收起、上下拖动的阻尼与甩出速度与原版数值一致。
- 绘制在 `ui/banners.slint:BannerLayer`。Slint 的弹层会盖住主窗口，因此会遮到横幅的对话框在同一位置再画一次，横幅始终在最上层，也不挡横幅以外的点击。
- `common/dialog.dart:showBanner / copy / showFailures / _FailureDetailsSheet` → `banners.rs:show / copy / Notices::failures` 与 `app.slint:failure-details`：批量导入、更新全部资源有多项失败时合为一条“{n} 项失败，点击查看”，点开按原因分组。
- worker 的 `status` / `tool_info` 改为 `Notices`（带编号，窗口漏取快照也不丢；超过 10 秒未显示的不再补弹）。提示时机按原版：选择节点、切换模式、保存设置、开始更新等不再提示；复制、导出、清除 DNS 缓存、加入本地代理、证书安装与移除、扩展“已应用”、Geo 更新等按原版级别提示。复制原先没有反馈的地方（请求、DNS、日志、内网 IP）一并补上。
- 保留的本程序提示：连接外部内核时“需手动应用”、切换内核下次生效、断开连接后内核继续运行等原版没有的场景，用信息级。
- `views/developer.dart` 的“消息测试”随之补上。
- 差异：横幅在本程序的标题行下方（距顶 76，窄窗口 90；原版为 59）；没有阴影，信息级以细边代替；操作所在的对话框已有错误行时，错误只显示在那里。“一键初始化并连接 / 连接设置”按钮随错误卡片移除，仍可从仪表盘启动按钮与工具页进入。
- 验证：排队、让位、重复、拖动、失败分组与错误只报一次由单元测试覆盖；`--render-banners-preview` 检查四个级别、深色、配置对话框与实时状态之上、拖走、失败详情和窄窗口。未在真实窗口里观察动画流畅度。

## 底部抽屉与底栏滚动（2026-12-14）

- prism_ui `sheet.dart:showSheet / showFormSheet`、`snap_sheet.dart`、`side_sheet.dart` → `ui/sheet.slint:SheetFrame / Sheets`。窗口宽 600 及以下从底部升起，停在窗口高度的 9/16 或 9/10；更宽时，详情类从右侧滑入（宽 40%，360–560；进 300ms、出 200ms），表单类为居中卡片。
- 数值照原版：弹簧质量 3、刚度 1000，抛出阻尼比 0.8，按 0.099 秒外推落点；拖过最高档有 100px 橡皮筋；低档四边留 8px、圆角 28，到高档贴边；遮罩浅色 20%、深色 48%；滚轮一次转动移动一档。点遮罩、向下拖走、Esc 与关闭按钮都会播放退出动画后再关闭。
- 已改用的弹层：仪表盘各卡片的弹层、策略组选择器、连接与 DNS 详情、MITM 交换详情、端口、WebDAV、Hosts 条目、从链接导入、配置排序、自定义主题色、错误详情、进阶配置的添加覆写项、自定义配置及其二级弹层（拨号代理、出口、快捷规则、筛选、规则、规则集与图标集的选项和 URL 导入）、进阶配置的字段页、主题字体。自定义配置内容多，只有 9/10 一档；放不下的表单可用滚轮滚动。
- `pages/home.dart:BottomInsetScope` → `ui/app.slint:foot` 与 `Sheets.foot`：悬浮底栏时页面延伸到窗口底边，滚动内容末尾留出底栏高度。底部有固定按钮的页面（进阶配置的表单与 YAML、MITM 正文）仍止于底栏上方；固定底栏不变。
- 差异：自定义配置里的编辑器（策略组、节点、规则表单、脚本、快速编辑）仍在原弹层内整页打开；表单内按住拖动移动的是抽屉，不滚动内容；自定义配置的二级抽屉拉到高档时，后面的抽屉会收窄并露出 10px（原版为整体缩小，软件渲染只收窄面板，不缩放内容）；没有阴影。
- 验证：`--render-sheets-preview` 断言拖到高档、拖回、滚轮换档、拖走、点遮罩与 Esc 关闭，检查 400 与 900 宽的各弹层，以及十三个页面滚到底的画面。未在真实窗口里用鼠标试过，也未观察动画流畅度。

## 弹簧与行动画、链接登记（2026-12-14）

- prism_ui `navigation_dock.dart:FloatingNavigationBar` → `src/motion.rs:Dock`、`ui/motion.slint`、`ui/app.slint:NavDock / DockItem`：选中块按原版弹簧移动（400ms、回弹 0.15），按速度拉伸、刹车压扁，按住时放大 8px 并把下方图标放大 16%，拖动跟手、过端有橡皮筋，快速甩动最多多走一格；悬停高亮向指针偏 20%，整条底栏按下时略微放大。覆盖到的图标和文字按选中块的边界变色。图标改为原版的 28px。
- `ElasticPress` 与 `current_outbound.dart:_StartToggle / _MorphPainter / _CountryBadge`、`app_glyphs.dart:playPause` → `src/motion.rs:Elastic`、`src/dashboard_cards.rs:start_shape / start_glyph / badge_shape`：启动按钮在圆形与九瓣之间渐变 450ms（回程 easeInCubic），播放与暂停图标互变，背后的花形同步放大转动；国家徽标检测时每 1.5 秒一圈，停在下一个四分之一圈。形状逐帧由 Rust 生成，因软件渲染器不能旋转元素。
- prism_ui `animated_entries.dart` → `src/form_rows.rs`：策略组、节点、规则、外部资源和覆写表单的行，加入时展开、移除时收拢（300ms，后半段淡入淡出），同时变动互不打断；打开另一项或调整顺序时直接就位。`selection_sheet.dart` 的“选中即移除”同样先收拢再消失。
- `collapsible_section.dart:UnfoldMotion` → `ui/app.slint:proxy-unfolding`：代理页展开、收起策略组时，卡片高度与其后各组 367ms 内平滑移动。
- `common/protocol.dart:registerWindows` → `src/app_links.rs:register`：每次启动都登记三种链接，不再让给其他程序（用户 2026-12-14 确认按原版）。想换回时启动一次原版即可，直到本程序再次启动。
- `_DockLayout / _dockLayout` → `src/motion.rs:Layout`：五项（或四项）标题较长时各格按文字宽度分配，放不下时等量压缩，文字最小缩到 9 号；标题都短时仍等宽。
- `ElasticPress / ElasticHover` → `ui/motion.slint:ElasticTouch`、`src/motion.rs:Stage::grab`：图标按钮、文字按钮与代理页分组标签悬停时略微放大，按下时放大并跟随指针拉伸，松开回弹。只改变绘制，不影响布局。
- `theme_cross_fade.dart` → `src/main.rs:old_colours / fade_colours`：切换深浅色、主题色、配色风格或纯黑时，旧画面 200ms 淡出。
- 转动的图标（策略组箭头、更新和加载指示）由 Rust 按 6° 一档重绘，不再按 90° 跳动（`src/motion.rs:turned`）。
- 差异：策略组展开以近似的贝塞尔曲线代替临界阻尼弹簧；底栏没有玻璃材质；免责声明、启动失败页和正文查找的按钮没有弹性；换色时若有弹层打开，弹层本身直接变色。
- 验证：`src/motion.rs`、`src/form_rows.rs` 的单元测试覆盖分步一致、拉伸与归位、拖动取消、悬停离开、行进出与中途取回；`--render-sheets-preview` 逐帧检查底栏悬停、移动、拖动，`--render-dashboard-preview` 检查启动按钮；另检查按钮悬停、按下与拉伸、俄文底栏、换色渐变和叠放的抽屉。未在真实窗口里观察流畅度。
- 窗口尺寸或缩放变化时先收起打开的菜单（`src/hotkeys/ui.rs:close_menus`）：菜单所属控件若随宽窄切换消失，Slint 1.18.1 会在绘制中崩溃（“RefCell already borrowed”）。`--render-configuration-preview` 有回归检查。

## 程序内更新与安装程序（2026-12-15）

- `common/app_update.dart`、`release_asset.dart`、`request.dart:downloadVerifiedRelease`、`providers/actions/common.dart`（_downloadUpdate、cancelUpdateDownload、installUpdate、testUpdateDownload） → `src/app_update.rs`、worker `update-download / update-cancel / update-discard / update-install / update-test`、`src/platform.rs:start_elevated`。只有 EXE 旁有 `unins000.exe`（由安装程序装好）的版本能自更新；先取发布中的 `FlClash-RS-<版本>-SHA256SUMS`，没有它或没有对应安装包时打开发布页。安装前再核对一次文件；授权被拒绝时更新仍保留。启动时清除上次的下载。
- `views/dashboard/widgets/live_status.dart`、`live_status_deck.dart`（_DownloadHero、_ReadyHero、_TicksPainter） → `ui/app.slint` 的 live-status 弹层与顶栏按钮、`src/update_ui.rs`（进度环）。下载完成的横幅可点击安装（`src/banners.rs:Notices::offer`）。
- `windows/packaging/exe/inno_setup.iss`、`ChineseSimplified.isl`、`tool/src/package/windows.dart` → `packaging/setup.iss`、`packaging/ChineseSimplified.isl`、`scripts/package.ps1`。需要 Inno Setup 6。
- 数据目录：安装版用 `%APPDATA%\FlClash-RS`（`src/installed.rs`），便携版不变。安装版首次启动且该目录不存在时，按 `clash://` 登记或开机启动项找到上次运行的便携版，复制其数据，原目录保留；便携版仍在运行时提示先退出。
- 差异：AppId、程序名、数据目录与原版分开，两者可并存；卸载时只清理指向本安装目录的开机启动项与链接登记。
- 发布时须上传 `scripts\package.ps1` 生成的三个文件：安装包、便携 zip 和 SHA256SUMS。缺少后者时安装版无法自更新。
- 验证：本地回环服务器测试覆盖校验通过、内容不符、缺少校验和、取消与落盘后被改动；迁移由单元测试覆盖；`--render-backup-preview` 检查对话框、卡片、进度与按钮。没有实际运行过安装程序、授权提示、更新后重新打开和卸载。

## 虚拟网卡开关保留与自有图标（2026-12-15）

- `models/clash_config.dart:PatchClashConfig.tun.enable`、`common/task.dart`（realPatchConfig.tun.coreJson）、`providers/actions/setup.dart:requestAdmin` → `src/network.rs:Network.tun_enable / after_overrides`、worker `tun` 与 `authorize_tun`。虚拟网卡开关随设置保存并写入每次生成的运行配置；此前只用 PATCH 打开，切换配置、保存网络或覆写设置、模块规则变化等重载后会被关闭。本程序启动内核时若开关开着而助手服务未就绪，按原版先请求一次管理员授权，拒绝则关闭开关并提示。
- 差异：导入原版备份时不恢复虚拟网卡开关。
- 图标（用户 2026-12-15 要求与原版区分，原版没有对应改动）：`ui/icons/app_icon.ico / app_icon.png` 改为橙红圆角方块与白色双箭头；托盘 `ui/tray/status_1..3.ico` 用同一双箭头，按原版 getTrayIcon 的三种状态取灰 / 蓝 / 青。原版的 status_4 未使用，同样替换以免遗留原版图形。

## 自定义配置概览（2026-12-15）

- `lib/views/profiles/custom/custom.dart`（`_Overview`、`_sectionRow`、`_CountText`、`_StatusText`、`_MoreSectionsView`）、`lib/providers/state/custom.dart:_collectIssues`、`customReferencedProviders` → `src/custom_profiles.rs:overview`、`ui/configuration.slint`（`OverviewRow`、`home`、`back-section`）。此前编辑页用宽下拉框切换九个分类，未列为缺口；现按原版打开为概览：有问题时显示“N 项存在问题，应用配置可能失败”，规则 / 外部资源 / DNS / 更多四行带数量或状态（问题数红色显示为“问题 / 总数”，生效状态着色），下面是策略组及其导入 / 添加；“更多”页为拨号代理 / NTP / 域名嗅探 / 虚拟网卡与模块出口。子页左上角返回概览（更多下的四项返回“更多”）。
- 问题统计按原版：策略组（group_form）、规则（rule_form::issue）、拨号代理（proxy_dialers）、已启用 DNS 中 `#代理` 指向不存在的策略组 / 节点、已启用 NTP 的 dialer-proxy 不存在；外部资源缺失只标在该行。
- 本地节点不再作为单个配置的分类：它们由各自定义配置共用，入口在进阶配置“代理”，与原版 advanced.dart 一致。
- 标题按 `Scaffold(title: label, titleMenuItems)` 显示配置名，点击弹出“重命名 / 运行配置”（与配置卡片菜单同一流程）；改名后标题随即更新。
- 适配：导入按钮放在策略组标题旁，下拉菜单随按钮位置弹出。

## 系统代理开关持久保存（2026-12-15）

- `models/config.dart:NetworkProps.systemProxy`（默认 true）、`common/proxy.dart:SystemProxyQueue.apply`（isStart && systemProxy）、`providers/actions/system.dart:updateSystemProxy`、`upstream backup networkProps.systemProxy` → `src/network.rs:Network.system_proxy`、worker `system-proxy` 与 `apply_system_proxy`。开关现在是设置：随时可切换并保存，本程序启动的内核运行时按它设置系统代理，停止时撤销而不改开关；仪表盘、网络页和托盘显示开关本身。旧设置没有该字段时按原版默认视为开启，因此升级后首次启动内核会自动设置系统代理。原版备份导入 / 导出带上 systemProxy。
- 适配：连接到外部本地内核时，切换开关仍即时设置系统代理，但连接时不自动应用；按需暂停期间不重新应用。设置失败以错误横幅提示，内核保持运行。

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

## v0.9.7 跟进计划（2026-12-21）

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
   - 已跟进：EasyTier 节点表单的“网络名称”必填、“初始节点”在节点未设 listeners 时必填（`2d8b3b0`，`src/proxy_schema.rs` required_keys）；排序模式中的排序按钮改为“排序完成”图标（`435faa4`，`ui/icons/sort-done.svg`，用于用户代理、主机、MITM 主机、按需运行与 MITM 模块列表；配置排序是弹层，没有该状态）。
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
