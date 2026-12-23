# 配置管线移植与上游映射

基线：最初为 0.30.0 批次的 FlClash `be84736`（Prism `63450c0`）；此后各节按标注的 v0.9.4 / v0.9.5 / v0.9.6 源码更新，未标注的行仍是 be84736 时期的核对结果。不能据此把整个重写标为完成。

## 2026-12-20 原版归档中的旧网络字段

当 patchClashConfig 未指定 test-url 时，迁移 appSettingProps.testUrl 的非空字符串。没有 general-override-keys 时，旧版强制项只有 unified-delay、tcp-concurrent 和 ipv6，另保留非默认测速地址。显式列表仍优先，geodata-loader 不自动加入。

当 networkProps 缺少 bypassPrivateRoute 时，旧 routeMode 为 bypassPrivate 表示绕过私有地址，并清空归档里旧 tun.route-address。保留排除地址及其他独立参数。若存在 tun-override-keys，包括空数组，则不再从旧 tun 推断覆写项。迁移只处理读入内存的副本。

## 2026-12-20 原版视图字段映射

appSettingProps.requestsView 仅覆盖 request_view.segment 与 filters，沿用本地样式、分组及请求表列宽。tableColumnWidths 的 dashboard.connections、dashboard.requests、dashboard.dns、logs 分别写入 dashboard_view.widths 的 live、recent、dns、logs。字段缺失时保留本地值，空对象重置列宽，越界或类型错误的单表沿用旧值并提示。旧 showLabel 和 isAnimateToPage 仅在 sidebarExpanded 和 tabAnimation 对应字段不存在时读取，旧动画为 true 对应滑动。

## 2026-12-20 列表缺省值（v0.9.6）

新建 Settings 和反序列化缺失字段时提供预设。Resources 单独构造时仍可为空。显式保存的数组完整保留，旧版本写入的空数组无法区分用户主动清空与历史默认值，升级不自动回填。恢复原版备份时 userAgents 优先于 customUserAgent，空数组清空、null 使用预设。只有旧单值时去首尾空白，非空且不重复才追加到预设。两项都省略时保留本机列表。

## 2026-12-19 脚本新建与导入（v0.9.6）

在配置扩展或共享脚本列表点击加号，选择从零开始、通过 URL 导入或通过文件导入。新建脚本名称留空，使用原版 const main 模板。手动保存会去掉名称两端的空白，同名校验区分大小写并排除自身。沿用现有名称输入框，未另开命名弹窗。编辑器仍支持外部编辑。

文件和 URL 在后台读取，按 UTF-8 解码并去除开头的 BOM，沿用 4 MiB 上限。名称来自文件名去掉最后一个扩展名，URL 先取末尾路径段并解码。保存时按最新列表处理重名，如 sample、sample(1)、sample(2)。远程脚本保留更新地址。导入不会自动选用脚本。更新已有脚本仍检查原有 ID、地址和正文，避免覆盖下载期间的修改。

## 原有核对表

