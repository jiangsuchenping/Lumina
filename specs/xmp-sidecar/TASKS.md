# TASKS · XMP sidecar 写回（P1-8）

> 上游：[`SPEC.md`](./SPEC.md) · [`DESIGN.md`](./DESIGN.md) · [`CONTRACT.md`](./CONTRACT.md)

| 项 | 值 |
|---|---|
| 对应规范 | P1-8 |
| 当前进度 | **17 / 17** |
| 迁移编号占用 | **0009**（独占） |
| 依赖 | P1-1/P1-2；新增 quick-xml/atomicwrites |
| 最后更新 | 2026-12-04 |

---

## 阶段 0 · 前置

- [x] **T0.1** 按依赖核查表确认 quick-xml 0.39.4、atomicwrites 0.4.4 许可证/MSRV/锁文件，更新 `THIRD_PARTY_NOTICES.md` — `Cargo.toml`、`THIRD_PARTY_NOTICES.md` — 验证：`Cargo.toml` 锁定 `quick-xml = "=0.39.4"`、`atomicwrites = "=0.4.4"`（均 MIT），`THIRD_PARTY_NOTICES.md` P1-8 节已登记；`cargo check --lib` exit 0 证明依赖可解析
- [x] **T0.2** 复核 settings 读写 helper 与 watcher 扩展名过滤点 — `src-tauri/src/commands.rs`、`watcher.rs` — 验证：`commands.rs::read_setting_bool` L67 / `write_setting_bool` L76（UPSERT）；`watcher.rs::drop_sidecar_paths` L77、worker normalize 前 L674 调用
- [x] **T0.3** 确认 P1-1/P1-2 标签 core 可用 — `src-tauri/src/tags.rs` — 验证：`cargo test --lib tags::` → **8 passed; 0 failed**

## 阶段 1 · 迁移与 XML

- [x] **T1.1** 0009 SQL + db.rs 事务/守卫/`SCHEMA_VERSION=9` — `migrations/0009_xmp_synced_at.sql`、`src-tauri/src/db.rs` — 验收 N1 — 验证：`cargo test --lib migration` → **12 passed; 0 failed**（含 `migration_0009_upgrade_from_v8_keeps_data`）
- [x] **T1.2** `xmp.rs` XML 事件树、路径规则、转义 — `src-tauri/src/xmp.rs` — 验收 N4 — 验证：`cargo check --lib` → **exit 0，0 error 0 warning**
- [x] **T1.3** N4 往返/特殊字符/命名规则单测 — `src-tauri/src/xmp.rs` — 依赖 T1.2 — 验证：`cargo test --lib xmp_` → `xmp_roundtrip_and_escape ... ok`
- [x] **T1.4** N5 未知节点保留单测（元素/属性/注释/PI/前缀） — `src-tauri/src/xmp.rs` — 依赖 T1.2 — 验证：`cargo test --lib xmp_` → `xmp_write_preserves_unknown_nodes ... ok`

## 阶段 2 · 文件安全与 core

- [x] **T2.1** 实现备份 + AtomicFile 写入 + canonical 路径校验 — `src-tauri/src/xmp.rs` — 验收 N7/N8 — 验证：`cargo check --lib` → **exit 0，0 error 0 warning**
- [x] **T2.2** N7 故障注入：替换失败不截断原 sidecar，备份存在 — `src-tauri/src/xmp.rs` — 依赖 T2.1 — 验证：`xmp_atomic_write_and_backup ... ok`（证据见下方完成记录 N7a/N7b）
- [x] **T2.3** N8 原图 SHA256 + watcher 排除 `.xmp`/`.xmp.bak-*` — `src-tauri/src/xmp.rs`、`watcher.rs` — 依赖 T2.1 — 验证：`xmp_never_changes_original ... ok`（SHA256 前后一致）+ `sidecar_paths_filtered_before_normalize ... ok`、`cargo test --lib watcher` → **28 passed**
- [x] **T2.4** 实现 `write_core` / `status_core` — `src-tauri/src/xmp.rs` — 依赖 T1.2/T2.1 — 验收 N1/N3 — 验证：`cargo check --lib` exit 0；`xmp_write_requires_enabled ... ok`
- [x] **T2.5** 实现 `import_core`，复用 P1-2 tag core — `src-tauri/src/xmp.rs` — 依赖 T0.3/T1.3 — 验收 N6 — 验证：`xmp_import_restores_tags_and_ratings ... ok`（2 标签+星级恢复、重复导入幂等 0）

## 阶段 3 · 命令与前端

