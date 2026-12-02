# 功能迁移清单

核对日期：2026-11-18（Asia/Shanghai）。目标是功能等价；当前仍处于迁移阶段，工作分支验证状态见 docs/PROGRESS_2026-11-18.md。

参考源码位于 `.dev/flclash-reference`，上游为 https://github.com/chen08209/FlClash 。

参考提交：v0.9.4 `89791d7c11978bf9b580ba71bffcb00506a17659`（此前为 `be84736`；v0.9.4 差异的跟进状态见 UPSTREAM_SYNC.md“v0.9.4 跟进”）。

| 原版入口 | 原版实现 | 本版本状态 |
| --- | --- | --- |
| 配置与订阅 | `lib/models/profile.dart`、`lib/providers/actions/profiles.dart`、`lib/views/profiles/edit.dart`、`lib/application.dart` | 部分：后台导入 / 单项及全部更新、紧凑卡片、点击应用、右键编辑 / 同步、添加弹窗、拖动排序及保存、名称和 URL 编辑、自动更新开关 / 分钟间隔、订阅配额与最后更新时间。远程默认 1440 分钟；启动后和每轮结束 20 分钟后检查，失败下轮重试。本地不自动更新；先下载解压和真实内核校验，再提交，活动自有内核重新应用并回退失败；外部内核手动应用。更多子菜单已支持复制链接、二维码、原始 YAML 导出、本项目运行配置只读预览；删除确认、选择首个剩余配置、最后一份停止自有内核并支持失败回退。已接入扩展脚本与附加规则（v0.9.4 起同时生效）、共享规则 / 脚本、基础自定义配置、共享节点池、use 订阅注入及引用刷新 / 改名跟随；详见 CONFIGURATION_PARITY.md。节点已有原生表单（含内核逐项校验与分享链接快速编辑），规则集合已改为全局共享，有原版管理页与资源页同步入口，完整 provider 表单、共享 provider 关联删除提示仍待迁移；整份自定义导入已接入（见 CONFIGURATION_PARITY.md）。已补配置文件入口：原始 YAML 文本编辑、未保存确认、生成运行配置后真实内核校验、活动自有内核应用与文件 / 内核失败回退，拒绝覆盖编辑期间已更新的文件并等待进行中的下载结束。文件编辑保存独立提交；原版先暂存在编辑页、再统一确认的步骤尚未对齐。语法高亮 / 行号 / 搜索替换等完整代码编辑器仍未迁移；已补上传文件替换草稿、确认放弃未保存修改、原生文件选择器与有界 UTF-8 读取，保存复用校验 / 回退；已补齐 Content-Disposition 名称回退并保留下载期间名称编辑。已接入 age 加密配置：下载 / 本地文件检测 armor 头，复用随包原版事件内核 `config.decrypt` 在短暂隔离会话中解密后再校验并保存明文；新导入缺私钥时弹出“配置已加密”输入，编辑页提供“age 私钥”字段，修改后重新更新；私钥只以 DPAPI 密文写入 profiles.json，其它机器的备份读成空值需重新填写。下载或本地导入的内容不是配置时，按原版调用事件内核 `proxy.convert`（mihomo ConvertsV2Ray）把纯文本或 Base64 分享链接列表转为 `{proxies: [...]}` 后再校验；转换不出节点则保留原错误。编辑页“上传文件替换”载入草稿时同样先解密 / 转换 |
| 策略组 | `lib/views/proxies/proxies.dart`、`list.dart`、`common.dart`，`lib/common/compute.dart`、`layout.dart` | 已迁移列表、标签页及三点菜单选项；另有用户授权的折叠分组。共用节点过滤、排序、选择与测速；模型增量更新，彩色国旗复用原版 Twemoji 图形；显示偏好持久化并随本项目备份恢复。卡片尺寸按 Slint 字体适配，非 Flutter 像素等同；按配置保存当前组、展开状态和选择（含计算组覆盖 / 取消），启动与重载通过原版 setup 恢复；已按 URL 记录延迟、排队 / 运行阶段和失败类别，32 并发后台测试；支持完整节点范围和缓存切页。已补齐全局超时选项、按组 600ms 防抖与连接处理偏好；自定义配置及 pinned 部分上下文操作仍待迁移，见 PROXY_PARITY.md |
| 仪表盘实时状态 | `lib/views/dashboard/widgets/live_status.dart`、`live_status_deck.dart` | 部分：顶栏状态按钮与核心卡片（已停止 / 启动中 / 运行中，重启核心、强制重启就地确认）；MITM 模块待同意卡片（模块已关闭，查看后逐个询问）与两张卡片叠放切换（点击后方卡片或滚轮）；更新卡片未迁移（无更新检查），见 UPSTREAM_SYNC.md |
| 仪表盘连接表格 | `lib/views/dashboard/widgets/connections_table.dart` | 三个标签在卡片内切换实时连接、最近请求、DNS；真实累计计数和完整已收集数据排序后最多 100 行事件 / 连接，来源头像、独立列与隔行底色。点击记录进入对应页查看详情；已按原版 620 / 880 表格宽度断点显示协议 / 时长及规则列；已补齐三个标签的三态排序、拖动列宽 / 重置及分别保存、ZIP 备份往返；已补齐溢出时 44px 底部渐隐及宽表格 TCP / UDP 数量提示 |
| 仪表盘策略组摘要 | lib/views/dashboard/widgets/proxy_groups.dart、card.dart:DashboardFadeOut | 部分：当前组 / 出口、单列 / 双列响应式网格、标准 / 紧凑尺寸与间距、按 URL 和当前选路统计超时组数、策略组 `icon`（远程 URL 或内联 base64，PNG / JPEG / GIF / WebP / BMP / SVG）与首字符图标回退、国旗与溢出时 44px 渐隐。组列表增量更新，保留原生列表。全局缩放、更多摘要形态仍待迁移；已接入桌面右侧弹层选择器，复用代理页视图和选路逻辑，独立搜索并在关闭后恢复原查询 / 滚动位置；移动底部抽屉及转场仍待迁移 |
| 请求（连接分段） | `lib/views/connection/requests.dart`、`connection_filters.dart`、`connection_conditions.dart`、`connection_filter_row.dart`、`tracker_info_item.dart`、`tracker_texts.dart`、`requests_detail_pane.dart`、`models/connection_log.dart`、`models/connection_query.dart`（v0.9.5） | 部分（2026-11-30 按 v0.9.5 重做）：一条打开 / 关闭连接共存的列表（`src/connection_log.rs`，最近 2,000 条已关闭、失败拨号及原因、快照 1 秒宽限），按开始分钟分组、最新在上，离开顶部时保留当前行并显示“回到最新”；状态菜单（全部 / 活动 / 失败及计数）、添加条件对话框与条件块（同行放宽、跨行收窄、排除单独成行、清除全部）、搜索读取 host / app / exit / rule / net / ip 条件（`src/connection_filter.rs`）；失败状态合并重复拨号（×N）；行含应用字母图标、主机或地址、出口节点 / 时长 / 失败标签、活动速率与总量；右键关闭连接、复制主机 / 目标地址、只看此应用、隐藏此主机；页面菜单“关闭全部活动连接”带确认；392 + 496px 以上详情在右侧卡片，否则右侧弹层；仪表盘实时连接打开“活动”、最近请求打开“全部”。详情按 tracker_info_detail.dart 分“时间线 / 信息”两个标签（`src/connection_detail.rs`）：时间线依次为关联 DNS 查询（类型 → 结果、DNS 模式、缓存、耗时，失败标红；日志已无该查询时以主机代替）、规则（第 N 条、→ 目标）、节点（选择它的策略组类型、延迟）、连接（协议与目标，失败时原因）、状态（活动时长 / 已关闭时长与流量）；开源内核不提供各步计时，所以没有时间列（原版在 rs 内核上才有）；信息页含失败段、链路（进程 → 规则 → 策略组 / 节点及类型、节点延迟）、下载 / 上传卡片（活动时带速率）与地址段。行图标复用原版 rust_api `app_icon`（`src/app_icon/`，按进程路径提取并缓存 PNG，取不到时用首字母），活动连接带绿色圆点；规则序号按当前规则表核对后才显示。不适用：详情的“HTTP 请求”标签与 MITM 标记依赖原版 rs 内核在连接元数据中标记解密，本程序 MITM 在内核之外运行。未完成：状态栏；样式切换（2026-12-02 用户授权的额外样式，非原版）：页面菜单“样式”可在“列表”（v0.9.5，默认）与“表格”（v0.9.4 的运行中 / 最近请求：标题下拉改为分段栏下的选择按钮、宽表格 / 窄卡片、筛选标签、分类、排序与列宽，`src/request_ui.rs`）之间切换并保存、随备份；只影响连接分段，DNS / HTTP 分段不变 |
| 日志输出 | `lib/models/config.dart:openLogs`、`lib/manager/core_manager.dart:_syncLogStream`、`lib/views/navigation.dart`、`core/log.go` | 0.23.0：默认关闭，常规开关控制入口与订阅；开启后切页、隐藏窗口继续收集，关闭停止订阅且保留已有记录。事件内核复用 log.start / log.stop；日志独立有界队列，不挤占请求 / DNS 队列。HTTP 模式后台订阅兼容；偏好持久化及 ZIP 备份，旧备份缺少该字段时保留本机值。0.24.0：按原版消息 / 级别全词 AND 搜索、级别多选 OR、出现级别计数及保留已选缺失项、时间与路由 / 错误卡片、完整消息右键复制，原生另存为导出全部已收集记录（不受筛选影响），格式按 encodeLogsTask / Log.toString；上限纠正为 5,000 条。0.25.0 接入默认跟随尾部、用户回滚暂停、按稳定 ID 保留裁剪掉的前缀（最多 10,000 条）、到底部恢复最新 5,000 条；搜索 / 筛选独立保留，隐藏窗口保留原生日志模型。0.26.0 接入桌面浮动滚动条、6/10px 悬停加粗、48px 最小滑块、按筛选后记录位置显示时间、松手 500ms 后 150ms 淡出和空闲淡出，轨道分页及拖动释放跟随；无溢出 / 空列表不显示。仍使用移植版正向列表（最新在下），与原版 reverse 轴的视觉顺序尚有差异；文字选择细节及其余转场仍待迁移；原有单帧 / 单行传输边界未扩大 |
| 工具 | `lib/views/tools.dart` | 已拆分资源、主题、备份恢复、进阶配置、常规、关于与免责声明；连接设置单独进入 |
| DNS 查询 | `lib/views/dns_queries.dart`、`core/hooks.go`、`core/dns_query.go` | 已接入定制内核 `dns.DefaultQueryNotify` 事件；支持最近 1,000 条、时间 / 域名 / 类型 / 发起者 / 结果 / 耗时表格，域名 / 上游 / 答案 / 错误搜索、类型筛选、暂停、清空与详情。已接入原版 dns.clearCache 独立清缓存操作，保留历史；通用 HTTP 不伪装等价。不是轮询活动连接推导的记录 |
| 资源 | `lib/views/resources.dart` | 部分：共享规则集合标为应用集合并经程序下载同步；代理集合、规则集合列表及 HTTP 资源更新；本机地理数据库大小及内核数据库更新。已接入共享脚本 CRUD、排序、单项 / 全部后台同步及原版自动更新开关 / 间隔；远程图标集列于此页可单独同步，并随地理数据自动更新开关 / 间隔后台更新 |
| 请求（DNS 分段） | `lib/features/connection/dns_queries.dart`、`dns_query_detail.dart`（v0.9.5） | 已按原版重做（2026-11-30，`src/dns_ui.rs`）：状态全部 / 失败 / 缓存及计数、domain / type / initiator / upstream 条件与搜索、按分钟分组的行（记录类型、域名、应答摘要或失败原因、发起方、缓存、耗时）、行菜单复制域名 / 复制应答 / 只看此域名、详情（类型与域名、发起方 / 时间 / 耗时、错误段与 dnsFailureTitle、应答逐条点击复制、相关的连接点击打开连接分段、查询字段）、页面菜单“清除DNS缓存”。记录为本地有界 3,000 条（maxDnsQueriesLength）；悬停暂缓新行；暂停跟随时按 retainTrimmedHead 保留被裁剪的旧记录，最多 6,000 条（pausedMaxDnsQueriesLength），恢复跟随时换回最新 |
| 请求（HTTP 分段） | `lib/features/connection/http_requests.dart`、`mitm_texts.dart`（v0.9.5） | 部分（2026-11-30，`src/http_ui.rs`）：开启 HTTPS 解密且抓包时出现，抓包关闭后回到连接分段；状态全部 / 失败 / 已改写及计数、host / path / method / status 条件与搜索、按分钟分组的行（方法、路径、主机、耗时、改写标记“X +N”、状态码 / 进行中 / 失败与响应大小）。数据来自本程序 MITM 代理的抓包（原版为私有内核 mitm.query），点击行打开 MITM 交换详情侧栏（原版在列表旁显示）。改写标记按 exchangeMark 先显示本地应答（拒绝 / 重定向 / 本地映射 / 脚本响应，脚本应答的动作阶段记为“应答”）；状态码按 httpStatusTone 着色。页面菜单在开启解密时含“抓包”段（开启 / 关闭 / 最多记录条数子菜单），连接分段附“关闭全部活动连接”、DNS 分段附“清除DNS缓存”。三个分段的添加条件对话框按 FieldDraft 显示当前取值建议与计数、“将筛出 N 条”和提示；鼠标停在列表上时暂缓新行。“应用”条件与搜索按原版 MitmApp（进程名 / 路径），由本机回环连接经 TCP 表查到发起进程（`src/mitm/owner.rs`）；未做：“内容类型”字段（取值由原版私有内核生成，格式未知） |
| 最近请求 | `lib/views/connection/requests.dart`（v0.9.5 起并入连接分段） | 旧版“运行中 / 最近请求”两个来源已合并为上一行的连接分段；记录仍只来自原版内核 request / requestTraffic 事件与快照，不以轮询声称完整历史 |
| 语言 | `lib/views/tools.dart` 的 `_LocaleItem`、`lib/l10n` | 未迁移；当前为中文 |
| 主题 | `lib/views/theme.dart`、`lib/views/font_family.dart`、`lib/common/system_fonts.dart` | 部分：跟随系统 / 浅色 / 深色模式、纯黑模式、字体（DirectWrite 列出已安装字体，选择器以各自字体显示）、文本缩放（跟随系统文字大小或自定义 80%–140%，步长 5%），持久化与 ZIP 备份。纯黑沿用本程序固定配色（页面纯黑、卡片逐级提亮）；仪表盘卡片随放大的文字增高。主题色彩（2026-11-30，`src/theme_color.rs`）：按 prism_ui `seededColorScheme` 移植 HCT 与鲜明 / 氛围 / 柔和 / 单色四种配色风格，色板含跟随系统（Windows 强调色）、默认 8 色、添加 / 右键编辑 / 删除及重置确认，持久化并随备份；只驱动强调色、强调色上的文字与选中底色（primary / onPrimary / primaryContainer），页面与卡片仍为本程序固定配色，因此“氛围”与“鲜明”外观相同。自定义颜色对话框含浅 / 深色预览（简化的桌面缩略图，非原版手机样式 MiniScreen）、十六进制输入及 widgets/palette.dart 的网格（12 色相 × 10 行 HCT）/ 光谱（HSL）/ 滑块（HSB）三种取色方式，可拖动。导航栏、标签动画、液态玻璃、侧栏模糊未迁移 |
| 快捷键管理 | `lib/views/hotkey.dart`、`lib/manager/hotkey_manager.dart`、`plugins/rust_api/rust/src/hotkey` | 部分：已有 Rust 注册、按键转换、管理入口和动作分发；注册 / 暂停恢复 / 冲突 / 清理及 12 项动作映射已通过隔离测试；离屏覆盖物理组合录制、冲突转移、无修饰键拒绝、Esc 取消和移除。没有向桌面发送按键或触发网络 / 退出动作 |
| 图标集 | `lib/views/config/icon_sets.dart`、`lib/providers/actions/icon_sets.dart`、`lib/views/profiles/custom/icon.dart`、`lib/database/icons.dart` | 已迁移：“规则与脚本 → 图标集”列表（封面、数量、远程 / 本地、同步、选项、删除、排序）、通过 URL / 文件导入（Quantumult X / Loon 图标订阅格式）、图标集预览与搜索；策略组表单“图标”行打开图标选择器（当前图标与移除、推荐 / 各图标集来源、跨来源搜索、图标链接、最近图标右键删除），保存带图标的策略组记录最近图标（上限 1000）。适配：数据存于 `icon-sets.json`（原版 SQLite）；长按删除改为右键；拖动排序改为排序手柄；选择器嵌在编辑器上，窗口缩放时关闭；图标随绘制按需经本程序代理下载；不支持 ICO |
| 备份与恢复 | `lib/views/backup_and_restore.dart`、`lib/providers/actions/backup.dart` | 部分：本地 ZIP、原生文件选择器、WebDAV PUT/GET 与认证。恢复前完整校验，追加配置并保留本机密钥；已纳入脚本、全局规则、扩展、共享节点、dialer 及 MITM 本地模块正文 / 附件（远程缓存重新下载），恢复重映射 ID / 引用 / 重名并清理失败残留；图标集与最近图标随备份恢复（同地址远程图标集不重复）；不支持原版 SQLite 备份，图标缓存不备份 |
| 进阶配置 | `lib/views/config/advanced.dart` | 部分：已迁移自定义资源中的“规则集”与“筛选”页；独立 YAML 覆写编辑器、深层对象合并、列表替换、真实内核验证与热加载、失败恢复旧覆写。配置脚本已接入原版引擎；应用级 DNS / 虚拟网卡 / 内核覆写页已按原版 PatchOverrideTarget 迁移（见 CONFIGURATION_PARITY.md），自定义配置的 DNS / NTP / 嗅探 / 虚拟网卡页已迁移；网络页已按原版桌面行迁移（排除域名、PAC 模式与 PAC 脚本（v0.9.4）；系统代理写入直接复用原版 rust_api proxy 模块（Windows），栈模式、出站网卡、绕过私有路由地址、TCP 保持活动），UWP 回环解锁未提供；MITM 按原版放入进阶配置（作为“MITM”标签页，2026-11-25） |
| 常规 | `lib/views/config/general.dart`、`lib/views/config/user_agents.dart`、`lib/common/http.dart`、`lib/views/logs.dart`（v0.9.5） | 部分（2026-11-30 按 v0.9.5 重排）：启动与后台（自启动、静默启动、自动运行、退出时最小化）、请求、入站（端口、局域网代理、认证及账号 / 密码）、连接（延迟测试超时选项、始终查找进程、自动关闭连接、仅统计代理流量）、内核（覆写项、Hosts、追加系统DNS）、日志与诊断（日志捕获）六个分区，开关即时保存，各分区脚注按原版。请求分区：用户代理列表页（默认 / 已保存项、点击选择、编辑按钮与右键编辑 / 删除、添加、排序以上移 / 下移代替拖动，校验空值与重复；`src/http_prefs.rs`），所选值写入运行配置 `global-ua`，并作为订阅、资源、MITM 模块与导入下载的 User-Agent（默认按 PackageInfo.ua 为 `flclash-rs/v版本 clash-verge Platform/windows`）；校验 TLS 证书关闭时，订阅、资源、图标与 WebDAV 备份接受无效证书。日志级别按原版移到日志页菜单（导出日志、日志级别子菜单）。随备份恢复。Hosts 按 MapEditView 为列表页（搜索、排序、添加 / 编辑键值表单及校验、`key: value` 快速编辑及逐行问题提示、右键多选删除、模块覆盖提示；`src/hosts_ui.rs`），多个目标按原版拆成列表写入运行配置 hosts，位于订阅之上、MITM 模块之下；追加系统DNS 在 dns.nameserver 末尾补 `system://`。两者保存后经真实内核校验并重新加载，失败恢复。认证按 AuthenticationProps：开启且无账号时生成 8 位账号、16 位密码，账号去掉冒号；写入运行配置 authentication 并清空 skip-auth-prefixes；本程序经代理的下载、服务检测与 MITM 代理连接内核时带上凭据（MITM 以 Proxy-Authorization），凭据变化时重启 MITM 代理。端口按 port_form.dart：混合 / HTTP / Socks / Redir / Tproxy 五项，校验空值、数字、1024–49151（其余四项可为 0）与互不相同；适配：混合端口即本程序自有内核的托管端口（默认从 17890 起找空闲端口以避开原版内核），也不能与控制器端口相同，新选端口保存前须未被占用（mihomo 监听失败不报错）；外部内核时只读。保存后校验并重新加载，再让系统代理与 MITM 代理跟随新端口；端口与本机相关，不随备份。未迁移：按需运行（on_demand.dart）、外部控制器与密钥、自动更新 |
| MITM | `lib/views/config/mitm.dart`、`lib/providers/mitm.dart`、`lib/common/mitm_trust.dart`、`lib/features/connection/mitm_exchanges.dart` | 部分：自有本地 HTTP/1.1 代理，按主机列表解密、非匹配主机透传、上游仍走 mihomo、普通 HTTP 绝对 URL 转发、有界交换 / body 捕获；本地 CA 首启生成，私钥 DPAPI 保护，进阶配置 → MITM 按 advanced.dart 列出 HTTPS 解密（开启前确认并在缺证书时生成）、模块、主机名、选项；选项页按 MitmOptionsView 提供证书（生成 / 安装 / 详情与移除 / 导出 / 重新生成）、抓包（开关、最多记录条数、交换记录入口）与跳过服务器证书验证、本机未信任时也解密；阻止 QUIC 与 HTTP/2 开关因自有代理不支持而禁用；CA 未被本机信任且未开启“本机未信任时也解密”时 TLS 直接透传（原版 decryptTls）；主机名按 ListEditorPage 为列表页：搜索、排序（上移 / 下移代替拖动）、添加（单项校验：空、多项、重复）与快速编辑、点击编辑、右键开始多选（代替长按）后删除 / 全选；无效项标注依赖原版内核的 mitm.validate，公开源码中没有其实现，未提供；可检测并用 certutil 安装 / 移除当前用户根证书库信任，安装由用户点击并需系统确认；独立“交换记录”页按原版显示方法路径、错误 / 状态及进行中 / 耗时，两行摘要、宽窄布局和抓包关闭空态已接入（docs/MITM_EXCHANGE_LIST.md）；按概览 / 请求 / 响应三标签查看元数据、请求响应头与 body 预览。支持 HTTP/1.1 有界流式上传 / 下载、请求响应 Connection 选项头过滤（docs/MITM_HOP_HEADERS.md）、在线切换抓包保留历史、链接 / POSIX cURL / 原始请求响应 / 正文复制与 HAR 导出（首次确认）。支持 Protobuf / gRPC-Web 正文预览、完整已捕获字节的响应式十六进制页与 Base64 复制；已补完整文本只读查看、静态图片预览及正文大小写 / 正则查找、循环导航与快捷键（仅当前匹配高亮，见 docs/MITM_BODY_FIND.md）；模块列表 / 详情 / 编辑 / 导入 / 更新 / 参数 / 附件 / 排序已接 UI 与后台任务，交换详情及列表右键可生成拒绝 / map-local 规则草稿（完整响应附件保存后写入，Stash 复制回退）；模块主机在线应用，普通规则前置到最终配置并校验后更新自有内核（失败保留旧配置，外部控制器不修改）；启用模块的 URL 重写（reject 系列、302 / 307、header）、本地映射、请求体替换、头部重写与正文重写（正则、jq）由自有代理执行（`src/mitm/rewrite.rs`，原版在未公开的内核中执行，本程序按 Surge 语义自行实现，详见 docs/PROGRESS_2026-11-22.md）；http-request / http-response 脚本在自有 QuickJS 运行时中执行（`src/mitm/script.rs`，Surge 脚本 API，自有实现）（同时运行数与单次堆上限取原版桌面 script-concurrency 4 / script-memory 256 MiB）；cron / event / generic 脚本由 `src/mitm/tasks.rs` 运行：cron 按 5 或 6 字段表达式逐秒检查，event 支持 network-changed（Windows NotifyAddrChange）、engine-started（代理启动）与 profile-reloaded（内核重载配置），generic 只能手动运行；脚本行右键“立即运行”（模块已开启且 HTTPS 解密开启时，运行中的显示进度并不可再次运行），结束后按 _runOutput 显示错误、面板标题 / 内容与日志。定时 / 事件脚本的输出不进入日志页。按原版 task.dart，应用的 MITM 设置覆盖配置自身的 mitm 段，配置不能开启 MITM；本程序生成运行配置时直接去掉该段。已补桌面详情侧栏、宽度随窗变化、遮罩 / Esc / 菜单层级、正文返回与迟到结果取消，见 docs/MITM_DETAIL_SHEET.md。未完成：HTTP/2、WebSocket / QUIC、重放。详见 docs/MITM_PLAN.md |
| 关于与免责声明 | `lib/views/about.dart`、`lib/views/disclaimer.dart` | 本项目版本、实现与许可信息；尚未迁移原版更新检查等交互 |

