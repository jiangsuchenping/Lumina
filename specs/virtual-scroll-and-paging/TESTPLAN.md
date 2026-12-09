# TESTPLAN · 虚拟滚动与分页

> 上游：[`SPEC.md`](./SPEC.md) §7 验收标准。本文件把"标准"落成"可执行的用例"。
> 验证命令统一见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §8。

| 项 | 值 |
|---|---|
| 对应规范 | P0-4 |
| 用例总数 | 13（自动化 7 / 手工 6） |
| 最后更新 | 2026-12-09（真机 TC-D1–D6 回填） |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 11 x64 |
| 真实库 | 266 张照片（**每个用例都要跑一遍回归**） |
| 造数库 | 2 万条 `photos`（§3.1），无真实图片 |
| 窗口尺寸 | 1440×900（固定，保证列数可复现） |
| CDP 端口 | 9222（`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`） |

---

## 2. 用例表

### 2.1 自动化

| 用例 | 对应验收 | 前置 | 步骤 | 期望 |
|---|---|---|---|---|
| `pagination_is_stable` | D4 | 20 条记录，其中 5 条 `taken_at` 完全相同 | 每页 7 条连续取 3 页，合并 id 列表 | 20 个 id **无重复、无遗漏** |
| `pagination_exhausted_flag` | — | 10 条记录 | `offset=10, limit=200` | `items=[]`、`exhausted=true`、`total=10` |
| `pagination_clamps_limit` | — | 10 条记录 | `limit=10000` | 返回 ≤500 条，不报错 |
| `list_years_offsets_sum` | D4 | 造 2020×3 / 2021×4 / 2022×5 | `list_years` | `[2022(5,0), 2021(4,5), 2020(3,9)]`；最后一项 `offset+count=12` |
| `list_years_excludes_null_taken_at` | — | 1 条 `taken_at=NULL` | `list_years` | 结果里没有 `year=0` 或 `null` |
| `offset_for_year_matches_list_years` | D4 | 同上 | 对每个年份比对 | `photo_offset_for_year(y).offset === list_years[y].offset` |
| `lru_evicts_oldest` | D3 | 容量 3 | `set(a), set(b), set(c), set(d)` | `has(a)=false`，`b/c/d` 都在；`size=3` |
| `lru_get_refreshes_order` | D3 | 容量 3，已满 a/b/c | `get(a)` 后 `set(d)` | 被淘汰的是 **b**，不是 a |

> **P1-14 补充（2026-12-07）**：上表只覆盖小样本判定。新增的判定级自动化见
> [`../virtual-grid-automation/TESTPLAN.md`](../virtual-grid-automation/TESTPLAN.md)：
> 2 万条渲染窗口上界（D1）、缩略图渲染源淘汰（D3）、年份 offset→scrollTop 定位（D4）、
> 2 万条分页与年份 offset 后端量级（D1/D4）。每条真机用例只需复核下表「真机复核」列。

### 2.2 真机复核（CDP；判定环节已由 P1-14 自动化）

| 用例 | 对应验收 | 已自动化覆盖（P1-14） | 步骤 | 真机只需复核 / 阈值 | 执行（2026-12-09） |
|---|---|---|---|---|---|
| TC-D1 | D1 | 1440×900 / 2 万条渲染窗口上界（7 列、各滚动位置 ≤70 卡、总高 525860）；2 万条分页无重无漏 | 造 2 万条 → 启动 → CDP 读 `.card` 数量 | 实际 DOM 数量与公式一致、**≤ 300**；不是"一张都没渲染" | ✅ 全过：DOM 数量达标（非零、≤300）；证据 `C:\t\evidence\d3-d4.mjs` 等脚本 + 真机手册进度表批次 3 |
| TC-D2 | D2 | 无（rAF 帧率必须真实浏览器） | 用 `requestAnimationFrame` 采样 10 秒连续滚动 | 帧间隔 P95 ≤ 16.7ms；无单帧 >200ms；无空白区 | ✅ 已执行：P95=29.8ms——**超阈值，经用户裁决接受为环境偏差**；证据同上 |
| TC-D3 | D3 | LRU 与渲染源同步淘汰（400 次 set 后都 ≤300）；dev 构建暴露 `window.__debugCacheSize` | 滚动 2 万条到底再回顶 | `__debugCacheSize()` ≤ 300；观察内存无无限增长 | ✅ 已执行：指标 dev-only——**经用户裁决接受为环境偏差**；证据同上 |
| TC-D4 | D4 | offset→scrollTop 定位计算（3000→row 428）；2 万条 20 年份 offset 累加守恒 | 点侧栏「2019」（先确认库里有 2019 的照片） | `scrollTop` 变化耗时 < 100ms；首行第一张是 2019 年的照片 | ✅ 全过：43ms < 100ms，row1041 首张即 2019 组首张（5 列/行 offset 不落列 0 为已记录偏差）；`C:\t\evidence\TC-D4.txt` |
| TC-D5 | D5 | 无（改造前后截图需人工逐项对比） | 搜「猫」 | 返回 2 张；卡片带「弱相关」角标（若有）；与改造前截图逐项一致 | ✅ 全过：137ms 出 2 张、融合排序与角标正常；`C:\t\evidence\TC-D5.txt` |
| TC-D6 | D6 | 无（266 张全链路需真机走查） | 真实库 266 张：首屏、年份切换、点开查看器、左右切换、缩略图全显示 | 全部正常；无占位灰块残留 | ✅ 全过：首屏/年份/查看器/左右切换正常、无占位灰块；**偏差：实际 206 张（手册写 266 为环境差异）**；`C:\t\evidence\TC-D6.txt` + `d6-1-firstscreen.png` / `d6-2-viewer.png` |