- [x] **T3.1** `commands.rs` 4 命令 + confirm/enabled 门槛 + 注册 — `src-tauri/src/commands.rs`、`lib.rs` — 依赖 T2.5 — 验收 N1/N2/N3 — 验证：`commands.rs` L3004 `xmp_set_enabled` / L3018 `xmp_status` / L3026 `xmp_write` / L3047 `xmp_import`，`lib.rs` 注册 4 命令；`cargo check --lib` exit 0
- [x] **T3.2** N1/N2/N3 单测：默认关、开启确认、写/导入确认 — `src-tauri/src/commands.rs`/`xmp.rs` — 依赖 T3.1 — 验证：`cargo test --lib xmp_` → `xmp_write_requires_enabled` / `xmp_enable_requires_confirm` / `xmp_commands_require_confirm` 三项 **ok**
- [x] **T3.3** 前端开关/写回/导入 + ConfirmDialog 文案（新增 sidecar 与备份） — `src/components/XmpPanel.vue`（新增）、`src/App.vue` — 依赖 T3.1 — 验证：`npm run build` → **vue-tsc 0 类型错误 + vite ✓ 58 modules**；XmpPanel 写回确认 lines 含「本操作新增 sidecar 与备份文件到原图旁边」

## 阶段 4 · 契约与回归

- [x] **T4.1** 前端 interface + contract/hardening — `src/components/XmpPanel.vue`、`tests/contract.test.mjs`、`src-tauri/tests/hardening.rs` — 验收 N9 — 验证：`cargo test --test hardening` → **15 passed**（含 `contract_snapshot_xmp_types`）；`node --experimental-strip-types tests/contract.test.mjs` → **2/2 pass**（新增 3 对 PAIRS）
- [x] **T4.2** 全量回归 + 规范校验 — 仓库根 — 依赖 T4.1 — 验证：`bash scripts/test-all.sh` → **通过 14 组，失败 0 组**；`node scripts/check-specs.mjs` → **14 目录 0 错误 0 警告**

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

> 全部任务完成。以下输出均来自真实运行，禁止编造。

**自动化验收（N1–N9）**

- `cargo test --lib xmp_ -- --nocapture` → **8 passed; 0 failed**（另 `serde_keys_match_contract`，xmp 合计 9 项全过）
- `cargo test --lib watcher` → **28 passed; 0 failed**（含 `sidecar_paths_filtered_before_normalize`）
- `cargo test --test hardening` → **15 passed; 0 failed**（含 `contract_snapshot_xmp_types`）
- `node --experimental-strip-types tests/contract.test.mjs` → **2/2 pass**（新增 XmpStatus / XmpWriteResult / XmpImportResult 3 对 PAIRS）
- `npm run build`（vue-tsc + vite）→ **0 类型错误，✓ 58 modules**
- `cargo test --lib tags::` → **8 passed**；`cargo test --lib migration` → **12 passed**（含 `migration_0009_upgrade_from_v8_keeps_data`）
- `bash scripts/test-all.sh` → **通过 14 组，失败 0 组**
- `node scripts/check-specs.mjs` → **14 目录 0 错误 0 警告**

**证据（TESTPLAN §6）**

- N8 原图 SHA256（`xmp_never_changes_original`）：写回前 `4d44c07cf62f61efdc4fe0ea126031bc958585f934e0ef8c1c7d2baca829aeae` = 写回后同值，一致=true
- N7a 备份（`xmp_atomic_write_and_backup`）：`a.png.xmp.bak-20261204T041004.826945Z`，sha256=`1e3afacf50a9e861c362c90871260f2ee8ee5b0f5917eda37a01937a577cf68a`，恰好 1 个
- N7b 故障注入输出：`[ERROR] [lumina_lib::xmp:924] [xmp] 写回失败 01M8ZKXE48K3GPH1R6WB68FX6W: 故障注入：替换前失败` → `written=0 failed=1 原 sidecar 字节不变=true 备份数=2`

**实现决策（与规范字面对齐说明）**

- photoIds 省略 = 处理全部可见照片（不设上限）；显式列表才校验 1..2000，超限 Err「单次最多处理 2000 张照片」（CONTRACT §1）
- `sidecarCount` = `photos.xmp_synced_at` 非空计数（与 lastSyncedAt 配对；删磁盘 sidecar 不回退，重建索引归零）
- 重复导入幂等：已是 manual 的关联直接跳过——`MANUAL_UPSERT` 的 `DO UPDATE` 会把重复行也计成 changed=1
- 前端按 T3.3 允许范围新建 `src/components/XmpPanel.vue`，`App.vue` 加侧栏入口与挂载，photoIds 一律省略

**留用户真机（TESTPLAN §4）**：GUI 走查「默认关 → 开启（取消/确认）→ 写回 → 检查 sidecar/备份 → 重建索引 → 导入」，未执行前不编造截图。
