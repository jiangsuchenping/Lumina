# TASKS · 主色回填前端入口（P1-17）

| 项 | 值 |
|---|---|
| 对应规范 | P1-17 |
| 当前进度 | **12 / 12** |
| 迁移编号占用 | 无（复用 0007） |
| 前置 | P1-3 dominant-color、P1-4 multi-filter |
| 验收编号 | Z1–Z5，见 [`TESTPLAN.md`](./TESTPLAN.md) |

> 勾选规则：完成一项就勾一项并写「验证：」证据（CONVENTIONS §9 硬要求）。
> 证据必须与 `- [x]` **同一行**，写在缩进子项里校验器不认。

---

## 阶段 1 · Z1 纯逻辑与契约

- [x] **Y1.1** `src/colorBackfillLogic.ts`：三个契约类型 + `DEFAULT_LIMIT`/`MAX_LIMIT`/`COLOR_BUCKETS` —— **验证：** 文件新增，`ColorBackfillResult` / `ColorReport` 键名与 `../dominant-color/CONTRACT.md` §2 逐字一致；`COLOR_BUCKETS` 8 桶固定
- [x] **Y1.2** 纯函数 `normalizeLimit` / `coveragePct` / `sortedBuckets` / `reportLine` / `backfillLine` / `backfillTitle` —— **验证：** `npm run test:color-backfill` **5 passed / 0 failed**（TC-Z1a～e 全过）
- [x] **Y1.3** `tests/colorBackfillLogic.test.mjs` + `package.json` 加 `test:color-backfill` + `scripts/test-all.sh` L2 接入 —— **验证：** `npm run test:color-backfill` 5 passed；`grep -n 'test:color-backfill' package.json` 命中；`test-all.sh` 的 `for task in ... test:color-backfill ...` 已含且全组 13 脚本 OK
- [x] **Y1.4** `tests/contract.test.mjs` PAIRS 增两行指向新 `.ts` 源文件 —— **验证：** 第 102–103 行源改为 `src/colorBackfillLogic.ts`；`npm run test:contract` **2 passed / 0 failed**

## 阶段 2 · Z2–Z4 面板与入口

- [x] **Y2.1** `ColorBackfillPanel.vue` 报告区：三数 + 覆盖率 + 8 色桶分布 + 失败重试 —— **验证：** `npm run build` ✓（**77 modules / built in 2.23s**，0 类型错误）；面板 `loadReport()` catch 写 `loadError` 并渲染「重试」按钮
- [x] **Y2.2** 回填区：`limit` 校验、`retryFailed`、开始回填、结果四段文案、进行中禁用 —— **验证：** `normalizeLimit` 非法时按钮 `:disabled="running || !limitValid"`；文案由 `backfillLine`/`backfillTitle` 纯函数生成（5 条单测钉死）；成功路径 `emit("changed")` + 刷新报告，失败不 emit
- [x] **Y2.3** 取消按钮与区分提示（`cancelled:false` vs `true`）—— **验证：** `cancelBackfill()` 对 `v.cancelled` 三元分支：「已请求取消，当前张跑完后停；未处理的仍保留」/「未找到进行中的回填」
- [x] **Y2.4** `App.vue` 侧栏「主色回填」入口 + `@changed` 刷新筛选选项与统计 + 删两处死接口 —— **验证：** 新增 import/`showColorBackfill`/`onColorBackfillChanged`/侧栏按钮/面板挂载；脚本复核三命令 `color_report`/`backfill_colors`/`cancel_color_backfill` 前端调用均 `True`；`grep -c 'interface ColorBackfillResult\|interface ColorReport' src/App.vue` = **0**（死接口已删）

## 阶段 3 · Z5 验收与收口

- [x] **Y3.1** Z1–Z5 逐条对证据，真机用例写入 TESTPLAN §4 留用户 —— **验证：** TESTPLAN §1 的 7 条自动化用例全过（node 5 + contract 2）；§4 真机 TC-Z2～Z5 标「留用户」，同步进 `docs/真机验收操作手册.md`
- [x] **Y3.2** 四条 DoD + `node scripts/check-specs.mjs` 全绿 —— **验证：** `cargo test --lib` **271 passed / 0 failed**、`cargo check --lib` **0 error / 0 源码 warning**、`npm run build` ✓ 77 modules、13 个 node 脚本全 OK、`check-specs` **24 目录 0 警告**
- [x] **Y3.3** `specs/README.md` / `STATUS.md` / 真机操作手册 / 日志与长期记忆回填 —— **验证：** README 新增 P1-17 段与目录表行；STATUS 已完成表新增一行并更新最后更新；真机手册批次 2 增 Z 组 4 条；当日日志与 MEMORY.md 追加
- [x] **Y3.4** 构建 release 并重打包 `release/Lumina-0.1.0-win-x64.zip` —— **验证：** `npm run tauri build` `Finished \`release\` profile in 50.85s`；`lumina.exe` 27,304,448 B @12:26:54；zip **9,853,879 B** @12:27:04，枚举仅一条 `entry=lumina.exe size=27304448`（根目录）

