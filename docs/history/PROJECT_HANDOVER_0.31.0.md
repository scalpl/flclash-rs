# FlClash RS 0.31.0 开发交接

记录时间：2026-11-11 14:24（Asia/Shanghai）
项目目录：`D:\Develop\flclash-rs`
当前分支：`main`
最后代码提交：`2cd451f`（`feat(mitm): 交换记录列表与详情页`）
远程：`https://git.eula.uk/scalp/flclash-rs.git`（私有）
本文件创建时的远程引用：`origin/main == 2cd451f`
本交接文档是后续 docs-only 提交，不改变代码基线。

本文用于把当前开发状态交给下一位接手者。先读“当前工作区”和“恢复步骤”，再读 MITM 架构与剩余工作。

---

## 1. 当前工作区：有未提交的损坏文件

`git status --short` 当前只有一项：

```text
 M src/mitm/proxy.rs
```

这个改动不是可交付代码。2026-11-11 凌晨为了测试大响应流式转发，使用了：

```powershell
(Get-Content src\mitm\proxy.rs -Raw).Replace(...) | Set-Content -Encoding utf8 ...
```

该环境的 `Get-Content` 把 UTF-8 当作 ANSI/GBK 读取，写回后 `src/mitm/proxy.rs` 的中文和部分相邻 ASCII 被破坏，`cargo check` 会报语法错误。损坏内容尚未提交，也不应提交。

### 必须先做的恢复

```powershell
cd D:\Develop\flclash-rs
git restore --source=HEAD -- src/mitm/proxy.rs
git status --short
cargo check --offline --locked
```

恢复后应回到 `2cd451f` 的可用状态，工作区干净。不要试图修补损坏文件里的中文，直接丢弃这次未提交的流式改动。

### 编码事故规则

- 禁止用 PowerShell `Get-Content` / `Set-Content` / `Out-File` 改写任何含中文的源码、文档或 Slint 文件。
- 修改源码只用 `edit`、`write` 或 Python：

```python
import io
text = io.open(path, encoding="utf-8").read()
io.open(path, "w", encoding="utf-8", newline="\n").write(text)
```

- 修改后至少运行 `cargo check --offline --locked`，并检查文件里没有 `\ufffd` / 乱码。
- 同一原因已经造成两次事故：`ui/app.slint` 一次、`src/mitm/proxy.rs` 一次。详细记录见第 11 节。

---

## 2. 版本与发布边界

| 项目 | 当前值 |
| --- | --- |
| 源码开发版本 | **0.31.0**（`Cargo.toml` / `Cargo.lock`） |
| 应用显示版本 | 窗口标题、侧栏、关于页统一绑定 `CARGO_PKG_VERSION`，显示 0.31.0 |
| 最近验收发布 | **0.30.0**，`dist/current.json` 仍指向它，未改动 |
| 0.31.0 发布构建 | 尚未做；`target/release/flclash-rs.exe` 是更早构建，不能当作 0.31.0 交付 |
| 已推送提交 | `294bee0` → `c6f3348` → `2cd451f` |
| 标签 | `dev-20261110`（294bee0）、`dev-20261111`（c6f3348） |

不要因为版本号已经提升就更新 `dist/current.json`。发布验收必须另做：完整回归、离屏状态、打包隔离后台自检、SHA 记录。

---

## 3. 已完成范围

### 3.1 0.30.0 基线

0.30.0 已验收的 Rust + Slint 原生 GUI、配置 / 订阅、策略组、测速、请求 / DNS / 日志、扩展、脚本、自定义配置、备份恢复、快捷键、主题模式等仍在。详细范围和缺口见：

- `../../FUNCTIONAL_PARITY.md`
- `../../CONFIGURATION_PARITY.md`
- `../../PROXY_PARITY.md`
- `../../REQUEST_PARITY.md`
- `VALIDATION.md`
- `docs/history/PROJECT_HANDOVER_0.30.0.md`

### 3.2 本轮 MITM 完成项