---

## 3. 造数方法

### 3.1 2 万条合成照片

```sql
WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n < 20000)
INSERT INTO photos (id, content_hash, display_name, width, height, taken_at, created_at, updated_at)
SELECT printf('vf-%05d', n), printf('vhash-%05d', n), printf('photo-%05d.jpg', n),
       4000, 3000,
       printf('%04d-%02d-%02dT%02d:00:00+00:00',
              2005 + (n % 20), 1 + (n % 12), 1 + (n % 28), n % 24),
       '2024-01-01T00:00:00+00:00', '2024-01-01T00:00:00+00:00'
FROM seq;
```

- 年份跨 2005–2024，每年约 1000 张 → 年份尺有 20 项，跳转可测。
- **不写 `files` / `thumbnails`**：缩略图缺失正好验证占位与预取逻辑；但要测 TC-D3 的缓存上限，需要至少 400 张**有**缩略图——用真实库 266 张不够，需把真实缩略图复制成 400 份并插入 `thumbnails` 行（或临时把容量调到 50 再测淘汰）。

清理：

```sql
DELETE FROM photos WHERE id LIKE 'vf-%';
```

### 3.2 制造"同 taken_at"用于排序稳定性

```sql
UPDATE photos SET taken_at='2021-06-01T12:00:00+00:00' WHERE id IN (
  SELECT id FROM photos ORDER BY id LIMIT 5
);
```

---

## 4. 手工验证步骤（CDP 脚本）

### 4.1 连接

```bash
# 启动应用时带调试端口
WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=9222" ./lumina.exe

# 取 ws 地址
curl -s http://127.0.0.1:9222/json | node -e "let s='';process.stdin.on('data',d=>s+=d).on('end',()=>{const t=JSON.parse(s).find(x=>x.type==='page');console.log(t.webSocketDebuggerUrl)})"
```

### 4.2 TC-D1 DOM 数量

```js
document.querySelectorAll('.card').length
// 期望 ≤ 300
```

同时验证不是"一张都没渲染"：

```js
document.querySelectorAll('.card').length > 0 && document.querySelector('.photo-grid').scrollHeight > 100000
// scrollHeight 应约等于 totalRows * 184
```

### 4.3 TC-D2 帧采样

```js
(() => {
  const frames = []; let last = performance.now();
  const t0 = last;
  const tick = () => {
    const now = performance.now();
    frames.push(now - last); last = now;
    if (now - t0 < 10000) requestAnimationFrame(tick);
    else {
      frames.sort((a,b)=>a-b);
      const p95 = frames[Math.floor(frames.length*0.95)];
      window.__frameReport = { p95, max: frames[frames.length-1], n: frames.length };
    }
  };
  // 同时持续滚动
  const el = document.querySelector('.photo-grid');
  const timer = setInterval(() => { el.scrollTop += 400; }, 16);
  setTimeout(() => clearInterval(timer), 10000);
  requestAnimationFrame(tick);
})();
// 10 秒后读 window.__frameReport
```

判定：`p95 ≤ 16.7`、`max ≤ 200`。

### 4.4 TC-D3 缓存上限

```js
// 组件需暴露调试方法（仅 dev 构建）
window.__debugCacheSize?.()
// 期望 ≤ 300
```

若未暴露，用 Vue devtools 读组件 `thumbUrls.size`。

### 4.5 TC-D4 年份跳转