| 原版行为 / 源码 | 原生适配 | 已接入行为 |
| --- | --- | --- |
| `providers/state/profile.dart`、`database/rules.dart:queryAddedRules`、`common/task.dart` | `configuration.rs`、`store.rs`、`worker.rs` | 每配置扩展脚本与附加规则同时生效（v0.9.4 79a6f91：先运行所选脚本，附加规则排在脚本返回的规则前面；旧的脚本模式配置按 schema 24 禁用全部全局规则，标准模式配置清除不再运行的脚本，每份配置只迁移一次，旧备份恢复时同样映射）、附加规则优先于全局规则、独立禁用全局规则、自定义出口（v0.9.4 c8b34f2：规则表单“分流策略”可选基础策略、已有出口或新建命名出口；扩展页“出口”列出每个出口的去向，可选默认 / 基础策略 / 策略组 / 节点，默认取同名组或节点、否则脚本处理后最后一条 MATCH 的目标，已不存在的目标标红并同样回退；旧 MATCH 占位与 MATCH-TARGET 按 v25 迁移为名为 MATCH 的出口）、增删改与拖动排序 |
| `views/config/rules.dart`、`views/profiles/extend/added_rules.dart`（`_selected`、`_handleSelectAll`、`_handleDelete`） | `configuration.slint`（`rule-picks`）、`configuration.rs` 的 `rule-delete` | 全局规则与每配置附加规则可多选删除（2026-12-04）：右键开始选择（原版长按），选择中点击行切换，标题处换成“已选择 N 项”与删除、全选（已全选时清空）、取消选择；确认“确定删除选中的规则吗？”后一次删除并清空选择；切换页面 / 打开时清空。全局规则编辑页按原版带搜索（规则类型与原文，所有词都须出现、不分大小写），搜索时隐藏排序；全选与删除只作用于当前显示的规则，被搜索隐藏的已选项保留 |
| `common/javascript.dart`、`plugins/rust_api/rust/src/script` | `config_script/`、`configuration.rs` | 直接复用原 Rust QuickJS 引擎及原测试；同步 / Promise、异常与超时、null / undefined 保留配置，拒绝非对象结果。脚本先于共同覆写，标准附加规则随后处理；自定义配置跳过两者 |
| `views/config/scripts.dart`、`providers/actions/resources.dart`、`application.dart` | `configuration.slint`、`resource_downloads.rs` | 共享脚本本地编辑 / URL 更新 / 全部更新 / 排序 / 删除 / 取消选择；后台下载，上限 4 MiB、UTF-8；20 分钟检查、geo-auto-update 默认关闭、geo-update-interval 默认 24 小时。保留源 URL / 内容标记，拒绝覆盖下载期间的新编辑 |
| `providers/state/custom.dart`、`custom_import.dart`、`views/config/` | `custom_profiles.rs`、`configuration.rs`、`configuration.slint` | 新建自定义配置；策略组与规则的原版表单（见“策略组表单”“规则表单”）、共享本地节点编辑与增删，以及原版“外部资源”页（代理集合选项表单与规则集合引用；规则集合本身在“规则与脚本 · 规则集合”管理）（与原版一样没有“子规则”分类）；列表排序；策略组按原版 EditProxyGroupView 表单（见“策略组表单”），与代码切换并保留未知字段；共享节点重名避让、内容去重、每配置 dialer |
| `views/proxies/card.dart`、`providers/actions/proxies.dart`、`core/config.go` | `proxies.rs`、`worker.rs`、`ProxyNode` | 节点右键选择 / 首选、实时实际选路与首选分别显示、取消首选、proxy.definition 加入共享本地池；自定义本地节点不重复提供导入；菜单冻结打开时目标，避免模型刷新后作用于另一个节点 |
| `providers/actions/setup.dart:_resolveInjectedProviders`、`database.dart:ProfilesNotifier.put`、`applyIfReferenced` | `custom_profiles.rs`、`worker.rs` | use 引用普通订阅名称，运行时注入绝对路径 file provider；订阅改名跟随全部自定义引用和 provider 覆写；被引用订阅更新 / 文件编辑后通知自有内核刷新 |
| 配置保存 / 应用、脚本变更、资源备份 | `Store.commit_configuration_files`、worker 事务、`tools.rs` | 候选生成与真实内核 -t 校验；仅受影响自有内核热加载；磁盘失败同时恢复内核和多份原文件。ZIP 保存脚本 / 全局规则 / 扩展 / 节点池，恢复按备份 ID 更新（兼容）或替换（覆盖），节点重名改名，失败清理新增文件；保留目标机器密钥 |

运行配置保持本程序的监听隔离和本地控制器约束，不把订阅携带的监听或控制器直接启用。外部内核不随资源编辑自动热加载。

验证入口：`cargo test --offline --locked -- --include-ignored --test-threads=1`，`--render-configuration-preview`、`--render-layout-preview`。`configuration_tests.rs` 组合检查规则 / 脚本 / 共享节点 / 关联订阅 / 文件锁失败回退 / 备份重名 / HTTP 403 与超大响应 / 并发编辑。离屏预览包含真实点击断言与深浅色、窄窗口；不操作用户桌面。

## 原生节点表单（v0.9.6 custom_proxy_edit.dart / custom_proxy_fields.dart）