---

## 完成记录

**2026-12-07 · P1-17 收口（Z1–Z5 全过）**

**背景**：全量盘点前后端命令覆盖（后端 `invoke_handler` 102 条 vs 前端 `invoke` 92 条）发现 10 个后端有、前端无的命令，其中 P1-3 的 `backfill_colors` / `cancel_color_backfill` / `color_report` 三条构成完整断链——`App.vue` 里两个契约 interface 定义了却从未使用，`scanner.rs` 只在扫描时算主色，历史库的颜色筛选永远为空。与 P1-9 `tag-ui` 同构：**后端能力已就绪、前端零入口**。

**新增文件**
- `specs/color-backfill-ui/` 五件套（P1-17，验收 Z1–Z5）
- `src/colorBackfillLogic.ts`：契约类型唯一来源 + 6 个纯函数 + 8 色桶常量
- `tests/colorBackfillLogic.test.mjs`：5 条用例
- `src/components/ColorBackfillPanel.vue`：报告区 / 回填区 / 取消 / 错误重试

**改动文件**
- `src/App.vue`：侧栏入口 + 面板挂载 + `onColorBackfillChanged` 刷新筛选选项与统计 + 删两处死接口
- `tests/contract.test.mjs`：PAIRS 两行源改指 `colorBackfillLogic.ts`
- `package.json` / `scripts/test-all.sh`：接入 `test:color-backfill`
- `specs/README.md` / `STATUS.md` / `docs/真机验收操作手册.md`：登记 P1-17 与 Z 组真机用例

**关键决策**
1. **不改后端**：三条命令签名、`generate_handler!`、schema 全部不动，纯前端补链。
2. **类型唯一来源**：从 App.vue 死接口迁到 `colorBackfillLogic.ts`，contract PAIRS 同步指向，避免两处漂移。
3. **不轮询**：P1-3 CONTRACT §4 明确本版无事件，命令返回即完成；只在 mount 与回填完成后拉报告。
4. **失败不误报**：`backfill_colors` 失败时不 emit `changed`、不刷新报告，避免界面显示成功而库里没写。
5. **取消区分文案**：`cancelled:false` 提示「未找到进行中的回填」，不与成功混用。

**实测汇总**：`cargo test --lib` 271 passed / `cargo check --lib` 0 error 0 warning / `npm run build` ✓ 77 modules / `test:color-backfill` 5 passed / `test:contract` 2 passed / 13 个 node 脚本全 OK / `check-specs` 24 目录 0 警告 / release 构建并打包。

**遗留**：~~真机 TC-Z2～Z5 留用户~~ → 2026-12-07 已执行（见下节）；批次 2 剩余 A4/B5/U3/U4a 待用户确认，与本模块无关。

**2026-12-07 · 真机 TC-Z2～Z5 执行与两处 bug 修复**

- **bug②**：打开面板永久「读取中…」（`color_report` 手动 invoke 正常返回）。根因 `ColorBackfillPanel.vue` 的 `onMounted` 只 import 从未调用 → 报告永不加载；12 个 import `onMounted` 的组件中唯一漏调者（已 grep 全量核对）。修复：`onMounted(loadReport)` + 注释标注真机出处。
- **bug③**：报告分桶缺黑白照片计数（后端 `byBucket.monochrome=1` 面板不显示）。根因 `colorBackfillLogic.ts` `COLOR_BUCKETS` 第 8 桶误写 `gray`，而契约（`dominant_color.rs BUCKETS` / SPEC §2.1）第 8 桶是 `monochrome`——契约漂移致该桶计数被 `sortedBuckets` 丢弃。修复：桶名改 `monochrome` + 面板 CSS `.cb-gray`→`.cb-monochrome` + 单测加双向断言（含 monochrome、不含 gray）防回归。
- **复验**（三修复重新打包后真机）：Z2 报告加载「已上色 119 / 271（剩余 152）」且分桶 `monochrome | 82` 正常显示 ✓；Z3 limit50「回填完成：处理 50 · 跳过 0 · 失败 0 · 剩余 219」✓；Z4 全量回填中取消「已取消：处理 67 · 跳过 0 · 失败 0 · 剩余 152」、报告刷新 119/271、按钮恢复 ✓；Z5 统计行与失败数在结果文案 ✓。`test:color-backfill` 6 passed、test-all 23 组 0 失败。