## 数据行为

- 覆写不写回订阅原文件。`overrides.yaml` 独立存放，更新订阅后继续应用；“配置文件”编辑由用户明确保存到原始 YAML，后续订阅更新仍会替换这些手工修改。
- 从订阅继承的监听器先做隔离，用户明确保存的 LAN、TUN 或 DNS 覆写随后生效。自定义配置按原版不应用应用级 DNS，自身已设的 TUN / NTP / 嗅探键优先。运行配置按原版写入网络页的出站网卡、TCP 保持活动和 TUN 栈 / 设备 / 自动路由，默认绕过私有路由地址。控制器仍限定本地，独立代理端口仍由程序管理。
- 独立内核之前保存的端口若被 Windows 系统保留，会重新选择可用端口；已有监听服务与外部控制器设置不会因此被改写。
- 保存内核设置前运行随包内核 `-t`；验证失败恢复旧覆写并重新生成运行配置。
- 本地 ZIP 使用 `flclash-rs-config`、版本 1 的清单，包含配置 YAML、订阅来源、选择状态、主题、关闭行为、策略组 / 请求页显示偏好和覆写。包含配置扩展、全局规则、脚本和共享节点池；控制器密钥不导出。
- 恢复仅导入新 ID，不覆盖已有配置；保留目标机器的控制器地址、可执行文件路径、独立端口和密钥。备份不包含 provider 缓存和 Geo 数据，因此不是全量迁移包。
- WebDAV 凭据仅保存在当前界面会话。URL 应指向一个完整 ZIP 文件；不自动创建远程目录，不跟随重定向。
- DNS 和最近请求已接入原版定制内核协议。使用本地所有者 / SYSTEM 管道，读取线程独立于窗口显示，隐藏时仍收集。IPC 事件队列 256 项、单事件上限 16 KiB、帧上限 4 MiB；页面报告本地丢弃数，上游队列丢弃无法统计。历史仅在内存中保留，退出清空。
- 通用 mihomo HTTP 模式及外部控制器连接不能提供相同历史，页面会明确提示；不会以轮询活动连接制造完整历史的假象。脚本引擎及标准 / 自定义核心配置管线已接入；完整表单和整份导入流程仍待迁移。

