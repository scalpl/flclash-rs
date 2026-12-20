# 当前开发交接

2026-12-20 更新。开发分支 `port/upstream-096`，最近代码提交 `d7455d5`。**完整 Debug 和 Release 构建均失败，尚未完成发布验收。** 先看下方构建记录，再按 [Windows 验收清单](../WINDOWS_ACCEPTANCE.md) 复查。

## 构建记录

| 目标 | 本机结果 | 日志（不入库） |
| --- | --- | --- |
| flclash-ui Debug / Release | 均通过，仅覆盖 UI 子包 | `.dev/desktop-ui.log`、`.dev/desktop-rel-ui.log` |
| 完整 Debug | E0599，`src/backdrop.rs:38` 使用了当前 slint::Color 没有的 `to_argb_u32()` | `.dev/desktop-debug.log` |
| 完整 Release | ring 0.17.14 编译 curve25519.c 时 zig-cc.cmd 返回 1，报 Unexpected，根因待查 | `.dev/desktop-release.log` |

最近一次整套回归在托盘重试补改之前，29 + 694 项通过。补改后离线构建通过，tray 过滤命中 9 项，其中含无关匹配，真实桌面用例未启用。这些结果不覆盖下方本地改动。

## 从哪个版本接手

- 开发线对照 FlClash v0.9.6（`dc3f620`）、Prism UI `be311026` 和 Concord `1a5fa60285bc2a864a5cd539c55a81f13b31eba0`。用 `git -C .dev/flclash-reference show v0.9.6:lib/views/theme.dart` 可直接查看指定版本。
- 0.38 维护线 `port/mitm-live-capture` 对照 v0.9.5，仅处理缺陷和安全修复。此次没有发布或打标签。
- 已提交的桌面改动包括仪表盘趋势与拖动放大、用户代理及筛选预设、原版备份视图与旧网络字段、托盘失败重试及 DirectWrite 字体加载。逐批证据见 [12 月 20 日记录](HANDOVER_2026-12-20.md)。

## 本地工作区快照

以下改动仅存在于本机。只拉取文档提交的开发者没有这些文件变更。继续前先比对 `git status -sb` 和 `git diff`，另查未跟踪文件。

| 范围 | 文件和行为 | 待确认 |
| --- | --- | --- |
| 侧栏材质 | `Cargo.toml`、**未跟踪的 `src/backdrop.rs`**、`src/main.rs`、`ui/app.slint`。对照原版 `lib/common/window.dart` 和 `plugins/rust_api/rust/src/window/windows/style.rs` 接入 Windows 窗口材质 | 提交代码时单独加入新文件。验证实际透明度、主区遮挡与失败回退 |
| 主题存档 | `src/appearance.rs`、`src/upstream_backup.rs`、`src/upstream_export.rs` 映射 `themeProps.sidebarBlur` | 旧档缺字段、启用和关闭后的往返 |
| 设置页 | `ui/app.slint`、`src/main.rs`、`src/preview.rs` 增加敏感输入遮罩、Tailscale 密钥回填与离屏检查 | 取消、重新打开、未改动保存和切换配置 |
| 策略组 | `src/proxies.rs` 在单次查询中复用共享节点匹配结果，保留组内位置 | 刷新与连续搜索的正确性、耗时和内存 |

## 目录速查

| 位置 | 用途 |
| --- | --- |
| `src/`、`ui/` | Rust 业务、平台适配与 Slint 界面。离屏入口在 `src/preview.rs` |
| `helper/`、`tests/` | Windows 服务辅助程序与测试样本。模块内测试也在各 Rust 源文件中 |
| `scripts/`、`.github/workflows/` | 环境、构建和打包脚本，以及 CI 发布流程 |
| `packaging/`、`licenses/` | 安装包资源与许可材料 |
| `docs/` | [文档索引](../README.md)、设计说明、MITM 记录与历史交接 |
| `.dev/`、`target/` | 本地工具链、上游参考、缓存与日志，以及 Cargo 产物。清理前确认无构建任务，保留工具链和参考源码 |
| `core/`、`data/`、`dist/` | 运行内核、私人运行数据、打包输出。测试使用隔离目录，不覆盖用户配置或已有发行包 |

## 后续范围

先恢复完整构建，再验收桌面、设置和性能。之后核对原版客户端导入、服务与 TUN、Tailscale 登录和出口选择、模块批量更新。MITM 的 HTTP/2、WebSocket 升级、QUIC、重放和内容类型仍需逐项核对。界面还需跟进液态玻璃、导航栈、标题栏和部分本地化。详细范围以[功能迁移清单](../../FUNCTIONAL_PARITY.md)为准。

保留已确认的外部编辑器方案和第三种折叠策略组风格。原版 macOS 专属的托盘分组、网速标题和单色图标不列为 Windows 缺陷。更多目录和历史验证见 [12 月 19 日交接](HANDOVER_2026-12-19.md)。
