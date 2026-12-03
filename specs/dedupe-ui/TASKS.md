# TASKS · 去重前端流程与二次确认（P1-7）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)
> 勾选规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §9。

| 项 | 值 |
|---|---|
| 对应规范 | P1-7 |
| 当前进度 | **0 / 13** |
| 迁移编号占用 | 无 |
| 依赖 | P1-6（去重命令）；复用 `ConfirmDialog.vue` |
| 最后更新 | 2026-12-03 |

---

## 阶段 0 · 前置

- [ ] **T0.1** 复核 `ConfirmDialog.vue` 的 props/emit 契约，确认 `@confirm` 仅点确认触发、`@cancel` 覆盖取消/Esc/遮罩 — `src/components/ConfirmDialog.vue` — 验证：贴出 emit 触发点行号；引用阶段 4 已验证的「点取消不触发 applyEnable」证据
- [ ] **T0.2** 确认 P1-6 三命令已注册且可用 — `src-tauri/src/lib.rs` — 验证：`cargo test --test hardening` 通过、5 命令在 `invoke_handler`

## 阶段 1 · 组件骨架（只读展示）

- [ ] **T1.1** 建 `DuplicatesPanel.vue`：加载 `duplicate_groups` + `similar_groups`，合并 + 分页（每页 50 组） — `src/components/DuplicatesPanel.vue` — 验收 M1 — 验证：`npm run build` 通过
- [ ] **T1.2** 组内缩略图展示：复用 `loadThumbsByIds`（并发 8）+ 缺失占位 — `DuplicatesPanel.vue` — 验收 M1 — 验证：`npm run build` 通过
- [ ] **T1.3** 保留项单选：未选时「移除其余」按钮 disabled — `DuplicatesPanel.vue` — 验收 M2 — 验证：组件逻辑自检（真机 M2 走查）

## 阶段 2 · 二次确认流程

- [ ] **T2.1** 接 `ConfirmDialog.vue`：apply 确认弹窗，文案含「仅从索引移除，不删除原图；可撤销」 — `DuplicatesPanel.vue` — 验收 M3 — 验证：`npm run build` 通过
- [ ] **T2.2** 确认回调里调 `dedupe_apply(confirm=true)`，取消/Esc/遮罩不发命令 — `DuplicatesPanel.vue` — 验收 M3/M4 — 验证：真机埋点（DESIGN §3.2）取证
- [ ] **T2.3** 接 `dedupe_history` + undo 确认弹窗 + `dedupe_undo(confirm=true)` — `DuplicatesPanel.vue` — 验收 M4 — 验证：`npm run build` 通过
- [ ] **T2.4** `App.vue` 挂载入口 + 操作成功后刷新分组与主视图 — `src/App.vue` — 验收 M4 — 验证：`npm run build` 通过

## 阶段 3 · 契约与验收

- [ ] **T3.1** `contract.test.mjs` 加消费侧 interface 断言（DuplicateGroup / DedupeAction 等） — `tests/contract.test.mjs` — 验收 M5 — 验证：`npm run test:contract` 通过
- [ ] **T3.2** 真机 M3 埋点：点取消 → `dedupe_apply` 调用计数 0；点确认 → 计数 1 — 真机（临时库） — 依赖 T2.2 — 验收 M3 — 验证：埋点日志贴入完成记录
- [ ] **T3.3** 真机 M1/M2/M4 全流程走查（选保留→取消→确认→撤销） + DOM ≤ 300 — 真机（临时库） — 依赖 T2.4 — 验收 M1/M2/M4 — 验证：按 TESTPLAN §4 记录
- [ ] **T3.4** 全量回归 `test-all.sh` + `check-specs` — 仓库根 — 依赖 T3.1、T3.3 — 验证：真实输出贴入完成记录

## 验收映射

| 验收编号 | 对应任务 | 证据位置 |
|---|---|---|
| M1 | T1.1、T1.2、T3.3 | 真机分组展示走查 |
| M2 | T1.3、T3.3 | 真机按钮禁用走查 |
| M3 | T2.1、T2.2、T3.2 | 真机埋点：取消 0 次 / 确认 1 次命令调用 |
| M4 | T2.3、T2.4、T3.3 | 真机 apply→undo 全流程 |
| M5 | T3.1 | `npm run test:contract` |

## 完成记录

> 全部任务未开始（草案阶段）。实现时把真实命令输出贴在这里，禁止编造。

（待填）