## 验证入口

0.28.0：测试服务器关闭方式修正后，完整串行回归 92/92 通过；并行真实内核测试仍有一次超时，未宣称解决所有环境性连接错误。最终 183 个离屏状态通过，详细失败与通过记录见 VALIDATION.md。

0.27.0 本轮新增的配置文件编辑测试通过；完整串行回归 90 通过、1 项策略组缓存 / 测速测试失败，单独复核仍失败，根因未确认。不能把已迁移或能渲染等同于所有行为均已验证通过，具体记录见 VALIDATION.md。

`cargo test --offline --locked -- --include-ignored` 验证 ZIP 往返、密钥保留、损坏清单拒绝恢复、YAML 合并、订阅隔离、WebDAV 本地 HTTP 上传下载和认证，以及真实 mihomo 的资源列表和覆写热加载。

离屏预览只渲染界面。`--verify-session` 创建短暂后台托盘会话，不显示桌面窗口，不开启系统代理或 TUN；退出后停止它自己启动的内核。

## 上游跟进

源码入口、适配模块和更新步骤见 [UPSTREAM_SYNC.md](UPSTREAM_SYNC.md)。优先完整功能和可维护性，再适度节省内存；三种布局共用业务逻辑，不为极限节省引入复杂的手动可见区域裁剪。

