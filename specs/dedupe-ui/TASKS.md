# TASKS · 去重前端流程与二次确认（P1-7）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)

| 项 | 值 |
|---|---|
| 对应规范 | P1-7 |
| 当前进度 | **0 / 12** |
| 迁移编号占用 | 无 |
| 依赖 | P1-6 |
| 最后更新 | 2026-12-03 |

---

## 阶段 0 · 前置

- [ ] **T0.1** 复核 ConfirmDialog emit 与取消/Esc/遮罩行为 — `src/components/ConfirmDialog.vue` — 验证：贴出触发点
- [ ] **T0.2** 确认 P1-6 命令与 `DuplicateGroup.files` 已可用 — `src-tauri/src/lib.rs`、`commands.rs` — 验证：契约测试通过

## 阶段 1 · 纯逻辑与展示

- [ ] **T1.1** 新建 `dedupeLogic.ts`：exact/similar 入参、分页、禁用状态 — `src/dedupeLogic.ts` — 验收 M2 — 验证：Node 测试通过
- [ ] **T1.2** 新建 `tests/dedupeLogic.test.mjs`：字段分派、保留项排除、分页 — `tests/dedupeLogic.test.mjs` — 依赖 T1.1 — 验收 M2 — 验证：`node --test tests/dedupeLogic.test.mjs`
- [ ] **T1.3** `DuplicatesPanel.vue` 加载分组、双层分页、缩略图/占位 — `src/components/DuplicatesPanel.vue` — 验收 M1 — 验证：`npm run build`
- [ ] **T1.4** exact 保留 fileId、similar 保留 photoId — `src/components/DuplicatesPanel.vue` — 依赖 T1.1 — 验收 M2 — 验证：纯逻辑 + build

## 阶段 2 · 确认与撤销

- [ ] **T2.1** apply ConfirmDialog，文案含“不删除原图”，确认回调才 invoke — `src/components/DuplicatesPanel.vue` — 验收 M3 — 验证：build + 代码审查
- [ ] **T2.2** history + undo ConfirmDialog + invoke — `src/components/DuplicatesPanel.vue` — 验收 M4 — 验证：build
- [ ] **T2.3** `App.vue` 入口与操作后刷新 — `src/App.vue` — 验收 M5 — 验证：build
- [ ] **T2.4** 真机 M3/M4/M5 留用户：隔离环境取消三种路径、apply、undo、DOM — 真机 — 依赖 T2.3 — 验证：未执行则明确留用户

## 阶段 3 · 契约与回归

- [ ] **T3.1** 前端 interface + contract/hardening — `src/`、`tests/contract.test.mjs`、`src-tauri/tests/hardening.rs` — 验收 M6 — 验证：契约测试通过
- [ ] **T3.2** 全量回归 + 规范校验 — 仓库根 — 依赖 T3.1 — 验证：`bash scripts/test-all.sh`、`node scripts/check-specs.mjs`

## 验收映射

| 验收编号 | 对应任务 | 证据位置 |
|---|---|---|
| M1 | T1.3/T2.4 | 展示/真机 |
| M2 | T1.1/T1.2/T1.4 | 纯逻辑 |
| M3 | T2.1/T2.4 | 取消真机 |
| M4 | T2.2/T2.4 | apply/undo |
| M5 | T2.3/T2.4 | 刷新 |
| M6 | T3.1 | 契约 |

## 完成记录

> 全部任务未开始。实现时贴真实输出，禁止编造。

（待填）
