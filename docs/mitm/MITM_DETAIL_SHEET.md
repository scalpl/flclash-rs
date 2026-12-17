# MITM 桌面交换详情弹层

## 固定来源

- FlClash `be84736605527034689c95bf27828ff27d912c5e`：`lib/features/connection/mitm_exchanges.dart:_MitmExchangeItem / MitmExchangeView / _MitmExchangeDetail`，`lib/features/connection/detail_tabs.dart`，`lib/features/connection/mitm_body.dart`，以及 `arb/intl_zh_CN.arb:httpRequestCleared`。
- 同一提交固定的 Prism 子模块 `63450c0ac0e8e1b2c0f3ed4ad7926dc94e083185`，本地 `.dev/prism-reference` 已核对与 gitlink 一致。`lib/paged_sheet.dart:showInSheet` 在已有 sheet 内推入页面，否则调用 showSheet；`lib/sheet.dart` 在桌面采用 side sheet；`lib/side_sheet.dart` 明确 0.4 / 360 / 560、满高和可点击遮罩关闭。
- `test/widgets/side_sheet_width_test.dart` 明确窗口 700 / 1280 / 1920 对应 360 / 512 / 560，1000 对应 400，并要求宽度随窗口变化、不能减去侧栏后再计算。

## 已接入

交换记录不再挤在列表底部显示详情。点击行立即打开右侧弹层，背景列表及其滚动状态保留；详情未就绪时显示加载状态，只有返回的 ID 与本次打开 ID 一致才展示数据。菜单和正文入口在就绪后才可用，刷新同一 ID 保留概览 / 请求 / 响应标签，重新打开回到概览。

桌面宽度共用 `desktop-sheet-width = clamp(window * 0.4, 360, 560)`，不扣除导航侧栏，满高并随窗口缩放。面板内事件不会穿透到列表或导航；点击遮罩、关闭按钮或 Esc 退出。导出菜单、敏感数据确认和规则目标选择使用已有组件，打开这些弹出菜单不会替换详情弹层；Esc 先关闭顶层菜单，再关闭详情。

详情文本使用原生只读 TextEdit 占满可用高度，去掉页面下部 212px 高度限制及其依赖窗口高度的布局。复制 / HAR 仍从捕获快照读取，显示预览上限未扩大，也不使用截短文本作为导出内容。

正文沿用独立全文 / 图片 / Hex 页面。打开正文后暂时隐藏详情；从正文返回时恢复原详情及当前标签，释放正文快照不会关闭详情。后台列表仍使用标准 ListView；正文页面导致控件重建时，保存其原生 content-y 并在下一轮布局后一次性恢复，不另造虚拟列表。普通切换页面则清掉返回意图，不会在以后回到列表时自动复活弹层。运行时停止、选中 ID 被整体清空时，关闭详情并取消正文返回意图，避免停在永久加载状态。

## 异步与清理

- 缺失记录的打开请求也返回同一选中 ID 和原版“这条请求的记录已清除”，清空旧头 / 正文，标记不存在。详情菜单、标签和正文入口隐藏，不再无限显示加载或继续显示上一条记录的数据。列表摘要自身的旧链接菜单保护不变。
- 正文请求附带本地临时 ticket，只用于 GUI / worker 路由，不进入配置、备份、代理网络请求或日志。用户关闭、换记录、换页面后拒绝迟到结果，避免突然跳入正文页。
- worker 按 ticket 丢弃被取消的正文；旧取消请求不能清掉更新的冻结快照。无 ticket 的既有直接工具调用仍兼容，Base64 导出继续验证正文 sequence，两个标识用途不同。

## 文件用途

- `ui/app.slint`：桌面宽度、独立 popup anchor、模态遮罩、标签和菜单、打开 / 关闭 / 返回以及 ticket 生命周期。独立 anchor 避免同父级 Slint PopupWindow 互相替换；保留已有导出确认。
- `src/worker.rs`：缺失详情也发布结果、exists 标记、清理旧字段、给正文快照带回 ticket、按 ticket 取消。
- `src/mitm_ui.rs:detail_session`：运行时失效时关闭详情 / 取消返回意图；`src/main.rs` 根据匹配的 GUI 请求接受正文，拒绝迟到结果并通知 worker 释放；只接受后才导航。
- `src/mitm/detail.rs`：统一原版记录清理文案；详情快照和三标签规则继续共用。
- `src/mitm/hex.rs`：冻结正文 ticket / 安全丢弃；与原始字节、正文类型及复制 sequence 分离。
- `src/worker_mitm_sheet_tests.rs`：未启动代理 / 内核时连续打开不存在记录，核对选中 ID、空字段和无旧能力；不依赖回环网络。
- `src/preview.rs:render_mitm_exports`：保留复制 / 导出 / 规则 / 列表 / 详情 / 全文 / 图片 / Hex / 查找断言，追加真实关闭、菜单层级、正文返回、取消、记录淘汰、加载与导航状态。
- `scripts/diagnostics/check_mitm_sheet_previews.py`：用 Pillow 读取固定合成截图，检查实际边界和满高遮罩，避免只检查宽度公式却没有验证渲染。只读开发工具，不随程序运行。

## 剩余差异

本批是桌面详情侧栏。原版窄 / 移动布局的底部抽屉、任意层级 SheetPagesNavigator / nested sheet、侧栏 300/200ms 进出与曲线转场、富文本 DetailRow、空态插图、完整代码编辑器及滑动关闭仍未全部迁移。模块草稿仍沿用原有独立编辑页，不把它称为原版完整嵌套导航。

现有 MITM 主窗口最小宽度仍为 1000px；700px 是与上游测试相同的组件离屏验证，不表示应用最小窗口宽度已改变。正文查看页仍有自己的最小宽度规则。

交换记录页仍是全局捕获列表；连接级 TrackerInfo 分组 / closed / since 已于 2026-12-12 在请求页连接详情的“HTTP 请求”标签接入。HTTP/2、WebSocket / QUIC、重写 / map-local / 脚本执行和回环传输异常不因详情弹层完成而解决。工作继续保存在 port/mitm-live-capture，不合并 main、不替换 dist，不操作系统代理 / TUN / 证书库或原版配置。测试及失败证据见 ../history/PROGRESS_2026-11-18.md。
