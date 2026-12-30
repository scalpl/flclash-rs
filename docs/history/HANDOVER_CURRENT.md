# 当前开发交接

2026-12-30 更新，对应 0.39.0-beta.7。上一版见 [12 月 21 日交接](HANDOVER_2026-12-21.md)。

## 分支与版本

| 分支 | 用途 | 现状 |
| --- | --- | --- |
| `port/upstream-096` | 功能移植，对照 FlClash v0.9.7（`d488ab6`）、Prism `c661c80`、Concord `75f4014` | 测试版 0.39.0-beta.7（2026-12-26 发布，标签 `v0.39.0-beta.7`） |
| `port/mitm-live-capture` | 0.38 发布线，对照 v0.9.5，只修 bug 和安全问题；推到 GitHub 时对应 `main` | 正式版 0.38.3（2026-12-26 发布） |

三个远端：origin、yit、github，推送后用 `git ls-remote` 核对。原版到 2026-12-30 为止，v0.9.7 之后只有两个官网提交。

查看原版源码：`git -C .dev/flclash-reference show v0.9.7:<路径>`；Prism 在 `.dev/prism-reference`，Concord 源码在 `.dev/concord-ref`。

## 构建与测试

- 先执行 `. .\scripts\env.ps1`，再 `cargo build --offline --locked`。从零编译约 15–25 分钟；改动 `.slint` 或 `.po` 会重编 `flclash-ui`，约 8–15 分钟；只改 Rust 约 3–5 分钟。
- 全部测试：`cargo test --offline --locked -- --include-ignored`。要让真实内核测试使用 Concord，把 `FLCLASH_RS_CONCORD` 设为 `.dev\concord-dist\75f4014\concord.exe` 的完整路径。2026-12-25 在 `eb161a2`（beta.7 的代码）上为 35 + 733 项通过。
- 界面改动用 `--render-…-preview <目录>` 离屏检查，入口在 `src/main.rs` 与 `src/preview.rs`。不要用未知参数启动程序，那会打开真实窗口。
- 改动菜单或弹层后，编译一次再运行 `python scripts/check-menu-actions.py`，找出点了没反应的菜单项。Slint 1.18.1 里，弹层中 `if` / `for` 行先 `close()` 再做别的事，后面的动作会丢失，要经弹层外声明的回调处理。
- AdGuard 或虚拟网卡开着时，回环测试可能随机失败，不一定是回归。

## 发版

1. 改 `Cargo.toml`、`Cargo.lock`、`README.md` 的版本号，把 CHANGELOG 的“未发布”改成版本标题，写 `packaging/release-notes/v<版本>.md`。
2. 提交、打轻量标签 `v<版本>`，把分支和标签推到三个远端。
3. GitHub Actions 的 `release.yml` 编译（测试版约一小时）并把安装包、便携版和 SHA256SUMS 上传到 git.eula.uk 的草稿，由用户检查后发布。

## 剩余工作

功能缺口与偏差以[功能迁移清单](../../FUNCTIONAL_PARITY.md)为准，概括如下。

- 界面：窄窗口打开子页的滑入动画、Tailscale 场景图的动画、MITM 弹层的加载角标、拖动卡片的倾斜与阴影、液态玻璃、自绘标题栏。Slint 1.18.1 的软件渲染器不支持旋转和缩放。
- 文字：内核与系统返回的错误、日志和正文保持原样；约 1300 条译文未经母语者校对。
- 实测：见 [Windows 验收清单](../WINDOWS_ACCEPTANCE.md)的“测试版实测步骤”。虚拟网卡、Tailscale 登录与出口节点、证书安装与移除、安装包升级与卸载都没有在真实环境验证。
- 许可材料：`licenses/` 只收录了单独登记的组件，见 [licenses/README.md](../../licenses/README.md)；程序静态链接的其余 crate（正常依赖共 373 个，含本项目自身）还没有汇总许可文本。
- 搁置或不做：代码签名（用户 2026-12 表示再议）、内置代码编辑器（改用外部编辑器）、子规则分类。

## 目录速查

| 位置 | 用途 |
| --- | --- |
| `src/`、`ui/` | Rust 业务、平台适配与 Slint 界面 |
| `helper/`、`tests/` | Windows 服务辅助程序与测试样本；模块内测试在各源文件中 |
| `scripts/`、`.github/workflows/` | 环境、构建、打包脚本与 CI |
| `packaging/`、`licenses/` | 安装包资源、发布说明与许可材料 |
| `docs/` | [文档索引](../README.md)、设计说明与历史记录 |
| `.dev/`、`target/` | 工具链、上游参考与 Cargo 产物，不入库。清理时保留工具链、参考源码和 `concord-dist` |
| `core/`、`data/`、`dist/` | 运行内核、私人运行数据、打包输出，不要覆盖 |
