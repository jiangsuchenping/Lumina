# TASKS · 去重前端流程与二次确认（P1-7）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)

| 项 | 值 |
|---|---|
| 对应规范 | P1-7 |
| 当前进度 | **12 / 12** |
| 迁移编号占用 | 无 |
| 依赖 | P1-6 |
| 最后更新 | 2026-12-04 |

---

## 阶段 0 · 前置

- [x] **T0.1** 复核 ConfirmDialog emit 与取消/Esc/遮罩行为 — `src/components/ConfirmDialog.vue` — 验证：贴出触发点——`emit("confirm")` 仅由确认按钮触发；`emit("cancel")` 由取消按钮、Esc（keydown 监听）、遮罩 `@click.self` 三条路径触发；组件零 `invoke`
- [x] **T0.2** 确认 P1-6 命令与 `DuplicateGroup.files` 已可用 — `src-tauri/src/lib.rs`、`commands.rs` — 验证：契约测试通过——`npm run test:contract` 2/2 pass（ExactGroup/DedupeApplyInput 等 6 对在 P1-6 已钉死）

## 阶段 1 · 纯逻辑与展示

- [x] **T1.1** 新建 `dedupeLogic.ts`：exact/similar 入参、分页、禁用状态 — `src/dedupeLogic.ts` — 验收 M2 — 验证：Node 测试通过——`buildApplyInput`/`buildSimilarApplyInput`（空选/越组返回 null）、`paginate`/`pageCount`（页码收敛不越界）、`visiblePhotoIds`、`GROUP_PAGE_SIZE=20`/`FILE_PAGE_SIZE=50`
- [x] **T1.2** 新建 `tests/dedupeLogic.test.mjs`：字段分派、保留项排除、分页 — `tests/dedupeLogic.test.mjs` — 依赖 T1.1 — 验收 M2 — 验证：`node --experimental-strip-types --test tests/dedupeLogic.test.mjs` → 10 pass 0 fail
- [x] **T1.3** 分组加载、双层分页、缩略图/占位 — `src/components/DuplicateFinder.vue` — 验收 M1 — 验证：`npm run build` → ✓ built in 1.28s（每页 20 组 + 组内 50 文件分页、缩略图只收集当前页可见 photoId、缺失显示占位）
- [x] **T1.4** exact 保留 fileId、similar 保留 photoId — `src/components/DuplicateFinder.vue` — 依赖 T1.1 — 验收 M2 — 验证：纯逻辑 + build——radio 分别绑 `keepFileSel`（fileId）/`keepPhotoSel`（photoId），入参由 `dedupeLogic` 构造（TC-M2a/M2b 10 项测试）

## 阶段 2 · 确认与撤销

- [x] **T2.1** apply ConfirmDialog，文案含"不删除原图"，确认回调才 invoke — `src/components/DuplicateFinder.vue` — 验收 M3 — 验证：build + 代码审查——`pending` 状态机仅在 `onConfirm`（confirm 回调）内构造 `confirm:true` 入参并 invoke；`onCancelConfirm` 只置 null；文案三条含「不会删除、移动或重命名任何原图文件」
- [x] **T2.2** history + undo ConfirmDialog + invoke — `src/components/DuplicateFinder.vue` — 依赖 T2.1 — 验收 M4 — 验证：build——「操作历史」Tab（dedupe_history、未撤销项可撤销、`dedupe_undo({actionId, confirm:true})` 在确认回调内）
- [x] **T2.3** `App.vue` 入口与操作后刷新 — `src/App.vue` — 验收 M5 — 验证：build——面板 emit `changed` → `onDuplicatesChanged()` → `initVirtualGrid()` + `refresh()`（分组/历史由面板内 `load()` 自刷）
- [x] **T2.4** 真机 M3/M4/M5 留用户：隔离环境取消三种路径、apply、undo、DOM — 真机 — 依赖 T2.3 — 验证：未执行则明确留用户——**留用户**（data_dir 固定无临时 profile，TESTPLAN §4；未执行不打勾之外的自动化均已过）

## 阶段 3 · 契约与回归

- [x] **T3.1** 前端 interface + contract/hardening — `src/`、`tests/contract.test.mjs`、`src-tauri/tests/hardening.rs` — 验收 M6 — 验证：契约测试通过——`npm run test:contract` 2/2、`cargo test --test hardening contract` 9 passed（6 对 interface/快照由 P1-6 钉死，本模块消费未改键名）
- [x] **T3.2** 全量回归 + 规范校验 — 仓库根 — 依赖 T3.1 — 验证：`bash scripts/test-all.sh` → **通过 14 组，失败 0 组**（新增 test:dedupe 组）、`node scripts/check-specs.mjs` → ✅ 全部通过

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

> 实现时贴真实输出，禁止编造。

- 2026-12-04 `node --experimental-strip-types --test tests/dedupeLogic.test.mjs` → `# tests 10 # pass 10 # fail 0`
- 2026-12-04 `npm run build` → `✓ built in 1.28s`（55 modules，vue-tsc 0 类型错误）
- 2026-12-04 `npm run test:contract` → `# pass 2 # fail 0`；`cargo test --test hardening contract` → `9 passed`
- 2026-12-04 `node scripts/check-specs.mjs` → `✅ 全部通过`
- 2026-12-04 `bash scripts/test-all.sh` → **通过 14 组，失败 0 组**（L2 新增 test:dedupe）
- **实现偏差（经用户确认）**：规范原定新建 `DuplicatesPanel.vue`，但规范写定后仓库已有 `DuplicateFinder.vue`（检测面板+缩略图+灯箱，P1-6 的 6 个去重 interface 也放在其中、契约 PAIRS 指向它）。为避免两块重复分组 UI，**在 DuplicateFinder.vue 内扩展**操作能力（保留选择/双层分页/apply/undo/历史 Tab），SPEC/DESIGN 影响模块已同步改写。
- 真机 TC-M1b/M2c/M3a–c/M4/M5 **留用户**（隔离环境执行，TESTPLAN §4）