0.13.0：常规设置增加 onlyStatisticsProxy（默认 false），对应 actions/common.dart、config/general.dart、core/connection.go；worker / api 直接读取事件内核实时率及累计量，偏好保存与备份。HTTP 无此累计口径时显示不可用；连接列表保持完整，统计范围不充当请求筛选。
`n0.30.0：116 项完整串行测试、最终发布 EXE 的 201 个离屏状态 / 操作断言及隔离后台会话通过。配置管线范围和缺口见 CONFIGURATION_PARITY.md，详细记录见 VALIDATION.md。

2026-11-10 状态更新：用户已要求实现 MITM，撤销此前暂缓。现有自有 HTTP/1.1 本地代理、本地 CA 和设置页；HTTP/2、脚本 / 重写、证书自动安装和交换详情 UI 仍未完成。旧记录保留为历史依据，详见 docs/MITM_PLAN.md。


0.31 开发分支补充：规则集合改名已接入原版直接 / 嵌套规则、DNS 与 sniffer 引用转换；仍按单配置存储适配，不能视为共享 provider 数据库完整迁移。源码映射、保留字段与剩余引用缺口见 docs/CONFIGURATION_REFERENCES.md。

0.31 开发分支续补：共享节点 / 策略组改名同步 DNS / NTP、默认节点 / 空组回退和每配置选择状态；保留原版同名策略组与 provider 选择语义，备份重名也复用引用映射。仍是自定义 YAML 存储适配，范围与剩余缺口见 docs/PROXY_REFERENCE_RENAMES.md。

0.31 开发分支续补：节点 / 策略组逐项删除前由后台查询最新依赖并显示原版确认文案，防止迟到结果误弹；仍保留内核校验和回退，不自动改写引用。多选 / 批量与共享 provider 提示尚未完整迁移，见 docs/CONFIGURATION_DELETE_DEPENDENCIES.md。

0.31 开发分支续补：本地代理集合 / 规则集合删除前依赖提示，读取 use、直接 / 嵌套 RULE-SET、DNS / sniffer，区分 fake-IP 规则模式；集合仍按单配置存储，尚非共享 provider SQLite 资源模型，见 docs/CONFIGURATION_DELETE_DEPENDENCIES.md。

2026-11-19 验证更新：用户关闭 AdGuard 后，1320299 同一源码完整串行 **245/245**、默认回环 32/32 与单探针 1/1；无生产传输补丁，证据见 docs/NETWORK_ADGUARD_COMPARISON_2026-11-19.md。此结果不表示未完成的 MITM / 配置功能已完成，也不保证开启过滤后的兼容性。
