# 原版系统代理

`mod.rs`（上半部分）、`pac.rs`、`windows.rs`、`wininet.rs` 来自 chen08209/FlClash v0.9.4
（`89791d7c11978bf9b580ba71bffcb00506a17659`）的 `plugins/rust_api/rust/src/proxy`，该目录最后一次改动为 ea458b5；`pac.rs` 已按 v0.9.6（`e64db21b`，同时处理的 PAC 请求上限 16）整文件更新，该提交对 `mod.rs` 的改动只涉及 Linux / macOS，Windows 路径不变。
遵循本项目与原项目 GPL-3.0-or-later；原始测试随文件保留。

改动只有：

- `windows.rs` 的 `windows_sys::` 路径改为 `windows_sys_061::`（Cargo 中以该名称引入 windows-sys 0.61，与本项目其余代码使用的 0.59 并存）。
- `mod.rs` 去掉 Linux / macOS 的 `command`、`linux`、`macos` 模块及 `without_wininet_local`（这些文件未带入），`pac` 与 `platform` 的平台条件随之只保留 Windows；文末“FlClash RS adaptation”一节为本项目适配：默认 PAC 脚本（`lib/models/config.dart` defaultPacScript）和按网络设置调用 `start` 的 `start_for`。

以后跟进时先对比上游该目录的差异，整文件替换后再重做以上两处改动，不要在拷贝文件里另写逻辑。
