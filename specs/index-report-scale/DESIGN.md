# DESIGN · 索引报告 10 万条量级自动化（P1-20）

## 1. 造数

复用 P0-5 TESTPLAN §3.2 的 SQL（已验证在当前 schema 可用）：

```sql
WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n < 100000)
INSERT INTO photos (id, content_hash, display_name, taken_at, created_at, updated_at)
SELECT printf('ir-%06d', n), printf('hash-%06d', n), printf('p%06d.jpg', n),
       '2024-01-01T00:00:00+00:00', ... FROM seq;

INSERT INTO embeddings (photo_id, model_version, dim, vector, normalized, created_at)
SELECT id, <CLIP_MODEL_VERSION>, 512, randomblob(2048), 1, '2024-01-01T00:00:00+00:00'
FROM photos WHERE id LIKE 'ir-%';
```

`model_version` 必须用 `lumina_lib::model_registry::CLIP_MODEL_VERSION`，否则报告会把它归到 non-active 组，`embeddings` 断言失败。

## 2. 计时

```rust
build_index_report(&conn, data_dir).unwrap();       // 预热，不计
let mut times = Vec::new();
for _ in 0..5 {
    let t0 = Instant::now();
    let report = build_index_report(&conn, data_dir).unwrap();
    times.push(t0.elapsed().as_millis() as u64);
    last_report = report;
}
times.sort_unstable();
let median = times[2];
assert!(median < 200, "5 次耗时={:?} 中位数={}ms", times, median);
```

## 3. 防假达标

同时断言 `last_report.photos == 100000` 且当前版本 embedding 组计数 == 100000。若查询被错误优化/表为空也可能「很快」，数字断言挡住这种情况。

## 4. 与真机 E6 的分工

| 环节 | 自动化 | 真机只复核 |
|---|---|---|
| 10 万条造数 | ✅ 临时内存库 | 无需（造数脚本相同） |
| `build_index_report` 聚合耗时 | ✅ 5 次中位数 | 无需 |
| CDP `invoke("index_report")` 总耗时 | ❌ 需 GUI | 5 次中位数 < 200ms（含 IPC） |

## 5. 边界

- 内存库不落盘，Drop 自动释放；不产生 10 万条临时文件。
- 若 CI 机器抖动导致个别次数超 200ms 但中位数达标，用例仍通过（与真机「取中位数」口径一致）。
