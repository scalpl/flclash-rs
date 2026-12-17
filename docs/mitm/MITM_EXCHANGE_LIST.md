# MITM 交换记录列表适配

上游基线：`be84736605527034689c95bf27828ff27d912c5e`。
来源：`lib/features/connection/mitm_exchanges.dart:_pathOf / _millis / _MitmExchangeItem / MitmExchangesView`、`lib/ui/list_item.dart:ListItem` 的默认居中对齐，中文空态来自 `arb/intl_zh_CN.arb:httpCaptureOff`。

## 本批对齐

- 标题为方法和路径 / 查询。带 authority 的 URL 不显示 scheme、host 和 fragment；空路径补 `/`，空查询保留 `?`。相对地址、非 authority URI 和无法解析的值显示原文。
- 副标题优先使用实际错误；没有错误且状态非零则显示状态码；状态为零且没有错误时不额外显示“失败”或“进行中”。进行中但已经收到响应头的记录仍可显示状态码。
- 右侧为进行中提示或耗时，低于 1000 显示整数毫秒，从 1000 起显示一位小数秒。创建时间、上下行大小仍可在交换详情查看，不再拼入列表副标题或挤占右侧耗时。
- 标题 / 副标题最多两行并省略，右侧独立预留宽度。行高随换行变化；单行维持至少 56px。浅深色错误颜色分别适配，提供悬停状态和可访问按钮名称。
- 列表为空时区分“暂无 HTTP 请求”和原版“抓包未开启”；关闭抓包但仍有历史记录时保留列表。
- 点击和右键仍绑定同一摘要 ID / URL / 菜单能力，刷新或淘汰后的旧链接能力沿用既有保护。没有增加第二份记录存储。

## 文件用途

- `src/mitm/list.rs`：纯展示适配及三项行为测试，不依赖 Slint。方法、路径、错误优先级、pending 和耗时边界按上游逐项对齐。
- `src/mitm/detail.rs:millis`：详情与列表共用耗时格式，避免上游更新时出现两套规则。
- `src/mitm_ui.rs:exchange_row`：摘要转换为原生行，统一 ID、URL 和导出 / 生成规则能力。
- `src/worker.rs:mitm_rows`：继续从同一有界捕获队列读取，保留已有显示顺序，仅调用适配器。
- `ui/mitm-exchange-item.slint`：独立原生列表项；标题 / 副标题 / 耗时几何隔离，避免此前长标题盖住右侧文字。
- `src/preview.rs:render_mitm_exports`：使用生产摘要适配器构造纯合成样本；新增宽窄 / 浅深色、两种 pending、长错误 / 长路径、空态和真实指针断言，保留旧菜单 / 详情 / 正文验证。

## 仍有差异

这一批只对齐列表项及基础空态，不能称为完整 MitmExchangesView。当时仍是本项目全局捕获列表；连接级分组、closed / since 生命周期、抓包开启前 / 淘汰记录缺失提示与按连接每 2 秒刷新已于 2026-12-12 在请求页连接详情接入（见 ../../UPSTREAM_SYNC.md“解密连接的 HTTP 请求”），本节列表项仍用于进阶配置 → MITM 的交换记录页。桌面详情侧栏已按 showInSheet / SideSheet 接入，生命周期及剩余嵌套 / 移动差异见 MITM_DETAIL_SHEET.md；完整空态插图、加载 / 错误状态、触摸长按 / 键盘上下文手势和转场尚未全部迁移。

URL 仍通过现有 url crate 解析，特殊或非标准 URI 的容错及规范化不保证与 Dart Uri 完全相同；原始捕获 URL 不修改。界面框架、字体和全局缩放不同，不宣称 Flutter 像素一致。现有 MITM 主窗口最小宽度仍为 1000px；620px 是列表组件的离屏布局验证，桌面详情侧栏已复用原版宽度规则，不能当作主窗口最小宽度已调整。

HTTP/2、WebSocket / QUIC、重写 / map-local / 脚本执行和间歇性回环 10054 仍是独立剩余项。具体验证结果见 ../history/PROGRESS_2026-11-18.md。本批继续放在 port/mitm-live-capture，不替换 dist 或改变用户系统代理 / TUN / 证书 / 原版配置。
