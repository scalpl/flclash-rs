# 策略组显示与测速核对

日期：2026-11-07；FlClash 参考提交 `be84736605527034689c95bf27828ff27d912c5e`，Clash.Meta 子模块提交 `024245dc72bc92f48237f865119afe0cd53ac9e6`。此后的测速与策略组变化（v0.9.4 起）记在 UPSTREAM_SYNC.md 各版本跟进节，现状以 FUNCTIONAL_PARITY.md 为准。

| 项目 | 原版依据 | 本项目适配 |
| --- | --- | --- |
| 完整节点与网格范围 | `lib/views/proxies/list.dart`、`common.dart` | `src/proxies.rs` 移除旧 1000 行截断；Rust 计算完整行数和高度，显式传入滚动容器；列数与实际组宽共用计算 |
| 大组背景绘制 | 原版 Sliver 组合与背景装饰 | `ui/app.slint` 将圆角端帽和可视范围内的背景填充分开，避开 Slint 1.18.1 软件渲染器的 16 位几何转换限制；节点投影保留完整数据 |
| 返回页面的数据 | 原版 Provider 保存状态 | `src/main.rs` 保留策略组模型；仅应用当前策略组页的快照，忽略其它页面的迟到空投影。隐藏后保留组缓存，继续降低刷新频率 |
| 首次连接与刷新 | 原版各数据 Provider 独立更新 | `src/worker.rs` 缓存存在时先发布；随后刷新内核数据。连接记录只在仪表盘 / 请求页读取；内存流改为后台采样，结果有会话代号校验。初次数据未返回时显示加载提示 |
| 延迟解析 | `lib/common/compute.dart`、`providers/state/proxies.dart` | `src/delay.rs`；逐层解析组选中节点及末级组测试 URL，缺省回退页面组 / 全局 URL；按照 URL + 节点保存，避免不同测试地址混用结果 |
| 并发与进度 | `providers/actions/proxies.dart`、`maxConcurrentDelayTests` | 默认 8000ms、最多 32 个后台任务，键去重，区分排队 / 运行中；批量完成后更新排序 / 隐藏快照；单节点测试保留旧顺序。操作队列继续处理切组与搜索 |
| 延迟结果 | `core/delay.go`、`core/hooks.go`、`adapter/adapter.go` | 原版 RPC `proxy.testDelay` 和 `delay` 通知保留正值、-1 超时、-2 失败，空回复保留旧值。HTTP 兼容模式只导入明确带 URL 的 `extra.history`，不使用无来源 URL 的通用最后一条 history；HTTP 接口对失败原因的信息较少 |
| 通知隔离 | `core/hooks.go` | 延迟通知进入独立、按键合并的有界缓冲（8192 个键），主动测试还会处理 RPC 回包。请求 / DNS 原有队列不承担测速通知，丢弃计数保持其原有含义 |
| 搜索 | `lib/common/search.dart`、`Proxy.searchFields` | 名称及类型的多关键词同时匹配；整组测试匹配当前搜索结果，测试目标按最终 URL / 节点去重 |
| 三种布局的节点测速 | `card.dart:proxyDelayTest` | 测速回调包含节点所属组，列表中测试其它组也使用正确 URL；排队时吸收测速区域点击，避免落到卡片选择操作；离线控件禁用 |

0.30.0 已接入节点右键加入共享本地池和 pinned 独立显示 / 上下文选择；节点实际使用与首选分别显示。基础自定义配置管线已接入，完整协议表单和整份导入仍缺，见 CONFIGURATION_PARITY.md。600ms 防抖、连接处理偏好及全局超时设置已在 0.11.0 补齐，HTTP 兼容边界见下文。

MITM 的界面与协议在原仓库中存在，但该开源提交的 `core/method.go` 未注册 `mitm.*`，`core/common_test.go:mitmAbsent` 明确记录此核心未实现 MITM；`FEATURE_MITM` 默认关闭。用户已确认暂缓 MITM，不能把界面声明当作可复用的内核实现。

策略组图标：按 `widgets/icon.dart` CommonTargetIcon 与 `views/proxies/list.dart` _GroupIcon，列表模式组标题在“色块”（6px 内边距）与“纯图标”样式下显示组的 `icon`，加载前或失败时显示首字符；远程图标由后台线程经本程序代理下载，按 192px 解码，磁盘缓存上限 64 MiB、单个 4 MiB，同一会话每个地址只请求一次；不支持 ICO。策略组表单的图标选择器与图标集见 FUNCTIONAL_PARITY.md。

验证入口：`--render-proxy-regression OUTDIR` 使用 1103 个合成节点，三种布局分别滚动并实际点击最后节点，同时渲染排队 / 运行图标；`worker::proxy_regressions` 使用隔离控制器，验证慢内存流不阻塞连接及缓存切页、慢测速不阻塞切组、不同 URL 的结果隔离。全部为离屏 / 测试配置，不操作用户桌面或生产节点。

## 2026-12-19 代理搜索（v0.9.6）

