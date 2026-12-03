# TESTPLAN · 标签数据模型与迁移（P1-1）

> 上游：[`SPEC.md`](./SPEC.md) §7 验收标准。本文件把「标准」落成「可执行的用例」。
> 验证命令统一见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §8。

| 项 | 值 |
|---|---|
| 对应规范 | P1-1 |
| 用例总数 | 5 |
| 自动化率 | 自动 5 / 手工 0 |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 10/11 x64 |
| 真实库 | `%APPDATA%\com.lumina.photo\lumina.db`（**本模块只读，不跑迁移**） |
| 造数库 | 内存库 `sqlite3::open_in_memory` + 临时库（迁移链测试） |
| 模型 | 不涉及 |

所有用例在内存库/临时库跑，不碰真实库。

## 2. 用例表

| 用例 | 对应验收 | 类型 | 前置条件 | 步骤 | 期望结果 | 判定阈值 |
|---|---|---|---|---|---|---|
| TC-G1 | G1 | 单测 | 空内存库跑到 v5 | 执行 0006，查 `sqlite_master` + `pragma_table_info('photos')` | `tags`/`photo_tags`/`idx_photo_tags_tag` 存在；`color_bucket` 列存在 | 3 对象 + 1 列齐全 |
| TC-G2 | G2 | 单测 | v6 库含 3 photos/2 tags/2 photo_tags | 再执行 0006 两遍 | 无报错；各表行数不变；无重复索引 | 行数前后相等 |
| TC-G3 | G3 | 单测 | v5 库 | 执行 0006 | `PRAGMA user_version = 6` 且 `db::SCHEMA_VERSION = 6` | 均为 6 |
| TC-G4 | G4 | 单测 | v6 库含关联数据 | 删 1 tag → 查 photo_tags；再删 1 photo → 查 photo_tags | 对应关联行消失；`tags`/`photos` 主表各自只剩未删行 | 级联行数 = 0 |
| TC-G5 | G5 | 单测 | v5 库含 266 photos | 迁移前后逐行比对 `photos` 的 `id/content_hash/created_at/updated_at` | 完全一致 | 266/266 行一致 |

## 3. 造数方法

- 内存库：`Connection::open_in_memory()`，依次 `execute_batch(MIGRATION_0001..0005)` 到 v5。
- 造 266 行 photos：`INSERT INTO photos (id, content_hash, created_at, updated_at) VALUES (...)`，id 用 `format!("p{}", i)`，hash 用 `format!("h{}", i)`。
- 清理：内存库随连接关闭自动释放；临时库 `Fixture::drop` 删目录（照 `watch_e2e.rs` 的 `Option<Connection>` 写法，避免 WAL 文件占用）。

## 4. 手工验证步骤

本模块无 UI、无命令，不需要真机手工验证。唯一人工确认：启动 release exe 观察启动页无「索引库迁移失败」提示（这是回归项，不是本模块验收项）。

## 5. 回归范围

| 模块 | 必测项 |
|---|---|
| `db.rs` 既有 3 个迁移测试 | v0→v3 各步数据不丢、`user_version` 正确 |
| `hardening.rs` 迁移链幂等 | 扩到 v6 后跑两遍，`integrity_check` = ok |
| `startup_e2e.rs` 冷/温启动 | 临时库 v6 启动 < 3s（迁移多一步不退化） |
| `contract.test.mjs` 契约交叉校验 | 不受影响（本模块无命令） |

## 6. 证据留存

- 单测输出：`cargo test --lib db:: -- --nocapture` 的终端输出贴入 `TASKS.md` 完成记录。
- 全量回归：`bash scripts/test-all.sh` 输出贴入 `TASKS.md` §完成记录。
- 禁止编造：所有数字必须来自真实运行；未执行的用例保持 `- [ ]`，不得提前打勾。