`src/proxy_schema.rs` 移植原版 v0.9.6 `clash_config.dart` 的 28 种协议类型（新增 naive，去掉改由 Tailscale 页管理的 tailscale）、251 个 ProxyField 路径 / 类型（含 OpenVPN、NaiveProxy、gRPC / XHTTP、ECH、smux、Realm 等字段，证书与私钥两种类型）、必填键、表单字段、账户键、可选项、选项值、选插件时补上插件模式、改类型时由读取同一键的字段判定（_judgesKey），以及大小写无关的嵌套路径编辑。`src/proxy_form.rs` 移植编辑页：基础信息（名称、代理类型、服务器、端口、非凭据字段、UDP）、EasyTier 的网络分区、认证、选项（已显示选项可移除，“添加设置项”按认证 / 传输协议 / TLS / 其他 / 连接分组）；改类型保留同义值、改值移除失效选项并为新解锁的选项加行（标为 extra 的选项只进“添加设置项”，不自动加行）；证书与私钥字段直接在行内粘贴全文，单行时按文件路径去掉首尾空白（原版 ProxyPemView 为推入页面，显示“已设置”）；名称为空 / 内置名 / 与其它共享节点或任一自定义配置策略组重名的提示沿用原版文案。自定义配置“本地节点”的新增与编辑默认打开表单，可与代码互切；每次修改同步回代码，保存仍走原有真实内核校验的 custom-save。

列表与键值字段按 _buildListItem / _buildMapItem 显示“无 / N 项”，点击进入独立页面（_ProxyValuesView / _ProxyEntriesView）：逐项添加 / 编辑（showListEntryDialog：单值、长度按 ProxyField.maxLength、不重复；_MapEntryForm：键 64 字符、键忽略大小写不重复且不能占用自有字段的键，如 ws-opts.headers 的 Host）、快速编辑（每行一项或“键: 值”，逐行问题最多三条，保留键报“X当前已存在”）、搜索、右键多选与全选 / 删除（“确定删除选中的X吗？”）、拖动排序；每次修改直接写入表单。与原版的适配差异：页面是节点表单上的覆盖层而非推入路由；选择项用原生下拉而非选择面板；只加未填值的选项保存后不保留（YAML 只能存内核读取的内容，原版存在数据库 emptyOptions）。已接入：编辑后 400 ms（及打开时）由内核 `proxy.validate` 校验节点，只采用最新一次回复，内核问题与名称问题一起显示并阻止保存（“无法保存”）；“快速编辑”用内核 `shareLink.encode` 显示本节点链接，确定后经 `shareLink.decode` 读回，按原版保留链接无法携带的字段、无名称时沿用原名、否则避开已占用名称，错误显示在对话框内。调用在自有内核运行时直接使用它，否则使用本程序启动的隔离辅助内核（不加载配置、不监听，闲置 2 分钟后结束）。已有节点的表单底部有“操作 → 删除”（原版 action 分区），沿用依赖提示查询，确认框嵌在编辑弹窗内：取消回到表单，确认后经原有带内核校验的删除。

## 自定义整份导入（v0.9.6 custom.dart / custom_profile_import.dart / profiles.dart importCustomProfile）

自定义配置编辑页按 `views/profiles/custom/custom.dart` 打开为概览（2026-12-15 起）：有问题时先显示“N 项存在问题，应用配置可能失败”；规则 / 外部资源 / DNS / 更多四行显示数量、问题数或启用状态；其下为策略组及“导入 / 添加”。“更多”页列出拨号代理 / NTP / 域名嗅探 / 虚拟网卡与模块出口。子页左上角返回概览或“更多”。标题为配置名，点击弹出“重命名 / 运行配置”。问题统计对应 `_collectIssues`（策略组、规则、拨号代理、DNS `#代理` 与 NTP dialer-proxy 引用）。本地节点按原版只在进阶配置“代理”中编辑。

