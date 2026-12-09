# TASKS · 手动重扫目录入口（P1-18）

| 项 | 值 |
|---|---|
| 对应规范 | P1-18 |
| 当前进度 | **11 / 11** |
| 迁移编号占用 | 无 |
| 前置 | P0-6 file-watcher-incremental-index |
| 验收编号 | U1–U4，见 [`TESTPLAN.md`](./TESTPLAN.md) |

> 勾选规则：完成一项就勾一项并写「验证：」证据（CONVENTIONS §9 硬要求）。
> 证据必须与 `- [x]` **同一行**，写在缩进子项里校验器不认。

---

## 阶段 1 · U1 纯逻辑

- [x] **Y1.1** `src/watchRescanLogic.ts`：`rescanTitle` / `rescanFailureLines` / `rescanDisabledReason` + 同形状类型 —— **验证：** 三函数 + `WatchRescanResult` / `RescanRoot` 类型落地，`npm run test:watch-rescan` 8 passed
- [x] **Y1.2** `tests/watchRescanLogic.test.mjs` + `package.json` 加 `test:watch-rescan` + `scripts/test-all.sh` L2 接入 —— **验证：** 8 断言覆盖 U1–U4；`package.json` 加脚本、`test-all.sh` 循环加入 `test:watch-rescan`，`bash scripts/test-all.sh` 该组 OK

## 阶段 2 · U2–U4 UI 入口

- [x] **Y2.1** `App.vue` 监听状态区加「重扫目录…」下拉，用已有 `roots` 渲染 path/携带 id —— **验证：** `.watch-rescan` select 遍历 `roots`、value=`r.id`、label=`r.path`；`rescanDisabledReasonText` 计算属性驱动禁用
- [x] **Y2.2** `rescanRoot()` 调 `watch_rescan({rootId})`，`rescanBusy` 防重复，成功后回读 `watch_status` —— **验证：** `invoke("watch_rescan", { rootId })`；`rescanBusy` 门 + finally 复位；成功后 `refreshWatchStatus()` + `refreshIndexAnomaly()`
- [x] **Y2.3** 结果提示：`rescanTitle` + `rescanFailureLines` 逐条显示 path/reason；Err 独立提示 —— **验证：** `.watch-rescan-result` 显示 `rescanTitleText`，`rescanFailureText` 逐行 `path：reason`；catch 分支独立写「重扫失败」；4s 后自动清空
- [x] **Y2.4** 禁用态：无根/未选/busy 三种；监听未启动不禁用 —— **验证：** `rescanDisabledReason` 返回「正在重扫…/暂无扫描目录/请先选择/所选目录已不存在」四态；合法选中（含监听未启动、`enabled=false` 的根）返回空串可点

## 阶段 3 · 验收与收口

- [x] **Y3.1** U1–U4 逐条对证据，真机用例写入 TESTPLAN §4 与真机手册批次 2 —— **验证：** TESTPLAN §4 TC-U1～U4；真机手册批次 2 增「Z/U 组」重扫用例
- [x] **Y3.2** 四条 DoD + `node scripts/check-specs.mjs` 全绿 —— **验证：** `cargo test --lib` 271 passed、`cargo check --lib` 0 源码 warning、`npm run build` 78 modules、14 个 node 组全 OK、`check-specs` 25 目录 0 警告
- [x] **Y3.3** `specs/README.md` / `STATUS.md` / 真机手册 / 日志与长期记忆回填 —— **验证：** README 表行+P1-18 段、STATUS「最后更新」+P1 行+P1-18 完成表行、真机手册批次 2 加 U 组、当日日志与长期记忆均已回填
- [x] **Y3.4** 构建 release 并重打包 `release/Lumina-0.1.0-win-x64.zip` —— **验证：** `npm run tauri build` `Finished release profile in 1m 40s`，`lumina.exe` 27,304,960 B @13:02:41；zip **9,855,224 B** @13:02:58，包内仅根目录 `lumina.exe`

## 阶段 4 · 入口合并（2026-12-08 真机反馈）

- [x] **Y4.1** 真机反馈「重扫目录与目录行 ▶ / 全部扫描重复」→ 核实三者底层同为 `scan_root_with_excludes`、`watch_rescan` 返回更弱（无 added/skipped/errors、无 `scan-progress`）→ 删除 `App.vue` 监听区 `.watch-rescan` 下拉/按钮及 `rescanBusy`/`rescanRoot`/`rescanDisabledReasonText`/`watchRescanLogic` import，保留 ▶ 与「全部扫描」—— **验证：** `grep -n "watch-rescan\|rescanRoot\|rescanSelectedRoot" src/App.vue` 0 命中；`npm run build` 78 modules / 223.88 kB 通过；`watch_rescan` 命令与 `watchRescanLogic.ts` 保留（TESTPLAN 契约仍校验其存在，`test:watch-rescan` 8 passed），真机手册 U 组四条改为对 ▶ 复核

---

## 完成记录

（2026-12-09）真机 U 组收口：**TC-U3 过**（暂停监听放新照片点 ▶ →「扫描完成：新增 1」进库，证据 `C:\t\evidence\u3-phase.mjs`/`u3-rescan.mjs`）、**TC-U4a 过**（失效根点 ▶ →「扫描失败: 目录不存在」不静默，证据 `C:\t\evidence\u4a-scan.mjs`）；连同 2026-12-07 批次 2 已过的 TC-U2/TC-U4b，真机四条全过（手册进度表 L69 有记录）。`SPEC.md` 状态翻「已验收（2026-12-09：…）」。TASKS 11/11 不变。

（2026-12-08）真机反馈批次：Y4.1 完成，TASKS 11/11。同批次另修两处（不属本规范但同批真机反馈）：① 「人脸补漏 · 手动」点击无反应——根因是结果只写顶部 `message` 条，而该条被 `v-if="message && !faceMode"` 门控，改侧栏按钮下方 `faceBackfillMsg` 就地提示 + `faceBackfillBusy` 忙碌态；② 「删除照片后仍显示、点定位报文件不存在」——`photo_visible_where` / `visible_file_path_select` 补 `is_missing=0`。验证：`cargo test --lib` 285 passed、`cargo check --lib` 0 源码 warning、`npm run build` ✓、`check-specs` 28 目录 0 警告。改动未提交未推送。

（2026-12-07）Y1.1–Y3.4 全部完成，TASKS 10/10。自动化验收全过：`cargo test --lib` 271 passed、`cargo check --lib` 0 源码 warning、`npm run build` 78 modules、`test:watch-rescan` 8 + 14 个 node 组全 OK、`check-specs` 25 目录 0 警告。断链复核：`invoke("watch_rescan", { rootId })` 前端已接入。release 重打包完成。真机 TC-U2～U4 留用户，执行前 SPEC 不翻「已验收」。

（2026-12-07 追加）真机部分执行：**TC-U2 过**（下拉列出 Pictures/Downloads 全部根 + 上次扫描时间，只读）、**TC-U4b 过**（连点两次：第一次后「重扫中…」`disabled=true`、第二次被挡不重复触发、完成后恢复）；**TC-U3/U4a 待用户确认**（放新照片进 Downloads / 改根为失效路径，涉真实目录与库配置）。同日发布 zip 因真机修复三处 bug（tagIds serde / onMounted / monochrome 色桶）重打：**9,855,752 B**、内含 lumina.exe 27,304,448 B。SPEC 保持「实现中」（U3/U4a 未过）。
