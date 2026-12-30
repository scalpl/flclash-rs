# 文档索引

项目根目录的文档描述现状：[README](../README.md)、[功能迁移清单](../FUNCTIONAL_PARITY.md)、[配置管线](../CONFIGURATION_PARITY.md)、[策略组](../PROXY_PARITY.md)、[请求页](../REQUEST_PARITY.md)、[上游跟进](../UPSTREAM_SYNC.md)、[更新记录](../CHANGELOG.md)。本目录是补充说明与历史记录。

## 接手开发

1. [当前交接](HANDOVER.md)列出分支与版本、构建测试、发版步骤和剩余工作。
2. [Windows 回归与发布验收](WINDOWS_ACCEPTANCE.md)列出实机验收项、复查命令和打包前检查。
3. [项目约定](../AGENTS.md)说明移植边界、测试隔离与上游对照要求。

## design：设计说明

- [自定义资源删除前依赖提示](design/CONFIGURATION_DELETE_DEPENDENCIES.md)
- [配置引用重命名](design/CONFIGURATION_REFERENCES.md)
- [节点与策略组引用改名](design/PROXY_REFERENCE_RENAMES.md)

## mitm：MITM 工作记录

以下是旧版抓包实现的设计与验证记录。开发分支的模块管理和资源同步现状见[功能迁移清单](../FUNCTIONAL_PARITY.md)。回顾早期设计时，从 [MITM_PLAN.md](mitm/MITM_PLAN.md) 读起。

- [MITM 完整文本与图片查看](mitm/MITM_BODY_CONTENT.md)
- [MITM 正文只读查找](mitm/MITM_BODY_FIND.md)
- [本地 MITM 抓包生命周期](mitm/MITM_CAPTURE_LIFECYCLE.md)
- [MITM 桌面交换详情弹层](mitm/MITM_DETAIL_SHEET.md)
- [MITM 交换详情标签移植](mitm/MITM_DETAIL_TABS.md)
- [MITM 交换记录列表适配](mitm/MITM_EXCHANGE_LIST.md)
- [交换记录生成模块规则（2026-11-17）](mitm/MITM_EXCHANGE_RULES.md)
- [MITM 正文十六进制页](mitm/MITM_HEX_VIEW.md)
- [MITM HTTP/1.1 临时头过滤](mitm/MITM_HOP_HEADERS.md)
- [MITM 模块备份与恢复（2026-11-17）](mitm/MITM_MODULE_BACKUP.md)
- [MITM 模块移植记录（2026-11-17）](mitm/MITM_MODULE_PORT.md)
- [模块普通规则应用（2026-11-17）](mitm/MITM_MODULE_ROUTING.md)
- [MITM 实现工作记录](mitm/MITM_PLAN.md)

## history：历史记录

当时的交接、进度、上游跟进、网络排查和逐版本验证记录，按原样保留，只调整了文件间的链接。其中的“当前”“下一步”“尚未完成”都指写成时的状态，现状以根目录文档为准。

- [逐版本验证记录（0.5.2 至 0.30.0 及 MITM 开发）](history/VALIDATION.md)
- [界面验收（0.23.0 至 0.30.0）](history/UI_AUDIT.md)
- [上游跟进记录：v0.9.5 及以前](history/UPSTREAM_SYNC_TO_0.9.5.md)
- [功能迁移清单的历史补充](history/FUNCTIONAL_PARITY_NOTES.md)
- [MITM 开工前项目交接基线](history/PROJECT_HANDOVER_0.30.0.md)
- [FlClash RS 0.31.0 开发交接](history/PROJECT_HANDOVER_0.31.0.md)
- [项目交接：2026-11-18](history/HANDOVER_2026-11-18.md)
- [项目交接：2026-11-24](history/HANDOVER_2026-11-24.md)
- [项目交接：2026-12-18](history/HANDOVER_2026-12-18.md)（分支、发版与内核背景）
- [项目交接：2026-12-19](history/HANDOVER_2026-12-19.md)（目录、日志页和回归基线）
- [项目交接：2026-12-20](history/HANDOVER_2026-12-20.md)（仪表盘、预设、备份、托盘和字体）
- [项目交接：2026-12-21](history/HANDOVER_2026-12-21.md)（构建恢复、侧栏材质与主题存档）
- [2026-11-16 接续记录](history/PROGRESS_2026-11-16.md)
- [2026-11-17 MITM 上传流式转发](history/PROGRESS_2026-11-17.md)
- [MITM 模块管理接线记录](history/PROGRESS_2026-11-17_MODULE_UI.md)
- [2026-11-18 接续记录](history/PROGRESS_2026-11-18.md)
- [2026-11-19 进度](history/PROGRESS_2026-11-19.md)
- [2026-11-20 进度](history/PROGRESS_2026-11-20.md)
- [2026-11-22 进度](history/PROGRESS_2026-11-22.md)
- [AdGuard 关闭后的回环对照](history/NETWORK_ADGUARD_COMPARISON_2026-11-19.md)
- [网络回归定位记录](history/NETWORK_REGRESSION_2026-11-17.md)
- [回环传输：套接字统计与非夹具错误页](history/NETWORK_SOCKET_EVIDENCE_2026-11-18.md)
- [2026-11-16 本地空间清理](history/CLEANUP_2026-11-16.md)
- [0.30.0 逐文件哈希基线](history/BASELINE_0.30.0.json)
