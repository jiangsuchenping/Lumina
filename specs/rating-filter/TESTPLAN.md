# TESTPLAN · 按星级筛选（P1-11）

| 项 | 值 |
|---|---|
| 对应规范 | P1-11 |
| 验收编号 | R1–R5 |
| 自动化入口 | `cargo test --lib filter_`、`npm run test:filter`、`cargo test --test hardening`、`npm run build` |
| 真机入口 | 发布版 exe（`release/Lumina-0.1.0-win-x64.zip`） |

---

## 1. 自动化用例

| 用例 | 覆盖 | 手段 | 断言要点 |
|---|---|---|---|
| TC-R1a | R1 | `cargo test --lib filter_` | 6 张照片 rating=0..5，`minRating=3` → 只含 3/4/5，total 一致 |
| TC-R1b | R1 | 同上 | `minRating=5` → 只含 5；`minRating=1` → 排除 0 星 |
| TC-R2a | R2 | 同上 | `None` 与 `Some(0)` 的 items/total 与改动前基线逐行一致 |
| TC-R3a | R3 | 同上 | `-1` / `6` → `"星级下限只能是 1 到 5"`；随后一次合法查询仍正常（无副作用） |
| TC-R3b | R3 | 同上 | 无匹配（`minRating=5` 且全为 0 星）→ `items` 空、`total=0`、`exhausted` 语义正确 |
| TC-R4a | R4 | 同上 | `year=2024` + `minRating=4` → 只含 2024 年的 4/5 星（AND 而非 OR） |
| TC-R5a | R5 | `filterLogic.test.mjs` | `buildFilterInput`：`minRating=3` 写入、`0`/`6`/`undefined` 不写入 |
| TC-R5b | R5 | 同上 | `isFilterActive`：有 minRating 为 true；`0`/undefined 为 false |
| TC-R5c | R5 | 同上 | `filterChips` 产出 `{key:"minRating", label:"≥3 星"}` |
| TC-R5d | R5 | 同上 | `stripChip(draft,"minRating")` 只删星级，年份/标签保留 |
| TC-R5e | R5 | `cargo test --test hardening` | `FilterInput` 快照含 `minRating`（与前端 TS interface 双向一致） |

执行命令：

```bash
cd src-tauri && cargo test --lib filter_ && cargo test --test hardening
npm run test:filter
npm run build
```

---

## 2. 代码级检查（人工可复核）

| 检查 | 期望 |
|---|---|
| `grep -n "p.rating >= ?" src-tauri/src/filter.rs` | 只出现 1 处，且在 `min_rating` 分支内 |
| `grep -n "minRating" src/filterLogic.ts` | 出现在类型、buildFilterInput、isFilterActive、filterChips、stripChip 五处 |
| `grep -n "filter_photos" src-tauri/src/filter.rs` | 仍是只读查询，无 `INSERT/UPDATE/DELETE` |

---

## 3. 契约一致性

- `FilterInput` 是 PAIRS 中的类型：前端 `src/filterLogic.ts` 与 Rust 快照必须同时含 `minRating`，
  否则 `contract.test.mjs` / `hardening.rs` 会失败（有意保护）。
- 其余类型不变，`filter_options` 不变。

---

## 4. 真机用例（留用户执行）

> 前置：用 `release/Lumina-0.1.0-win-x64.zip` 解压后的 `lumina.exe` 启动（先关旧进程）。
> 先按 P1-10 的 TESTPLAN 给几张照片设不同星级。

| 用例 | 覆盖 | 步骤 | 预期 |
|---|---|---|---|
| TC-R6a | R1/R5 | 侧栏「多维筛选」→ 点第 4 颗星 | 网格只剩 4/5 星照片；顶栏出现「≥4 星」chip |
| TC-R6b | R5 | 再点第 4 颗星 | 条件取消，恢复全部照片，chip 消失 |
| TC-R6c | R4 | 选「2024 年」+「≥3 星」 | 结果是交集；两个 chip 同时显示 |
| TC-R6d | R5 | 点「≥3 星」chip 的 ✕ | 只移除星级，年份条件与 chip 保留 |
| TC-R6e | R2 | 面板不点任何星 | 与未使用筛选时完全一致（不出现空网格） |

真机全过后，把结果追加到 `TASKS.md` 完成记录，并将 `SPEC.md` 状态改为「已验收」。

---

## 5. 未执行说明

- §4 真机用例**尚未执行**（2026-12-06 立规范时留空）：需真实 GUI 点击与真实库数据。
- 自动化部分（§1、§2、§3）在实现完成后由本轮执行并回填结果。
