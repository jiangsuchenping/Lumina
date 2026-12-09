# TESTPLAN · 索引诊断与手动重建

> 上游：[`SPEC.md`](./SPEC.md) §7 验收标准。本文件把"标准"落成"可执行的用例"。
> 验证命令统一见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §8。

| 项 | 值 |
|---|---|
| 对应规范 | P0-5 |
| 用例总数 | 14（自动化 9 / 手工 5） |
| 最后更新 | 2026-12-09（真机 TC-E1/E2/E3/E5/E6 全过回填） |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 11 x64 |
| 真实库 | 266 照片 / 266 向量 / 266 OCR / 72 人脸（19 排除）/ 0 人物簇 |
| 造数库 | 10 万条 `photos` + 10 万条 `embeddings`（§3.2），用于 E6 压测 |
| 对照工具 | `sqlite3`（与 `index_report` 返回值逐项比对） |

---

## 2. 用例表

### 2.1 自动化

| 用例 | 对应验收 | 前置 | 步骤 | 期望 |
|---|---|---|---|---|
| `report_counts_match_db` | E1 | 内存库：3 照片 / 2 向量 / 2 OCR / 3 人脸（1 排除） | `index_report` | photos=3、embeddings 合计=2、ocr.docs=2、faces.total=3、faces.excluded=1 |
| `report_groups_embeddings_by_version` | E1 | 2 条 `v1` + 3 条 `v2`（v2 为当前） | `index_report` | 数组 2 项；`v2` 的 `active=true`、`v1` 的 `active=false` |
| `report_persons_excludes_orphans` | E1 | 1 个有成员的 person + 1 个无成员的空壳 | `index_report` | `faces.persons == 1` |
| `report_handles_empty_db` | E1 | 空库（仅迁移） | `index_report` | 全 0，`embeddings=[]`，不 panic |
| `ocr_delete_breaks_then_restores_search` | E3 | 写 2 条 OCR 文档 | 搜到 → 删当前引擎 → 搜 → 再写 1 条 → 搜 | 删后**搜不到**；再写后**又能搜到**（证明 bigram 索引未损坏） |
| `ocr_delete_only_target_engine` | E3 | 1 条 `ppocrv5` + 1 条旧引擎 | 删 `ppocrv5` | 只剩旧引擎 1 条；旧引擎仍可搜到 |
| `verify_thumbnails_finds_missing` | E2 | 3 条缩略图记录，只留 1 个文件 | `verify_thumbnails(200, 0)` | `missing` 长度 2，`checked=3` |
| `regenerate_thumbs_fills_gaps` | E2 | 上一步之后 | `regenerate_thumbs(missing)` | `ok=2, failed=0`；再 `verify` 缺失为 0 |
| `rebuild_requires_confirm` | E4 | 5 条向量 | `rebuild_index("embed", false)` | 返回 Err；`embeddings` 仍 5 条 |
| `rebuild_rejects_face` | E4 | 72 人脸 + 1 人物簇（有命名） | `rebuild_index("face", true)` | 返回 Err；`faces` 仍 72、`face_person` 行数不变、人物名不变 |

### 2.2 真机

| 用例 | 对应验收 | 步骤 | 期望 / 阈值 | 真机结果（2026-12-09） |
|---|---|---|---|---|
| TC-E1 | E1 | 打开面板，逐项与 `sqlite3` 查询对照 | 6 个关键数字全部一致（贴两侧输出） | ✅ 两侧对照 6/6 一致（`C:\t\evidence\batch1-evidence.txt`） |
| TC-E2 | E2 | 手动删 2 个缩略图文件 → 点「检查缩略图」→ 点「补生成」 | 先列出 2 张；补生成后缺失归零，网格里这 2 张显示正常 | ✅ verify 列出缺失 → 补生成 341ms 归零；发现计数文案 bug → 修复 0fd383b 后复验「补生成 3 张，失败 0 张」正确（`TC-E2-E3.txt`） |
| TC-E3 | E3 | 点「重建语义索引」→ 确认 → 观察 `job-progress` | `embeddings` 先归零，再逐步回升，最终 = 266 | ✅ 32ms 清空至 0、32.9s 回 205，重建后搜「猫」仍 2 张（`TC-E2-E3.txt`） |
| TC-E5 | E5 | 记 `lumina.db` mtime → 打开面板 → 等 5 秒 → 再记 mtime | **两次 mtime 完全相同** | ✅ 两次 mtime 相同（raw=639322190994038287，`batch1-evidence.txt`） |
| TC-E6 | E6 | 10 万条造数库，CDP 计时 `index_report` | < 200ms（贴 5 次测量值，取中位数）。**聚合部分已自动化**（P1-20 `index_report_scale_e2e`：10 万条内存库 5 次中位数 **11ms**，数字断言防假达标）；真机只测含 Tauri IPC 的总耗时 | ✅ 含 IPC 5 次 [22,20,23,24,24]ms 中位数 **23ms**（`TC-E6.txt`） |

