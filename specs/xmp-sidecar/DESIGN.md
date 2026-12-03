# DESIGN · XMP sidecar 写回（P1-8）

> 上游：[`SPEC.md`](./SPEC.md)。通用约定见 [`../CONVENTIONS.md`](../CONVENTIONS.md)。

| 项 | 值 |
|---|---|
| 对应规范 | P1-8 |
| 设计版本 | v2（2026-12-03） |
| 新增文件 | `migrations/0009_xmp_synced_at.sql`、`src-tauri/src/xmp.rs` |
| 修改文件 | `Cargo.toml`、`Cargo.lock`、`db.rs`、`commands.rs`、`lib.rs`、`watcher.rs`、前端设置、`THIRD_PARTY_NOTICES.md` |
| 新增依赖 | `quick-xml = "=0.39.4"`（MIT，MSRV 1.56）；`atomicwrites = "=0.4.4"`（MIT） |

> 版本与许可证已于 2026-12-03 实时核查：quick-xml 0.39.4 为 MIT 且不抬高项目声明 MSRV；atomicwrites 仓库与 crates.io 均标 MIT，支持 POSIX/Windows。实现前仍须按项目依赖核查表留档。

---

## 1. 模块划分

| 文件 | 职责 |
|---|---|
| `xmp.rs` | XML 事件树、路径安全、写/读/状态 core |
| `commands.rs` | 4 命令、confirm/enabled 门槛 |
| `watcher.rs` | 排除 sidecar 与备份 |
| 前端设置 | 开关、写回/导入、确认弹窗 |

## 2. 数据结构

```rust
#[derive(Serialize)] #[serde(rename_all="camelCase")]
pub struct XmpStatus { pub enabled: bool, pub sidecar_count: i64, pub last_synced_at: Option<String> }
#[derive(Serialize)] #[serde(rename_all="camelCase")]
pub struct XmpWriteResult { pub written: i64, pub skipped: i64, pub failed: i64 }
#[derive(Serialize)] #[serde(rename_all="camelCase")]
pub struct XmpImportResult {
    pub tags_imported: i64, pub ratings_imported: i64, pub skipped: i64, pub failed: i64,
}
```

XML 事件树节点枚举：`Start{name,attrs}` / `End` / `Text` / `Comment` / `PI` / `DocType` / `Empty`。保留 lexical QName 与原始属性顺序；不依赖命名空间前缀的固定拼写。

## 3. 关键流程

### 3.1 路径规则

```rust
pub fn sidecar_path_for(original: &Path) -> PathBuf {
    let mut os = original.as_os_str().to_os_string();
    os.push(".xmp");
    PathBuf::from(os)
}
pub fn backup_path_for(sidecar: &Path, utc: &str) -> PathBuf {
    PathBuf::from(format!("{}.bak-{}", sidecar.display(), utc))
}
```

`ensure_within_dir`：

1. canonicalize 原图父目录。
2. sidecar 父目录必须相同。
3. 若 sidecar 已存在，canonicalize 后仍须位于该目录；否则拒绝。
4. 备份路径同目录、固定后缀，不允许用户输入路径。

### 3.2 XML 合并

1. `quick_xml::Reader` 读事件，构建保留未知节点的树。
2. 定位首个 `rdf:Description`（按本地名 `Description` + RDF namespace），找不到则在 RDF 下新增。
3. `dc:subject`：保留 Bag 结构，清空其 `rdf:li` 后写 manual 标签；若不存在则新增。
4. `xmp:Rating`：库中 rating>0 时写 1..5；否则删除本模块管理的 Rating 节点。
5. 其他节点/属性/注释/PI 不变。
6. `Writer` 输出；禁止用字符串 replace 修改 XML。

### 3.3 原子写入与备份

```text
serialize xml
if sidecar exists and non-empty:
  backup = sidecar.bak-<UTC>
  if backup exists -> failed（不覆盖）
  copy sidecar→backup; sync_all; verify SHA256
AtomicFile::new(sidecar, AllowOverwrite).write(|f| {
  f.write_all(xml.as_bytes())?;
  f.sync_all()
})
```

`AtomicFile` 负责同目录临时文件与发布；任何同步/替换失败都不得先截断目标。备份是额外恢复点，不自动删除。

### 3.4 导入

解析 sidecar → manual 标签去重 → 调 P1-2 `create_tag_core` / `tag_photos_core` → rating 1..5 才写；非法 rating 记 failed。重复导入 changed=0。

### 3.5 watcher

`normalize` 前过滤：扩展名 `.xmp` 或以 `.xmp.bak-` 开头且含 `.xmp.bak-` 的文件一律忽略；大小写不敏感。

**线程与锁**：4 命令 async。文件 IO 不持有 `state.conn` 锁；DB 读取、文件写入、DB 更新时间三段分开。

## 4. 迁移

```sql
ALTER TABLE photos ADD COLUMN xmp_synced_at TEXT;
```

Rust 守卫 + 0009 事务，`SCHEMA_VERSION=9`。

## 5. 性能预算

| 操作 | 目标 |
|---|---|
| 单张写回 | <10ms |
| XML 解析 | <2ms |
| 266 张 | <3s |

## 6. 失败模式与处置

| 现象 | 处置 |
|---|---|
| XML 非法 | failed，不覆盖 |
| 备份冲突 | failed，不覆盖任何文件 |
| 原子替换失败 | 原 sidecar 保持完整，备份可恢复 |
| 符号链接越界 | failed |
| watcher 循环 | 扩展名过滤 |
| 原图变化 | 仅旁路文件，SHA256 测试 |

## 7. 实现顺序建议

1. 依赖核查/NOTICE + 0009。
2. XML 事件树与 N4/N5。
3. 原子写入/备份与 N7/N8。
4. 命令/导入/watcher/UI。
5. N1–N9 与全量回归。