自定义配置编辑页“导入”菜单提供“通过URL导入”和“通过文件导入”。`src/custom_import.rs` 按原版 v0.9.6（7e648b0c）只读取编辑页能保存的部分：新增 / 复用的代理集合（类型限 http / file / inline，按 URL 与 age 私钥匹配已有订阅，重名用 `(n)` 避让）、规则集合、共享节点（内容相同或同名同服务器且账户非空相同则复用，其余按 `-01` 避让，策略组与 Core 保留名分开处理）、改名后的策略组定义与规则，以及被策略组使用的代理集合选项。编辑页不能编辑的节点（类型不在表单中、zerotier、带 target-sub-rule 的 rematch、网络 / 传输 / 协议 / 插件不在表单选项中，内联代理集合同样过滤）、节点的 dialer-proxy、SUB-RULE 行和其余顶层段（dns / ntp / sniffer / tun 等）均不导入，只计数，导入后提示“已跳过 N 项界面不支持的设置”；什么都不剩时直接报“此文件不是可导入的配置”或该提示，不替换现有内容。被跳过节点的名称不会被生成名占用，引用它而应用里恰有同名节点时报“X 是一个无效的代理”；策略组 use 了文件声明却被跳过、而应用里有同名集合时报“X 是一个无效的代理集”；空回退（empty-fallback）指向没有策略组列出的节点、规则直接指向没有策略组列出的本地节点、改名后的规则集名称含逗号时按原版拒绝；条目错误按文件中的位置标为“#N 名称”；relay 类型的策略组按原版拒绝；各类型不用的策略组字段（如 select 的 strategy、tolerance）直接丢弃而不报错。配置非空时先确认“导入会替换此配置现有的策略组、规则和设置”。应用时先把新代理集合存为订阅配置（远程的随后下载，带 age 私钥的连同私钥保存；本地内联集合写入其节点，文件集合为空），再在一次真实内核校验的事务里替换自定义配置文件、追加共享节点、清空 dns / ntp / sniffer / tun 覆写和本配置的 dialer；校验失败则删除刚建的订阅配置，文件与节点池保持原样。

与原版的适配差异：节点按运行中内核的 `core.capabilities` 判断（2026-12-17 接入，`src/core_capabilities.rs`；Go 事件内核 / mihomo 不回报，视为支持全部类型）；smart 策略组可新建、编辑和导入（2026-12-23 按 v0.9.7 接入；`tolerance` 可在表单编辑，`policy-priority` 与原版一样没有表单项，只随配置保留）；规则集合按原版建为全局共享集合（见下节）；“是否为空”的判断额外计入配置内的代理 / 规则集合，因为导入会替换它们。

## 全局共享规则集合（第 1 批：存储与运行时）

按原版 `ClashProvider`：规则集合是应用级资源（名称、URL、behavior、format），存于程序资源，文件在数据目录 `providers/rules/` 下；由事件内核 `ruleSet.compile` 下载并识别 behavior / format，非 classical 文本集合编译为 `.mrs`（自有内核运行时用它，否则用以数据目录为家目录的短暂内核，后台逐个执行）。运行时只向引用它的自定义配置注入（规则、嵌套规则、DNS 策略、fake-ip 与 sniffer 匹配，同 `_resolveInjectedProviders`）。整份导入的规则集合改为创建共享集合（按 URL 复用已有集合，名称冲突用 `(n)` 避让）。备份包含共享集合及本地集合内容，恢复时同 URL 复用、重名避让并改写引用。

经用户确认，首次启动把各自定义配置文件中的 `rule-providers` 一次性迁移为共享集合：同 URL 合并，名称冲突改名并改写该配置内引用；迁移前把被改的配置文件备份到 `data/backups/rule-set-migration-<时间>/`，先保存共享集合再改写配置文件，中断时旧定义仍可用。恢复旧备份时对其中的旧式定义同样迁移。

适配差异：缓存文件名用 SHA-256（原版 MD5）；远程集合首次下载完成前以 `http` 类型写入同一缓存路径，由内核自行下载，本地集合在编译完成前直接读取源文件。资源页入口见下节“第 3 批”。

## 规则集合管理页（第 2 批）

按 `views/config/providers.dart` ClashProvidersView 与 `providers/actions/clash_providers.dart`：列表显示名称、behavior 标签、远程 / 本地与缓存文件更新时间；添加菜单为“从零开始 / 通过URL导入 / 通过文件导入”；本地文本集合点击编辑内容，其它集合点击预览（mrs 经内核 `ruleSet.dump` 显示规则）；远程集合可同步；“选项”改名称和远程 URL（URL 变化重新下载并清理旧缓存）；拖动排序；删除前列出引用它的自定义配置（`providerInUse` 提示）。内容保存按 `_compileContent` 先以 `.new` 暂存并由内核编译，成功后才替换缓存文件。改名按 `ClashProviders.put` 同时改写所有自定义配置中的直接 / 嵌套 RULE-SET、DNS 与 sniffer 引用。URL 导入支持单个（名称可选，留空取 URL 文件名）与批量（`parseUrlInput`：空白分隔、去列表标记与引号、已存在跳过）。自定义配置编辑器已移除旧的“规则集合”分类。

