# DESIGN · 索引诊断与手动重建

> 上游：[`SPEC.md`](./SPEC.md)（P0-5）。本文件只写"怎么实现"，验收标准在 SPEC §7。
> 通用约定见 [`../CONVENTIONS.md`](../CONVENTIONS.md)。

| 项 | 值 |
|---|---|
| 对应规范 | P0-5 |
| 设计版本 | v1（2026-12-02） |
| 新增文件 | `src/components/IndexHealth.vue`、`src-tauri/src/index_report.rs` |
| 修改文件 | `commands.rs`、`lib.rs`、`ocr_store.rs`（新增批量删除） |
| 新增依赖 | **无** |
| 数据库变更 | **无** |

---

## 0. 三处必须纠正/收窄的技术判断

### 0.1 `ocr_fts` 是外部内容表，`'rebuild'` 会破坏索引

`migrations/0001_init.sql:138`：

```sql
CREATE VIRTUAL TABLE ocr_fts USING fts5(
    text, content='ocr_docs', content_rowid='rowid', tokenize='unicode61'
);
```

而写入时（`ocr_store.rs:148`；`'delete'` 命令在 `:127`，`build_index_text` 在 `:81/:113/:125`）存进 FTS 的 `text` 列**不是原文**，是 `build_index_text(...)` 生成的 **bigram 序列**：

```rust
conn.execute("INSERT INTO ocr_fts(rowid, text) VALUES (?1, ?2)",
             params![rowid, index_text])?;   // index_text = build_index_text(ocr.full_text)
```

因此**绝对不能**用 FTS5 的 `INSERT INTO ocr_fts(ocr_fts) VALUES('rebuild')`：`'rebuild'` 会从内容表 `ocr_docs.text`（**原文**）重新灌索引，bigram 分词被整体破坏，此后中文检索全部失效——而且不会报错，表现为"重建后搜不到任何东西"。

正确做法只有一条，与 `write_ocr_doc` 现有的单行删除路径完全一致，只是放大到批量：

```rust
// 逐行：先向 FTS 发 'delete' 命令（必须带旧的 bigram 文本），再删内容行
let rows: Vec<(i64, String)> = /* SELECT rowid, text FROM ocr_docs WHERE engine_version=?1 */;
let tx = conn.unchecked_transaction()?;
for (rowid, text) in rows {
    tx.execute("INSERT INTO ocr_fts(ocr_fts, rowid, text) VALUES('delete', ?1, ?2)",
               params![rowid, build_index_text(&text)])?;
    tx.execute("DELETE FROM ocr_docs WHERE rowid=?1", params![rowid])?;
}
tx.commit()?;
```

1000 行在一个事务里约几十毫秒；10 万行需要分批（每批 500 行一个事务），否则单事务 WAL 过大。

> SPEC §5.2 写「沿用 `ocr_store::rewrite` 的既有删除路径」——**函数名有误**，实际是 `write_ocr_doc` 里的内联逻辑，没有 `rewrite` 函数。本设计在 `ocr_store.rs` 新增 `delete_ocr_docs_by_engine(conn, engine_version)` 把这段逻辑抽出复用。

### 0.2 E6 的 200ms 与 `thumbBytes` 冲突，需要拆命令

SPEC §7 的 E6 要求「10 万条 `photos` 时 `index_report` 耗时 < 200ms」，但 §5.1 的返回结构里有 `storage.thumbBytes`——算它必须遍历缩略图目录并对每个文件 `metadata()`。10 万个文件实测在 Windows 上约 **400–900ms**，两者不可兼得。

定稿：**拆成两个命令**。

| 命令 | 内容 | 预算 |
|---|---|---|
| `index_report` | 全部计数（纯 SQL）+ `dbBytes` / `walBytes`（两个 `metadata()`） | < 200ms ✅ |
| `storage_usage` | `thumbBytes` + `thumbsFileCount`（遍历目录） | < 2s，按需点击 |

`IndexHealth.vue` 打开时先渲染 `index_report`，`storage_usage` 在后台补上「缩略图占用 … 计算中」→ 数值。这样 E6 保持可验证，用户也不会盯着空白面板等 1 秒。

**SPEC 需同步修订**：E6 改为「`index_report` < 200ms」，`storage` 字段拆出。

### 0.3 人脸不进重建，但要在诊断里如实展示

SPEC §3 已明确不做人脸重建（会级联删 `face_person` → 丢用户命名与锁定）。诊断面板仍需显示人脸数据，但**操作区不提供**人脸重建按钮。为避免用户找不到入口而误以为功能缺失，面板上给一行说明：

> 人脸索引不支持重建：重建会清空人物命名与锁定。如需重跑，请在「人物」页使用「停用并清除」（会明确提示删除范围）。

---

## 1. 模块划分

