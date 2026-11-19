# AdGuard 关闭后的回环对照

2026-11-19（Asia/Shanghai），用户告知 AdGuard 已关闭。代理 / GUI 生产代码保持在 `13202990902f8a18faf1c99bfb011679b54d77ff`，工作区开始时干净；由用户改变过滤状态，代理没有代为调整过滤软件、系统代理、TUN 或证书设置。

## 结果

| 检查 | 之前记录 | 用户关闭后本次 |
| --- | --- | --- |
| 默认回环矩阵 + TCP 统计 | 29/32 原字节一致，部分客户端 0 字节 / 10054 | **32/32** 原字节一致，无失败 |
| 单探针：服务器发送 pong 4 字节 | 客户端收到 96,894 字节的 AdGuard 模板 HTTP 502 页 | **收到 pong 4 字节**，无替换页或产品标记 |
| 完整应用串行回归 | 最近一次 243/245，普通 HTTP 与进行中 HTTP 空响应失败 | **245/245**，0 failed、0 ignored，68.30 秒 |

本次普通 HTTP、进行中请求关闭捕获、大上传、TLS 解密、脚本 / 订阅传输、配置与资源事务等均通过。此前失败断言和测试数量未变，没有加入请求重试、延时、确认屏障或生产参数修改；默认矩阵没有启用 NODELAY 或诊断 ACK-before-FIN。

## 证据与复现

- `.dev/adguard-off-matrix-20261119.json`：默认固定 32 样本，单次运行，全部返回服务器原字节。
- `.dev/adguard-off-parser-20261119.json`：固定单样本，发送 / 接收 4 字节，原始 TCP 对照没有 HTTP 替换响应。
- `.dev/adguard-off-full-20261119.log`：完整回归，退出 0。
- `.dev/adguard-off-comparison-20261119.json`：校验样本数量、原字节、完整结果及被测源码提交的汇总。
- 关闭前证据见 `NETWORK_SOCKET_EVIDENCE_2026-11-18.md` 与其链接的本地 JSON / 日志；均保留。

```powershell
$env:PYTHONDONTWRITEBYTECODE='1'
python scripts/diagnostics/loopback_http_matrix.py --tcp-info
python scripts/diagnostics/loopback_http_matrix.py --tcp-info --parser-probe
. .\scripts\env.ps1
$env:CARGO_PROFILE_TEST_DEBUG='1'
$env:CARGO_INCREMENTAL='0'
cargo test --offline --locked -- --include-ignored --test-threads=1
```

## 结论与边界

同一代码在用户关闭 AdGuard 后，独立回环错误页与本次应用回归失败均消失，表明 AdGuard 过滤影响了这套回环测试环境。此前历史记录里的失败应与此环境条件一起解释，不能继续无条件标注为“当前代码必现的未修复传输故障”。

本次没有重新开启过滤来重复注入故障，也没有定位其具体规则、内部模块或所有触发条件，因此不能承诺开启过滤后的兼容性，亦不能把一次完整通过解释为全部 MITM 能力已经移植完成。

没有更改 Rust / Slint 源码，沿用已验证的 GUI 构建与 34 个配置弹层状态；不为文档更新重复构建和离屏渲染。尚未完成的共享 provider 数据库、完整导入、MITM HTTP/2 / 重写 / 脚本等继续按 parity 文档保留。稳定 dist 仍为 0.30.0，本次不执行发布替换。
