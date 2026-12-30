# 第三方组件来源与许可

程序链接的全部 Rust 组件及其许可文本见 THIRD-PARTY.txt，由 `scripts/third-party-licenses.py` 从本机已下载的源码生成；依赖变化后重新运行。mingw-w64 运行库的许可见 mingw-w64-ZPL.txt。以下是单独登记的组件与移植代码。

- image 0.25.10：MIT OR Apache-2.0，选择 MIT，见 image-MIT.txt。既有 PNG / JPEG 传递依赖改为显式使用，并启用 GIF / WebP / BMP；仅解码本地已捕获字节，提供有界内存缩略。GIF / WebP 新增使用的 gif 0.14.2、image-webp 0.2.4 均选择 MIT，见 gif-MIT.txt / image-webp-MIT.txt；color_quant 1.1.0 为 MIT，见 color_quant-MIT.txt。版本均已在原 Cargo.lock 中锁定，本批未升级版本。

- qrcode 0.14.1：MIT OR Apache-2.0，选择 MIT，见 qrcode-MIT.txt。负责二维码编码；参数按原版 qr_matrix.dart 的字节模式、UTF-8 ECI、M 级纠错与 1–40 版本适配。
- rqrr 0.11.0：(MIT OR Apache-2.0) AND ISC，选择 MIT 与 ISC，见 rqrr-MIT.txt、rqrr-ISC.txt；其依赖 lru 0.18.5（MIT，lru-MIT.txt）与 g2p / g2gen / g2poly 1.2.2（选择 MIT，g2p-MIT.txt）。负责从图片识别二维码。
- clipboard-win 5.4.3：BSL-1.0，项目 https://github.com/DoumanAsh/clipboard-win 。用于 Windows 原生剪贴板（此前为 Slint 的传递依赖）。
- unicode-segmentation 1.13.3：MIT OR Apache-2.0，选择 MIT，见 unicode-segmentation-MIT.txt。原为传递依赖，本轮直接用于保留组名首个完整字素簇，匹配原版 GroupMonogram 回退。
- 配置菜单、文案及业务移植来源为 chen08209/FlClash，GPL-3.0-or-later，基线见 UPSTREAM_SYNC.md。

- regex 1.13.1：MIT OR Apache-2.0，选择 MIT，见 regex-MIT.txt。原为传递依赖，本轮直接用于按原版 log_payload.dart 识别路由和拨号失败消息；未匹配则保留普通消息。
- MITM 新增：rcgen 0.13.2（MIT OR Apache-2.0，证书生成）、ring 0.17.14（Apache-2.0 AND ISC，密码学）；rustls 0.23.46（Apache-2.0 OR ISC OR MIT）只用于测试。以上均为 crates.io 依赖。rcgen 选择 MIT，见 rcgen-MIT.txt；ring 的许可说明见 ring-NOTICE.txt，各部分原文见 ring-ISC.txt、ring-BoringSSL.txt 与 ring-once_cell-MIT.txt。

- 主题色彩（src/theme_color.rs）：HCT 色彩空间、求解器、色调调色板与动态色调规则移植自 chen08209/prism_ui（cae9a43，GPL-3.0）的 lib/hct，后者源自 Google material_color_utilities（Copyright 2021 Google LLC，Apache-2.0，https://github.com/material-foundation/material-color-utilities）；按 Apache-2.0 保留版权声明，许可全文见 Apache-2.0.txt。

- 圆形国旗（ui/circle-flags/）：circle_flags 7.0.0（pub.dev，原版 v0.9.7 锁定的同一归档），MIT，Copyright (c) 2021-2030 Cedric Vanden Bosch，全文见 circle_flags-MIT.txt，改动见 ui/circle-flags/NOTICE.md。
- resvg 0.48.1：Apache-2.0 OR MIT。原为 Slint 的传递依赖（版本已在 Cargo.lock 锁定），本轮直接用于把出口国旗栅格化后绘制球面翻转；选择 MIT，见 resvg-MIT.txt。
