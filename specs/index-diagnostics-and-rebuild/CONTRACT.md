# CONTRACT · 索引诊断与手动重建

> 前后端接口契约。**实现前冻结**，任何改动需双方确认并升版本号。
> 命名/错误/事件规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §2–§4。

| 项 | 值 |
|---|---|
| 对应规范 | P0-5 |
| 契约版本 | v1 |
| 冻结日期 | 2026-12-02 |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §2–§4 |

---

## 1. 命令清单

| 命令 | 线程 | 入参 | 返回 | 写操作 |
|---|---|---|---|---|
| `index_report` | async | — | `IndexReport` | **只读** |
| `storage_usage` | async | — | `StorageUsage` | **只读**（遍历目录） |
| `verify_thumbnails` | async | `limit?: number, offset?: number` | `ThumbVerifyResult` | **只读** |
| `regenerate_thumbs` | async | `photoIds: string[]` | `RegenResult` | 写缩略图 |
| `rebuild_index` | async | `kind: string, confirm: boolean` | `RebuildKindResult` | 删 + 入队 |
| `export_index_report` | **sync** | — | `{ text: string }` | **只读** |

`rebuild_index` 的 `kind` 只接受 `"embed"` / `"ocr"`。传 `"face"` 返回 `Err("人脸索引不支持重建...")`——**不是忽略，是明确拒绝**，避免前端误以为支持。

---

## 2. 类型定义

### 2.1 Rust

```rust
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexReport {
    pub photos: i64,
    pub files: i64,
    pub files_missing: i64,
    pub thumbs: ThumbStats,
    pub embeddings: Vec<EmbeddingGroup>,
    pub ocr: OcrStats,
    pub faces: FaceStats,
    pub jobs: JobStatsLite,
    pub storage: StorageStats,
    pub last_scan_at: Option<String>,
    pub model_dir_ok: bool,
}

#[derive(serde::Serialize)] #[serde(rename_all = "camelCase")]
pub struct ThumbStats { pub records: i64 }

#[derive(serde::Serialize)] #[serde(rename_all = "camelCase")]
pub struct EmbeddingGroup { pub version: String, pub count: i64, pub active: bool }

#[derive(serde::Serialize)] #[serde(rename_all = "camelCase")]
pub struct OcrStats { pub docs: i64, pub active_docs: i64, pub engine: String }

#[derive(serde::Serialize)] #[serde(rename_all = "camelCase")]
pub struct FaceStats { pub total: i64, pub excluded: i64, pub persons: i64, pub engine: String }

#[derive(serde::Serialize)] #[serde(rename_all = "camelCase")]
pub struct JobStatsLite { pub pending: i64, pub running: i64, pub failed: i64 }

#[derive(serde::Serialize)] #[serde(rename_all = "camelCase")]
pub struct StorageStats { pub db_bytes: u64, pub wal_bytes: u64 }

#[derive(serde::Serialize)] #[serde(rename_all = "camelCase")]
pub struct StorageUsage { pub thumb_bytes: u64, pub thumb_files: u64, pub elapsed_ms: u64 }

#[derive(serde::Serialize)] #[serde(rename_all = "camelCase")]
pub struct ThumbVerifyResult { pub checked: usize, pub missing: Vec<String>, pub has_more: bool }

#[derive(serde::Serialize)] #[serde(rename_all = "camelCase")]
pub struct RegenResult { pub ok: usize, pub failed: usize }

#[derive(serde::Serialize)] #[serde(rename_all = "camelCase")]
pub struct RebuildKindResult { pub deleted: i64, pub enqueued: i64 }
```

### 2.2 TypeScript

