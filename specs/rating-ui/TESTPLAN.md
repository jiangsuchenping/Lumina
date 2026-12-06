# TESTPLAN · 照片星级设置（P1-10）

| 项 | 值 |
|---|---|
| 对应规范 | P1-10 |
| 验收编号 | Q1–Q5 |
| 自动化入口 | `cargo test --lib rating`、`npm run test:rating`、`npm run build` |
| 真机入口 | 发布版 exe（`release/Lumina-0.1.0-win-x64.zip`） |

---

## 1. 自动化用例

| 用例 | 覆盖 | 手段 | 断言要点 |
|---|---|---|---|
| TC-Q1a | Q1 | `cargo test --lib rating::` | 0..=5 逐个 `set_rating` 后 `get_rating` 读回同值 |
| TC-Q1b | Q1 | 同上 | 写 A 的星级不影响 B；A 的 `display_name` / `taken_at` 前后一致（只改一列） |
| TC-Q2a | Q2 | 同上 | `-1` / `6` 返回「星级只能是 0 到 5」，库里仍是旧值（零副作用） |
| TC-Q2b | Q2 | 同上 | 不存在的 photoId：读/写都返回「照片不存在」 |
| TC-Q3a | Q3 | `ratingLogic.test.mjs` | `nextRating(3,3)===0`（点当前星清零） |
| TC-Q3b | Q3 | 同上 | `nextRating(3,5)===5`、`nextRating(0,2)===2` |
| TC-Q3c | Q3 | 同上 | 越界/非整数 `clicked`（0、6、2.5）返回 `current` 不变 |
| TC-Q5a | Q5 | `cargo test --lib rating::` | 3 星 + `min_rating=3` 的规则 → `archive::resolve` 命中；降到 2 星后不再命中 |

执行命令：

```bash
cd src-tauri && cargo test --lib rating::
npm run test:rating
npm run build
```

---

## 2. 代码级检查（人工可复核）

| 检查 | 期望 |
|---|---|
| `grep -n "UPDATE photos SET" src-tauri/src/rating.rs` | 只出现 `SET rating=?2`，无其他列 |
| `grep -n "updated_at" src-tauri/src/rating.rs` | 无命中（不污染「最近更新」语义） |
| `grep -rn "xmp_write\|archive_execute" src/App.vue` | 评分路径不触发 XMP 写回或归档执行 |

---

## 3. 契约一致性

- 新增 `photo_rating` / `set_photo_rating`，不改既有命令。
- `RatingResult` 未进 `contract.test.mjs` 的 PAIRS（单字段结构，理由见 CONTRACT §2 注）。
- `Photo` / `FilterInput` 契约不变，因此 `contract.test.mjs` 与 `hardening.rs` 无需改动。

---

## 4. 真机用例（留用户执行）

> 前置：用 `release/Lumina-0.1.0-win-x64.zip` 解压后的 `lumina.exe` 启动（先关旧进程）。

| 用例 | 覆盖 | 步骤 | 预期 |
|---|---|---|---|
| TC-Q4a | Q4 | 打开任意照片 → 点第 4 颗星 | 星星变 4 颗金色；顶部无错误提示 |
| TC-Q4b | Q4 | 关闭查看器 → 重新打开同一张 | 仍是 4 星（已持久化） |
| TC-Q4c | Q4 | 再点第 4 颗星 | 回到 0 星（未评分） |
| TC-Q4d | Q4 | 点第 2 颗星后翻到下一张再翻回 | 该张仍是 2 星，另一张不受影响 |
| TC-Q5 | Q5 | 给某张设 4 星 → 打开「规则归档」→ 规则星级下限设 4 → 预览 | 该照片出现在预览里（评分已喂给归档规则） |

真机全过后，把结果追加到 `TASKS.md` 完成记录，并将 `SPEC.md` 状态改为「已验收」。

---

## 5. 未执行说明

- §4 真机用例**尚未执行**（2026-12-06 立规范时留空）：需真实 GUI 点击与真实库，且评分会改动用户数据。
- 自动化部分（§1、§2、§3）在实现完成后由本轮执行并回填结果。