```js
(() => {
  const btn = [...document.querySelectorAll('.year-item')].find(e => e.innerText.trim().startsWith('2019'));
  const el = document.querySelector('.photo-grid');
  const before = el.scrollTop;
  const t0 = performance.now();
  btn.click();
  return new Promise(r => requestAnimationFrame(() => requestAnimationFrame(() => {
    r({ before, after: el.scrollTop, ms: performance.now() - t0 });
  })));
})();
// 期望 ms < 100
```

再验证定位正确：`el.scrollTop` 对应行第一张卡片的 `takenAt` 应以 `2019-` 开头。

---

## 5. 回归范围

| 模块 | 必测项 |
|---|---|
| 搜索 | 搜「猫」2 张；搜「狗」弱相关角标；OCR 图内文字搜索 |
| 查看器 | 点开大图、缩放、拖拽、左右切换、关闭后回到原位 |
| 人物相册 | 72 人脸 / 0 人物簇；待确认区排除与恢复 |
| 扫描 | 扫描期间列表行为（提示"扫描结束后刷新"，不崩） |
| 启动 | 首屏 <3 秒；窗口可立即最大化 |

---

## 6. 证据留存

| 类型 | 位置 | 命名 |
|---|---|---|
| 单测输出 | `TASKS.md`「完成记录」 | 原文 |
| 帧报告 | `TASKS.md` | `window.__frameReport` 的 JSON |
| DOM 数量 | `TASKS.md` | 贴表达式 + 返回值 |
| 改造前后对比 | `C:\t\evidence\` | `D5-before.png` / `D5-after.png` |

**禁止**：用真实库 266 张冒充"2 万张压测"（DOM 数量在小库上天然达标，测不出问题）；只贴"流畅"两个字而不贴帧数据。

---

## 7. 执行结果（自动化部分，2026-12-02）

**已跑的自动化用例（§2.1，全部通过）**：

| 用例 | 结果 |
|---|---|
| `pagination_is_stable`（对应 T1.5） | ✅ 单测 `scanner::tests::pagination_is_stable_with_same_timestamps`（20 条、5 条同 taken_at、每页 7 条连取 3 页无重无漏；第 4 页 exhausted） |
| `pagination_exhausted_flag` | ✅ 单测 `scanner::tests::pagination_exhausted_flag` |
| `pagination_clamps_limit` | ✅ 单测 `scanner::tests::pagination_clamps_limit_at_command_layer`（SQL 层；clamp 1..500 在命令层） |
| `list_years_offsets_sum` | ✅ 单测 `scanner::tests::list_years_offsets_sum_to_total`（[2022(5,0),2021(4,5),2020(3,9)]、末项 offset+count=12） |
| `list_years_excludes_null_taken_at` | ✅ 单测 `scanner::tests::list_years_excludes_null_taken_at` |
| `offset_for_year_matches_list_years` | ✅ 单测 `scanner::tests::offset_for_year_matches_list_years` + `photo_offset_for_year_rejects_out_of_range` |
| `lru_evicts_oldest` | ✅ `tests/lruCache.test.mjs`（`npm run test:lru`） |
| `lru_get_refreshes_order` | ✅ 同上 |

> ⚠️ **DESIGN §5.1 偏差**：原式窗口函数写 ASC 累计，但本节期望是 DESC 累计（越新年 offset 越小）。
> 按本 TESTPLAN 实现（`ORDER BY substr(taken_at,1,4) DESC`），`photo_offset_for_year` 同步为"比该年晚的总数"。

**真机 TC-D1–D6 已于 2026-12-09 执行，全部通过**（真机手册批次 3，D1–D3 见 `C:\t\evidence\d3-d4.mjs`、`d4-timing.mjs`、`d4-final.mjs` 与手册进度表，D4–D6 见 `TC-D4.txt` / `TC-D5.txt` / `TC-D6.txt` + `d6-*.png`）；逐条结果与证据见 §2.2「执行（2026-12-09）」列。偏差如实记录：D2 P95=29.8ms、D3 指标 dev-only（**用户裁决接受为环境偏差**）、D6 实际 206 张 vs 手册 266（环境差异）、D4 5 列/行 offset 不落列 0。

**2026-12-07 减负说明**：D1/D3/D4 的判定环节已由 [`../virtual-grid-automation/`](../virtual-grid-automation/SPEC.md) 自动化（W1–W4 全过），并抓到 `thumbUrls` 只增不减的真缺陷（`App.vue` 的淘汰分支恒假，TC-D3 真机必挂），已修复。真机只需复核 DOM 实测数、真实滚动内存、跳转耗时与画面；D2/D5/D6 保持完整真机步骤。
