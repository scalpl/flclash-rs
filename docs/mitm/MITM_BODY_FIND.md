# MITM 正文只读查找

上游基线：`be84736605527034689c95bf27828ff27d912c5e`。本功能属于 `port/mitm-live-capture` 工作分支，未合并 main、未替换 dist。

## 来源与文件用途

- `lib/pages/editor.dart:FindPanel`：查找栏、区分大小写、正则、前后导航、只读时隐藏替换，以及 440px 内宽断点。
- `plugins/code_forge/lib/code_forge/find_controller.dart`：默认不区分大小写、不启用正则 / 全词，多行 ECMAScript 正则、无效表达式返回空结果、循环导航、异步结果过期处理。
- `plugins/code_forge/lib/code_forge/keyboard_shortcuts.dart`：Ctrl+F / Ctrl+H；只读正文仅查找，不显示替换。
- `plugins/code_forge/lib/code_forge/controller.dart`：只将 CRLF 显示为 LF，保留单独 CR。
- `src/mitm/find.rs`：不依赖 Slint 的查询、UTF-16 到 UTF-8 偏移转换、串行后台任务、取消和导航；四项专项测试。
- `src/mitm_find_ui.rs`：快照生命周期和 Slint 属性桥接。查询运行时才启动 40ms 定时器，空闲停止；旧快照结果不能覆盖新内容。
- `ui/body-text.slint`：只读原生 TextEdit、查找栏和响应式两行布局。`ui/icons/chevron-up.svg` 是现有向下 SVG 的镜像路径，避免软件渲染器忽略图像旋转。
- `src/mitm/hex.rs` / `src/mitm_ui.rs`：冻结正文及导出原始字节，切换 / 清理快照时重置查找。
- `src/preview.rs:render_mitm_exports`：合成正文、实际键盘 / 指针输入及离屏断言，无用户桌面操作。

## 已移植行为

正文全文页的搜索图标或 Ctrl+F 打开查找；Ctrl+H 在只读页同样只打开查找。Enter / Shift+Enter 及上下箭头循环切换匹配，显示当前位置 / 总数，原生选择滚动到当前匹配。Escape 或关闭按钮关闭栏、清除匹配并保留同一快照的查询及选项；重新打开可继续查询。切换正文快照、离开正文页或清理内容时取消旧查询并清除旧结果。

普通查询转义正则符号。正则使用现有 QuickJS 引擎的 ECMAScript 语义及 gm / gmi 标志，对齐上游 Dart 默认非 unicode 的多行查找；支持 lookbehind。无效表达式显示无结果。UTF-16 匹配偏移按字符边界向上转换到原生 TextEdit 所需 UTF-8 字节偏移，包括中文和代理对；零宽匹配向前推进以免死循环。全词规则保留在逻辑层，上游本查找栏未暴露全词开关，因此本页也不新增按钮。

正文显示的 CRLF 规范化不修改原始抓包字节、十六进制或 Base64。没有查询 / 正文日志，也不使用网络或临时正文文件。

## 执行边界与剩余差异

每次查询在后台独立 QuickJS Runtime 执行，最多一个运行任务和一个待执行的最新查询，取消由 generation 标识和引擎中断处理器完成。单次查询限 5 秒、Runtime 内存限 256 MiB，限制触发显示失败 / 超时；这是查找任务上限，不是常驻占用。改变查询不为每次输入无限创建并发线程。关闭后旧任务只等待取消收尾，不会恢复已关闭结果。

目前只有当前匹配使用原生选择高亮，尚无 CodeForge 的全部匹配高亮；起始位置依据上次查找位置，不能读取用户手动移动的任意光标位置。没有完整代码高亮、行号、折叠或通用配置编辑器的搜索替换。按钮有可访问名称，悬停提示仍未移植。上述差异不能称为完整 EditorPage 移植。

HTTP/2、重写 / map-local / MITM 脚本执行和真实回环网络失败仍是独立缺口，不因查找功能完成而消失。详细验证和失败证据见 `../history/PROGRESS_2026-11-18.md`。
