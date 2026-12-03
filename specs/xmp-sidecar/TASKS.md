# TASKS · XMP sidecar 写回（P1-8）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)

| 项 | 值 |
|---|---|
| 对应规范 | P1-8 |
| 当前进度 | **0 / 17** |
| 迁移编号占用 | **0009**（独占） |
| 依赖 | P1-1/P1-2；新增 quick-xml/atomicwrites |
| 最后更新 | 2026-12-03 |

---

## 阶段 0 · 前置

- [ ] **T0.1** 按依赖核查表确认 quick-xml 0.39.4、atomicwrites 0.4.4 许可证/MSRV/锁文件，更新 `THIRD_PARTY_NOTICES.md` — `Cargo.toml`、`THIRD_PARTY_NOTICES.md` — 验证：核查记录完整
- [ ] **T0.2** 复核 settings 读写 helper 与 watcher 扩展名过滤点 — `src-tauri/src/commands.rs`、`watcher.rs` — 验证：贴出函数/行号
- [ ] **T0.3** 确认 P1-1/P1-2 标签 core 可用 — `src-tauri/src/tags.rs` — 验证：标签单测通过

## 阶段 1 · 迁移与 XML

- [ ] **T1.1** 0009 SQL + db.rs 事务/守卫/`SCHEMA_VERSION=9` — `migrations/0009_xmp_synced_at.sql`、`src-tauri/src/db.rs` — 验收 N1 — 验证：迁移测试通过
- [ ] **T1.2** `xmp.rs` XML 事件树、路径规则、转义 — `src-tauri/src/xmp.rs` — 验收 N4 — 验证：`cargo check --lib`
- [ ] **T1.3** N4 往返/特殊字符/命名规则单测 — `src-tauri/src/xmp.rs` — 依赖 T1.2 — 验证：`xmp_roundtrip_and_escape`
- [ ] **T1.4** N5 未知节点保留单测（元素/属性/注释/PI/前缀） — `src-tauri/src/xmp.rs` — 依赖 T1.2 — 验证：`xmp_write_preserves_unknown_nodes`

## 阶段 2 · 文件安全与 core

- [ ] **T2.1** 实现备份 + AtomicFile 写入 + canonical 路径校验 — `src-tauri/src/xmp.rs` — 验收 N7/N8 — 验证：`cargo check --lib`
- [ ] **T2.2** N7 故障注入：替换失败不截断原 sidecar，备份存在 — `src-tauri/src/xmp.rs` — 依赖 T2.1 — 验证：`xmp_atomic_write_and_backup`
- [ ] **T2.3** N8 原图 SHA256 + watcher 排除 `.xmp`/`.xmp.bak-*` — `src-tauri/src/xmp.rs`、`watcher.rs` — 依赖 T2.1 — 验证：原图不变、watcher 单测通过
- [ ] **T2.4** 实现 `write_core` / `status_core` — `src-tauri/src/xmp.rs` — 依赖 T2.1 — 验收 N1/N3 — 验证：`cargo check --lib`
- [ ] **T2.5** 实现 `import_core`，复用 P1-2 tag core — `src-tauri/src/xmp.rs` — 依赖 T0.3/T1.3 — 验收 N6 — 验证：`xmp_import_restores_tags_and_ratings`

## 阶段 3 · 命令与前端

- [ ] **T3.1** `commands.rs` 4 命令 + confirm/enabled 门槛 + 注册 — `src-tauri/src/commands.rs`、`lib.rs` — 依赖 T2.5 — 验收 N1/N2/N3 — 验证：confirm=false 零副作用
- [ ] **T3.2** N1/N2/N3 单测：默认关、开启确认、写/导入确认 — `src-tauri/src/commands.rs`/`xmp.rs` — 依赖 T3.1 — 验证：`xmp_commands_require_confirm`
- [ ] **T3.3** 前端开关/写回/导入 + ConfirmDialog 文案（新增 sidecar 与备份） — `src/App.vue` 或设置组件 — 依赖 T3.1 — 验证：`npm run build`

## 阶段 4 · 契约与回归

- [ ] **T4.1** 前端 interface + contract/hardening — `src/`、`tests/contract.test.mjs`、`src-tauri/tests/hardening.rs` — 验收 N9 — 验证：契约测试通过
- [ ] **T4.2** 全量回归 + 规范校验 — 仓库根 — 依赖 T4.1 — 验证：`bash scripts/test-all.sh`、`node scripts/check-specs.mjs`

## 验收映射

| 验收编号 | 对应任务 | 证据位置 |
|---|---|---|
| N1 | T1.1/T2.4/T3.2 | 默认关闭 |
| N2 | T3.1/T3.2 | 开启确认 |
| N3 | T3.1/T3.2 | 写/导入确认 |
| N4 | T1.2/T1.3 | 往返/转义 |
| N5 | T1.4 | 未知字段 |
| N6 | T2.5 | 导入 |
| N7 | T2.1/T2.2 | 原子/备份 |
| N8 | T2.3 | 原图/watcher |
| N9 | T4.1 | 契约 |

## 完成记录

> 全部任务未开始。实现时贴真实输出，禁止编造。

（待填）
