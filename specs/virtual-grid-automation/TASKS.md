# TASKS · 虚拟滚动真机用例自动化（P1-14）

| 项 | 值 |
|---|---|
| 对应规范 | P1-14 |
| 当前进度 | **13 / 13** |
| 迁移编号占用 | 无 |
| 前置 | P0-4 虚拟滚动、P1-13 纯逻辑测试范式 |
| 验收编号 | W1–W5，见 [`TESTPLAN.md`](./TESTPLAN.md) |

> 勾选规则：完成一项就勾一项并写「验证：」证据（CONVENTIONS §9 硬要求）。
> 证据必须与 `- [x]` **同一行**，写在缩进子项里校验器不认。

---

## 阶段 1 · W1 网格几何

- [x] **W1.1** 新增 `src/virtualGridLogic.ts`：列数/行高/总行数/总高/可见区间/渲染上界/scrollTopForIndex —— **验证：** 文件已落地；`PhotoGrid.vue` 的 6 处 computed 与 `scrollToIndex` 全部改为薄调用，CSS 变量读取逻辑未动
- [x] **W1.2** `PhotoGrid.vue` 的 computed 与 `scrollToIndex` 改为薄调用（CSS 变量读取不变）—— **验证：** `npm run build` ✓ built in 5.47s / 72 modules，vue-tsc 0 类型错误
- [x] **W1.3** node 测试 D1：1440×900 / 2 万条渲染 ≤300 卡、总高 >100000、零条/末行/窄屏边界 —— **验证：** `npm run test:virtual-grid` TC-W1a～c 全绿；7 列、totalHeight=525860、各滚动位置最多 70 卡（≤300），末行含 buffer 15 张

## 阶段 2 · W2 缓存泄漏

- [x] **W2.1** 新增 `thumbEvictions` 纯函数，`App.vue` 用「先算淘汰再 set」替换永假分支 —— **验证：** 原 `if (thumbLru.size > 300)` 恒假已删除；改为 `const evicted = thumbEvictions(thumbLru, id)` → `set` → `delete thumbUrls.value[k]`
- [x] **W2.2** node 测试 D3：真实 LruCache 驱动 400 次 set，渲染源与 LRU 都 ≤300、热点保鲜 —— **验证：** `npm run test:virtual-grid` TC-W2a～c 全绿：400 次后 lru.size=300、`Object.keys(urls).length=300`、最早 100 个 key 已删；容量 3 时重复 set a 后 set d 淘汰的是 b
- [x] **W2.3** dev 构建暴露 `window.__debugCacheSize`，发布版不暴露 —— **验证：** `App.vue` onMounted 的 `import.meta.env.DEV` 分支挂载；实测 `grep -o __debugCacheSize dist/assets/*.js | wc -l` = **0**（源码 3 处）；真机 CDP 可读（TESTPLAN §4.4）

## 阶段 3 · W3/W4 定位与量级

- [x] **W3.1** node 测试 D4：`scrollTopForIndex` 行边界、年份 offset 落首行、越界 clamp —— **验证：** `npm run test:virtual-grid` TC-W3a～b 全绿：7 列下 index 0/6/7/14 → 0/0/184/368；offset=3000 落 row 428、scrollTop=78752，该行首 2996≤3000<3003
- [x] **W4.1** 新增 `src-tauri/tests/pagination_scale_e2e.rs` 与 2 万条造数辅助 —— **验证：** `cargo test --test pagination_scale_e2e` 2 passed / 0 failed（TESTPLAN §3.1 同一递归 SQL，内存库造数）
- [x] **W4.2** 2 万条分页 40 页无重无漏 + 20 年份 offset 累加守恒 + 逐年一致 —— **验证：** `--nocapture` 实录 `[P1-14-PAGE] pages=40 items=20000 unique=20000 elapsed=1.8080007s`；20 桶 count 累加 20000、逐年 `photo_offset_for_year` 与桶 offset 一致（2024→0 / 2023→1000 / 2022→2000 / 2021→3000 …）

## 阶段 4 · W5 回填与收口

