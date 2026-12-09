# TESTPLAN · 虚拟滚动真机用例自动化（P1-14）

> 对应 [`SPEC.md`](./SPEC.md) §7 / §8。上游真机见 [`../virtual-scroll-and-paging/TESTPLAN.md`](../virtual-scroll-and-paging/TESTPLAN.md) §2.2。

| 项 | 值 |
|---|---|
| 对应规范 | P1-14 |
| 用例总数 | 12（自动化 12 / 手工 0；本规范本身无真机用例） |
| 破坏性 | 无，全部内存库 / 临时目录 / 纯函数 |
| 最后更新 | 2026-12-09（真机 D 组回填） |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 11 x64 |
| 隔离 | 内存库造数；禁止触碰真实 `%APPDATA%` 库 |
| 命令 | `npm run test:virtual-grid` / `cargo test --test pagination_scale_e2e` / `npm run test:contract` |

## 2. 用例表

### 2.1 W1 · 网格几何（D1）

| 用例 | 对应验收 | 步骤 | 期望 |
|---|---|---|---|
| `gridGeometry1440x900Under300Cards` | W1 / D1 | `contentW=1240`、`viewportH=900`、`total=20000` | columns=7；渲染卡片数 ≤300；`totalHeight > 100000` |
| `gridGeometryBoundaries` | W1 / D1 | total=0/1/6/7、scrollTop=0/行中/底部 | `firstRow≥0`、`lastRow<totalRows`、末行不越界、0 条时 0 卡 |
| `gridColumnsClampsTinyWidth` | W1 | contentW=0/负数/极小值 | 恒 ≥1，无 NaN |

### 2.2 W2 · 缓存泄漏（D3）

| 用例 | 对应验收 | 步骤 | 期望 |
|---|---|---|---|
| `thumbEvictionsReleaseRenderSource` | W2 / D3 | 真实 `LruCache(300)` 驱动 400 次 set，同步维护 urls | `urls` 与 `lru` 都 ≤300；最早 100 个 key 已从 urls 删除 |
| `thumbEvictionsKeepsHotEntry` | W2 / D3 | 容量 3，set a/b/c 后重复 set a | 不淘汰；再 set d 淘汰的是 b，不是 a |
| `thumbEvictionsNormalizesOverflow` | W2 | 异常 size=350 时新增 | 返回最旧 51 个 key |

### 2.3 W3 · 年份定位（D4）

| 用例 | 对应验收 | 步骤 | 期望 |
|---|---|---|---|
| `scrollTopForIndexRowBoundary` | W3 / D4 | 7 列，index 0/6/7/14 | scrollTop 0/0/184/368 |
| `scrollTopForIndexYearOffset` | W3 / D4 | 20000 条、offset=3000、columns=7 | 落在 row 428；该行首 index ≤3000<行尾，首行即该年 |

### 2.4 W4 · 2 万条后端量级

| 用例 | 对应验收 | 步骤 | 期望 |
|---|---|---|---|
| `twenty_thousand_pagination_no_duplicate_or_loss` | W4 / D1,D4 | 递归 SQL 造 20000 条，limit=500 取 40 页 | 20000 id 无重无漏；耗时 <5s（宽松上界） |
| `twenty_thousand_years_offsets_sum` | W4 / D4 | 同库 `list_years` + 逐年 `photo_offset_for_year` | 20 个年份；offset+count 累加=20000；逐年一致 |

### 2.5 W5 · 回填

| 用例 | 对应验收 | 步骤 | 期望 |
|---|---|---|---|
| `check_specs_no_warnings` | W5 | `node scripts/check-specs.mjs` | 21 目录 0 警告（20 + 本规范） |
| `upstream_testplan_annotated` | W5 | grep 上游 §2.2 | 6 行都标注「已自动化 / 真机复核」 |

---

## 3. 真机复核（从上游继承，非本规范用例）

| 上游用例 | 自动化已覆盖 | 真机只需复核 |
|---|---|---|
| TC-D1 | 渲染窗口上界计算、总高 | CDP 数 `.card` 实际数量与公式一致 |
| TC-D2 | 无 | rAF 10 秒帧采样 P95 ≤16.7ms / max ≤200ms、无空白区 |
| TC-D3 | LRU 淘汰与渲染源同步、`__debugCacheSize` 可用 | 真实滚动到底再回顶，读缓存大小、观察内存 |
| TC-D4 | offset→scrollTop 定位计算、后端 2 万条 offset | <100ms 实测、首行卡片日期目视 |
| TC-D5 | 无 | 搜「猫」结果与改造前截图逐项对比 |
| TC-D6 | 无 | 266 张真实库全链路回归 |

**真机执行结果（2026-12-09，上游 TC-D1–D6 全过）**：

| 上游用例 | 结果 | 证据 |
|---|---|---|
| TC-D1 | ✅ DOM `.card` 数量达标（非零、≤300） | `C:\t\evidence\d3-d4.mjs` 等脚本 + 真机手册进度表批次 3 |
| TC-D2 | ✅ 已执行：P95=29.8ms——**偏差：超 16.7ms 阈值，经用户裁决接受为环境偏差** | 同上（手册进度表批次 3「偏差（用户裁决接受为环境偏差）」） |
| TC-D3 | ✅ 已执行：缓存指标 dev-only——**偏差：经用户裁决接受为环境偏差** | 同上 |
| TC-D4 | ✅ 全过：row1041 跳转 43ms（<100ms），首行第一张即 2019 组首张；5 列/行、年份组头 offset 不落列 0（5206=row1041 col1）为已记录偏差 | `C:\t\evidence\TC-D4.txt` |
| TC-D5 | ✅ 全过：搜「猫」137ms 出 2 张，融合排序与角标正常 | `C:\t\evidence\TC-D5.txt` |
| TC-D6 | ✅ 全过：首屏/年份/查看器走查正常、无占位灰块；**偏差：实际单年份 206 张（手册写 266 为环境差异）**，年份切换位移 0 属预期、机制由 TC-D4 覆盖 | `C:\t\evidence\TC-D6.txt` + `d6-1-firstscreen.png` / `d6-2-viewer.png` |

## 4. 证据留存

| 类型 | 位置 |
|---|---|
| node 测试输出 | 本规范 `TASKS.md`「完成记录」原文 |
| e2e 输出 | `cargo test --test pagination_scale_e2e -- --nocapture` 全文 |
| 日志数值 | 必须实际跑出来再写，禁止凭印象填写 |

**纪律**：`cargo test` 输出先 `> /tmp/xxx.log 2>&1` 再 grep，避免 `tail` 吃掉失败用例名。