适配差异：入口放在共享“规则与脚本”视图的“规则集合”标签（原版在高级配置的自定义资源中，资源页入口属第 3 批）；行菜单改为行内图标（编辑 / 预览、同步、选项、删除）；编辑器名称留空时显示“名称不能为空”而不是另弹名称对话框；远程集合添加后立即保存并在后台下载（原版等下载完成才保存），下载失败时集合保留并在状态栏提示；本程序的配置事务会校验当前配置，因此删除或改动当前自定义配置正在引用的集合若导致内核校验失败会被拒绝（原版允许删除，下次应用时出错）；内容保存时未运行自有内核则临时启动短暂内核编译。

## 规则集合资源入口与重新加载（第 3 批）

按 `providers/actions/proxies.dart:updateProvider` 与 `clash_providers.dart:remoteProviderOf / syncRemote / _reloadIfReferenced`：资源页把当前自定义配置注入的共享集合标为“应用远程 / 应用本地”，远程集合的“更新”走程序自己的下载编译（而非内核的 provider 更新），完成后列表刷新；本地集合在“规则与脚本 · 规则集合”编辑。集合内容变化而定义不变（同步或保存内容）时只让内核重新加载该集合，不重载整份配置，失败时回退为重载配置；behavior / format 变化，或首次下载 / 首次生成 mrs 使注入定义改变时重载配置。原版没有规则集合的定时更新（只有配置每 20 分钟的自动更新），因此本项目也不增加。

适配差异：原版按内核返回的 provider 路径识别应用集合，本项目的控制接口不返回路径，改为按“当前为自定义配置、名称被引用且该配置未自带同名定义”识别（与注入规则一致）。

## 外部资源与筛选

按 `views/config/filters.dart`：“规则与脚本 · 筛选”管理应用级命名筛选（标签 + 正则），新增 / 编辑 / 删除 / 排序；标签非空且不重复，正则由事件内核 `filter.validate`（mihomo regexp2，按反引号分段）检查，内核不可用时不阻止保存（同 `checkFilters` 返回 null）。筛选存于共享资源并随备份；“恢复所有数据”时以备份中的筛选替换，“仅恢复配置文件”时保留。

按 `views/profiles/custom/providers.dart` CustomProvidersView：自定义配置的“外部资源”分类列出策略组 `use` 引用的代理集合（订阅显示最后更新时间）和规则引用的规则集合（显示缓存更新时间），没有来源的标为“X 是一个无效的代理集 / X 不是有效的规则集”。代理集合的选项表单按 `_ProviderOption`：筛选（包含 / 排除，按原版只从“筛选”预设中选用，已有分段按预设标签显示、可移除）与添加设置项（健康检查：测速链接 / 测试间隔 / 超时 / 使用时测试 / 预期状态；名称前缀 / 后缀；UDP / 跳过证书验证 / IP 版本），新增项从原版默认值开始，删除项移除；保存为配置内 `proxy-providers.<名称>`（`ProxyProviderOptions.definition`），运行时并入注入的订阅集合，并由真实内核校验（无效正则被拒绝）。

适配差异：每个反引号分段一行（包含在前、排除在后，带所属类别标签），可在同类内拖动，不记录两类如何穿插（memberLayout，只影响显示）；表单不管理的键（配置自带定义的 `type` / `path` / `dialer-proxy` / `exclude-type`）保存时原样保留；`use` 名称若在配置内有带 `type` 的自带定义也视为有效（原版只认订阅，保留以免已有配置失效）。原版“代理集合”的 YAML 分类已移除。筛选页按 ListEditorPage 搜索标签与正则（全部词、不区分大小写），右键开始多选（原版长按），选择中点击行切换；全选与删除只作用于当前显示的行，删除提示“确定删除选中的筛选吗？”，标签按行发送（标签可含逗号）；搜索或选择时隐藏排序。下拉“添加”选择延后一帧再重建行，避免下拉弹层未关闭时被销毁（节点表单同样受益）。

## 策略组表单

