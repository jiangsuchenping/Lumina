# TESTPLAN · 主色提取与回填（P1-3）

> 上游：[`SPEC.md`](./SPEC.md) §7 验收标准。本文件把「标准」落成「可执行的用例」。
> 验证命令统一见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §8。

| 项 | 值 |
|---|---|
| 对应规范 | P1-3 |
| 用例总数 | 8 |
| 自动化率 | 自动 8 / 手工 0 |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 10/11 x64 |
| 真实库 | `%APPDATA%\com.lumina.photo\lumina.db`（**本模块只读**） |
| 造数库 | 内存库（纯函数/迁移）+ 临时库（回填/性能） |
| 模型 | 不涉及（纯像素统计） |

## 2. 用例表

| 用例 | 对应验收 | 类型 | 前置条件 | 步骤 | 期望结果 | 判定阈值 |
|---|---|---|---|---|---|---|
| TC-I1 | I1 | 单测 | v6 内存库含 266 photos | 执行 0007 两遍 | `dominant_color` 列存在；行数与列值不变 | 266/266 一致 |
| TC-I2a | I2 | 单测 | `RgbImage::from_pixel(FF0000)` | `from_dynamic_image` | hex=`#FF0000`、bucket=`red` | 精确匹配 |
| TC-I2b | I2 | 单测 | 纯蓝 / 纯灰 / 近黑 / 近白 | 同上 | blue / monochrome / monochrome / monochrome | 5/5 正确 |
| TC-I3 | I3 | 单测 | 70% 绿 + 30% 蓝 64×64 图 | 同上 | bucket=`green` | 归类正确 |
| TC-I4a | I4 | 单测 | 临时库 20 张 + 1 missing + 1 损坏图 | `backfill_colors(limit=50)` | `processed=18, skipped=1, failed=1` | 和 = 20 |
| TC-I4b | I4 | 单测 | 同上，再调用一次 | `backfill_colors(limit=50)` | `processed=0`（已填的不重做） | 幂等 |
| TC-I5a | I5 | E2E | 临时库 20 张真实扫描 | 跑 `perf_e2e.rs` + `perf-report.py` | 20 张回填 100% 覆盖 | withColor=20 |
| TC-I5b | I5 | E2E | 同上的 `[perf] op=index_one` 日志 | 对比基线 P95=77ms | 增量 < 30ms | P95 < 107ms |

## 3. 造数方法

- 纯色图：`image::RgbImage::from_pixel(64, 64, Rgb([r,g,b]))`（照 `clip_e2e.rs` 造图写法）。
- 混合图：逐像素画 70% 绿 + 30% 蓝。
- 临时库 20 张：生成内容唯一 PNG（改像素避免 content_hash 去重），真实扫描入 photos。
- missing 一张：插入 photos 后在 `files` 标 `is_missing=1`。
- 损坏一张：写一个非图片字节的 `.png` 文件。
- 清理：临时目录由 `Fixture::drop` 删除（`Option<Connection>` 写法，避免 WAL 占用）。

## 4. 手工验证步骤

本模块无 UI。回填完成后可在 P1-4 的筛选面板真机验证「按颜色筛选」（归 P1-4 TESTPLAN）。

## 5. 回归范围

| 模块 | 必测项 |
|---|---|
| `scanner.rs` 既有扫描测试 | `index_one` 新增两列写入不影响 content_hash 去重 |
| `hardening.rs` 迁移链 | 扩到 v7，`integrity_check` ok |
| `perf_e2e.rs` | P95 不退化超过 30ms |
| `contract.test.mjs` | 新增 2 个 interface 键名交叉校验 |

## 6. 证据留存

- 单测输出贴入 `TASKS.md` 完成记录；性能数据来自 `perf-report.py` 读真实日志，不用合成数据当性能证据。
- 未执行的用例保持 `- [ ]`，禁止编造数字。