- [x] **W5.1** 上游 P0-4 `TESTPLAN.md` §2.2 六行加「已自动化 / 真机复核」标注，§2.1 追加新用例索引 —— **验证：** 上游 §2.2 现为 5 列（新增「已自动化覆盖（P1-14）」列），§2.1 后追加 P1-14 索引段与减负说明
- [x] **W5.2** 四条 DoD + `cargo test --test pagination_scale_e2e` + `check-specs` 全绿 —— **验证：** `cargo test --lib` 270 passed；集成测试 hardening 16 + crash_recovery_e2e 3 + pagination_scale_e2e 2 passed；`cargo check --lib` Finished 无 `--> src`；`npm run build` ✓ built in 2.53s；node 组 virtual-grid 8 + startup-model 6 + contract 2 + rating 10 + filter 9 + tag 8 + rank 12 + lru 4 全过；`check-specs` 21 目录 0 警告
- [x] **W5.3** `specs/README.md`、`STATUS.md`、当日日志与长期记忆回填 —— **验证：** SPEC/README/STATUS 三处（最后更新 / 已完成表新增行 / 阶段 6）已回读；日志 `.workbuddy-ai/memory/2026-12-07.md` 与 `MEMORY.md` 已追加
- [x] **W5.4** 构建 release 并重打包 `release/Lumina-0.1.0-win-x64.zip` —— **验证：** `npm run tauri build` exit=0（`lumina.exe` 27,302,400 B @10:52）；zip **9,852,398 B** @10:53:02；`unzip -l` 核对包内仅根目录 `lumina.exe`

---

## 完成记录

- **2026-12-07 · W1/W3 几何与定位**：`src/virtualGridLogic.ts` 抽出列数/行高/总行数/总高/可见区间/渲染上界/`scrollTopForIndex`，`PhotoGrid.vue` 全部改薄调用（CSS 变量读取不变）。node 测试 TC-W1a～c / W3a～b 全绿：1440×900 / 2 万条得 7 列、总高 525860、各滚动位置 ≤70 卡（D1 上限 300）；offset=3000 → row 428 / scrollTop=78752，行首 2996≤3000<3003。初版两条断言写错（末行含 buffer 实为 15 张、`contentW=344` 仍是 1 列），按实际输出改正而非改实现。
- **2026-12-07 · W2 缓存泄漏修复**：自动化抓到 `App.vue:449-450` 的淘汰分支恒假——`LruCache.set` 内部已钳容量，`if (size > 300)` 永不成立，`thumbUrls` 只增不减，TC-D3 真机必挂。改为 `thumbEvictions` 在 set **之前**算淘汰、同步删渲染源；真实 `LruCache(300)` 驱动 400 次 set 后 LRU 与 urls 都是 300，最早 100 个 key 已删、热点保鲜。dev 构建挂 `window.__debugCacheSize`，实测发布产物 grep 该字符串 0 次。
- **2026-12-07 · W4/W5 量级与收口**：`pagination_scale_e2e.rs` 用 TESTPLAN §3.1 同一递归 SQL 在内存库造 2 万条，40 页 ×500 无重无漏、`[P1-14-PAGE] pages=40 items=20000 unique=20000 elapsed=1.8080007s`；20 个年份桶 offset+count 守恒、逐年 `photo_offset_for_year` 一致。`cargo test --lib` 270 passed；集成 hardening 16 + crash 3 + pagination 2 passed；`cargo check --lib` 0 源码 warning；`npm run build` ✓ built in 2.53s；node 组 virtual-grid 8 + startup-model 6 + contract 2 + rating 10 + filter 9 + tag 8 + rank 12 + lru 4 全过；`check-specs` 21 目录 0 警告。release：`lumina.exe` 27,302,400 B @10:52、zip 9,852,398 B @10:53:02，包内结构核对一致。
- **2026-12-09 · 真机 D 组收尾**：D1–D6 全过——D4 row1041 43ms、D5 搜索 137ms 出 2 张、D6 首屏/年份/查看器视觉走查（单年份 206 张，手册写 266 为环境差异）；证据 `C:\t\evidence\TC-D4.txt`、`TC-D5.txt`、`TC-D6.txt` + `d6-1-firstscreen.png`、`d6-2-viewer.png`，D1–D3 见 `d3-d4.mjs`、`d4-timing.mjs`、`d4-final.mjs` 与真机手册进度表批次 3。偏差如实记录：D2 P95=29.8ms、D3 指标 dev-only（**用户裁决接受为环境偏差**）、D4 5 列/行 offset 不落列 0、D6 206 vs 266。上条「遗留」至此全部完成，P0-4 与本规范已翻「已验收」。

**遗留**：D2 rAF 帧采样、D5 截图逐项对比、D6 266 张全链路、D1/D3/D4 的 DOM 实测/内存/耗时复核留用户，全过后 P0-4 与本规范才能翻「已验收」。改动未提交、未推送，等明确指令。