按 `views/profiles/custom/groups.dart` EditProxyGroupView 与 `members.dart`：常规（名称、代理类型 select / url-test / fallback / load-balance / relay、图标）；节点成员按 `_MemberPicker` 分类添加（基础策略、自动包含全部被引用的代理 / 代理集、本地代理、策略组、代理集、筛选 / 排除筛选预设），成员行显示类别标签，在整行上拖动排序，代理与代理集按 `use-position` 保存位置（排在全部代理之后的不写位置，同 `effectiveUsePosition`）；选项按 `_GroupOption` 随类型 / 策略出现（空组兜底、测速链接、测试间隔、超时、最大失败次数、使用时测试、预期状态、容差、默认选中、策略、按入站用户哈希、从列表中隐藏、禁用UDP），新增从原版默认值开始；问题按 `proxyGroupIssues`（名称为空 / 内置名 / 重名、无代理来源、不存在的代理或代理集、循环引用、空组兜底不是代理），新建表单在首次保存前不显示“未填写”类问题，有问题时不能保存。保存写回策略组代码，经原有事务（重命名引用、真实内核校验）。

筛选与排除筛选的正则在打开和修改后 400ms 由内核检查并提示（`_scheduleFilterCheck`），保存时再查一次。

适配差异：拖动限于同一段（代理与代理集、筛选、排除筛选），不记录各段如何穿插（memberLayout，只影响显示）；图标行打开图标选择器（icon.dart：推荐 / 图标集 / 链接 / 移除），保存时记录最近图标；拨号环路交给保存时的内核校验；表单不认识的键原样保留。原“名称 / 类型 / 每行一个成员 / use / 其它 YAML”简化表单已移除。

## 规则表单

按 `views/profiles/custom/rules.dart`：规则列表按 `customRuleIssues` 标出不存在的规则集、策略与无效内容；每条可编辑、复制（插在其后）、删除、排序。表单为基础信息（类型，不含 SUB-RULE；内容，RULE-SET 时改为从共享与配置自带规则集中选择；分流策略，按基础策略 + GLOBAL、策略组、本地代理选择）与附加参数（仅 GEOIP / IP-ASN / IP-CIDR / IP-CIDR6 / IP-SUFFIX / RULE-SET：不解析主机名、匹配来源IP，开启来源时不解析主机名随之开启），保存前按 `_ruleSaveError` 检查（NETWORK 只允许 tcp / udp，端口 / UID 范围，DSCP 不超过 63，内容 / 规则集 / 分流策略不能为空），新表单首次保存前不提示。保存写回规则行，经真实内核校验。

“快捷操作”按 `features/form/rule_preset.dart` 提供 7 个预设（屏蔽 QUIC / STUN / DNS over TLS、防止代理回环、局域网直连、Apple 与 Microsoft 直连、BT 下载直连），多选后按预设顺序插到列表最前（`putAll`）；“快速编辑”按 `encodeRuleList` / `decodeRuleList` 把整张规则表作为 YAML 列表编辑（跳过空行、注释与 `rules:` 标题，丢弃 SUB-RULE，任一行无效则整体不保存并提示“第 N 行：…”）。

类型、策略与规则集在选择页里选（2026-12-13，`selection_sheet.dart`）。2026-12-04 按 ListEditorPage 补上搜索（规则类型与原文）与多选删除（右键开始选择代替长按，全选 / 删除只作用于搜索显示的行，确认文案 deleteMultipTip / deleteTip）；搜索时隐藏排序。删除后，被搜索隐藏的已选项按原版保留（2026-12-13，`configuration_ui.rs:keep_picks`；本程序按位置标识规则，所以同时换算成新位置）；筛选与字段列表相同。本地节点同样按 custom_proxies.dart 加了搜索（名称、类型、服务器）。

## 自定义配置设置页（DNS、NTP、域名嗅探、虚拟网卡）

按 `views/config/override.dart` 的 OverrideView 通用框架移植为 `src/override_form.rs`（开关 / 数字范围 / 文本与主机校验 / 选项 / 列表字段，新增项从原版默认值开始、整项移除、页面只写列出的键），首批两页按 `ntp.dart`（状态、服务器、端口、同步间隔、拨号代理、写入系统）与 `sniffer.dart`（状态、覆盖目标地址、强制 DNS 映射、解析纯 IP、强制嗅探 / 跳过域名、跳过来源 / 目标地址，以及 HTTP / TLS / QUIC 协议的端口与覆盖目标地址“默认 / 开启 / 关闭”）。随后按 `dns.dart`（选项、Fake-IP、Nameserver 与两类 Policy、Fallback 过滤共 31 项，默认值同 `Dns()`，监听地址与网段校验）与 `tun.dart`（Windows 上 sing-tun 读取的 MTU、TCP 拥塞控制、严格路由、路由 / 排除路由地址、DNS 劫持、UDP 超时、禁用 ICMP 转发，Linux 专有项不列出）补齐 DNS 与虚拟网卡页。自定义配置分类新增“DNS”“NTP”“域名嗅探”“虚拟网卡”，各为一行摘要（默认 / 已开启 · N 项设置），表单可切换代码，空页面移除该段，保存经真实内核校验。

