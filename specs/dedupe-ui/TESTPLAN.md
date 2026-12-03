# TESTPLAN · 去重前端流程与二次确认（P1-7）

> 上游：[`SPEC.md`](./SPEC.md) §7。验证命令见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §8。

| 项 | 值 |
|---|---|
| 对应规范 | P1-7 |
| 用例总数 | 11 |
| 自动化率 | 自动 4（纯逻辑/契约）/ 手工 7（真机留用户） |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 10/11 x64 |
| 真实库 | `%APPDATA%\com.lumina.photo\lumina.db`（绝不写入） |
| 造数库 | 临时库/临时目录；GUI 需隔离 profile |
| 模型 | 不涉及 |

## 2. 用例表

| 用例 | 对应验收 | 类型 | 前置条件 | 步骤 | 期望结果 | 判定阈值 |
|---|---|---|---|---|---|---|
| TC-M1a | M1 | 纯逻辑 | exact/similar fixtures | 分页/缩略图 ID 收集 | 只收集可见项 | 不越界 |
| TC-M1b | M1 | 真机 | 隔离环境 | 打开面板 | 两组展示、占位正常 | 留用户 |
| TC-M2a | M2 | 纯逻辑 | exact 组 | 构造 apply | 只含 fileId | 0 photoId |
| TC-M2b | M2 | 纯逻辑 | similar 组 | 构造 apply | 只含 photoId、groupKey 含 threshold | 0 fileId |
| TC-M2c | M2 | 真机 | 未选保留项 | 观察按钮 | disabled | 留用户 |
| TC-M3a | M3 | 真机埋点 | 弹窗打开 | 点取消 | apply 调用 0 | 0 |
| TC-M3b | M3 | 真机埋点 | 弹窗打开 | Esc | apply 调用 0 | 0 |
| TC-M3c | M3 | 真机埋点 | 弹窗打开 | 点遮罩 | apply 调用 0 | 0 |
| TC-M4 | M4 | 真机 | apply 后 | 确认→撤销 | 各调用 1 次，视图恢复 | 留用户 |
| TC-M5 | M5 | 真机 | 操作成功 | 观察分组/历史/主视图 | 三处刷新 | 留用户 |
| TC-M6 | M6 | 前端/Rust | interface | contract+hardening | 键名一致 | 0 差异 |

## 3. 造数方法

- exact 必须由真实扫描生成同 hash 多文件。
- similar 使用真实 pHash 候选。
- 真机埋点必须来自真实 invoke/日志，禁止合成。

## 4. 手工验证步骤

当前 `data_dir` 固定且无临时 profile 入口，所有真机用例标“留用户”。用户在隔离环境执行时记录 DPI-aware 截图与调用日志；未执行不得打勾。

## 5. 回归范围

| 模块 | 必测项 |
|---|---|
| ConfirmDialog | 既有取消行为 |
| P1-6 | apply/undo/history |
| P0-4 | DOM/分页 |
| 契约 | 消费侧 interface |

## 6. 证据留存

- 纯逻辑/契约输出贴入 `TASKS.md`。
- 真机日志/截图必须同轮同源。
- 禁止编造。
