# TESTPLAN · 去重决策与撤销闭环（P1-6）

> 上游：[`SPEC.md`](./SPEC.md) §7 验收标准。本文件把「标准」落成「可执行的用例」。
> 验证命令统一见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §8。

| 项 | 值 |
|---|---|
| 对应规范 | P1-6 |
| 用例总数 | 11 |
| 自动化率 | 自动 11 / 手工 0（本模块无 UI，UI 走 P1-7） |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 10/11 x64 |
| 真实库 | `%APPDATA%\com.lumina.photo\lumina.db`（**本模块绝不写入**） |
| 造数库 | 内存库（逻辑）+ 临时目录 `C:\t\dedupe-test`（真实图片文件，验证 SHA256 不变） |
| 模型 | 不涉及（pHash 是纯计算） |

## 2. 用例表

| 用例 | 对应验收 | 类型 | 前置条件 | 步骤 | 期望结果 | 判定阈值 |
|---|---|---|---|---|---|---|
| TC-L1a | L1 | 单测 | v8 库含 3 张同组照片 | `dedupe_apply(confirm=false)` | Err「需二次确认」；3 张 `dedupe_removed=0`；actions 表 0 行 | DB 无变化 |
| TC-L1b | L1 | 单测 | 同上 | `dedupe_apply(confirm=true)` 后 `dedupe_undo(confirm=false)` | undo 被拒，标记仍为 1 | DB 无变化 |
| TC-L2 | L2 | 单测 | 临时目录 3 张真实 PNG + 库记录 | apply(confirm=true) | 标记位 1；3 个文件仍存在，SHA256 与操作前逐字节一致 | 3/3 文件不变 |
| TC-L3 | L3 | 单测 | 移除项带标签 + 人物归属 + 向量 | undo(confirm=true) | 标记位 0；标签/归属/向量行数与移除前一致 | 全部恢复 |
| TC-L4a | L4 | 单测 | 已撤销的 action | 再次 `dedupe_undo(confirm=true)` | Err「该操作已撤销」 | 拒绝 |
| TC-L4b | L4 | 单测 | 未撤销 action | `dedupe_undo(confirm=false)` | Err「需二次确认」 | 拒绝 |
| TC-L5a | L5 | 单测 | apply 后 | `list_photos_page` / `list_years` / `get_stats` / 搜索 / 人物相册逐视图查 | 移除项均不出现 | 5/5 视图隐藏 |
| TC-L5b | L5 | 单测 | undo 后 | 同上逐视图查 | 移除项全部恢复 | 5/5 视图恢复 |
| TC-L6a | L6 | 前端测试 | TS interface 已声明 | `npm run test:contract` | interface 键名与 Rust 快照一致 | 0 差异 |
| TC-L6b | L6 | Rust 集成 | 同上 | `cargo test --test hardening` | 3 个 serde 结构快照通过 | 0 差异 |
| TC-L7 | L1 | 单测 | 3 张同组 | apply 时 `removePhotoIds` 含 `keepPhotoId` | Err「保留的照片不能同时移除」，DB 无变化 | 拒绝 |

## 3. 造数方法

- 同组照片：`content_hash` 设为相同值（exact 组）；相似组用 pHash 汉明距离 ≤ 阈值。
- 真实图片文件：临时目录生成 3 个 PNG，记录操作前 SHA256（`hashlib.sha256`），apply 后再算比对。
- 附加数据：给移除项插入 `photo_tags` / `face_person` / `embeddings` 记录，undo 后断言行数不变。
- 清理：内存库随连接关闭；临时目录 `Fixture::drop` 删除。

## 4. 手工验证步骤

本模块无 UI。真机走查（确认弹窗「取消不生效」、撤销入口）归 P1-7 的 TESTPLAN。

## 5. 回归范围

| 模块 | 必测项 |
|---|---|
| `duplicate_groups` / `similar_groups` | 既有单测通过（本模块依赖其分组键） |
| 所有照片视图 | T0.2 清单逐条加过滤，L5 覆盖 |
| `hardening.rs` 迁移链 | 扩到 v8，`integrity_check` ok |
| `contract.test.mjs` | 新增 4 个 interface 交叉校验 |

## 6. 证据留存

- 单测输出贴入 `TASKS.md` 完成记录。
- **L2 的 SHA256 前后比对值必须真实贴出**——这是「不删原图」红线的核心证据，禁止编造。
- 未执行的用例保持 `- [ ]`。
