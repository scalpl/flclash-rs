# MITM 模块管理接线记录

参考提交仍为 FlClash `be84736605527034689c95bf27828ff27d912c5e`。

## 模块动作与后台任务

- `src/mitm/manager.rs` 对应原版 `providers/actions/mitm_modules.dart` 和 `features/mitm/module_editor.dart`。由 worker 串行处理索引 / 正文提交，下载线程仅准备正文 / 资源，不从线程直接修改模块索引。
- 本地创建 / 编辑、文件 / URL 导入、远程更新、删除、排序、参数、附件、脚本确认均有实际处理；网络与资源下载在独立线程，界面线程不读文件或下载。
- 下载结果在提交前核对模块是否仍存在、同步地址及原正文是否变化。参数读取当前行，保留下载期间的用户修改。编辑器保存失败仍保留草稿；不能将旧结果复活成已删除模块。
- 参数变化引入的新资源可以排在当前更新之后；资源补全只合并新资源，不用旧快照覆盖下载期间添加的附件。
- 脚本确认包含冻结的模块 ID、序列号与声明 / 资源范围。确认期间代码变化时要求重新确认；取消不会开启。解析或保存模块均不执行 JS。
- 自动更新遵循原版 `mitm.enable`、`geo-auto-update`（默认 false）和 `geo-update-interval`（默认 24 小时）；正文 / 已知资源缺失时，即使自动更新关闭也尝试修复。缺少正文的本地模块没有远程来源，不能自动找回。
- 仅在任务队列和运行任务都为空时清理无引用资源，不与下载中的临时资源争抢。

## 安装链接与编辑辅助

`src/mitm/module/links.rs` 对照 `lib/common/mitm_module.dart`，解析 HTTP/HTTPS、Surge、Loon、Shadowrocket、Stash/Clash、Quantumult X 安装链接；仅导入其中的模块 URL，不把节点订阅 / 其它资源混入。还移植了 URL 转拒绝 / map-local 规则、附件命名和 INI 节追加辅助；这些辅助已在后续批次接入交换详情菜单（`../mitm/MITM_EXCHANGE_RULES.md`）。

## 当前验证

- 安装链接 / 附件名 / 规则编辑辅助 3/3：`.dev/mitm-manager-compile-20261117.log`。
- 后台动作 4/4：`.dev/mitm-module-ui-compile-fixed-20261117.log`，覆盖编辑冲突、删除中的结果、脚本确认失效、导入期间继续打开编辑器。
- 模块 UI 已接入工具 → MITM → 模块，独立 Slint 组件与 Rust 显示适配层分开；新建 / 编辑、URL / 文件导入、更新 / 删除、参数、附件、排序、解析分组与跳过原因均接实际动作。
- 新增无内核 worker 命令测试、缺失远程正文修复、完整文件导入 / 参数 / 附件 / 排序 / 删除测试。当前全量 **189/190**：`.dev/mitm-modules-ui-acceptance-20261117.log`，唯一失败是已有配置脚本下载的 Windows 10054；没有跳过、重试或放宽断言。前两轮全量 187/188（大上传 10054）与 188/189（配置脚本 10054）日志保留。
- 模块缺失正文的行为补齐原版 `providers/state/profile.dart:mitmModuleSources` 与 `providers/mitm.dart:mitmModuleDetails`：缺失模块暂不参与规则汇总，详情仍可打开；后台恢复后重新应用。
- `Proxy::set_decrypt` 在线替换主机表，监听地址和交换历史保留；原有解密集成测试改为先启动空表、再在线加入主机并检查捕获，已包含在本轮回归。
- 离屏真实点击已验证添加菜单、行开关 / 详情 / 更新、保存 / 保存失败保留草稿、取消退出时选择“取消”后继续编辑、放弃更改、脚本取消 / 确认及冻结 ID / 序列号。脚本提示在编辑期间延后，返回页面不会重新弹出旧编辑器。
- 深浅色、620px 窄窗口、长名称、参数 / 解析内容滚动已人工检查。修正深色主按钮对比度和模块错误提示重复挤压编辑器的问题。预览入口 `--render-mitm-modules-preview`，不启动桌面窗口、worker 或网络。
- 最终离线构建 `.dev/mitm-modules-states-final-build-20261117.log` 成功；23 张离屏状态及点击断言通过（退出码 0），证据 `.dev/mitm-modules-states-final-preview-20261117/`。包含空列表、更新中禁用控件和 bool / input / select 参数；已检查参数页和更新中状态。
- 本批 76 张生成 BMP 逐张比对像素后无损转 PNG，仅删除对应 BMP，节省 252,623,941 字节。清理清单 `.dev/mitm-module-preview-compression-20261117.json`；原始失败日志及用户数据保留。

## 实现边界

模块管理与运行能力分开。模块主机列表的代理接线在界面批次中完成；普通 `[Rule]` 的 mihomo 配置注入及自有内核更新已在后续批次完成（`../mitm/MITM_MODULE_ROUTING.md`）。URL / 头 / 正文重写、map-local、MITM JS、定时脚本执行及 HTTP/2 / WebSocket / QUIC 仍待实施。原版声明了相关 RPC，但固定参考内核没有这些方法的处理器，当前 Rust 适配仍不会假装调用成功。

后续批次已接 RS 本地 / WebDAV 模块备份恢复，见 `docs/mitm/MITM_MODULE_BACKUP.md`。原版 SQLite 互通、完整拖放排序、富文本编辑器与全部测试样例仍未完成。详细剩余清单继续维护在 `docs/mitm/MITM_MODULE_PORT.md`。
