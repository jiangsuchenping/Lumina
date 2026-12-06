# TESTPLAN · 标签管理面板与打标入口（P1-9）

> 用例编号与 [`SPEC.md`](./SPEC.md) §7 的验收编号一一对应。
> 自动化部分必须真实跑过并贴命令；真机部分标「留用户」，**不得用构建通过代替**。

| 项 | 值 |
|---|---|
| 对应规范 | P1-9 |
| 验收编号 | P1–P7 |
| 自动化入口 | `npm run test:tag`、`npm run test:contract`、`npm run build` |
| 真机入口 | 发布版 exe（`release/Lumina-0.1.0-win-x64.zip`） |

---

## 1. 自动化用例（可在 CI/本机秒级复现）

| 用例 | 覆盖验收 | 手段 | 断言要点 |
|---|---|---|---|
| TC-P2a | P2 | `tagLogic.test.mjs` | `normalizeTagName("  海边  ") === "海边"`；`"   "` → `null` |
| TC-P2b | P2 | 同上 | 空名返回「标签名不能为空」；重名返回「标签「X」已存在」；重命名排除自身 id |
| TC-P2c | P2 | 同上 | 大小写敏感：`Tag` 与 `tag` 不判重名 |
| TC-P1a | P1 | 同上 | `sortTags` 照片数降序 → 名称 → id，且不修改入参数组 |
| TC-P5a | P5 | 同上 | `diffTagSelection(["a","b"], ["b","c"])` → `{toAdd:["c"], toRemove:["a"]}` |
| TC-P5b | P5 | 同上 | 无变化时 `canSaveTagSelection === false`，有变化为 `true` |
| TC-P4a | P4 | 同上 | `deleteTagLines` 文案含标签名与照片数，且含「原图不受影响」 |
| TC-P7a | P7 | `contract.test.mjs` | `src/tagLogic.ts` 的三个 interface 与 Rust 快照键名逐字一致 |
| TC-P7b | P7 | `npm run build` | `vue-tsc --noEmit` 0 类型错误（组件与纯逻辑类型对齐） |

执行命令：

```bash
npm run test:tag        # TC-P1a / P2a-c / P4a / P5a-b
npm run test:contract   # TC-P7a
npm run build           # TC-P7b
```

---

## 2. 代码级检查（人工可复核）

| 检查 | 期望 |
|---|---|
| `grep -n "confirm: true" src/components/TagPanel.vue src/components/TagPicker.vue` | 只出现在确认回调内 |
| `grep -n "untag_photos" src/components/TagPicker.vue` | 只在 `onConfirmRemove` 内调用 |
| `grep -n "source" src/components/TagPicker.vue` | 恒为 `"manual"` |
| `grep -rn "delete photos\|remove_file\|std::fs::remove" src/components/Tag*.vue` | 无命中（不碰原图） |

---

## 3. 契约一致性

- 本模块不新增命令，P1-2 的 CONTRACT v2 不变。
- `tests/contract.test.mjs` 的 `PAIRS` 中三个标签类型的源文件改为 `src/tagLogic.ts`，断言内容不变（仍与 `src-tauri/src/hardening.rs` 的快照逐字比对）。

---

## 4. 真机用例（留用户执行）

> 前置：用 `release/Lumina-0.1.0-win-x64.zip` 解压后的 `lumina.exe` 启动（关掉旧进程）。
> 日志：`%APPDATA%\com.lumina.photo\logs\lumina-YYYY-MM-DD.log`，先看日志再判断。

| 用例 | 覆盖 | 步骤 | 预期 |
|---|---|---|---|
| TC-P1 | P1 | 侧栏点「标签」 | 面板打开，列出已有标签（无标签时显示空态文案） |
| TC-P2 | P2 | 输入「  海边  」→ 新建 | 列表出现「海边」（无前后空格）；再输入「海边」→ 提示重名且列表不新增 |
| TC-P3 | P3 | 对「海边」点「改名」→ 输入「海滩」→ Enter | 名称变「海滩」，照片数不变；再改成空 → 提示不能为空 |
| TC-P4 | P4 | 点「删」→ 看文案 → 先点取消 → 再点删并确认 | 取消后列表不变、日志无 `delete_tag`；确认后标签消失并提示移除 N 条关联 |
| TC-P5 | P5 | 网格右击任一照片 → 「标签…」→ 勾「海边」→ 保存 | 保存后无报错；再打开 picker，「海边」已勾选；不做改动时「保存」为禁用 |
| TC-P6 | P6 | picker 里取消勾选 → 保存 | 弹出确认框（说明将移除关联）；点取消 → 标签仍勾选、照片标签不变；再确认 → 移除成功 |
| TC-P7 | P7 | 筛选面板打开标签条件 | 新建的标签出现在筛选选项里（打标成功后自动刷新） |

真机全过后，把本文件 §4 的结果追加到 `TASKS.md` 完成记录，并将 `SPEC.md` 状态改为「已验收」。

---

## 5. 未执行说明

- §4 全部真机用例**尚未执行**（2026-12-06 立规范时留空）：需真实 GUI 点击与真实库数据，且删除操作会改动用户数据，故留给用户按上表执行。
- 自动化部分（§1、§2、§3）在实现完成后由本轮执行并回填结果。
