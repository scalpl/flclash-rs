# 交换记录生成模块规则（2026-11-17）

来源：FlClash `be84736605527034689c95bf27828ff27d912c5e` 的 `lib/features/connection/mitm_exchange_menu.dart`、`lib/features/mitm/module_editor.dart` 和 `lib/common/mitm_module.dart`。

## 行为与适配

- `src/mitm/exchange_rule.rs` 对照菜单条件与 `_addMapLocal`：状态非 0 才显示复制响应；非 pending 且正文大小大于 0 才显示复制正文；非 pending 且状态非 0 才显示 map-local。后端再次检查，避免过期菜单绕过条件。
- 拒绝规则使用 originalUrl（空时使用 url），生成 URL 模式时去掉查询与片段并转义正则。map-local 使用最终 URL、状态与 Content-Type，附件名称按本地现有附件去重。
- 完整、已解码、非空响应可以作为二进制附件；截断、仍有 content encoding、缺少或空正文按原版生成空文本草稿，不把不完整 / 压缩字节冒充原文。
- `src/mitm/manager.rs:rule` 打开新建或已有本地模块的编辑器，规则先是待保存的更改。附件留在内存，只有保存任务才写内容哈希文件并加入模块；取消不会保存附件。下载 / 保存冲突仍保留草稿，不覆盖后来写入的同名附件。
- Stash YAML 无法直接追加 INI 节时只复制生成的规则，保持模块原文；远程模块不出现在目标列表，后端也拒绝作为目标。
- `ui/app.slint` 的目标选择冻结交换记录 ID，包含新建及本地模块，长名称省略、较多模块可滚动。`src/mitm_ui.rs` 在成功生成草稿后切换到模块编辑器，草稿与风险确认仍由原模块管理状态负责。
- `ui/mitm-modules.slint` 将生成规则作为未保存更改，未经额外输入也会询问保存 / 放弃；取消确认后仍保留草稿。

## 列表行右键菜单

后续接入 `mitm_exchanges.dart:_MitmExchangeItem` 的 ContextMenuRegion 行为：右键使用摘要立即显示菜单，不为了打开菜单读取正文。行摘要和详情共用 `Menu::from_parts` 的状态条件；菜单固定记录 ID、URL 与状态，不随另一次详情选择或列表清理改变目标。

复制摘要链接不依赖仍然存在的抓包记录或运行中的内核；其它数据操作仍按原版在执行时读取交换快照，已清理则明确报错。菜单位置按点击点放置并限制在窗口内，详情按钮复用同一入口。此批实现 Windows 右键入口，不宣称已覆盖所有触摸 / 键盘上下文菜单手势。

最新全串行 204/206：`.dev/mitm-row-context-checked-20261117.log`。摘要状态和无内核复制链接检查通过；失败是原有事件内核请求 / DNS 等待超时，以及解密回环 TLS 收到 HTTP 400 / 10054。未修改这些网络断言；先前不同网络失败日志继续保留。最初 Slint 减法表达式缺少空格导致编译失败，已修正，日志 `.dev/mitm-row-context-full-20261117.log` 保留。

最终构建 `.dev/mitm-row-context-final-build-20261117.log` 成功；26 个离屏状态与点击断言通过（退出码 0），覆盖摘要直接打开而不请求详情、记录清理后复制保留的 URL、当前详情变化后仍向原记录生成规则，以及窄窗边界。最终画面 `.dev/mitm-row-context-final-preview-20261117/` 已检查，菜单静态文字可完整显示。52 张生成 BMP 逐张比对像素后无损转 PNG，节省 172,503,989 字节；清单 `.dev/mitm-row-context-compression-20261117.json`，故障日志和用户数据保留。

## 验证

- 原模块管理 8/8：`.dev/mitm-exchange-draft-initial-20261117.log`。
- 本批菜单条件 / 规则 2 项、模块草稿 / 附件 2 项通过。MITM 专项 85/86：`.dev/mitm-exchange-draft-tests-20261117.log`，失败为原有普通 HTTP 回环测试的 Windows 10060。
- 全量串行 203/206：`.dev/mitm-exchange-draft-full-20261117.log`。本批新增 4 项通过；配置脚本下载与大上传仍报 Windows 10054，恢复后远程模块补全测试本次也出现下载失败。没有跳过或重试以标绿。
- 最终构建 `.dev/mitm-exchange-draft-target-fixed-build-20261117.log` 成功。18 个导出 / 规则菜单离屏状态与实际点击断言通过，包含固定交换 ID、已有 / 新建目标、状态条件、自动打开编辑器及生成草稿的放弃确认；23 个模块页点击状态回归也通过。最终证据 `.dev/mitm-exchange-draft-target-preview-20261117/` 和 `.dev/mitm-exchange-draft-module-regression-20261117/`。
- 目标菜单初版点击断言失败，最终改为普通滚动菜单列并统一在窗口级回调提交目标后关闭；没有绕过点击断言。中间失败画面、编译诊断和日志保留。96 张生成 BMP 逐张比对后无损转 PNG，节省 324,491,159 字节，清单 `.dev/mitm-exchange-draft-compression-20261117.json`。

## 尚未完成

这里完成菜单与规则草稿保存，不代表重写运行引擎已经具备。URL / 头 / 正文重写、map-local 与 MITM JS 执行仍未接入。普通 `[Rule]` 路由规则与主机列表的已有运行支持见 `MITM_MODULE_ROUTING.md`。
