# 原版应用图标

`mod.rs`、`windows.rs`、`png.rs` 来自 chen08209/FlClash v0.9.5（`deba70d`）的
`plugins/rust_api/rust/src/app_icon/`（该目录最后一次改动为 888a1df），原始测试随文件保留。遵循 GPL-3.0-or-later。

改动只有：

- `windows_sys::` 路径改为 `windows_sys_061::`（Cargo 以该名称引入 windows-sys 0.61，新增 `Win32_Graphics_Gdi` 特性）；
- `mod.rs` 去掉 Linux / macOS 两个模块及其选择分支（本项目只在 Windows 上运行），非 Windows 回退保留。

调用方式同上游 `api/app_icon.rs:app_icon_file`：按进程路径取 `size` 像素的 PNG 缓存文件，缓存放在本程序数据目录 `app-icons/`。
以后跟进时整文件替换这三个文件后重做以上改动。
