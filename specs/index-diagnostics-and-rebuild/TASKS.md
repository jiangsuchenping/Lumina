# TASKS · 索引诊断与手动重建

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)
> 勾选规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §9。

| 项 | 值 |
|---|---|
| 对应规范 | P0-5 |
| 当前进度 | **0 / 21** |
| 迁移编号占用 | **无** |
| 依赖 | 无（失败项展示可选依赖 P0-2） |
| 最后更新 | 2026-12-02 |

---

## 阶段 0 · 前置修订

- [ ] **T0.1** 修 SPEC：§5.1 把 `storage.thumbBytes` 从 `index_report` 拆到独立 `storage_usage`；§7 的 E6 改为「`index_report` < 200ms」；§5.2 的 `ocr_store::rewrite` 更正为 `write_ocr_doc` / 新增 `delete_ocr_docs_by_engine` — `specs/index-diagnostics-and-rebuild/SPEC.md` — 验证：与 `DESIGN.md` §0.1/§0.2 一致

## 阶段 1 · 只读聚合

- [ ] **T1.1** `index_report.rs`：`IndexReport` 结构 + 11 条聚合 SQL，**只读不写**，不调 `wal_checkpoint` — `src-tauri/src/index_report.rs`、`lib.rs`（`mod index_report;`） — 验收 E1
- [ ] **T1.2** `storage_usage`：遍历 `thumb_dir` 累加 `metadata().len()`，返回 `{thumbBytes, thumbFiles, elapsedMs}` — `index_report.rs` — 验收 E6
- [ ] **T1.3** 单测：内存库造数（3 照片 / 2 向量含两个版本 / 2 OCR 文档 / 3 人脸含 1 排除 / 1 空壳 person），逐字段断言 — `index_report.rs` 内 — 依赖 T1.1 — 验收 E1
- [ ] **T1.4** 单测：`faces.persons` **不**统计空壳簇（造一个无成员的 `persons` 行，断言 persons=0） — `index_report.rs` 内 — 依赖 T1.3 — 验收 E1

## 阶段 2 · OCR 批量删除（最易出错，单独隔离）

- [ ] **T2.1** `ocr_store::delete_ocr_docs_by_engine(conn, engine_version)`：逐行 `INSERT INTO ocr_fts(ocr_fts,rowid,text) VALUES('delete',?,?)` 带 **bigram 文本**，再 `DELETE FROM ocr_docs`；每 500 行一个事务 — `src-tauri/src/ocr_store.rs` — 验收 E3
- [ ] **T2.2** 往返单测（**必须**）：写 2 条 OCR → 能搜到 → 按引擎删除 → **搜不到** → 再写 1 条 → **又能搜到** — `ocr_store.rs` 内 — 依赖 T2.1 — 验收 E3
- [ ] **T2.3** 反例断言：确认实现里**没有**使用 `INSERT INTO ocr_fts(ocr_fts) VALUES('rebuild')`（该写法会用原文重建、破坏 bigram 索引） — 代码审查项 — 依赖 T2.1 — `DESIGN.md` §0.1

## 阶段 3 · 缩略图检查与补生成

- [ ] **T3.1** `verify_thumbnails(limit, offset)`：分页检查 `Path::exists()`，返回缺失 `photo_id` 与 `has_more` — `index_report.rs` — 验收 E2
- [ ] **T3.2** `regenerate_thumbs(photo_ids)`：跳过 `is_missing=1`，逐张 `RustThumbnailer.generate`，部分失败返回 `{ok, failed}` 而非 Err — `commands.rs` — 依赖 T3.1 — 验收 E2
- [ ] **T3.3** 单测：临时目录建 3 个缩略图记录但只留 1 个文件，`verify_thumbnails` 返回 2 个缺失；`regenerate_thumbs` 后缺失归零 — `index_report.rs` 内 — 依赖 T3.2 — 验收 E2

## 阶段 4 · 重建

- [ ] **T4.1** `rebuild_index(kind, confirm)`：`confirm=false` → Err 且零副作用；`kind="face"` → Err 且零副作用；`embed` → 删当前版本 + 入队；`ocr` → 调 T2.1 + 入队 — `commands.rs` — 依赖 T2.1、P0-1 的 T1.2 — 验收 E3/E4
- [ ] **T4.2** 单测：`confirm=false` 后 `embeddings` 行数**不变**；`kind="face"` 后 `faces`/`face_person` 行数**不变** — `commands.rs` 内 — 依赖 T4.1 — 验收 E4
- [ ] **T4.3** `export_index_report`：把 `IndexReport` 转纯文本（不含文件路径，除非用户勾选），返回 `{text}` — `commands.rs` — 依赖 T1.1 — 验收 E1

## 阶段 5 · 前端面板

- [ ] **T5.1** `IndexHealth.vue` 抽屉：概览卡片 / 版本区（旧版本折叠）/ 异常区 / 操作区；打开时**先渲染 `index_report`**，`storage_usage` 异步补位 — `src/components/IndexHealth.vue` — 依赖 T4.3 — 验收 E5
- [ ] **T5.2** 侧栏入口「索引状态 · 正常 / N 项异常」，异常数 = `filesMissing + jobs.failed + (modelDirOk ? 0 : 1)` — `src/App.vue` — 依赖 T5.1 — 验收 E5
- [ ] **T5.3** 操作区三个按钮各带二次确认与影响说明；**人脸不提供重建按钮**，改为一行说明文字 — `IndexHealth.vue` — 依赖 T5.1 — `DESIGN.md` §0.3
- [ ] **T5.4** 重建后订阅 `job-progress`（按 kind 过滤）显示进度；完成后刷新 `index_report` — `IndexHealth.vue` — 依赖 T5.1、P0-1 的 T3.3 — 验收 E3

## 阶段 6 · 验收与收尾

- [ ] **T6.1** 按 [`TESTPLAN.md`](./TESTPLAN.md) 跑 E1–E6，逐条留证据 — 依赖全部 — 验收 E1–E6
- [ ] **T6.2** 跑四条 DoD 命令，输出贴入「完成记录」 — 依赖 T6.1
- [ ] **T6.3** 更新 `STATUS.md`；`SPEC.md` 状态改「已验收」；同步 `specs/README.md` — 依赖 T6.2

---

## 验收映射

| 验收编号 | 标准摘要 | 对应任务 | 证据位置 |
|---|---|---|---|
| E1 | `index_report` 各项与直接查库一致 | T1.1、T1.3、T4.3 | `index_report::tests::*` + TC-E1 |
| E2 | 删 2 个缩略图文件后能列出这 2 张 | T3.1–T3.3 | TC-E2（真机） |
| E3 | `rebuild_index(embed)` 后向量先归零再回升至照片数 | T2.1、T2.2、T4.1、T5.4 | TC-E3（真机） |
| E4 | `confirm=false` 被拒绝且零副作用 | T4.1、T4.2 | `commands::tests::rebuild_requires_confirm` |
| E5 | 面板打开时 DB mtime 不变 | T5.1、T5.2 | TC-E5（真机） |
| E6 | 10 万条时 `index_report` < 200ms | T1.2、T1.3 | TC-E6（压测） |

---

## 完成记录

### 阶段 1

```
（待填）
```

### 阶段 2（OCR 删除往返测试，重点）

```
（待填）
```

### 阶段 3–4

```
（待填）
```

### 阶段 5–6

```
（待填）
```

### 最终 DoD

```
（待填）
```