列表与键值字段（含 Nameserver Policy、嗅探端口）按 ConfigListEditItem / MapEditView 显示“无 / N 项”（嗅探端口为空时“默认”），点击进入 ListEditView：在副本上添加 / 编辑 / 快速编辑 / 右键多选删除 / 拖动排序，有更改时显示重置与保存，返回时询问“是否保存更改？”（取消即放弃）；逐项按原版限长与校验（validateCidr、validateIpMatcher、validatePortRange），字段说明显示在页脚。

适配差异：配置文件的段即模型（原版另存类型化模型与已列键集合）；原版放在自定义配置的“更多”页，这里作为分类。进阶配置里的应用级 DNS / 虚拟网卡页使用同一页面（FieldPage），保存写回该页表单，仍需“验证、保存并应用”。

## 应用级覆写（DNS、虚拟网卡、内核）

按 `override.dart:PatchOverrideTarget` 移植：`dns.dart` DnsView()（只提供 `DnsOverrideKey.normalProfileKeys` 的 15 项，含 v0.9.4 新增的使用 Hosts / 使用系统 Hosts / 遵守规则 / 缓存算法）、`network.dart` TunSection / `tun.dart:appTunOverrideSpec`（Windows 的 8 项）、`general/overrides.dart`（测速链接、统一延迟、TCP 并发、IPv6、Geo 低内存模式，默认值同 `defaultClashConfig`）。页面称“覆写项”，说明文字取原版 dnsOverrideDesc / tunOverrideDesc / generalOverrideDesc。运行配置按 `profile.dart:setupState`：订阅 / 文件配置应用全部覆写；自定义配置不应用应用级 DNS，且自身已设的 TUN 键优先（`ProfileOverrides.overAppTun`），NTP / 嗅探同样以配置自身为准。保存经真实内核校验，失败恢复旧覆写。

适配差异：入口按 v0.9.7 放置（2026-12-22 起不再有进阶配置页）：DNS 在工具页“核心”，虚拟网卡在网络页“覆写项”，内核在常规页“内核 · 覆写项”；存储仍为 `overrides.yaml`（原版另存键集合），常规页的“YAML 覆写”（原版没有，用户决定保留）可直接编辑全部覆写，页面不认识的键保留不动；常规页原有的 IPv6 / TCP 并发强制写入改为内核页的可选覆写项，与原版一致。

## 网络页

按 `views/config/network.dart` 的 NetworkListView（Windows 桌面行）移植为 `src/network.rs` 与“工具 → 核心 → 网络”页：系统（系统代理、排除域名，默认值同 defaultBypassDomain，由原版 `plugins/rust_api/rust/src/proxy` 写入（见 `src/system_proxy/UPSTREAM.md`）：WinINet 按局域网与每个拨号 / VPN 连接写入，排除列表去尾部斜杠、裸 IPv6 加方括号、去重，`<local>` 仅在列出时写入；PAC 模式指向本机回环服务的脚本；关闭时设为直连，不恢复开启前的设置，Windows 注销 / 关机时自动关闭）；选项（虚拟网卡、栈模式 gvisor / system / mixed / mips，默认 mips；出站网卡 清空 / 跟随配置 / 自定义与网卡名称）；虚拟网卡（绕过私有路由地址，默认开启，以及进入覆写项）；出站（禁用 TCP 保持活动、空闲时间 15 秒、间隔 30 秒，范围 0–4294967295）。运行配置按 `common/task.dart`：覆写前把 TUN 的 dns-hijack 设为 any:53，覆写后写入 interface-name、keep-alive 三项，以及 TUN 的 device（FlClash）、stack、auto-route、auto-detect-interface，开启绕过时追加 privateRouteAddress 到 route-exclude-address。改动经真实内核校验并重新加载，失败恢复旧设置；排除域名只影响系统代理，启用时即时重新应用。网络设置随 ZIP 备份恢复。

