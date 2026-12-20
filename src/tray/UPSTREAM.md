# 原版托盘

`windows.rs` 来自 chen08209/FlClash v0.9.6（`dc3f620159197a3bfeb99f6d70185266d314de42`）的
`plugins/rust_api/rust/src/tray/windows.rs`（文件最近改动 e64db21b），保留原始测试，遵循 GPL-3.0-or-later。
`ui/tray/status_1~4.ico` 保留本项目 0.38.0 的图标，见 4dc776a。

本地适配包括以下改动。

- 保留 os_build 的 crate 可见性。原版 OnceLock 会记住第一次创建失败，现用 Mutex 串行创建，只缓存成功的句柄。
- main.rs 的 TrayShared 仅缓存已接受的菜单。安装或显示失败后，至少五秒再随下一次状态快照重试，连续相同错误只记录一次。首次失败时静默启动显示窗口，关闭到托盘改为最小化。Explorer 重启和 Shell_NotifyIconW 的重试仍由底层处理。
- `windows_sys::` 路径改为 `windows_sys_061::`（与系统代理相同，Cargo 以该名称引入 windows-sys 0.61）；
- `use crate::api::tray::…` 改为 `use super::…`：`mod.rs` 里的类型取自上游 `api/tray.rs`，去掉 Flutter 桥接（`TrayImage` 只保留 Windows 用到的 `path`），上游发给 Dart 的 `StreamSink` 换成 `mpsc::Sender`。

`menu.rs` 是 `lib/common/tray.dart` 的 Windows 部分（菜单、状态图标、提示文字）与 `lib/common/keyboard.dart`
ShortcutLabels（快捷键列）的 Rust 移植，属于本项目适配；`main.rs` 按原版 `tray_manager.dart`：左键打开窗口，右键打开菜单。

适配：“启动 / 暂停”对本程序启动的内核为停止，对外部内核为断开；图标由程序写入数据目录 `tray/` 后按路径加载（上游从安装目录加载）；未接入安全模式图标（本项目无安全模式）。
以后跟进时先对比上游 tray 目录与 tray.dart，整文件替换 `windows.rs` 后重做以上改动。
