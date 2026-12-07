# TESTPLAN · 主色回填前端入口（P1-17）

> 对应 [`SPEC.md`](./SPEC.md) §8。真机清单同步进 [`docs/真机验收操作手册.md`](../../docs/真机验收操作手册.md) 批次 2。

| 项 | 值 |
|---|---|
| 对应规范 | P1-17 |
| 验收编号 | Z1–Z5 |
| 用例总数 | 9（自动化 5 / 手工 4） |
| 最后更新 | 2026-12-07（收口：7 条自动化用例全过，真机 TC-Z2～Z5 留用户） |

---

## 1. 自动化用例

| 用例 | 覆盖 | 手段 | 断言要点 |
|---|---|---|---|
| TC-Z1a | Z1 | `npm run test:color-backfill` | `normalizeLimit(null)=200`、边界 1/2000 保留 |
| TC-Z1b | Z1 | 同上 | `0`/`-1`/`2001`/`2.5`/`NaN` → `null` |
| TC-Z1c | Z1 | 同上 | `coveragePct`：0 张→0、12/266→5、异常 withColor>total 夹到 100 |
| TC-Z1d | Z1 | 同上 | `sortedBuckets`：计数降序、同计数按名排、缺桶补 0 共 8 行 |
| TC-Z1e | Z1 | 同上 | `reportLine` / `backfillLine` / `backfillTitle` 文案逐字（含已取消前缀） |
| TC-Z5a | Z5 | `npm run test:contract` | PAIRS 含 `ColorBackfillResult`/`ColorReport`，源为 `colorBackfillLogic.ts` |
| TC-Z5b | Z5 | `grep` | `App.vue` 无重复 interface 声明；`src/` 三命令的 invoke 命中数 ≥3 |

执行命令：

```bash
npm run test:color-backfill
npm run test:contract
npm run build
```

## 2. 代码级检查

| 检查 | 期望 |
|---|---|
| `grep -n 'pub fn backfill_colors\|pub fn cancel_color_backfill\|pub fn color_report' src-tauri/src/commands.rs` | 三条签名与 P1-3 CONTRACT §1 一致，未被本模块改动 |
| `grep -rn 'invoke.*color_report\|invoke.*backfill_colors\|invoke.*cancel_color_backfill' src/` | 三命令均有前端调用 |
| `grep -n 'interface ColorBackfillResult\|interface ColorReport' src/App.vue` | 无命中（死接口已删） |

## 3. 契约一致性

- 不新增命令，不改 `Photo` / `FilterInput` / `FilterOptions`；`hardening.rs` 快照不动。
- 类型唯一来源迁到 `src/colorBackfillLogic.ts`，PAIRS 两行指向该文件。

---

## 4. 真机用例（留用户执行）

> 前置：用 `release/Lumina-0.1.0-win-x64.zip` 解压后的 `lumina.exe` 启动（先关旧进程）。
> 数据目录 `%APPDATA%\com.lumina.photo\`（见 `docs/真机验收操作手册.md` §0.1）。

| 用例 | 覆盖 | 步骤 | 预期 |
|---|---|---|---|
| TC-Z2 | Z2 | 侧栏点「主色回填」 | 面板显示总计/已上色/剩余 + 8 色桶计数；数字与 `SELECT COUNT(*) FROM photos` 等 SQL 对得上 |
| TC-Z3 | Z3 | 设 limit=50 → 点「开始回填」→ 等返回 | 显示「处理 N · 跳过 N · 失败 N · 剩余 N」；再打开「多维筛选」的颜色下拉，新上色的照片可被筛出 |
| TC-Z4 | Z4 | 回填 2000 张期间点「取消」 | 提示「已请求取消，当前张跑完后停」；剩余项仍保留，下次可继续 |
| TC-Z5 | Z5 | 回填完成后看顶栏统计与筛选选项 | 统计刷新、颜色选项包含新出现的色桶；当前已设的筛选条件不被清空 |

真机全过后，把结果追加到 `TASKS.md` 完成记录，并将 `SPEC.md` 状态改为「已验收」。

## 5. 未执行说明

- §4 真机用例**尚未执行**（2026-12-07 立规范时留空）：需真实历史库与真实点击，回填会改动 `photos` 表。
- 自动化部分在实现完成后由本轮执行并回填结果。
