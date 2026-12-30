# Windows 回归与发布验收

适用分支 `port/upstream-096`。2026-12-30 核对时尚未全部通过。下列复查项只在取得对应证据后勾选。分支、构建与发版步骤见[当前交接](history/HANDOVER_CURRENT.md)。

## 测试版实测步骤

用便携版或虚拟机，先备份。每项记录 Windows 版本、程序版本和结果；截图前遮住订阅、节点和密钥。

- [ ] 虚拟网卡：首次开启时授权助手服务，能上网；关闭后网络恢复；重启程序后仍能开关。
- [ ] HTTPS 解密：安装证书后访问列出的主机，HTTP 分段出现请求；移除证书并关闭解密后，网站照常打开。
- [ ] MITM 模块：启用一个模块，确认规则生效；停用后恢复。
- [ ] Tailscale：登录、设备列表、选择与取消出口节点。
- [ ] 安装包：全新安装；从 0.38.3 覆盖升级后设置和配置还在；卸载后助手服务已移除。
- [ ] 快捷键、关闭到托盘、静默启动和开机启动。
- [ ] 请求页：滚动连续，HTTP 详情在宽、窄窗口间切换正常；流量统计能立即显示。

## 1. 恢复完整构建

- [x] Debug 检查锁定版本 Slint 的颜色分量访问方式和 Windows 接口所需的分量顺序、透明度。2026-12-21：改用 `as_argb_encoded()`（0xAARRGGBB），`accent_color` 转 ABGR 的单元测试保留；浅色、深色的实际着色仍待第 3 节实机检查。
- [x] Release 记录 Zig 版本、目标平台和缓存路径，先单独低并发重试，再检查 ring 的首条编译错误。2026-12-21：Zig 0.13.0、x86_64-pc-windows-gnu、缓存 `.dev/zig-cache`；默认并发直接通过，错误未复现。
- [x] 两个完整构建分别返回 0（2026-12-21）。核对可执行文件来自本次构建，避免旧文件掩盖失败。
- [ ] UI 子包的根元素旋转警告（`ui/motion.slint:38`，自 d6aa5d4 起即有，Slint 不应用根元素的 `transform-rotation`）需检查实际效果。

在仓库根目录用 PowerShell 逐条执行，失败就保留日志并停止依赖该步骤的检查。

```powershell
. .\scripts\env.ps1
git status -sb
git rev-parse HEAD
cargo build --offline --locked
cargo build --release --offline --locked -j 1
```

## 2. 回归与离屏检查

以下新增用例来自 2026-12-21 提交的策略组改动。检查输出中确实运行了目标用例，匹配零项不算通过。全量测试涉及回环网络和隔离内核。不得复用个人配置或停止外部内核。

```powershell
cargo test --offline --locked shared_members_keep_per_group_positions_during_typing_and_refresh -- --nocapture
cargo test --offline --locked -- --include-ignored
$run = Join-Path .dev ("accept-" + (Get-Date -Format yyyyMMdd-HHmmss))
New-Item -ItemType Directory -Path $run | Out-Null
.\target\debug\flclash-rs.exe --render-general-preview "$run\general"
.\target\debug\flclash-rs.exe --render-theme-preview "$run\theme"
.\target\debug\flclash-rs.exe --render-proxy-regression "$run\proxy"
```

- [ ] 记录测试通过、失败、忽略和条件跳过的数量。检查预览文件实际生成，抽查宽窄窗口、深色、选中态、标签溢出和下拉菜单。
- [ ] 改动过菜单或弹层后，编译一次再运行 `python scripts/check-menu-actions.py`，确认没有“点了没反应”的菜单项。
- [ ] 设置页只用合成数据。控制器密钥、认证密码和 Tailscale 密钥默认遮罩。验证取消、Esc、重新进入与不修改保存，避免旧值串入其他配置。核对侧栏模糊开关重启后保留及原版 ZIP 往返。
- [ ] 策略组用 20 组共享 2,000 个节点和 9 次查询，核对组内顺序、刷新及选中位置。用例输出的 direct 和 cached 是两条算法路径，不能当作版本间提速百分比。
- [ ] 用同机同配置的 Release 对照基线与候选版本，分别记录冷启动到首屏、输入到结果、切组、节点刷新耗时。区分 GUI 与内核，分别采样前台、托盘和长时间运行的工作集与专用字节，记录采样时长与重复次数。

## 3. 隔离 Windows 实机

- [ ] 在测试账户或虚拟机检查 Windows 11 22621 及以上、22000 系列和旧版回退路径。切换主题、展开收起、最大化和托盘恢复后，只有侧栏显示材质。系统禁用透明或 API 失败时页面仍应清晰可读。
- [ ] 验证托盘首次创建失败时可以找回窗口，恢复后关闭到托盘生效。检查静默启动及 Explorer 重启。离屏截图无法证明系统实际合成或托盘行为。
- [ ] 用合成归档在原版客户端导入并回读请求筛选、四张表的列宽和网络字段。服务、TUN、Tailscale 与模块更新分别记录环境、结果和未覆盖项。

## 4. 发布包

测试版与正式版由 GitHub Actions 编译打包，工作流会按 `dist.json` 核对内核文件。随包 Concord 为 `75f4014`，2026-12-30 核对本机 `.dev/concord-dist/75f4014/` 与其 `dist.json` 一致：

| 文件 | SHA-256 |
| --- | --- |
| concord.exe | `2b218016fb20b8e45b02c4385295ce0392f29b29448fc0402eb44980ca76da8d` |
| concord_tsnet.dll | `b99a9485560d0e9bad27b25414873c3c8083c210e0736380b2b1d730ea70f21a` |

- [ ] 在独立干净工作区按 [发布工作流](../.github/workflows/release.yml) 对照固定内核版本，重新校验清单并将成对文件放进 `core/`。核对 Inno Setup 6 和 EnableLoopback.exe。
- [ ] 执行 [打包脚本](../scripts/package.ps1)。脚本会改写 `dist/package` 和同版本产物。检查安装程序、便携 ZIP、许可材料及 SHA256SUMS，解压后再核对两个内核文件。
- [ ] 在隔离环境完成全新安装、升级保留设置、启动、退出、卸载和回退。记录提交、系统版本、产物哈希及异常，再决定是否发布。此清单不触发发布。