1. **协议 / 模型层**
   - 8 个 `mitm.*` 方法常量与 `Mitm` / `MitmRules` 模型。
   - 桌面 / Android 限额、捕获选项、CA 指纹选择、主机提升、参数构造、交换 / body / 证书解析。
   - `src/event_core.rs` 增加 `CallError` / `call_checked`，区分 `not_implemented` 与 IPC 故障。

2. **本地 HTTP/1.1 MITM 代理**
   - `src/mitm/proxy.rs`。
   - CONNECT 解密；非匹配主机字节透传。
   - TLS 服务端证书来自本地 CA；上游 TLS 走 mihomo mixed 端口的 CONNECT。
   - 普通 HTTP 绝对 URL 转发。
   - HTTP/1.1 请求 / 响应，TLS close_notify 与 Windows 关闭排空。
   - 有界交换 / body 捕获；`proxy::describe` 生成详情文本。

3. **本地 CA**
   - `src/mitm/ca.rs`。
   - 首启生成 ECDSA P-256 CA；私钥 PKCS#8 后用 DPAPI 保护。
   - 证书、指纹、有效期持久化；主机证书缓存上限按 desktop limits。
   - 文件不完整时拒绝静默重建。
   - 当前用户 Root 库信任检测（crypt32 + SHA-1）。
   - `certutil -addstore -user Root` 安装、`certutil -user -delstore Root` 移除；安装需 Windows 确认，不自动执行。

4. **设置与 UI**
   - `Settings.mitm` 持久化；控制器密钥仍不进 settings.json。
   - 工具 → MITM 页：开关、主机列表、捕获开关、状态、监听地址、SHA-256、CA 文件路径、信任状态与安装 / 移除按钮。
   - 工具 → MITM → 交换记录页：方法 / 路径 / 状态 / 耗时 / 上下行字节 / 时间，1 秒刷新；点击查看请求响应头与 body 预览。
   - 应用版本统一绑定 `CARGO_PKG_VERSION`，不再写死 0.28.0。

5. **生命周期**
   - 连接 / 启动内核后自动启动 MITM（如已启用）。
   - 停止 / 断开 / 退出时停止代理；系统代理曾指向 MITM 时恢复或指回 mihomo。
   - MITM 开关切换时如系统代理已开启，会重新指向当前 MITM 或 mixed 端口。
   - 启动时不会因为 MITM 已启用而自动改系统代理。

---

## 4. MITM 架构与数据流

```text
浏览器 / 系统代理
        |
        | HTTP CONNECT 或普通 HTTP
        v
127.0.0.1:<ephemeral>  (src/mitm/proxy.rs)
        |
        | 主机表命中 -> 本地 CA 签发的证书，终止 TLS
        | 主机表不命中 -> 字节透传
        v
HTTP/1.1 解析 + 请求 / 响应 body 捕获
        |
        | 通过 mihomo mixed 端口的 CONNECT 建立上游连接
        |（普通 HTTP 使用绝对 URL）
        v
mihomo / FlClashCore
        |
        v
实际出口
```

- MITM 是**本程序自己的本地代理**，不依赖内核的 `mitm.*` 实现。上游固定参考提交和当前 FlClash `main` 都没有这些处理器；这是明确边界，不要改回“调用 not_implemented 当作成功”。
- 规则、DNS、选路、出口仍由 mihomo 决定。
- CA 只在本机 `data/mitm/`；私钥不进入日志、截图、普通备份或 Git。
- 交换记录只在本进程内存中，有界；退出即清空。

### 4.1 主机匹配语义

`decrypts(patterns, host)`：

- 顺序匹配，first match wins。
- `-host` 表示排除。
- `*` 支持简单 glob。
- 列表为空不解密。
- 排除项需要放在宽泛通配之前，否则会被前面的 `*` 先命中。

### 4.2 上游

- 默认 `upstream = Some(127.0.0.1:<mixed-port>)`，由 worker 从 `configs["mixed-port"]` / `port` 读取。
- 上游 TLS 使用 Windows 根证书库 + `extra_roots`（测试用）。
- 当前固定 ALPN `http/1.1`。
- 请求头会过滤 hop-by-hop；上游固定 `Connection: close`。