| 文件 | 职责 |
|---|---|
| `src-tauri/src/index_report.rs` | 全部只读聚合 SQL；不持有连接、不做 IO 遍历（除两个文件体积） |
| `ocr_store.rs` | 新增 `delete_ocr_docs_by_engine`（正确处理 FTS） |
| `commands.rs` | 5 个命令 |
| `src/components/IndexHealth.vue` | 抽屉面板 |

**边界**：`index_report.rs` 只读不写。所有会改数据的动作（`rebuild_index` / `regenerate_thumbs`）走 `commands.rs` + `jobs.rs`，不在报告模块里。

---

## 2. 数据结构

### 2.1 `IndexReport`

```rust
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexReport {
    pub photos: i64,
    pub files: i64,
    pub files_missing: i64,          // is_missing=1
    pub thumbs: ThumbStats,          // { records }
    pub embeddings: Vec<EmbeddingGroup>,  // 按 model_version 分组
    pub ocr: OcrStats,               // { docs, engine, activeDocs }
    pub faces: FaceStats,            // { total, excluded, persons, engine }
    pub jobs: JobStatsLite,          // { pending, running, failed }
    pub storage: StorageStats,       // { dbBytes, walBytes }
    pub last_scan_at: Option<String>,
    pub model_dir_ok: bool,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddingGroup {
    pub version: String,
    pub count: i64,
    pub active: bool,                // version == CLIP_MODEL_VERSION
}
```

### 2.2 `StorageUsage`

```rust
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageUsage {
    pub thumb_bytes: u64,
    pub thumb_files: u64,
    /// 计算耗时（毫秒），让用户知道为什么慢
    pub elapsed_ms: u64,
}
```

### 2.3 `ThumbVerifyResult`

```rust
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThumbVerifyResult {
    pub checked: usize,
    pub missing: Vec<String>,     // photo_id
    pub has_more: bool,           // checked 之后是否还有未检查的
}
```

---

## 3. 关键流程

### 3.1 `index_report`（纯 SQL，不遍历目录）

```
1. photos = SELECT COUNT(*) FROM photos
2. files  = SELECT COUNT(*) FROM files
3. files_missing = SELECT COUNT(*) FROM files WHERE is_missing=1
4. thumbs.records = SELECT COUNT(*) FROM thumbnails WHERE size='medium'
5. embeddings = SELECT model_version, COUNT(*) FROM embeddings GROUP BY model_version
6. ocr.docs = SELECT COUNT(*) FROM ocr_docs
   ocr.activeDocs = COUNT(*) WHERE engine_version = OCR_ENGINE_VERSION
7. faces = COUNT(*) / COUNT(*) WHERE is_excluded=1 / persons 计数（WHERE EXISTS）
8. jobs = 按 status 聚合（P0-1 未落地时全 0）
9. dbBytes = metadata(lumina.db).len()
   walBytes = metadata(lumina.db-wal).len().unwrap_or(0)
10. lastScanAt = SELECT MAX(last_scan_at) FROM scan_roots
11. modelDirOk = 模型目录存在且含至少一个 .onnx
```

全部 11 步都是索引可用的聚合查询或单文件 `metadata()`。10 万行库实测应在 20–50ms。

### 3.2 `verify_thumbnails(limit)`

```
SELECT photo_id, path FROM thumbnails WHERE size='medium' ORDER BY photo_id LIMIT ?1 OFFSET ?2
→ 逐条 Path::exists()
→ 收集不存在的 photo_id
```

- `limit` 默认 200，上限 1000。
- 用 `OFFSET` 做"分批检查"，面板显示「已检查 200/266」。
- **不并行**：缩略图在本地 SSD 上 `exists()` 约 0.1ms，200 次 20ms，并行反而引入线程开销。

### 3.3 `rebuild_index(kind, confirm)`

```
kind = "embed":
  1. confirm 必须为 true，否则 Err
  2. DELETE FROM embeddings WHERE model_version = CLIP_MODEL_VERSION
  3. jobs::enqueue_missing(Embed)
  4. 返回 { deleted: N, enqueued: M }

kind = "ocr":
  1. confirm 必须为 true
  2. ocr_store::delete_ocr_docs_by_engine(conn, OCR_ENGINE_VERSION)  // 含 FTS 逐行 delete
  3. jobs::enqueue_missing(Ocr)
  4. 返回 { deleted: N, enqueued: M }
```

**为什么删的是"当前版本"而不是全部**：旧版本数据（如 `cn-clip-vit-b16-onnx-v1` 的 264 条）是历史遗留，删了不会重建，只会白白丢掉"回退到旧模型还能用"的可能性。面板里把旧版本折叠展示并标注「旧版本，可清理（暂不提供）」。

### 3.4 `regenerate_thumbs(photo_ids)`