系统代理与虚拟网卡开关按原版持久保存（系统代理默认开启，2026-12-15 起），本程序启动的内核运行时即按开关设置。适配差异：Windows 的“UWP 回环解锁”同原版以管理员身份启动程序目录中的 EnableLoopback.exe（构建脚本从原版 windows/ 目录复制）；Linux 的路由标记与 macOS 的自动设置系统 DNS 不适用。

## 拨号代理（2026-12-05）

按 `views/profiles/custom/dialers.dart` CustomProxyDialersView 与 `providers/state/custom.dart`（_DialerGraph、dialerLoop、proxyDialerIssues、appProxiesPayload）移植为自定义配置的“拨号代理”分类（`src/proxy_dialers.rs`）：列出本配置策略组引用的本地节点（namedProxies），副标题为其拨号代理；点击打开选择面板（无 / 本地代理 / 策略组，附类型，当前项打勾），不会绕回该节点的目标不列出（经组成员、不带筛选的 include-all 组和其它节点的拨号代理判断）。问题按原版显示：拨号代理不存在（customIssueMissingDialer）与形成环路（customIssueDialerLoop）。选择按配置保存在 `proxy_dialers`（原版 per-profile dialers 表），经原有事务校验与重新加载；生成运行配置时按 appProxiesPayload 丢弃会回到自身的拨号代理。没有可选节点时显示“暂无本地代理”。

与原版一样放在自定义配置“更多”页（与 NTP、嗅探、虚拟网卡同列，2026-12-15 起）。适配差异：问题以红色副标题代替问题按钮；运行配置丢弃环路拨号时不写日志（本程序无应用日志通道）。

## 子规则：与原版一致

原版 be847366 自定义配置没有 sub-rules。本项目早期版本曾提供“子规则”分类，2026-11-19 用户先授权保留、随后要求整体对齐上游，现已移除该分类、编辑入口及配套引用代码（`custom_sub_rules.rs`）。已有配置文件里的 sub-rules 段不做改写，只是不再提供编辑入口；整份导入按原版丢弃 SUB-RULE，计入“已跳过”的条数。

## 尚未覆盖

- 代理集合选项表单已按原版迁移（见“外部资源与筛选”）；节点 / 策略组、全局 / 附加规则与筛选的多选删除均已迁移（2026-12-04，见 UPSTREAM_SYNC.md“规则多选删除”）；节点 / 策略组 / 本地 provider 定义的逐项删除已补依赖提示，见 docs/design/CONFIGURATION_DELETE_DEPENDENCIES.md。表单不管理的 YAML 字段保存时原样保留。
- 已补直接与嵌套 RULE-SET、DNS / sniffer 的规则集合改名引用（详见 docs/design/CONFIGURATION_REFERENCES.md）；共享 provider 数据库已对齐（2026-12-05 核对 v0.9.5：原版 clash_providers 表只存应用级规则集合，改名经 renameRuleProvider 只改写自定义配置的规则与覆写，本程序见“全局共享规则集合”三批）；节点 DNS / NTP / 默认选项及选择状态已有引用适配，见 docs/design/PROXY_REFERENCE_RENAMES.md。
- 原版 code_forge 编辑器（语法高亮、行号、查找替换）按用户 2026-12-06 决定不移植，改用外部编辑器（见 FUNCTIONAL_PARITY.md“配置与订阅”）。编辑页统一暂存再提交的生命周期已于 2026-12-06 对齐。
- 原版 SQLite 备份已能读入，也可导出原版格式（配置、共享资源、MITM 模块与应用设置），语言和主题高级选项等其它页面，见 FUNCTIONAL_PARITY.md。
- MITM 已按用户后续授权恢复开发，当前范围与缺口见 FUNCTIONAL_PARITY.md 和 docs/mitm/MITM_PLAN.md；本文件 0.30.0 的历史范围不代表其最新状态。

跟进上游时先比较表中原始路径和 `config_script/UPSTREAM.md`。引擎文件与桥接适配分开，规则 / 节点业务与 Slint 模型分开，三个代理布局共用同一行为。不要为降低内存另写 JS 子集解释器，或以轮询连接代替原事件历史。
