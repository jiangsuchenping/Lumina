# DESIGN · 失败可见真机用例自动化（P1-15）

> 对应 [`SPEC.md`](./SPEC.md) §5。只设计与本模块新增/修改有关的细节。

## 1. 总体思路

把 B1/B2/B3/B5 的判定搬进 node:test 与内存库 e2e；B6 的遮挡与耗时留真机。遇到规范自相矛盾时以设计意图（SPEC §10）为准修文档，不为迎合错误期望改实现。

## 2. 影响面

| 文件 | 改动 |
|---|---|
| `src/failureModel.ts` | **新增**：`FailureRow`/`FailureCounts` + 纯函数 |
| `src/components/JobFailures.vue` | 类型从新文件导入，5 处内联函数改薄调用；模板不变 |
| `src/App.vue` | 徽标「失败 N」改调纯函数 |
| `tests/contract.test.mjs` | `PAIRS` 两个类型源文件改指 `src/failureModel.ts` |
| `tests/failureModel.test.mjs` | **新增**：页面模型测试 |
| `src-tauri/tests/failure_e2e.rs` | **新增**：B1/B3/B5 三条 e2e |
| `src-tauri/src/job_errors.rs` | 加一条 hint 逐字单测（B2 面板文案） |
| `package.json` / `scripts/test-all.sh` | 加 `test:failure` |
| `specs/failure-visibility-and-retry/TESTPLAN.md`、`SPEC.md` | 标注覆盖 + 统一 B5 口径 |
| `specs/README.md` / `STATUS.md` | 登记 P1-15 |

## 3. 各部分设计

### 3.1 X1 · 页面模型抽取

`src/failureModel.ts`：

```ts
export type JobKind = "embed" | "ocr" | "face" | "face_backfill";
export type ErrorKind = "decode" | "missing" | "permission" | "unsupported" | "busy" | "unknown";
export interface FailureRow { /* 与 JobFailures.vue:11-22 逐字一致 */ }
export interface FailureCounts { embed: number; ocr: number; face: number; faceBackfill: number; total: number }

export const FAILURE_TABS: { key: JobKind | "all"; label: string }[] = [...];
export function failureBadgeText(total: number): string { return `失败 ${total}`; }
export function failurePanelTitle(total: number): string { return `处理失败 (${total})`; }
export function kindLabel(k: string): string { ... }   // 逐字沿用原 switch
export function countOf(c: FailureCounts, k: JobKind | "all"): number { ... }
export function shortTime(iso: string): string { return iso ? iso.slice(0, 10) : ""; }
export function isBenignRetryError(msg: string): boolean {
  return msg.includes("已不存在") || msg.includes("不在失败状态");
}
export const DISMISS_CONFIRM_TEXT =
  "确定忽略这些失败项吗？\n\n只是不再提示，不会删除照片或影响已建索引。";
```

`errorHint` 由后端返回，前端不复制映射；B2 的「图片格式损坏」在 `job_errors.rs` 加逐字单测。

### 3.2 X2 · B1 坏图分类 e2e

内存库 + `db::run_migrations`，插 1 张 photos + files(role='primary') + 1 条 embed job：

1. 写临时文件：PNG 魔数 + 随机体（`load_image_guess` 会按魔数选 PNG 解码器后失败），调用 `thumbnail::load_image_guess` 拿真实 `Err(String)`。
2. `jobs::settle(&conn, id, Err(msg))` 三次 → 第三次后 status=failed、attempts=3。
3. `jobs::list_failures(&conn, None, 50, 0)` → 1 行；断言 `error_kind == "decode"`、`error_hint.contains("图片格式损坏")`、`file_name == 坏图名`、`error_msg == 原始串`（不翻译）。
4. 清理临时文件。

### 3.3 X3 · B3 重试闭环 e2e

沿用 B1 造数，记录 `vector_store::count_embeddings(...)` = 0：

- `jobs::retry_job(&conn, id)` → 返回 `JobKind::Embed`，status=pending、attempts=0、error_msg=NULL；
- `vector_store::upsert_embedding(&conn, photo_id, CLIP_MODEL_VERSION, &vec![0.0; 512])` 模拟向量化成功；
- `jobs::settle(&conn, id, Ok(()))` → status=done；
- `count_embeddings` +1，`list_failures` 为空。

### 3.4 X4 · B5 忽略可逆 e2e

造 2 张照片 + 2 条 failed job（embed/ocr 各一）：

- `dismiss_failed(None)` → 2；`counts_by_kind().total == 0`、`job_stats` failed=0 / cancelled=2；
- `enqueue_missing(Embed)` / `enqueue_missing(Ocr)` 各返回 1 —— **忽略可逆**（SPEC §10）；
- `enqueue_missing(Face)` 返回 0 —— P0-1 红线「存在过 face 任务就不再自动入队」。

同步把上游 TESTPLAN §2.3 的 B5 期望改为「`total=0`；`failed=0`、`cancelled=2`；忽略**可逆**——重新 `enqueue_jobs` 会把 embed/ocr 补回 pending，`face` 不会（SPEC §10）」，并在 SPEC §7 B5 行补同一口径注记。

### 3.5 X5 · 回填

上游 TESTPLAN §2.3 五列化（新增「已自动化覆盖」列），§7.2 状态行标注 B1/B2/B3/B5 已自动化、B6 留真机；DoD + release 打包同既有流程。

## 4. 红线

- 不改 `dismiss_failed` / `enqueue_*` 行为。
- B6 不伪装成自动化通过。
- 所有证据数字来自实际运行。
