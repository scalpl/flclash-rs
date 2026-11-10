# 原版脚本引擎

`mod.rs`、`console.rs` 与 `tests/fixtures/profile_script.js`、`profile_config.json` 来自
chen08209/FlClash 提交 be84736605527034689c95bf27828ff27d912c5e 的
`plugins/rust_api/rust/src/script` 和 `plugins/rust_api/rust/tests/fixtures`。
遵循本项目与原项目 GPL-3.0-or-later。未把 Flutter / FRB 桥接生成文件带入原生程序。

脚本语义、10 秒超时、256 MiB 最大堆与 console 保持原实现；原始测试同步复制。
`configuration.rs` 对应 `lib/common/javascript.dart` 的配置对象编解码与返回对象检查。
底层 rquickjs 锁定的具体版本见 Cargo.lock；第三方许可证位于 licenses。
以后更新时先比较上述原始路径及测试，再更新适配层，不能将 JS 语义另写成简化解释器。
