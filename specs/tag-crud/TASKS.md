# TASKS · 标签增删改与照片打标（P1-2）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)
> 勾选规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §9。

| 项 | 值 |
|---|---|
| 对应规范 | P1-2 |
| 当前进度 | **0 / 13** |
| 迁移编号占用 | 无（复用 P1-1 的 0006） |
| 依赖 | P1-1（标签表与迁移） |
| 最后更新 | 2026-12-03 |

---

## 阶段 0 · 前置

- [ ] **T0.1** 确认 P1-1 已落地：`tags`/`photo_tags` 存在、`SCHEMA_VERSION=6` — `src-tauri/src/db.rs` — 验证：`cargo test --lib migration_0006_from_v5_creates_tag_schema` 通过
- [ ] **T0.2** 复核 `duplicate_groups_core` 的分层写法，作为 `tags.rs` core 函数的模板 — `src-tauri/src/commands.rs` — 验证：贴出 core 函数签名与命令封装的对应关系

## 阶段 1 · 后端 core（内存库可测）

- [ ] **T1.1** 新建 `tags.rs`：2 个返回结构体（`TagInfo`/`TagChange`）+ `DeleteTagResult` + `TagSource` 解析 — `src-tauri/src/tags.rs` — 验收 H6 — 验证：`cargo check --lib` 通过
- [ ] **T1.2** 实现 `list_tags_core` / `tags_for_photo_core`（带照片数的聚合查询） — `tags.rs` — 验收 H1 — 验证：单测 `tag_crud_create_then_list` 通过
- [ ] **T1.3** 实现 `create_tag_core`（trim + 空名/重名校验 + 转中文错误） — `tags.rs` — 验收 H1/H2 — 验证：单测 `tag_crud_rejects_empty_and_duplicate_name` 通过
- [ ] **T1.4** 实现 `tag_photos_core` / `untag_photos_core`（事务 + 全量存在性校验 + `INSERT OR IGNORE` 幂等） — `tags.rs` — 验收 H3 — 验证：单测 `tag_photos_is_idempotent` 通过
- [ ] **T1.5** 实现 `rename_tag_core`（保 ID、保关联、UNIQUE 冲突转中文） — `tags.rs` — 验收 H4 — 验证：单测 `rename_tag_keeps_id_and_relations` 通过
- [ ] **T1.6** 实现 `delete_tag_core` 的 core 部分（统计关联数 + 级联删） — `tags.rs` — 验收 H5 — 验证：单测 `delete_tag_requires_confirm_and_cascades` 的 core 部分通过

## 阶段 2 · 命令层

- [ ] **T2.1** `commands.rs` 加 7 个命令封装（confirm 硬门槛在 delete_tag 命令层）+ async 标注 — `src-tauri/src/commands.rs` — 依赖 T1.6 — 验收 H5 — 验证：`cargo check --lib` 通过，delete_tag confirm=false 返回 Err
- [ ] **T2.2** `lib.rs` 注册 7 命令 — `src-tauri/src/lib.rs` — 依赖 T2.1 — 验证：`invoke_handler` 列表含 7 个新命令，构建通过

## 阶段 3 · 契约与验收

- [ ] **T3.1** `contract.test.mjs` 加 `TagInfo` / `TagChange` / `DeleteTagResult` 前端 interface 断言（从 TS 源码抄） — `tests/contract.test.mjs` — 验收 H6 — 验证：`npm run test:contract` 通过
- [ ] **T3.2** `hardening.rs` 加 3 个 serde 键名快照，与前端交叉校验 — `src-tauri/tests/hardening.rs` — 依赖 T3.1 — 验收 H6 — 验证：`cargo test --test hardening` 通过
- [ ] **T3.3** 全量回归：`test-all.sh` 全绿 + `check-specs` 0 error + 完成记录贴真实输出 — 仓库根 — 依赖 T3.2 — 验证：`bash scripts/test-all.sh` 与 `node scripts/check-specs.mjs`

## 验收映射

| 验收编号 | 对应任务 | 证据位置 |
|---|---|---|
| H1 | T1.2、T1.3 | `cargo test --lib tag_crud_create_then_list` |
| H2 | T1.3 | `cargo test --lib tag_crud_rejects_empty_and_duplicate_name` |
| H3 | T1.4 | `cargo test --lib tag_photos_is_idempotent` |
| H4 | T1.5 | `cargo test --lib rename_tag_keeps_id_and_relations` |
| H5 | T1.6、T2.1 | `cargo test --lib delete_tag_requires_confirm_and_cascades` |
| H6 | T1.1、T3.1、T3.2 | `npm run test:contract` + `cargo test --test hardening` |

## 完成记录

> 全部任务未开始（草案阶段）。实现时把真实命令输出贴在这里，禁止编造。

（待填）
