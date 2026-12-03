# TASKS · XMP sidecar 写回（P1-8）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)
> 勾选规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §9。

| 项 | 值 |
|---|---|
| 对应规范 | P1-8 |
| 当前进度 | **0 / 16** |
| 迁移编号占用 | **0009**（独占，已登记） |
| 依赖 | 无（可选消费 P1-2 标签） |
| 最后更新 | 2026-12-03 |

---

## 阶段 0 · 前置

- [ ] **T0.1** 确认 `settings` 表的读写 helper（`get`/`set`）位置与用法，作为 `xmp_enabled` 开关的落点 — `src-tauri/src/db.rs` — 验证：贴出 settings 读写函数签名
- [ ] **T0.2** 复核 `watcher.rs` 的 `thumb_dir` 排除逻辑，确认追加 `.xmp` 排除的插入点 — `src-tauri/src/watcher.rs` — 验证：贴出排除判断的行号

## 阶段 1 · 迁移与纯函数

- [ ] **T1.1** 建 `migrations/0009_xmp_synced_at.sql`（加列语句单列）+ `db.rs` 常量/分支/守卫/`SCHEMA_VERSION=9` — `migrations/0009_xmp_synced_at.sql`、`src-tauri/src/db.rs` — 验收 N1 — 验证：`cargo check --lib` 通过
- [ ] **T1.2** 迁移单测：v8→v9 加列、幂等、数据不丢 — `db.rs` 测试模块 — 依赖 T1.1 — 验证：`cargo test --lib migration_0009_*` 通过
- [ ] **T1.3** 建 `xmp.rs`：`build_xmp` / `parse_xmp` / `sidecar_path_for` / `escape_xml` — `src-tauri/src/xmp.rs` — 验收 N4 — 验证：`cargo check --lib` 通过
- [ ] **T1.4** 单测 N4：往返一致（build→parse 标签/星级相同）+ 特殊字符转义（`< & > " '`）+ 命名规则（`IMG.jpg` → `IMG.jpg.xmp`） — `xmp.rs` 测试模块 — 验收 N4 — 验证：`cargo test --lib xmp_write_produces_valid_xml` 通过

## 阶段 2 · 核心逻辑

- [ ] **T2.1** 实现 `write_core`（开关/目录校验/合并已有 sidecar/写文件/更新 synced_at） — `src-tauri/src/xmp.rs` — 验收 N3/N5 — 验证：`cargo check --lib` 通过
- [ ] **T2.2** 单测 N1/N3：`xmp_write(confirm=false)` 被拒；未开启时被拒；两种情况下均不产生 sidecar 文件 — `commands.rs`/`xmp.rs` 测试 — 验收 N1/N3 — 验证：`cargo test --lib xmp_write_requires_enabled` 与 `xmp_write_requires_confirm` 通过
- [ ] **T2.3** 单测 N5：已有 sidecar 含人工字段（`lr:hierarchicalSubject`）时写回保留该字段 — `xmp.rs` 测试模块 — 依赖 T2.1 — 验收 N5 — 验证：`cargo test --lib xmp_write_merges_existing_fields` 通过
- [ ] **T2.4** 实现 `import_core` + `status_core` + 单测 N6（从 sidecar 恢复标签/星级；缺失记 skipped） — `xmp.rs` — 依赖 T1.4 — 验收 N6 — 验证：`cargo test --lib xmp_import_restores_tags_and_ratings` 通过

## 阶段 3 · 命令与前端

- [ ] **T3.1** `commands.rs` 加 4 命令（confirm 门槛 + 开关检查）+ `lib.rs` 注册 — `commands.rs`、`lib.rs` — 依赖 T2.4 — 验收 N2 — 验证：`cargo check --lib`，`xmp_set_enabled(confirm=false)` 返回 Err
- [ ] **T3.2** 单测 N2：`xmp_set_enabled(enabled=true, confirm=false)` 被拒，settings 不变 — 测试模块 — 依赖 T3.1 — 验收 N2 — 验证：`cargo test --lib xmp_enable_requires_confirm` 通过
- [ ] **T3.3** `watcher.rs` 追加 `.xmp` 排除（大小写不敏感） — `src-tauri/src/watcher.rs` — 依赖 T0.2 — 验证：`cargo test --lib watcher::` 通过
- [ ] **T3.4** 前端开关 + 写回/导入按钮 + 确认弹窗（复用 ConfirmDialog，文案说明会在原图旁新增文件） — `src/App.vue` 或 `SettingsPanel.vue` — 依赖 T3.1 — 验证：`npm run build` 通过

## 阶段 4 · 契约与验收

- [ ] **T4.1** `contract.test.mjs` + `hardening.rs` 加 3 个结果结构快照/interface 断言 — `tests/contract.test.mjs`、`src-tauri/tests/hardening.rs` — 验收 N7 — 验证：`npm run test:contract`、`cargo test --test hardening` 通过
- [ ] **T4.2** 全量回归 `test-all.sh` + `check-specs` + 完成记录贴真实输出 — 仓库根 — 依赖 T4.1 — 验证：真实输出贴入完成记录

## 验收映射

| 验收编号 | 对应任务 | 证据位置 |
|---|---|---|
| N1 | T1.1、T2.2 | `cargo test --lib xmp_write_requires_enabled` |
| N2 | T3.1、T3.2 | `cargo test --lib xmp_enable_requires_confirm` |
| N3 | T2.2 | `cargo test --lib xmp_write_requires_confirm` |
| N4 | T1.4 | `cargo test --lib xmp_write_produces_valid_xml` |
| N5 | T2.3 | `cargo test --lib xmp_write_merges_existing_fields` |
| N6 | T2.4 | `cargo test --lib xmp_import_restores_tags_and_ratings` |
| N7 | T4.1 | `npm run test:contract` + `cargo test --test hardening` |

## 完成记录

> 全部任务未开始（草案阶段）。实现时把真实命令输出贴在这里，禁止编造。

（待填）
