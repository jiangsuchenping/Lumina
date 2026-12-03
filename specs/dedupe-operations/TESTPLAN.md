# TESTPLAN · 去重决策与撤销闭环（P1-6）

> 上游：[`SPEC.md`](./SPEC.md) §7。验证命令见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §8。

| 项 | 值 |
|---|---|
| 对应规范 | P1-6 |
| 用例总数 | 14 |
| 自动化率 | 自动 14 / 手工 0 |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 10/11 x64 |
| 真实库 | `%APPDATA%\com.lumina.photo\lumina.db`（绝不写入） |
| 造数库 | 内存库 v8 + 临时目录真实 PNG |
| 模型 | 不涉及 |

## 2. 用例表

| 用例 | 对应验收 | 类型 | 前置条件 | 步骤 | 期望结果 | 判定阈值 |
|---|---|---|---|---|---|---|
| TC-L1a | L1 | 单测 | exact 组已入库 | `dedupe_apply(confirm=false)` | Err；标记/action 不变 | 0 变化 |
| TC-L1b | L1 | 单测 | 已有未撤销 action | `dedupe_undo(confirm=false)` | Err；标记不变 | 0 变化 |
| TC-L2 | L2 | 单测 | 真实扫描 3 个同 hash 文件 | 保留 1、隐藏 2 | 照片仍可见；主路径=保留文件；SHA256 不变 | 3/3 原图不变 |
| TC-L3a | L3 | 单测 | 同上 | 隐藏全部 3 个文件 | 所有视图无该照片 | 0 返回 |
| TC-L3b | L3 | 单测 | 全部隐藏后 | undo | 3 个文件标记恢复，视图恢复 | 3/3 |
| TC-L4 | L4 | 单测 | similar 组 + 标签/归属/向量 | apply→undo | 照片隐藏/恢复；附属数据行数不变 | 完全恢复 |
| TC-L5a | L5 | 单测 | 活跃 action 已存在 | 对同一目标再次 apply | Err「已在另一条未撤销操作中」 | 拒绝 |
| TC-L5b | L5 | 单测 | 已撤销 action | 再次 undo | Err「该操作已撤销」 | 拒绝 |
| TC-L6a | L6 | 单测 | exact 部分隐藏 + similar 隐藏 | 查分页/年份/统计/OCR/语义/人物 | 全部遵守可见性规则 | 6/6 |
| TC-L6b | L6 | 单测 | undo 后 | 重复上述查询 | 全部恢复 | 6/6 |
| TC-L7 | L7 | 单测 | 临时目录 3 个字节相同 PNG | 真实 `index_one` 三次 | 1 个 photoId、3 个 fileId、组返回 files | 1/3 |
| TC-L8a | L8 | 前端测试 | TS interface 已声明 | `npm run test:contract` | 键名一致 | 0 差异 |
| TC-L8b | L8 | Rust 集成 | 同上 | `cargo test --test hardening` | serde 快照一致 | 0 差异 |

## 3. 造数方法

- exact：临时目录写 3 个字节完全相同 PNG，调用真实扫描器，禁止手工插入重复 `content_hash`。
- similar：内容不同但 pHash 汉明距离 ≤ 8 的 PNG，使用真实 pHash 计算结果。
- 附属数据：给 similar 照片插入 `photo_tags`、`face_person`、`embeddings`，undo 前后比对行数与内容。
- 清理：内存库随连接关闭；临时目录由测试 fixture 删除。

## 4. 手工验证步骤

本模块无 UI；确认弹窗与取消路径归 P1-7。真机 GUI 在当前 `data_dir` 固定且无临时 profile 入口的条件下不执行，留用户在隔离环境走查。

## 5. 回归范围

| 模块 | 必测项 |
|---|---|
| `duplicate_groups` / `similar_groups` | 既有分组测试不退化 |
| `scanner.rs` | content_hash 去重、分页、年份、统计 |
| OCR/语义/人物查询 | 可见性过滤与主路径回退 |
| `hardening.rs` | 迁移链扩到 v8、`integrity_check=ok` |
| 契约测试 | `DuplicateGroup.files` 与所有新结构 |

## 6. 证据留存

- 单测输出贴入 `TASKS.md`。
- L2/L3 的原图 SHA256 前后值必须来自真实运行。
- 未执行用例保持未勾选，禁止编造。
