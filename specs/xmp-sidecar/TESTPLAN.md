# TESTPLAN · XMP sidecar 写回（P1-8）

> 上游：[`SPEC.md`](./SPEC.md) §7。验证命令见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §8。

| 项 | 值 |
|---|---|
| 对应规范 | P1-8 |
| 用例总数 | 15 |
| 自动化率 | 自动 15 / 手工 0（GUI 留用户，不计自动化） |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 10/11 x64 |
| 真实库 | `%APPDATA%\com.lumina.photo\lumina.db`（绝不写入） |
| 造数库 | 内存库 v9 + 临时目录真实 PNG |
| 模型 | 不涉及 |

## 2. 用例表

| 用例 | 对应验收 | 类型 | 前置条件 | 步骤 | 期望结果 | 判定阈值 |
|---|---|---|---|---|---|---|
| TC-N1a | N1 | 单测 | 新 settings | status | enabled=false | 默认关 |
| TC-N1b | N1 | 单测 | 开关关闭 | write confirm=true | Err，无文件 | 0 文件 |
| TC-N2 | N2 | 单测 | 开关关闭 | set_enabled confirm=false | Err，settings 不变 | 0 变化 |
| TC-N3a | N3 | 单测 | 开关开启 | write confirm=false | Err，无文件 | 0 文件 |
| TC-N3b | N3 | 单测 | 开关开启 | import confirm=false | Err，DB 不变 | 0 变化 |
| TC-N4a | N4 | 单测 | 2 标签+rating4 | build→parse | 往返一致 | 完全一致 |
| TC-N4b | N4 | 单测 | 特殊字符标签 | 往返 | 正确转义还原 | 无注入 |
| TC-N4c | N4 | 单测 | IMG_001.jpg | sidecar_path | IMG_001.jpg.xmp | 精确 |
| TC-N5 | N5 | 单测 | 含 lr/注释/PI/属性 | write | 未知节点保留 | 节点对比一致 |
| TC-N6a | N6 | 单测 | sidecar 2 标签+rating5 | import | 标签/星级恢复 | 2+1 |
| TC-N6b | N6 | 单测 | 无 sidecar | import | skipped=1 | 1 |
| TC-N7a | N7 | 单测 | 已有 sidecar | write | 生成唯一备份，sidecar 更新 | 1 备份 |
| TC-N7b | N7 | 故障注入 | 替换前失败 | write | 原 sidecar 字节不变，备份在 | 不截断 |
| TC-N8 | N8 | 单测 | 真实 PNG | write + watcher normalize | 原图 SHA256 不变；sidecar 被忽略 | 全部通过 |
| TC-N9 | N9 | 前端/Rust | interface | contract+hardening | 键名一致 | 0 差异 |

## 3. 造数方法

- 3 张真实 PNG，记录原图 SHA256。
- 预置 sidecar 含 `lr:hierarchicalSubject`、注释、PI、额外属性。
- 故障注入通过注入的 writer/替换钩子触发，不伪造日志。
- 清理：临时目录由 fixture 删除。

## 4. 手工验证步骤

当前无临时 profile 入口，GUI 真机不在真实库执行。用户在隔离环境走查：默认关→开启取消/确认→写回→检查 sidecar/备份→重建索引→导入。未执行则保持留用户，不得编造截图。

## 5. 回归范围

| 模块 | 必测项 |
|---|---|
| watcher | `.xmp`/`.xmp.bak-*` 不触发 |
| hardening | 迁移链 v9 |
| P1-2 | 标签 core 复用 |
| 原图安全 | SHA256 前后一致 |
| 契约 | 3 个结果结构 |

## 6. 证据留存

- 原图 SHA256、备份哈希、故障注入输出贴入 `TASKS.md`。
- 真机证据必须 DPI-aware、真实操作。
- 禁止编造。
