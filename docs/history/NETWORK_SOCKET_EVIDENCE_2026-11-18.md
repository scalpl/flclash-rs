# 回环传输：套接字统计与非夹具错误页

这是网络故障定位结果，不是 MITM 功能修复或发布验收。稳定入口保持 0.30.0，生产 Rust 传输和用户网络设置均未修改。

## 新的可复现证据

独立 Python 进程中的 TCP listener / client，不启动 FlClash RS、mihomo、浏览器或其它 HTTP 客户端库。双方仅传输合成请求；`example.invalid` 只是字节串，不解析或连接外部域名。

`socket_tcp_info.py` 根据缓存的 windows-sys 0.59 WinSock `TCP_INFO_v0` / `SIO_TCP_INFO` 布局读取调用者自己的套接字。返回长度与结构大小均为 88 字节。另读取 TCP 连接表，但仅保存与本次合成连接两个端点完全匹配的行，不输出系统完整连接表。

| 固定实验 | 结果 | 日志 |
| --- | --- | --- |
| 原 32 样本 + TCP 统计 | 29/32 字节完全一致 | `.dev/loopback-http-tcp-info-20261118.json` |
| 测试服务端 TCP_NODELAY | 31/32，仍有 10054 | `.dev/loopback-http-nodelay-20261118.json` |
| 客户端读完后以进程内 Event 通知服务端，随后才发 FIN | 32/32，32 次均先完成读取 | `.dev/loopback-http-ack-before-fin-20261118.json` |
| 原始 / HTTP 请求与响应交叉组合 | 22/32 与服务器原字节一致 | `.dev/loopback-protocol-factorial-20261118.json` |
| 交叉组合补充安全响应头信息 | 23/32 与服务器原字节一致 | `.dev/loopback-protocol-origin-20261118.json` |
| 单个 HTTP 请求 + 4 字节原始响应 | 收到非服务器生成的 502 页 | `.dev/loopback-single-parser-probe-20261118.json`、`loopback-parser-marker-20261118.json` |

这不是重复运行直到全绿：前几组分别检验套接字身份、Nagle / FIN 时序和协议格式；单探针用于识别可稳定复现的替换页。非 HTTP 响应是有意的原始 TCP 对照，不能把它的 HTTP 合法性算成应用协议测试失败。

### TCP 已计入数据，应用读取失败

第一组 3 个失败全部是应用 recv 0 字节 / 10054，但客户端 TCP_INFO.BytesIn 为 59，恰等于完整合成响应。服务端也计入 BytesOut 59，未见重传。所有五组矩阵在写响应前，32/32 两端连接表记录均属于测试 Python 自己；应用层交叉地址也一致。

因此不能只凭 sendall 成功或抓包模型状态 200 就声称客户端收到响应，也不能把所有失败解释成另一个监听进程接走了连接。TCP 统计不等于应用交付确认。

NODELAY 对照仍有失败，不足以据此改生产代码。Event 屏障是诊断控制，不是 HTTP 客户端可提供的协议确认，未加入生产代理；32 个成功样本只支持继续调查交付与关闭时序，不能证明解决了根因。

### 收到服务器没有发送的错误页

`http_request_raw_response` 的服务器只写出 `pong` 4 字节；客户端却收到 96,894 字节，开头为 `HTTP/1.1 502 Bad Gateway`。客户端 TCP 字节统计仍是入站 4 字节。

保留的响应头为 Connection: close、Content-Type: text/html; charset=utf-8、Content-Length: 96784。仅单探针记录固定标记附近的有限片段，发现模板注释：`blocking-pages - Blocking pages for AdGuard projects`，版本 v2.1.0.184557088。未保存完整 HTML、Cookie / 认证头或任何用户正文。

可以确认：在这组独立回环探针中，应用收到了非测试服务器生成、带 AdGuard blocking-pages 模板标记的错误页。**尚未证明该页与所有合规 HTTP 请求的 10054 / TLS 400 同根，也未确认具体注入组件、运行位置或配置。** 当前可见进程列表没有同名 AdGuard 进程，这不能证明环境中没有相关过滤层。

新建未连接套接字的只读 provider 查询显示基础 MSAFD TCP/IP、chain length 1、默认 linger 未启用。这仅是新套接字的观测，不能排除 WFP、其它层过滤或故障连接上的不同状态；不作为排除环境问题的依据。查询本进程模块发生在创建网络连接之前，亦不用于否定过滤层。

## 复现与边界

```powershell
$env:PYTHONDONTWRITEBYTECODE='1'
python scripts/diagnostics/loopback_http_matrix.py --tcp-info
python scripts/diagnostics/loopback_http_matrix.py --tcp-info --server-nodelay
python scripts/diagnostics/loopback_http_matrix.py --tcp-info --ack-before-fin
python scripts/diagnostics/loopback_http_matrix.py --tcp-info --protocol-factorial
python scripts/diagnostics/loopback_http_matrix.py --tcp-info --parser-probe
```

默认矩阵仍固定 32 样本；单探针 1 样本，无网络重试。请求 / 接受 / 读取都有边界，响应总量最多 1 MiB，异常前缀最多 32 字节；安全头仅允许 Server / Via / Content-Type / Content-Length / Connection，模板片段每段有长度上限且隐藏 URL。整页仅短暂存在本次合成探针的内存中，不写文件。

本批未安装 / 删除证书、改变系统代理 / TUN、操作原版内核、修改过滤软件设置或启动全局抓包。要进一步确认过滤影响，需明确范围的一次过滤前后对照；在没有用户配合或明确授权前，不替用户调整其它软件。

Rust / Slint 源码与二进制未改动，不重复相同完整网络回归或构建来获取全绿；取证开始时的应用验收是删除提示阶段的 240/242，以及 GUI 34 状态通过。交接与下一步选择见 HANDOVER_2026-11-18.md。

后续集合删除提示扩展后的应用结果为 243/245，传输实现仍未改；最新状态见完整交接第 11 节。


## 2026-11-19 对照更新

用户关闭 AdGuard 后，同一 1320299 源码的默认回环 32/32、原字节单探针 1/1、完整串行回归 245/245，未修改生产代码。此前错误页和失败日志保留为关闭前证据；最新结论与适用边界见 NETWORK_ADGUARD_COMPARISON_2026-11-19.md。