```ts
export interface IndexReport {
  photos: number; files: number; filesMissing: number;
  thumbs: { records: number };
  embeddings: { version: string; count: number; active: boolean }[];
  ocr: { docs: number; activeDocs: number; engine: string };
  faces: { total: number; excluded: number; persons: number; engine: string };
  jobs: { pending: number; running: number; failed: number };
  storage: { dbBytes: number; walBytes: number };
  lastScanAt: string | null;
  modelDirOk: boolean;
}

export interface StorageUsage { thumbBytes: number; thumbFiles: number; elapsedMs: number }
export interface ThumbVerifyResult { checked: number; missing: string[]; hasMore: boolean }
export interface RegenResult { ok: number; failed: number }
export interface RebuildKindResult { deleted: number; enqueued: number }
```

### 2.3 前端调用样例

```ts
const report = await invoke<IndexReport>("index_report");
// 面板先渲染 report，再异步补存储占用
invoke<StorageUsage>("storage_usage").then(u => storage.value = u).catch(() => storage.value = null);

const v = await invoke<ThumbVerifyResult>("verify_thumbnails", { limit: 200, offset: 0 });
if (v.missing.length) await invoke<RegenResult>("regenerate_thumbs", { photoIds: v.missing });

if (await confirmDialog("重建语义索引会清空现有向量并重跑，可能耗时数小时。继续？"))
  await invoke<RebuildKindResult>("rebuild_index", { kind: "embed", confirm: true });
```

---

## 3. 错误返回

| 场景 | `Err(String)` 内容 | 前端处理 |
|---|---|---|
| `rebuild_index(confirm=false)` | `重建索引需要确认` | 不应发生（先弹确认）；记录为 bug |
| `rebuild_index("face")` | `人脸索引不支持重建：会清空人物命名与锁定，请使用「停用并清除」` | 按钮不渲染，防御性提示 |
| `rebuild_index("xxx")` | `未知索引类型: xxx` | 控制台报错 |
| `regenerate_thumbs` 全部失败 | **不报错**，返回 `{ ok: 0, failed: N }` | 提示「N 张失败，可能原图已丢失」 |
| `verify_thumbnails(limit>1000)` | 不报错，截断到 1000 | — |
| `storage_usage` 目录不可读 | `无法统计缩略图占用: <原始错误>` | 显示「无法计算」占位 |
| 数据库错误 | `读取索引报告失败: <原始错误>` | 面板错误态 + 重试 |

**约定**：`regenerate_thumbs` 部分失败不算命令失败。批量操作里"个别失败"是正常状态，用返回值表达，不用 `Err`——否则前端拿不到"成功了几张"。

---

## 4. 事件

**本规范不新增事件。**

重建走 P0-1 的队列，进度复用 `job-progress`。`IndexHealth.vue` 在触发重建后订阅 `job-progress`（按 `kind` 过滤）即可，不需要新事件。

---

## 5. 只读承诺（E5 的契约依据）

| 命令 | 是否写 DB | 是否写文件 |
|---|---|---|
| `index_report` | 否 | 否（只 `metadata()`） |
| `storage_usage` | 否 | 否（只 `read_dir` + `metadata`） |
| `verify_thumbnails` | 否 | 否（只 `exists()`） |
| `export_index_report` | 否 | 否（返回字符串，由前端决定是否保存） |

打开面板**不得**触发任何写操作。这条是可测的：E5 用「`lumina.db` 的 mtime 不变」判定。

⚠️ 注意：`index_report` 里读 `PRAGMA page_count` 之类不会改 mtime；但如果实现中不小心开了事务或触发了 WAL checkpoint，mtime 就会变。**实现时不要在报告路径里调用 `wal_checkpoint`。**

---

## 6. 契约自检清单

- [ ] `embeddings` 数组里恰好有**一个** `active: true`（当且仅当库里有当前版本数据）
- [ ] `ocr.docs` 是总数、`ocr.activeDocs` 是当前引擎版本数，两者可不等
- [ ] `faces.persons` 只统计有成员的簇（`WHERE EXISTS`），不含空壳
- [ ] `rebuild_index("face")` 返回 Err，且**未删除任何数据**
- [ ] `regenerate_thumbs` 部分失败时返回 `{ok>0, failed>0}` 而不是 Err
- [ ] 打开面板后 `lumina.db` 的 mtime 与打开前**相同**
