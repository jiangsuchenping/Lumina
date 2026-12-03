# TESTPLAN · 去重前端流程与二次确认（P1-7）

> 上游：[`SPEC.md`](./SPEC.md) §7 验收标准。本文件把「标准」落成「可执行的用例」。
> 验证命令统一见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §8。

| 项 | 值 |
|---|---|
| 对应规范 | P1-7 |
| 用例总数 | 8 |
| 自动化率 | 自动 2（契约）+ 手工 6（真机） |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 10/11 x64 |
| 真实库 | `%APPDATA%\com.lumina.photo\lumina.db`（**真机走查用临时 profile，不碰真实库**） |
| 造数库 | 临时库 + 临时目录造 3 组重复照片（内容相同/相似 PNG） |
| 模型 | 不涉及 |

⚠️ 真机走查必须隔离到临时 profile：`data_dir` 由 Tauri `app_data_dir()` 固定，无环境变量覆盖；若无法隔离，则真机用例留用户执行，不得在真实库上跑 apply/undo。

## 2. 用例表

| 用例 | 对应验收 | 类型 | 前置条件 | 步骤 | 期望结果 | 判定阈值 |
|---|---|---|---|---|---|---|
| TC-M1 | M1 | 真机 | 临时库 3 组重复 | 打开去重面板 | 显示 exact/similar 两类，缩略图/占位正常 | 3 组全显示 |
| TC-M2 | M2 | 真机 | 未选保留项 | 观察「移除其余」按钮 | 按钮 disabled | 不可点击 |
| TC-M3a | M3 | 真机埋点 | 已选保留项 | 点「移除其余」→ 点取消 | 弹窗关闭，`dedupe_apply` 调用计数 **0**，分组不变 | 0 次调用 |
| TC-M3b | M3 | 真机埋点 | 同上 | 点「移除其余」→ 按 Esc | 同上 | 0 次调用 |
| TC-M3c | M3 | 真机埋点 | 同上 | 点「移除其余」→ 点遮罩 | 同上 | 0 次调用 |
| TC-M4a | M4 | 真机 | 弹窗已开 | 点确认 | `dedupe_apply(confirm=true)` 调用 1 次；移除项从视图消失 | 1 次调用 |
| TC-M4b | M4 | 真机 | apply 后 | 打开历史点撤销→确认 | `dedupe_undo(confirm=true)` 调用 1 次；照片恢复 | 恢复原状 |
| TC-M5 | M5 | 前端测试 | TS interface 已声明 | `npm run test:contract` | interface 键名与 Rust 快照一致 | 0 差异 |

## 3. 造数方法

- 临时库造 3 组：2 张内容完全相同（exact）、2 张 pHash 相近（similar）、1 组单张（不应显示）。
- 临时目录造对应 PNG 文件供缩略图读取。
- 真机埋点方法：沿用阶段 4 的前端临时 `console.log` 埋点（如 `CONFIRM BUTTON CLICKED` → `invoke dedupe_apply`），抓日志看时序；完成后移除埋点代码。
- 清理：临时库/目录随测试删除；埋点代码不提交。

## 4. 手工验证步骤

1. 启动隔离 profile 的应用，进入去重面板。
2. 逐条执行 TC-M1~M4，每步记录埋点日志与截图（DPI-aware，`scripts/capture_window.py`）。
3. 特别核对 TC-M3a/b/c 三种取消路径——这是用户红线，必须三种都为 0 次调用。
4. 确认弹窗文案显示「仅从索引移除，不删除原图」。

⚠️ 取证纪律：埋点日志与截图必须来自真实操作；截图需与埋点事件时序对应（延续阶段 4 的 `GATE BUTTON clicked → CONFIRM CLICKED → applyEnable` 方法），禁止合成。

## 5. 回归范围

| 模块 | 必测项 |
|---|---|
| `ConfirmDialog.vue` | 既有二次确认行为不变（阶段 4 用例回归） |
| P1-6 命令 | apply/undo/history 单测全过 |
| `contract.test.mjs` | 消费侧 interface 交叉校验 |
| `npm run build` | vue-tsc 通过 |

## 6. 证据留存

- 埋点日志：`C:\t\evidence\dedupe-ui-<日期>.log`（真实运行输出）。
- 截图：`C:\t\evidence\dedupe-ui-<场景>.png`，DPI-aware 抓取，命名含场景（cancel-esc / confirm / undo）。
- 未执行的真机项保持 `- [ ]`，不得编造或伪造截图。
