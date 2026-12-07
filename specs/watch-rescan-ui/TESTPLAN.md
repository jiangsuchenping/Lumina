# TESTPLAN · 手动重扫目录入口（P1-18）

> 对应 [`SPEC.md`](./SPEC.md) §8。真机清单同步进 [`docs/真机验收操作手册.md`](../../docs/真机验收操作手册.md) 批次 2。

| 项 | 值 |
|---|---|
| 对应规范 | P1-18 |
| 验收编号 | U1–U4 |
| 用例总数 | 7（自动化 3 / 手工 4） |
| 最后更新 | 2026-12-07（实现收口：自动化 §1/§2 已跑，TC-U1a~c/U3a/U4a 过；§4 真机 TC-U2~U4 留用户） |

---

## 1. 自动化用例

| 用例 | 覆盖 | 手段 | 断言要点 |
|---|---|---|---|
| TC-U1a | U1 | `npm run test:watch-rescan` | `rescanTitle`：成功含 roots 数、纯失败、部分失败含 N 个失败 |
| TC-U1b | U1 | 同上 | `rescanFailureLines`：逐条 `${path}：${reason}`，空数组返回 `[]` |
| TC-U1c | U3 | 同上 | `rescanDisabledReason`：无根/未选/busy/选中已失效 → 返回禁用原因文案；合法选中（含监听未启动）→ 返回空串 |
| TC-U3a | U3 | `npm run build` + `grep` | `watch_rescan` 在前端有 invoke 调用，入参为 `rootId` |
| TC-U4a | U4 | `grep` | 模板中监听未启动不禁用重扫按钮（无 `watchStatus.active` 门控） |

执行命令：

```bash
npm run test:watch-rescan
npm run build
```

## 2. 代码级检查

| 检查 | 期望 |
|---|---|
| `grep -rn 'watch_rescan' src/` | 至少 1 处 invoke（App.vue），不再为零 |
| `grep -n 'pub fn watch_rescan' src-tauri/src/commands.rs` | 签名不变，`rootId: String` |
| `grep -n 'watch_rescan' tests/contract.test.mjs` | 无新增（契约未变） |

## 3. 契约一致性

- 不新增命令、不改 `WatchStatus` / `WatchActionResult` / `WatchFailure`；
  `contract.test.mjs` 与 `hardening.rs` 均不动。
- 纯逻辑里的类型只用于文案函数，非契约真值来源。

---

## 4. 真机用例（留用户执行）

> 前置：用 `release/Lumina-0.1.0-win-x64.zip` 解压后的 `lumina.exe` 启动（先关旧进程）。
> 数据目录 `%APPDATA%\com.lumina.photo\`（见 `docs/真机验收操作手册.md` §0.1）。

| 用例 | 覆盖 | 步骤 | 预期 |
|---|---|---|---|
| TC-U2 | U2 | 看侧栏监听状态区 → 展开「重扫目录…」下拉 | 列出所有已启用的扫描目录 path；无目录时按钮禁用并提示「请先添加扫描目录」 |
| TC-U3 | U3 | 暂停监听 → 在某目录放 1 张新照片 → 下拉选该目录 → 点「重扫」 | 提示「已安排重扫 1 个目录」；随后该照片进库并索引（无需重启） |
| TC-U4a | U4 | 选一个已失效路径的根 → 点「重扫」 | 提示含失败路径与原因（不是静默失败） |
| TC-U4b | U4 | 连点两次「重扫」 | 第二次按钮已禁用，不会重复触发 |

真机全过后，把结果追加到 `TASKS.md` 完成记录，并将 `SPEC.md` 状态改为「已验收」。

## 5. 未执行说明

- §4 真机用例**尚未执行**（2026-12-07 立规范时留空）：需真实目录与真实点击。
- 自动化部分在实现完成后由本轮执行并回填结果。