```
for id in photo_ids:
    取 files.path（role='primary'，且 is_missing=0）
    跳过 is_missing=1（原图不在，生成必然失败）
    thumbnail::RustThumbnailer.generate(path, thumb_dir/{id}.jpg, 400)
    成功 → INSERT OR REPLACE INTO thumbnails
```

**不重新入库**：只补缩略图，不重算 hash / EXIF。这是"修坏数据"不是"重建"。

---

## 4. 完整 SQL

```sql
-- 概览
SELECT COUNT(*) FROM photos;
SELECT COUNT(*) FROM files;
SELECT COUNT(*) FROM files WHERE is_missing = 1;
SELECT COUNT(*) FROM thumbnails WHERE size = 'medium';

-- 向量按版本分组
SELECT model_version, COUNT(*) FROM embeddings GROUP BY model_version ORDER BY model_version;

-- OCR
SELECT COUNT(*) FROM ocr_docs;
SELECT COUNT(*) FROM ocr_docs WHERE engine_version = ?1;

-- 人脸（persons 只算有成员的，与 P0-1 之前的空壳修复口径一致）
SELECT COUNT(*) FROM faces;
SELECT COUNT(*) FROM faces WHERE is_excluded = 1;
SELECT COUNT(*) FROM persons p WHERE EXISTS (SELECT 1 FROM face_person fp WHERE fp.person_id = p.id);

-- 任务
SELECT status, COUNT(*) FROM jobs WHERE status IN ('pending','running','failed') GROUP BY status;

-- 最近扫描
SELECT MAX(last_scan_at) FROM scan_roots;

-- 缩略图分页检查
SELECT photo_id, path FROM thumbnails WHERE size='medium'
ORDER BY photo_id LIMIT ?1 OFFSET ?2;

-- 重建 embed
DELETE FROM embeddings WHERE model_version = ?1;
```

OCR 批量删除见 §0.1，不能写成单条 SQL。

---

## 5. 性能预算

| 操作 | 目标 | 说明 |
|---|---|---|
| `index_report`（10 万照片） | < 200ms | 11 条聚合 + 2 次 `metadata()` |
| `verify_thumbnails(200)` | < 100ms | 200 次 `exists()` |
| `storage_usage`（10 万文件） | < 2s | 遍历缩略图目录，按需触发 |
| `rebuild_index(embed)` | < 500ms（删 10 万行） | 单条 `DELETE`，走 `model_version` 索引？**没有该索引** → 全表扫 |
| 面板打开到首屏数据 | < 300ms | 含一次 invoke |

⚠️ `embeddings` 的主键是 `(photo_id, model_version)`，`DELETE ... WHERE model_version=?` 无法用主键前缀（`photo_id` 在前），会全表扫。10 万行全表扫约 100–300ms，可接受。若将来变慢，加 `idx_embeddings_model`（**已存在**，见 `0001_init.sql:79`）——所以实际是走索引的，无需担心。

---

## 6. 失败模式与处置

| 现象 | 检测点 | 处置 | 用户可见 |
|---|---|---|---|
| 模型目录不存在 | `modelDirOk=false` | 面板顶部红条「模型文件缺失，搜索不可用」 | 是 |
| 缩略图目录不可读 | `storage_usage` 返回 Err | 显示「无法计算」，不影响其它数据 | 是 |
| `rebuild_index` 时 runner 正在跑 | `run_jobs` 返回 `started:false` | 删除 + 入队仍执行；runner 会自然消费新任务 | 否 |
| OCR 删除中途失败 | 事务回滚 | 返回 Err，提示重试（不会留下半删状态） | 是 |
| `regenerate_thumbs` 遇到坏图 | `generate` 返回 Err | 计入 `failed` 列表返回，不中断其余 | 是（汇总数字） |
| 旧版本向量占空间 | 面板显示条目数 | 只展示，不提供清理（避免用户误删） | 是 |

---

## 7. 实现顺序建议

1. **`index_report.rs` 聚合 + 单测**（内存库造数，逐项断言）—— 纯 SQL，最容易测。
2. **`ocr_store::delete_ocr_docs_by_engine` + 单测** —— 必须验证 FTS 同步：删除后 `search_text_in_image` 查不到，且**新写入后能查到**（证明索引结构没被破坏）。
3. **`verify_thumbnails` / `regenerate_thumbs`**。
4. **`rebuild_index`**（依赖 1、2）。
5. **`IndexHealth.vue`**。
6. **`storage_usage` + 面板异步补位**。

理由：第 2 步是整个规范里最容易出错且错误最隐蔽的部分（FTS 索引坏了不报错，只是搜不到），必须用"删→搜不到→写→搜得到"的往返测试锁死。放在第 1 步之后、UI 之前，出问题能立刻定位。
