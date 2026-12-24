# 模块普通规则应用（2026-11-17）

> 2026-12-24 起自写的本地代理、重写与脚本引擎已删除，解密改由 Concord 内核完成，见 [UPSTREAM_SYNC.md](../../UPSTREAM_SYNC.md) 的“MITM 改用 Concord”。以下做法只用于非 Concord 内核。

参考 FlClash `be84736605527034689c95bf27828ff27d912c5e`：

- `providers/state/profile.dart:setupState / mitmModuleSources`：只有 MITM 开启时汇总模块，只使用已启用且正文存在的模块。
- `common/mitm_module.dart:mergeMitmModules`：模块顺序、参数替换与规则转换。
- `common/task.dart:makeRealProfileTask`：先完成脚本 / 覆写 / 扩展处理，最后以 `[...mitm.rules, ...rules]` 前置模块普通路由规则。
- `test/common/task_test.dart:modules join the mitm lists and lead the rules`：模块规则在原配置规则之前。

## 适配层

- `src/mitm/runtime.rs`：读取现有仓库的启用模块编译结果，将普通规则加入最终 YAML；不把 URL / 头 / 正文重写或脚本伪装成普通路由规则。
- `src/store.rs:runtime_with_profiles`：统一入口，标准 / 脚本扩展 / 自定义配置、配置预览、订阅更新和启动都使用同一套规则组合，不修改原始配置正文或覆写文件。
- `src/worker.rs:apply_module_rules / apply_module_changes`：模块新增 / 更新、参数、启用状态、排序、删除完成后应用到本程序启动的内核。有效普通规则未变化时不重载；打开详情、编辑草稿等动作也不重载。
- MITM 总开关关闭时移除模块普通规则，打开时重新加入。模块主机列表仍通过原有本地代理在线更新。

自有内核应用前先生成候选并运行现有核心校验，成功后才重载并保存 `runtime.yaml`。重载或文件保存失败时尝试恢复旧内核配置；校验失败不修改正在运行的配置。模块源仍保存，供用户修正后再次保存或切换模块状态重新应用；不在后台无限重复重载。

本地保存模块不会更新附加的外部控制器。它的规则不修改，退出该客户端也不停止外部内核；模块会在将来启动本程序自有内核时使用。测试中的外部控制器由另一组测试实例启动，未操作用户原版进程。

## 验证与边界

- 配置组合专项 3/3：`.dev/mitm-routing-unit-20261117.log`，覆盖标准 / 自定义配置、脚本 / 扩展顺序、覆写、模块排序 / 参数、禁用 / 缺失正文、不重复注入，以及关闭 MITM 时不读取损坏模块索引。
- 真实自有 / 附加控制器专项 2/2：`.dev/mitm-routing-owned-fixed-20261117.log`。检查真实 `/rules`、参数更新、模块开关、MITM 总开关、校验候选写入失败、Windows 运行文件共享锁造成的提交失败及旧配置恢复。
- 初次新增用例有两项错误前提：客户端可能在启动时已经连接控制器；非法 CIDR 会按上游语义在解析阶段跳过。已修正测试前提，以实际校验候选写入失败验证保留旧配置，未放宽生产校验或现有断言。原失败和诊断日志保留。
- 全串行（含忽略项）200/202：`.dev/mitm-routing-full-20261117.log`。新增 5 项通过；失败仍为既有配置脚本下载和 MITM 大上传的 Windows 10054，没有修改断言、增加重试或跳过。未替换 0.30.0 发布入口。
- 开发版离线构建成功：`.dev/mitm-routing-build-20261117.log`。模块页 23 个离屏状态及实际点击断言通过（退出码 0），已检查 620px 窄窗的提示和详情显示；证据 `.dev/mitm-modules-routing-preview-20261117/`。
- 本批 23 张生成 BMP 逐张核对像素后无损转换为 PNG，节省 76,734,038 字节，清单 `.dev/mitm-routing-preview-compression-20261117.json`；用户数据 / 发布目录和故障日志保留。

已接入的是模块普通路由规则和主机列表；URL / 头 / 正文重写、map-local、MITM JS、定时脚本以及 HTTP/2 / WebSocket / QUIC 仍未完成。详见 `MITM_MODULE_PORT.md`。
