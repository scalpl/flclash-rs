# MITM HTTP/1.1 临时头过滤

> 2026-12-24 起自写的本地代理、重写与脚本引擎已删除，解密改由 Concord 内核完成，见 [UPSTREAM_SYNC.md](../../UPSTREAM_SYNC.md) 的“MITM 改用 Concord”。以下为历史记录。

## 来源和范围

固定上游 `be84736605527034689c95bf27828ff27d912c5e` 的 `core/protocol.go` 只有 MITM 方法声明；`core/common_test.go` 明确将相关方法列为缺失处理器。因此本批属于用户已授权的自有代理传输修正，不声称迁入了不存在的上游实现。

协议依据：[RFC 9110 §7.6.1](https://www.rfc-editor.org/rfc/rfc9110.html#section-7.6.1)。代理转发消息前应移除 Connection 点名的临时头；字段名和选项匹配不区分大小写。多个 Connection 字段都要参与处理，包括选项字段先出现、Connection 字段后出现的情况。

## 问题与修正

此前 `src/mitm/proxy.rs:hop_by_hop` 只排除固定列表，例如 Connection、Transfer-Encoding 和 Proxy-Authorization。收到 `Connection: X-Hop` 后，X-Hop 仍会原样进入下一跳；该问题同时存在于普通 HTTP、解密 HTTPS 请求、小响应以及三种流式响应路径。

现在 `forwarded_headers` 先收集全部 Connection 的逗号分隔选项，再逐项筛选，五处请求 / 响应转发共用同一规则。正常字段、同名重复字段和原有顺序保留；Content-Length / Transfer-Encoding 继续由已有分帧代码处理。捕获记录保存的原始头不修改，因此详情和原始导出仍能显示收到的内容。

- `src/mitm/proxy.rs`：生产过滤器及五个调用入口。
- `src/mitm/proxy_header_tests.rs`：内存中的请求字段、完整缓冲响应、固定长度 / chunked / EOF 三条流式响应断言；验证字段、实际正文、捕获前缀和原始头不变。
- `scripts/diagnostics/loopback_http_matrix.py`：独立回环诊断增加双端连接身份、阶段耗时、首字节 / EOF / 出错阶段，以及仅失败合成响应的 32 字节前缀；不读取用户流量，不自动随软件运行。

## 验证和限制

具体测试、构建结果见 ../history/PROGRESS_2026-11-18.md。这一修正有确定的协议依据，但现有 10054 / 10060 失败没有包含上述 Connection 选项，不能将其归因于本问题，也不能声称网络回归已根除。

32 样本诊断只运行固定的一轮，不通过重试取得全绿。最新 `.dev/loopback-http-identity-20261118.json` 为 29/32，全部 32 个样本的双端地址交叉一致；三个失败都在服务器确认完整请求并写出 59 字节后，客户端收到 0 字节和 10054。连接身份一致排除了本次样本中简单的连错 fixture 解释，但不能证明重置来源、传输层完全正确或任何外部程序有责任。

仍保持工作分支隔离，不合并 main、不替换 dist、不更改系统代理 / TUN / 证书库或原版配置。