### 4.3 捕获

- `Capture` 有界：桌面默认 2,000 条 / 64 MiB；超限按最旧记录淘汰。
- 单边 body 上限当前 **4 MiB**（`max-body-size`）。
- 交换列表 UI 最多显示 500 条，1 秒刷新。
- `proxy::describe` 输出合并后的只读文本：状态、耗时、大小、错误、动作、请求头、请求 body、响应头、响应 body。
- 文本 body 直接显示；二进制显示前 8 行十六进制；未解码编码 / 截断会标注。

---

## 5. 关键文件

| 文件 | 职责 |
| --- | --- |
| `src/mitm.rs` | MITM 协议常量、模型、限额、`Mitm` / `MitmRules`、能力探测 |
| `src/mitm/body.rs` | base64 body 解码、文本 / 二进制判断、JSON 缩进、预览、十六进制 |
| `src/mitm/base64.rs` | 本地标准 base64 |
| `src/mitm/ca.rs` | CA 生成 / 加载、DPAPI 私钥、签发缓存、Root 信任检测 / 安装 / 移除 |
| `src/mitm/proxy.rs` | 本地代理、CONNECT / TLS、上游转发、交换捕获、`describe` |
| `src/event_core.rs` | 原版事件内核 IPC；`CallError` / `call_checked` |
| `src/store.rs` | `Settings`、`Settings.mitm`、配置持久化 |
| `src/worker.rs` | MITM 生命周期、交换行 / 详情、信任动作、系统代理联动 |
| `src/main.rs` | 应用版本 setter、MITM snapshot → Slint 属性 |
| `ui/app.slint` | MITM 设置页（18）、交换记录页（19）、信任 UI、Tool 入口 |
| `src/preview.rs` | 离屏 UI 状态，含 MITM 设置 / 交换记录样例 |
| `docs/mitm/MITM_PLAN.md` | MITM 计划、进度、限制 |
| `VALIDATION.md` | 测试与验收证据 |

---

## 6. 数据与安全

- `data/` 被 `.gitignore` 排除，含订阅、节点、controller secret、运行数据，**不得提交或上传**。
- `data/mitm/ca.pem` 公开证书；`data/mitm/ca-key.dpapi` 是 DPAPI 私钥；`data/mitm/ca.json` 是元信息。
- 不要复制、打印或备份 CA 私钥。
- 不要自动安装证书、开启系统代理 / TUN，或改动已有外部内核。
- 测试只使用本机回环服务端，不访问生产订阅 / 节点。
- Gitea Token 由用户持有；没有写入 `.git/config`、`.git-credentials` 或 `_netrc`。不要把 Token 写进任何文档或提交。

---

## 7. Git 工作流

当前仓库没有全局提交身份，仓库本地身份为：

```text
scalp <scalp@localhost>
```

需要改时：

```powershell
git config user.name "你的名字"
git config user.email "你的邮箱"
```

日常：

```powershell
git status
git diff
git add -A
git commit -m "说明这次改了什么"
git push origin main
```

远程是私有仓库。推送需要用户提供的 Access Token；推荐用一次性 header 或凭据管理器，不要把 Token 写进 remote URL / `.git/config`：

```powershell
# 示例，不要把真实 Token 写进文件
git -c http.extraheader="Authorization: Basic <base64>" push origin main
```

已验证的提交：

- `294bee0` 初始化仓库，387 个文件，标签 `dev-20261110`
- `c6f3348` 证书信任 + 0.31.0，标签 `dev-20261111`
- `2cd451f` 交换记录列表 / 详情页，`origin/main`

历史标签：

```powershell
git show dev-20261110
git show dev-20261111
git log --oneline --decorate
```

---

## 8. 备份位置

- 最新 Git 历史：仓库自身 `.git` + 远程 `origin`。
- 源码快照：`D:\Develop\flclash-rs-备份\source-20261110-2316`  
  这是 2026-11-10 23:16 的检查点，**早于**证书信任和交换记录提交；不是最新源码。最新源码以 Git `2cd451f` 为准。
