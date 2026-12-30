# FlClash RS 0.39.0

Rust + Slint 编写的 Windows 原生桌面客户端，以原版 [chen08209/FlClash](https://github.com/chen08209/FlClash) 的源码为依据迁移功能与交互。界面为 Slint 本地绘制，不依赖 Flutter、Electron 或 WebView。

这是仍在完善的重写，尚未覆盖原版全部功能，缺口见 [FUNCTIONAL_PARITY.md](FUNCTIONAL_PARITY.md)。当前版本 **0.39.0**，在 [发布页](https://git.eula.uk/scalp/flclash-rs/releases) 下载；各版本变化见 [CHANGELOG.md](CHANGELOG.md)。

## 分支

- `port/upstream-096`：当前开发与发布分支（0.39 起），跟进原版 v0.9.7，内核为原版的 Concord。跟进记录见 [UPSTREAM_SYNC.md](UPSTREAM_SYNC.md) 的“v0.9.7 跟进计划”。
- `port/mitm-live-capture`：0.38 发布线，只修 bug 与安全问题。

开发分支的构建、测试和待办见[当前交接](docs/HANDOVER.md)。0.39.0 相对 0.38.3 新增的主要功能：

- 随包内核换成原版的 Concord：HTTPS 解密、抓包和 MITM 模块由内核完成，支持 HTTP/2 与虚拟网卡流量。
- Tailscale 组网、流量统计、出站 IP 纯净度评分、内存趋势卡，以及两列和四列仪表盘的卡片编辑。
- 页面与弹层改用原版 v0.9.7 的分组列表；可用 Tab、方向键和回车操作；窄窗口的子页可逐级返回。
- 在「工具 → 常规 → 入站」启用自管 Concord 的外部控制器后，可选择「允许跨域访问」。默认关闭。开启后网页面板可从任意来源访问回环控制器，仍需密钥。关闭后不再允许跨域请求。
- 「工具 → 资源」列出远程图标集、规则集、脚本和模块。右键可同步单项或复制链接。启动后及每 20 分钟检查一次是否到期，间隔按小时设置。规则集按源文件修改时间判断，定时刷新要求内核已连接。模块另行扫描，批量更新后可能需要确认。

## 安装

发布页提供两种下载，任选其一：

- **安装版**（`…-setup.exe`）：装到 Program Files。“关于”页发现新版本后可直接下载、校验并安装，完成后自动重新打开。数据在 `%APPDATA%\FlClash-RS`；首次启动会复制上次运行的便携版的数据（原数据保留），请先退出便携版。
- **便携版**（`.zip`）：解压后运行 `FlClash-RS.exe`，`core` 目录需与程序放在一起。有新版本时只提示，需手动更新。数据在程序同级的 `data`。

也可用环境变量 `FLCLASH_RS_HOME` 指定数据目录。

从原版切换时，先确认本程序的内核已连接，再退出原 FlClash，最后在本程序开启“系统代理”。

## 首次使用

还没有配置时，点仪表盘的启动按钮，或在「工具 → 内核连接」中点“导入 FlClash 配置副本并启动”：

1. 读取 `%APPDATA%/com.follow/clash/config.yaml`，保存为本程序的独立配置副本，不改写原版配置。
2. 复制必要的本地地理数据库和 provider 缓存，并把缓存路径指向新数据目录。
3. 为独立内核选择空闲端口，优先用控制器 `127.0.0.1:19090`、代理 `127.0.0.1:17890`。
4. 生成随机控制器 Secret，用 Windows DPAPI 按当前用户加密保存。
5. 校验配置，启动随包内核，建立连接。

没有装原版时，可先在「配置」页导入 Clash / mihomo YAML 文件、订阅或二维码图片。网页上的 `clash://` 一键导入会打开本程序：与原版一样，每次启动都会登记 `clash`、`clashmeta`、`flclash` 三种链接，同时装有原版时最后启动的那个生效。

虚拟网卡按原版经辅助服务运行：首次开启时 Windows 会请求一次管理员授权，安装 `FlClashRSHelperService`（复制到 `Program Files\FlClash-RS\Helper`），之后无需以管理员身份运行。运行程序目录下的 `uninstall-helper.ps1` 可卸载。

## 连接已有内核

在「工具 → 内核连接」中输入已有内核的 HTTP 控制器地址和 Secret，点“保存并连接”。代理端口与控制器端口用途不同，例如 `7890` 通常是代理端口，不能代替控制器。连接原版 FlClash 的内核前，需要先在原客户端开启外部控制。

只连接通用 HTTP 控制器时，取不到原版事件内核的请求 / DNS 历史，页面会明确提示，不以轮询活动连接冒充完整历史。

## 托盘与退出

- 默认关闭窗口后留在托盘，内核和代理继续工作。
- 托盘菜单与原版 Windows 版一致：显示、启动 / 暂停、规则 / 全局 / 直连、虚拟网卡 / 系统代理、自启动、复制环境变量、退出；图标随运行与虚拟网卡状态变化。
- 从托盘“退出”，或关闭“退出时最小化”后关闭窗口，会停止本程序启动的内核，并关闭本次开启的系统代理。外部内核不会被停止。
- 同一数据目录只运行一个实例，重复启动会唤醒已有窗口。

## 数据与内存

`settings.json` 不含 Secret；`secret.dpapi` 是按当前 Windows 用户加密的密钥。内核运行所需的 `runtime.yaml` 仍含 Secret，订阅内容和完整 YAML 也在数据目录中，不要把自己的数据目录当作程序分发。

仪表盘的应用内存是本进程 WorkingSetSize，内核内存是内核报告的常驻内存（连接外部控制器时取 `/memory` 的使用量）；内存卡按原版显示两者之和，“分布”样式另列各自的值，“趋势”样式画最近 40 次合计。日志、请求和 DNS 历史都有上限，隐藏窗口时降低刷新频率并清理图表等缓存；请求历史策略见 [REQUEST_PARITY.md](REQUEST_PARITY.md)。

## 构建与验证

缺少 Rust 时先运行 `scripts\setup.ps1`。工具链放在项目 `.dev`，不修改系统 PATH。

```powershell
. .\scripts\env.ps1
cargo test --offline --locked -- --include-ignored
```

- `scripts\build.ps1`：构建程序到 `dist`；`启动.cmd` 打开 `dist\current.json` 指向的版本，没有时先构建。
- `scripts\package.ps1`：在 `dist` 生成安装包、便携 zip 和 SHA256SUMS，三个文件都要上传。需要 Inno Setup 6，装在别处时用 `INNO_SETUP_PATH` 指定。
- 正式发版由 GitHub Actions（`.github/workflows/release.yml`）在推送 `v*` 标签时编译打包，并上传到发布页的草稿。
- `scripts\build-core.ps1`：从上游源码重新构建 Go 事件内核（首次会下载 Go 到 `.dev\go`）。`port/upstream-096` 的 Concord 内核由 `.github/workflows/concord.yml` 编译。
- 真实内核集成测试需要 `core\mihomo.exe`；来源与哈希见 [core/NOTICE.md](core/NOTICE.md)。设置 `FLCLASH_RS_CONCORD` 指向 `concord.exe` 可改用 Concord 运行与测试。

开发检查命令（先 `cargo build`，并把 `FLCLASH_RS_HOME` 指向临时目录；不显示桌面窗口，只停止自己启动的内核）：

```powershell
.\target\debug\flclash-rs.exe --initialize          # 初始化独立配置
.\target\debug\flclash-rs.exe --verify-core         # 启动临时内核，读取 API 后停止
.\target\debug\flclash-rs.exe --verify-session      # 后台托盘会话自检；会应用已保存的系统代理和虚拟网卡设置
.\target\debug\flclash-rs.exe --render-preview .\previews-bmp   # 离屏生成各页预览
```

## 文档

| 文档 | 内容 |
| --- | --- |
| [FUNCTIONAL_PARITY.md](FUNCTIONAL_PARITY.md) | 功能迁移清单：每个原版入口的迁移状态与缺口 |
| [CONFIGURATION_PARITY.md](CONFIGURATION_PARITY.md) | 配置管线（自定义配置、节点表单、规则集合、覆写等） |
| [PROXY_PARITY.md](PROXY_PARITY.md) | 策略组显示与测速 |
| [REQUEST_PARITY.md](REQUEST_PARITY.md) | 请求页 |
| [UPSTREAM_SYNC.md](UPSTREAM_SYNC.md) | 上游源码映射、跟进步骤与各版本跟进记录 |
| [CHANGELOG.md](CHANGELOG.md) | 各版本变化 |
| [docs/](docs/README.md) | 当前交接、Windows 验收清单、设计说明与历史记录 |
| [AGENTS.md](AGENTS.md) | 本项目的工作约定 |

## 来源与许可

功能、文案与交互移植自 [chen08209/FlClash](https://github.com/chen08209/FlClash)，界面使用 [Slint](https://slint.dev/)。本项目采用 GPL-3.0-or-later，全文见 [LICENSE](LICENSE)；随包内核与第三方组件的来源和许可见 `core/` 下的 NOTICE 文件与 [licenses/README.md](licenses/README.md)。
