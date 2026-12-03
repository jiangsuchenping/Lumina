# TESTPLAN · 标签增删改与照片打标（P1-2）

> 上游：[`SPEC.md`](./SPEC.md) §7 验收标准。本文件把「标准」落成「可执行的用例」。
> 验证命令统一见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §8。

| 项 | 值 |
|---|---|
| 对应规范 | P1-2 |
| 用例总数 | 10 |
| 自动化率 | 自动 10 / 手工 0 |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 10/11 x64 |
| 真实库 | `%APPDATA%\com.lumina.photo\lumina.db`（**本模块只读，不跑写命令**） |
| 造数库 | 内存库，执行到 v6（P1-1），造 5 张照片 |
| 模型 | 不涉及 |

## 2. 用例表

| 用例 | 对应验收 | 类型 | 前置条件 | 步骤 | 期望结果 | 判定阈值 |
|---|---|---|---|---|---|---|
| TC-H1 | H1 | 单测 | v6 内存库 | `create_tag("海边")` → `list_tags()` | 返回含 1 项，`name=海边`、`kind=manual`、`photoCount=0` | 往返一致 |
| TC-H2 | H2 | 单测 | 同上 | `create_tag("  ")`、`create_tag("海边")` 各一次 | 两次均 Err，DB 仍只有 1 条 tag | 错误文案含「不能为空」「已存在」 |
| TC-H3 | H3 | 单测 | 有 1 tag + 5 photos | `tag_photos(ids, tag)` 连续两次 | 第一次 `changed=5`，第二次 `changed=0`，`photo_tags` 仍 5 行 | 幂等 |
| TC-H4 | H4 | 单测 | 5 photos 已打标 | `rename_tag(id, "海岸")` → `tags_for_photo` 逐张查 | 所有照片显示「海岸」，`tag.id` 不变 | 5/5 一致 |
| TC-H5a | H5 | 单测 | 5 photos 已打标 | `delete_tag(id, confirm=false)` | Err「需二次确认」，`tags`/`photo_tags` 行数不变 | DB 无变化 |
| TC-H5b | H5 | 单测 | 同上 | `delete_tag(id, confirm=true)` | `removedRelations=5`，tag 消失，5 张 photos 仍在 | 级联正确 |
| TC-H6a | H6 | 前端测试 | 前端 TS interface 已声明 | `npm run test:contract` | 反向解析 TS 源码，键名与 Rust 快照一致 | 0 差异 |
| TC-H6b | H6 | Rust 集成 | 同上 | `cargo test --test hardening` | 3 个 serde 结构键名快照通过 | 0 差异 |
| TC-H7 | H3 | 单测 | 1 tag + 5 photos | `untag_photos(ids, tag)` 后 `tags_for_photo` | 5 张照片均无该标签，`changed=5` | 清除干净 |
| TC-H8 | H3 | 单测 | 1 tag + 5 photos | `tag_photos` 含 1 个不存在 id | 整批 Err「有 1 张照片不存在，未打标」，DB 无任何新增关联 | 事务回滚 |

## 3. 造数方法

- 内存库跑到 v6（复用 P1-1 的 `MIGRATION_0001..0006`）。
- 5 张 photos：`INSERT INTO photos (id, content_hash, created_at, updated_at) VALUES (...)`。
- tag：通过 `create_tag_core` 创建（测真实路径），不直接 SQL 插入。
- 清理：内存库随连接关闭释放。

## 4. 手工验证步骤

本模块无 UI，不需要真机手工验证。P1-4 落地标签面板后，在真机补一轮「创建→打标→筛选→删除（确认/取消）」走查，届时归入 P1-4 的 TESTPLAN。

## 5. 回归范围

| 模块 | 必测项 |
|---|---|
| `hardening.rs` 契约快照 | 既有 20 结构 + 本模块 3 结构，全部通过 |
| `tests/contract.test.mjs` | 既有 2 项 + 本模块新增，双向校验 |
| `commands.rs` 既有命令 | 无签名变化，全量 `cargo test --lib` 观察 |
| `npm run build` | 前端 TS interface 新增后 vue-tsc 通过 |

## 6. 证据留存

- 单测输出：`cargo test --lib tags:: -- --nocapture` 终端输出贴入 `TASKS.md` 完成记录。
- 契约测试：`npm run test:contract` 与 `cargo test --test hardening` 输出一并贴入。
- 禁止编造：所有数字来自真实运行；未执行的用例保持 `- [ ]`。
