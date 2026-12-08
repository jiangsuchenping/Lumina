# CONTRACT · 索引报告 10 万条量级自动化（P1-20）

## 1. 不变量

本模块**不新增、不修改**任何跨语言契约：

- 不新增 Tauri 命令，`generate_handler!` 不变；
- 不改 `IndexReport` / `EmbeddingGroup` / `ThumbStats` 等 TS/Rust 类型；
- 不改 `tests/contract.test.mjs` 的 `PAIRS`；
- 不改 schema。

## 2. 内部调用契约（仅 e2e 使用）

| 符号 | 来源 | 用途 |
|---|---|---|
| `lumina_lib::index_report::build_index_report(conn, data_dir)` | P0-5 既有 pub 函数 | 被测对象 |
| `lumina_lib::model_registry::CLIP_MODEL_VERSION` | 既有常量 | 造数时写正确的 model_version，使报告归入 active 组 |
| `lumina_lib::db::{open_database, run_migrations}` | 既有 | 建内存库 |

## 3. `IndexReport` 断言字段

- `photos`：应为 100000
- `embeddings`：按 model_version 分组的数组，当前版本组的 `count` 应为 100000、`active=true`

字段含义来自 P0-5 `CONTRACT.md`，本模块只读取断言，不改语义。