- 中间快照：`D:\Develop\flclash-rs-备份\source-20261110-2306`
- 旧完整备份：`D:\Develop\flclash-rs-备份` 根目录下的旧 `src/`、`ui/`、`docs/` 和 `flclash-rs-备份.rar`（19:46 左右）。里面可能有 `data/`，不要整体上传。
- UI 原始恢复材料：`D:\Develop\flclash-rs-备份\ui\app.slint`（2026-11-10 02:48:33 原始文件）和 `.dev/app.slint.restored-0.31.0`（当前恢复后的 UI 备份）。

---

## 9. 测试与验证

### 9.1 命令

```powershell
. .\scripts\env.ps1
cargo test --offline --locked -- --test-threads=1
cargo build --release --offline --locked
```

完整含忽略项：

```powershell
cargo test --offline --locked -- --include-ignored --test-threads=1
```

离屏 UI：

```powershell
cargo run --offline --locked -- --render-layout-preview .dev\layout-check .dev\layout-source-v0300.json
```

### 9.2 最近证据

- 非忽略串行回归：**135/135 通过**，14 项忽略。
- 日志：`.dev/tests-exchanges.log`、`.dev/tests-exchanges2.log`
- 离屏：**206 个状态**，`.dev/mitm-exchange-layout2`
- 交换页截图：`.dev/mitm-exchange-png2/mitm-exchanges-light.png`
- MITM 相关测试：31 项（模型、body、CA、信任检测、代理隧道、解密、普通 HTTP、上游 CONNECT、详情文本）
- 含忽略项完整回归曾 148/148 通过；重复整套运行时既有 `configuration_tests::script_updates...` 的 403 断言偶发失败，单独运行通过，不是 MITM 测试。

### 9.3 已知测试不稳定

- `mitm::proxy::tests::an_unlisted_host_is_tunnelled_byte_for_byte` 偶发本地回环超时 `os error 10060`。已加入显式 socket drop 和 500ms 隔离，仍偶发；不要把它当作功能稳定通过。
- 完整含忽略项运行中，`configuration_tests::script_updates_do_not_block_edits_overwrite_newer_content_or_commit_failed_downloads` 在整套负载下偶发 403 断言失败；单独运行通过，属于既有测试时序问题。

---

## 10. 已知缺口与优先级

### P0：先恢复工作区

- 按第 1 节 `git restore` 丢弃损坏的 `src/mitm/proxy.rs`。
- 恢复后重新 `cargo check` / `cargo test`。

### P1：大 body 流式转发

当前请求 / 响应单边 body 超过 `max-body-size`（桌面 4 MiB）直接返回 502。2026-11-11 的流式尝试未提交，且测试在 5 MiB 响应时超时；恢复工作区后需要重做。

建议设计：

- 响应：读 `Content-Length > max` 时不要 `read_body`；写响应头后从上游流式复制到客户端，只保留前 `max` 字节做捕获；`response_size` 记录完整长度；`truncated` 为真。
- 请求：`Content-Length > max` 时先发上游头，再从客户端流式复制到上游，同样只捕获前缀。
- chunked：优先保留原始 chunked 帧转发，捕获解码前缀；或明确继续拒绝并记录。
- 先用 1 MiB / 5 MiB 本机服务端测试，再测真实浏览器。
- 必须用 `edit` / Python 改文件，禁止 PowerShell 写源码。

### P2：HTTP/2 / WebSocket / QUIC

- 当前固定 ALPN `http/1.1`；`h2` 设置未生效。
- WebSocket Upgrade 未处理。
- QUIC / HTTP/3 未处理。
- 上游 TLS 目前使用 native roots；h2 需要 ALPN + 多路复用实现。

### P3：重写与脚本

- URL rewrite、header rewrite、body rewrite、map-local。
- MITM 脚本 API（不能复用配置 main(config) 脚本环境冒充）。
- 模块解析、导入导出、更新 / 热加载。

### P4：交换记录完善

- 分页 / 手动清理 / 重放 / 分享 / 导出 / protobuf 解码。
- 详情目前是单页只读合并文本，不是原版多标签页面。
- body 查看只有文本 / 前 8 行十六进制。

