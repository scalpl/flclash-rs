# 本轮新增依赖来源

- qrcode 0.14.1：MIT OR Apache-2.0，选择 MIT，见 qrcode-MIT.txt。负责二维码编码；参数按原版 qr_matrix.dart 的字节模式、UTF-8 ECI、M 级纠错与 1–40 版本适配。
- clipboard-win 5.4.3：BSL-1.0，项目 https://github.com/DoumanAsh/clipboard-win 。用于 Windows 原生剪贴板（此前为 Slint 的传递依赖）。
- unicode-segmentation 1.13.3：MIT OR Apache-2.0，选择 MIT，见 unicode-segmentation-MIT.txt。原为传递依赖，本轮直接用于保留组名首个完整字素簇，匹配原版 GroupMonogram 回退。
- 配置菜单、文案及业务移植来源为 chen08209/FlClash，GPL-3.0-or-later，基线见 UPSTREAM_SYNC.md。

- regex 1.13.1：MIT OR Apache-2.0，选择 MIT，见 regex-MIT.txt。原为传递依赖，本轮直接用于按原版 log_payload.dart 识别路由和拨号失败消息；未匹配则保留普通消息。
- MITM 新增：rcgen 0.13.2（MIT OR Apache-2.0，证书生成）、rustls 0.23.46（Apache-2.0 OR ISC OR MIT，TLS 客户端 / 服务端）、ring 0.17.14（ISC，密码学）、x509-parser 0.16.0（MIT OR Apache-2.0，重新加载 CA）、rustls-native-certs 0.8.1（Apache-2.0 OR ISC OR MIT，Windows 根证书）。以上均为 crates.io 依赖；发布前需补对应许可文本并复核版本。
