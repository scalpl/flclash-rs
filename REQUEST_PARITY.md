# 请求页源码核对

> 2026-11-30：请求页已按 v0.9.5 重做为一条连接列表（见 FUNCTIONAL_PARITY.md“请求（连接分段）”）。下表记录的是 be84736 时期“运行中 / 最近请求”表格的核对结果，保留作为历史依据。
>
> 现状（2026-12-30 核对）：请求页有连接、HTTP、DNS 三个分段，对照原版 v0.9.7，见 FUNCTIONAL_PARITY.md 的三行“请求”条目。HTTPS 解密与抓包由 Concord 内核完成，下表“开源内核未实现”“暂缓”的说法已过时。表格样式后来按用户授权恢复为可切换的样式（2026-12-02，见[早期跟进记录](docs/history/UPSTREAM_SYNC_TO_0.9.5.md)）。历史保留策略（通常 1000 条，滚离时最多 2000 条）仍适用。

核对日期：2026-11-07；FlClash 基线 `be84736605527034689c95bf27828ff27d912c5e`。
本表区分“上游无实现”和“本项目未完成”。请求展示与操作多数有完整实现；MITM 只有界面 / 协议，当前开源内核缺少处理器，不能算完整实现。此项纠正 0.8.0 的笼统说明。

| 功能 | 上游入口 | 本项目适配 / 状态 |
| --- | --- | --- |
| 运行中 / 最近请求标题下拉、搜索、关闭全部 | `lib/views/connection/requests.dart` | `ui/app.slint`、`src/request_ui.rs`；侧栏默认来源持久化，仪表盘显式打开某一来源不改默认值。规则保留在工具入口；0.23.0 日志入口由“日志输出”控制，开启后在侧栏和工具显示 |
| 自动卡片 / 表格 | `lib/widgets/record_table.dart` | 内容区小于 720 逻辑像素为卡片，其余表格。不是窗口物理像素；720 下限允许 Windows 窗口实际缩窄 |
| 表格列与信息密度 | `lib/features/connection/tracker_info_table.dart` | 720 / 1000 / 1200 断点；最近请求的时间、规则列，宽表累计流量、协议，详细活动表时长；36 像素表格行 |
| 速率与稳定顺序 | `tracker_speed_ranker.dart` | `src/requests.rs`；500ms 最小采样间隔、0.5 平滑、对数桶、桶内保留前序位置、流量 / 开始时间 / ID 回退；活动页每秒轮询 |
| 组合筛选、关键词 | `lib/models/record_filter.dart`、`lib/widgets/record_filter.dart`、`lib/common/search.dart`、`lib/models/common.dart` | `src/request_view.rs`；同维度 OR、跨维度 AND；全部空白分词同时匹配、忽略大小写；协议 / 规则 / MITM 选项，最常见 12 项与已选保留；规则 / 代理链点击加入筛选 |
| 分组 | 同上、`tracker_info_list.dart` | 菜单沿用“分类 → 无 / 应用 / 主机 / 规则 / 出口”；组的首次出现顺序，折叠和数量，分组方式持久化 |
| 排序与列宽 | `record_table.dart`、Prism `lib/table_layout.dart` | 三态排序；数字 / 时间先降序；列边界拖动即时预览、释放保存，双击或表头右键菜单重置。活动 / 最近各自保存列宽；缩窄时按原规则缩放 |
| 卡片字段 | `tracker_info_item.dart`、`lib/widgets/record.dart` | 时间、协议 / MITM、活动速率、主机端口、目的 IP、规则、完整反向代理链、进程 / 来源端口。国家和分组图形复用原版 Twemoji 导出资源 |
| 记录菜单 / 详情 | `tracker_info_item.dart` | 有主机 / 目标时显示对应复制项；复制目标含端口；仅活动记录可关闭。详情保留基本、地址、地区 / ASN、特殊规则 / 代理、DNS 模式、完整代理链；使用只读文本适配，内容可选择复制 |
| 最近请求完整事件 | `core/hooks.go`、`core/request_traffic.go` | `src/event_core.rs`、`src/history.rs`；真实事件保存短连接及最终流量，原始元数据和代理名不再从展示字符串反解 |
| 最近记录自动跟随 | `requests.dart`、`tracker_info_list.dart`、`lib/common/fixed.dart` | 跟随最新、滚离后保留阅读锚点与被上游裁去的历史前缀（最多 2000）、恢复跟随；通常历史保留 1000 |
| MITM 解密 / 排除域名及 HTTP 请求标签 | `tracker_info_item.dart` 的 `_MitmHostSection`、`mitm_exchanges.dart`、`lib/views/config/mitm.dart` | **上游有界面与协议，开源内核未实现**：`core/common_test.go:mitmAbsent` 明确记录无 MITM，`core/method.go` 未注册 `mitm.*` 处理器，`lib/common/constant.dart:FEATURE_MITM` 默认关闭。用户已确认暂缓补写 MITM。当前只展示已有 MITM 标记和筛选 |
| 行插入 / 消失的过渡动画 | `TrackerInfoAnimatedList`、`record_feed_list.dart` | **上游已有，动效尚未等价**；当前为 Slint ListView 更新与稳定模型身份。字段、筛选、顺序和操作共用适配层 |
| Android 应用包图标 | `tracker_info_item.dart` 的 `showIcon` | 上游仅 Android 且 always 进程模式启用；Windows 本轮不适用，不以伪造图标代替 |

请求业务规则集中在 `src/request_view.rs`，UI 映射集中在 `src/request_ui.rs`；内核与事件线程只传递可跨线程的数据，不传递 Slint 模型。显示偏好进入本项目 ZIP 备份，旧备份缺少此字段仍可读取。更新上游时先比对本表入口及其调用方，再更新规则和离屏检查。

验证使用合成域名 `example.invalid`、文档保留 IP 与假进程；`--render-request-preview` 不启动内核、不联网、不打开桌面窗口、不写真实剪贴板。完整业务和真实核心回归见 `docs/history/VALIDATION.md`。