### P5：信任与生命周期

- `certutil` 安装 / 移除代码已在提交中，但**从未实际执行**过；测试只读证书库。需要一次人工验证：安装、浏览器信任、移除。
- 当前只覆盖系统代理指向 MITM 的流量；TUN 流量不经过本地代理。
- 系统代理生命周期仍有细化空间。

---

## 11. 两次编码事故记录

### 11.1 `ui/app.slint`

- 2026-11-10 晚，使用 PowerShell `(Get-Content -Raw).Replace(...) | Set-Content -Encoding utf8` 修 Heading 分号。
- PowerShell 按 ANSI/GBK 读取 UTF-8，导致整个 UI 源文件乱码和引号丢失。
- 先用事故前 `target` 生成代码恢复字符串，之后按用户提示从 `D:\Develop\flclash-rs-备份\ui\app.slint`（02:48:33 原文件）直接还原，再只重新加入 MITM 页面。
- 生成代码字符串集比对：原有 604 条全部保留；恢复后 204 个离屏状态通过，后续新增交换页为 206。
- 恢复材料：`.dev/app.slint.restored-0.31.0`。

### 11.2 `src/mitm/proxy.rs`

- 2026-11-11 凌晨，为了把大响应测试从 5 MiB 改成 1 MiB，再次使用同一 PowerShell 管道。
- `src/mitm/proxy.rs` 中文与相邻 ASCII 被破坏，出现 `bail!("chunk 闀垮害…")` 之类语法错误。
- 该改动未提交；正确做法是 `git restore --source=HEAD -- src/mitm/proxy.rs`，丢弃这次未完成的流式尝试。
- 当前工作区仍处于这个未恢复状态；接手第一件事就是恢复。

**结论：任何源码编辑都不再使用 PowerShell 文本管道。**

---

## 12. 用户约束与偏好

- 用户要求以原 FlClash 为主要移植依据，先查 `.dev/flclash-reference`；原版没有的能力先说明缺口和方案，不要用简化设置冒充。
- 原版两种策略组样式必须仍叫“标签页”和“列表”，允许切换并持久化；不要扩展第三种样式。
- 代理页布局以原版截图为准：标签按内容宽度、圆形溢出按钮、搜索 / 测速集中在右上角；修改后必须检查常用 / 窄窗口、选中、溢出和下拉菜单。
- 请求页按原版表格组织进程 / 目标 / 出口 / 下载 / 上传 / 流量；最近请求来自真实内核事件，不能用轮询活动连接冒充历史。
- 低内存是目标之一，但不能牺牲功能、可维护性或引入复杂手动虚拟化；内存比较要注明指标和前台 / 后台场景。
- 不停止用户外部内核，不修改原版配置，不自动开启系统代理 / TUN，不自动安装证书。
- 有意外立即告诉用户，不要最后才说。

---

## 13. 接手后的建议顺序

1. 恢复 `src/mitm/proxy.rs`，确认工作区干净、`cargo check` 通过。
2. 跑一次非忽略测试，确认 135/135。
3. 用正确编辑方式重做大 body 流式响应；先只做 `Content-Length`，加 1 MiB / 5 MiB 回环测试。
4. 流式稳定后再做请求 body、chunked。
5. 人工验证证书安装 / 移除 / 浏览器信任。
6. 做交换记录菜单（复制 URL、重放、导出）和 body 查看器。
7. 最后才考虑 h2 / WebSocket / 脚本 / 重写。

---

## 14. 恢复与回滚命令

回到最后一次可用提交：

```powershell
git restore --source=HEAD -- src/mitm/proxy.rs
git status --short
git log --oneline --decorate -3
```

回到 0.31.0 证书信任提交：

```powershell
git switch --detach c6f3348
```

回到 0.30.0 基线提交：

```powershell
git switch --detach 294bee0
```

从源码快照恢复（不是 Git 历史）：

```text
D:\Develop\flclash-rs-备份\source-20261110-2316
```

注意：快照早于信任 / 交换记录提交；恢复后需要重新套用后续 Git 版本，或直接用 Git 回滚。