**P1-20 `index-report-scale` 追加（2026-12-08）**：TC-E6 的 `build_index_report` 聚合耗时已用内存库 10 万条自动化（5 次中位数 11ms），真机不再需要为「聚合是否 < 200ms」造数，只需在 CDP 上确认含 IPC 的总耗时仍达标。详见 [`specs/index-report-scale/`](../index-report-scale/SPEC.md)。

---

## 3. 造数方法

### 3.1 OCR 往返测试的数据

```sql
-- 2 条文档（真实中文文本，确保 bigram 生效）
INSERT INTO ocr_docs (photo_id, text, engine_version, created_at)
SELECT id, '发票 金额 人民币 一千元', 'ppocrv5-mobile-onnx-v1', '2026-12-02T00:00:00Z'
FROM photos LIMIT 1;
INSERT INTO ocr_docs (photo_id, text, engine_version, created_at)
SELECT id, '会议纪要 项目进度', 'ppocrv5-mobile-onnx-v1', '2026-12-02T00:00:00Z'
FROM photos LIMIT 1 OFFSET 1;
```

⚠️ **不能**直接 `INSERT INTO ocr_fts` 造数据——必须走 `write_ocr_doc`，否则 FTS 的 `text` 列不是 bigram 格式，往返测试就测不出真问题。

### 3.2 10 万条压测库（E6）

```sql
WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n < 100000)
INSERT INTO photos (id, content_hash, display_name, taken_at, created_at, updated_at)
SELECT printf('ir-%06d', n), printf('irhash-%06d', n), printf('p%06d.jpg', n),
       '2024-01-01T00:00:00+00:00', '2024-01-01T00:00:00+00:00', '2024-01-01T00:00:00+00:00'
FROM seq;

INSERT INTO embeddings (photo_id, model_version, dim, vector, normalized, created_at)
SELECT id, 'cn-clip-vit-b16-onnx-v2-preproc2', 512, randomblob(2048), 1, '2024-01-01T00:00:00+00:00'
FROM photos WHERE id LIKE 'ir-%';
```

清理：

```sql
DELETE FROM photos WHERE id LIKE 'ir-%';
```

---

## 4. 手工验证步骤

### TC-E5 只读承诺（最容易被实现细节破坏的一条）

```bash
# ⚠️ 2026-12-07 更正：identifier 为 com.lumina.photo，旧路径 com.lumina.app 已失效
D="$APPDATA/com.lumina.photo"
stat -c '%Y %s' "$D/lumina.db" > /tmp/before.txt
# 打开面板，停留 5 秒，滚动、点「检查缩略图」（只读操作）
stat -c '%Y %s' "$D/lumina.db" > /tmp/after.txt
diff /tmp/before.txt /tmp/after.txt && echo "PASS: mtime 未变"
```

若 mtime 变了，最常见原因是实现里误调了 `wal_checkpoint` 或开了写事务——按 `CONTRACT.md` §5 排查。

### TC-E3 重建闭环

1. 记 `SELECT COUNT(*) FROM embeddings`（应为 266）。
2. 点「重建语义索引」→ 二次确认。
3. 立刻查 `SELECT COUNT(*) FROM embeddings`（应接近 0，可能残留几条正在处理的）。
4. 观察 `job-progress` 直到 `pending=0`。
5. 再查，应回到 266。
6. **额外验证搜索仍可用**：搜「猫」应仍返回 2 张。

### TC-E1 数字对照

```bash
sqlite3 "$D/lumina.db" "
SELECT 'photos', COUNT(*) FROM photos
UNION ALL SELECT 'files', COUNT(*) FROM files
UNION ALL SELECT 'missing', COUNT(*) FROM files WHERE is_missing=1
UNION ALL SELECT 'thumbs', COUNT(*) FROM thumbnails WHERE size='medium'
UNION ALL SELECT 'emb', COUNT(*) FROM embeddings
UNION ALL SELECT 'ocr', COUNT(*) FROM ocr_docs
UNION ALL SELECT 'faces', COUNT(*) FROM faces
UNION ALL SELECT 'excluded', COUNT(*) FROM faces WHERE is_excluded=1;"
```

把输出与面板上的数字逐项对齐，贴进 `TASKS.md`。

---

## 5. 回归范围

| 模块 | 必测项 |
|---|---|
| 搜索 | 搜「猫」2 张；图内文字搜索仍命中；重建 OCR 后仍命中 |
| 人物相册 | 72 人脸 / 0 人物簇；命名与锁定不受任何操作影响 |
| 队列 | 重建入队后 `job_stats` 正确；可取消 |
| 启动 | 首屏 <3 秒；`-wal` 不异常增长 |
| 扫描 | 扫描后 `index_report` 数字同步更新 |

---

## 6. 证据留存

| 类型 | 位置 | 命名 |
|---|---|---|
| 单测输出 | `TASKS.md`「完成记录」 | 原文 |
| 数字对照 | `TASKS.md` | `sqlite3` 输出 + 面板截图并排 |
| mtime 对比 | `TASKS.md` | `before.txt` / `after.txt` 内容 |
| E6 计时 | `TASKS.md` | 5 次测量值 + 中位数 |

**禁止**：用真实库 266 张冒充 E6 的 10 万条压测；重建后不验证搜索可用（OCR 重建最容易"看起来成功但搜不到"）。
