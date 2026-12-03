# CONTRACT · 标签数据模型与迁移（P1-1）

> 前后端接口契约。**实现前冻结**，任何改动需双方确认并升版本号。
> 命名/错误/事件规则见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §2–§4。

| 项 | 值 |
|---|---|
| 对应规范 | P1-1 |
| 契约版本 | v1 |
| 冻结日期 | 2026-12-03 |
| 设计依据 | [`DESIGN.md`](./DESIGN.md) §2–§3 |

---

## 1. 命令清单

| 命令 | 线程 | 入参 | 返回 | 幂等 |
|---|---|---|---|---|
| （无） | — | — | — | — |

本模块**不暴露任何 Tauri 命令**，只改数据库 schema。前端无感知。

## 2. 类型定义

本模块无 Rust/TS 对外类型。仅落库的概念模型（供后续规范引用，非本契约的一部分）：

```rust
// 只在 DB 层存在，P1-2 才 serde 化并暴露
// Tag { id: ULID, name: String, kind: manual|auto, color: Option<String>, created_at: RFC3339 }
// PhotoTag { photo_id: String, tag_id: String, source: manual|auto, created_at: RFC3339 }
// photos.color_bucket: Option<String>  -- P1-3 回填，本模块只留空列
```

## 3. 错误返回

无命令，故无 `Err(String)` 对外。迁移失败走现有 `startup.rs` 的 `StartupError::Database`，文案沿用，不新增：

| 场景 | 对外表现 | 前端处理 |
|---|---|---|
| 迁移 0006 执行失败 | 启动页显示「索引库迁移失败」，保留原库不覆盖 | 现有启动错误页，提示可重建索引 |

## 4. 事件

| 事件名 | payload | 触发时机 | 节流 |
|---|---|---|---|
| （无） | — | — | — |

迁移在启动阶段同步完成，不发事件。

## 5. 兼容性

- **向后兼容**：v5 库执行 0006 后原数据全部保留；v6 库重复执行不报错。
- **向前兼容**：无。降级到旧版本 exe 打开 v6 库，旧 exe 忽略 `user_version=6` 仍可读写已有表（多出的表/列不影响旧查询）。
- **破坏性变更**：无命令签名变化，无字段删除。
- **灰度开关**：不需要（纯 schema 增量）。
- **契约冻结说明**：后续 P1-2/P1-3/P1-4 若要改 `tags / photo_tags / color_bucket` 的列定义，须升本契约到 v2 并同步修改 SPEC §5.1 与 DESIGN §2，三处一致才算完成。
