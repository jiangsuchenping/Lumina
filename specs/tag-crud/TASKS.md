# TASKS · 标签增删改与照片打标（P1-2）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)

| 项 | 值 |
|---|---|
| 对应规范 | P1-2 |
| 当前进度 | **14 / 14** |
| 迁移编号占用 | 无（复用 0006） |
| 依赖 | P1-1 |
| 最后更新 | 2026-12-03 |

---

## 阶段 0 · 前置

- [x] **T0.1** 确认 P1-1 已落地，tags/photo_tags 新列存在 — `src-tauri/src/db.rs` — 验证：`migration_0006_` 测试通过
- [x] **T0.2** 复核现有 core/command 分层与事务写法 — `src-tauri/src/commands.rs` — 验证：贴出参考函数

## 阶段 1 · 后端 core

- [x] **T1.1** 新建 `tags.rs`：3 个返回结构 + source/kind 解析 — `src-tauri/src/tags.rs` — 验收 H7 — 验证：`cargo check --lib`
- [x] **T1.2** list/create/rename core + H1/H2/H5 单测 — `src-tauri/src/tags.rs` — 验收 H1/H2/H5 — 验证：`cargo test --lib tags::`
- [x] **T1.3** tag_photos core + H3/H4 单测（幂等、来源优先级） — `src-tauri/src/tags.rs` — 验收 H3/H4 — 验证：`tag_source_precedence`
- [x] **T1.4** untag_photos core（source 过滤、事务、changed） — `src-tauri/src/tags.rs` — 验收 H6 — 验证：`cargo check --lib`
- [x] **T1.5** delete_tag core（统计关联 + 级联） — `src-tauri/src/tags.rs` — 验收 H5 — 验证：`cargo check --lib`
- [x] **T1.6** tags_for_photo core — `src-tauri/src/tags.rs` — 验收 H1 — 验证：`cargo check --lib`

## 阶段 2 · 命令与确认

- [x] **T2.1** `commands.rs` 7 命令 + async + delete/untag confirm 硬门槛 — `src-tauri/src/commands.rs` — 依赖 T1.5 — 验收 H5/H6 — 验证：confirm=false 零副作用
- [x] **T2.2** `lib.rs` 注册 7 命令 — `src-tauri/src/lib.rs` — 依赖 T2.1 — 验证：`cargo check --lib`
- [x] **T2.3** H6 单测：去标未确认被拒、确认后按 source 删除 — `src-tauri/src/commands.rs`/`tags.rs` — 依赖 T2.1 — 验证：`untag_requires_confirm_and_filters_source`

## 阶段 3 · 契约与回归

- [x] **T3.1** 前端 TS interface + `contract.test.mjs` — `src/`、`tests/contract.test.mjs` — 验收 H7 — 验证：`npm run test:contract`
- [x] **T3.2** `hardening.rs` 3 个 serde 快照 — `src-tauri/tests/hardening.rs` — 依赖 T3.1 — 验收 H7 — 验证：`cargo test --test hardening`
- [x] **T3.3** 全量回归 + 规范校验 — 仓库根 — 依赖 T3.2 — 验证：`bash scripts/test-all.sh`、`node scripts/check-specs.mjs`

## 验收映射

| 验收编号 | 对应任务 | 证据位置 |
|---|---|---|
| H1 | T1.2/T1.6 | create/list/photo 单测 |
| H2 | T1.2 | 空名/重名 |
| H3 | T1.3 | 幂等 |
| H4 | T1.3 | 来源优先级 |
| H5 | T1.2/T1.5/T2.1 | rename/delete |
| H6 | T1.4/T2.1/T2.3 | untag 确认与 source |
| H7 | T3.1/T3.2 | 契约 |

## 完成记录

> T0.1–T0.2、T1.1–T1.6、T2.1–T2.3、T3.1–T3.3 全部完成（2026-12-03）。本 spec 14/14 收口。

**T0.1** `cargo test --lib migration_0006_` 4 passed，P1-1 的 3 列 + 2 索引与 `user_version=6` 均在位，tags/photo_tags 可用。

**T0.2** 分层参考 `commands::rebuild_index_core`（confirm 最前、零副作用）与 `jobs::dismiss_failed`（core 收在业务模块、命令层薄封装）；事务用 `conn.unchecked_transaction()` + `tx.commit()`，时间戳 `chrono::Utc::now().to_rfc3339()` 与 jobs/scanner 同格式。

**T1.1–T1.6** 新建 `src-tauri/src/tags.rs`：三个返回结构（`#[serde(rename_all = "camelCase")]`）、`parse_kind`/`parse_source` 白名单、`check_name` 空名校验、`normalize_photo_ids`（非空/去重/≤500）、`ensure_photos_exist`（`IN` 按 400 分批避开绑定参数上限）、list/create/rename/delete/tag/untag/tags_for_photo 七个 core。打标用 DESIGN §3.1 的两条 SQL：manual 走 `ON CONFLICT DO UPDATE`（可把 auto 升级），auto 走 `INSERT OR IGNORE`（不得覆盖已有来源）。

**T2.1–T2.3** `commands.rs` 加 7 个命令（读 sync 短锁、写 `#[tauri::command(async)]`）；confirm 门槛抽成 `delete_tag_checked` / `untag_photos_checked`，命令层与单测共用同一实现，未确认时在查库前直接返回。`lib.rs` 注册 7 命令。

**T3.1–T3.3** 前端 `TagInfo`/`TagChange`/`DeleteTagResult` 三个 interface（`src/App.vue`）+ `contract.test.mjs` PAIRS 三行；`hardening.rs` 加三条 `CONTRACT_SNAPSHOTS` 与 `contract_snapshot_tags`。全量回归与规范校验通过。

真实输出（2026-12-03）：

```
cargo test --lib tags::
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 192 filtered out

cargo test --lib
test result: ok. 202 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.09s

cargo test --test hardening
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.47s

npm run test:contract
1..2
# pass 2
# fail 0

node scripts/check-specs.mjs
✅ 全部通过（检查了 14 个功能目录，0 个警告）

bash scripts/test-all.sh
===================================
通过 12 组，失败 0 组
✅ 全功能自动化测试通过
```

> `test-all.sh` 必须用 Git Bash（`C:\Program Files\Git\bin\bash.exe`）跑；PowerShell 里 `bash` 会解析到 WSL，产生 8 组假红（同 tag-schema T2.3 的坑）。

（待填）