- 搜索节点名和类型，忽略大小写，多个词需全部命中。每个词可以命中不同字段。组名不参与匹配。
- 标签页、下拉菜单和分组列表只展示命中组，组内数量按搜索结果计算。先筛选关键词，再应用隐藏超时设置。组测速使用搜索范围。
- 当前组未命中时临时选取首个命中组。定位使用当前显示组。清空关键词后恢复先前的组，手动切换仍会保存。零命中保留侧栏代理入口。
- 使用 --render-proxy-regression 生成 proxy-search-empty、proxy-search-narrow 以及三种布局的 1103 节点首尾帧。离屏数据均为模拟节点。

## 0.10.0 按配置恢复策略组状态

- 对应 `models/profile.dart` 的 `currentGroupName`、`selectedMap`、`unfoldSet` 及 `providers/actions/proxies.dart` 的更新 / 失败回滚。Rust 在每份 Profile 中保存独立的当前组、展开组和手动选择；使用最新元数据更新，避免覆盖订阅设置。旧 JSON 缺失字段按空状态读取，本项目 ZIP 备份自动随 Profile 往返。
- `common/task.dart` 的 `profile.store-selected=false` 同样在生成运行配置时固定；选择不依赖内核跨配置共享的组名缓存。
- 原版事件内核启动和重新加载时把目标配置的 selected-map 传入 `config.setup`，直接复用 `core/proxy.go:patchSelectGroup`。恢复发生在 provider 载入之前；原版 `core/hub_test.go:TestPatchSelectGroupRestoresASelectionWithoutValidatingIt` 说明过期节点名由内核安全回退到首个节点。没有以“当前成员未加载”丢弃保存选择。
- HTTP 兼容模式只能在加载后对已存在的成员恢复；当前尚不追踪晚到 provider 的选择恢复。这是兼容边界，不能宣称和原版 setup 协议相同。连接已有外部内核时不自动套用本地选择；手动应用配置才恢复。
- 选择成功后持久化；写入失败恢复内核旧选择，保存的配置状态不变。应用失败恢复旧 YAML 和旧配置选择；订阅更新、覆写更新、删除活动配置后切换也使用目标状态。
- 当前手动选择仍由工作线程串行调用；本轮没有冒充迁入原版按组防抖和连接重置偏好。
- 自动组的 `fixed` 表示手动覆盖，`now` 表示当前实际选路，两者可能因存活检查而不同；恢复和取消通过固定字段验证，继续由原版内核决定可用节点。原版 card.dart 的 pinned / inUse 徽标（图钉 / 对勾）与右键“选择 / 首选 / 添加到本地代理”已迁移。

## 0.11.0 选择防抖、连接处理和超时偏好

- 原版 `common/function.dart:Debouncer` 默认 600ms，`providers/actions/proxies.dart:changeProxyDebounce` 按组保留最后选择。适配为 `src/selection.rs:Queue`：每组独立截止时间，连续点击覆盖待提交值；Selector 立即高亮待选项，计算组保留实际 inUse，600ms 后由工作线程串行调用原版选择接口。RPC 在工作线程执行，未宣称为并行选择任务。
- 切换 / 应用配置、发起依赖当前选择的测速、保存覆写、备份及正常退出前处理待选任务；断开失败或内核退出时清空。持久化仍在实际选择成功后执行，写入失败恢复旧选择；这是 Rust 事务适配，与原版提前写入再回滚的时间点不同。
- 原版 `actions/proxies.dart:changeProxy` 只在 Changed 为真时执行连接处理：`closeConnections=true`（默认）调用 `connection.closeAll`，false 调用 `connection.reset`。直接复用原版 `core/connection.go`；失败只记录连接处理错误，不撤销已成功的节点选择。
- HTTP 兼容模式比较刷新前后的实际 now；开启时 DELETE /connections，关闭时保留现有连接。HTTP 没有 resolver.ResetConnection 等价接口，不能把关闭所有连接冒充内部池重置。
- `views/config/general.dart:DelayTestTimeoutItem`、`common/constant.dart` 提供 500 / 1000 / 2000 / 5000 / 8000 ms，默认 8000；新增常规设置控件，应用偏好独立保存并随 ZIP 备份往返。旧设置缺少字段按默认读取，旧备份缺少字段时保留本机现有偏好。
- `src/delay.rs` 每个排队任务捕获发起批次的超时，不在稍后调度时套用新设置；后续批次读取新偏好。
- 原版事件内核通过 `CoreOptions.delay-test-timeout` 在初次 setup 前设置 provider 默认超时；改动时走 config.update，Session 保留值以供后续 setup / reload 使用。主动节点 / 整组测试同时使用显式 timeout 参数。
- 离屏测试真实点击关闭连接复选框、打开超时菜单并用键盘选择 500ms，同时检查浅深色及窄窗口。真实内核测试持有一条本地请求，确认 reset 保留请求、closeAll 清空连接；HTTP 502 等失败状态属于请求被关闭的正常结果。
