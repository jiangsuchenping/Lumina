# DESIGN · XMP sidecar 写回（P1-8）

> 上游：[`SPEC.md`](./SPEC.md)（P1-8）。本文件只写「怎么实现」，验收标准在 SPEC。
> 通用约定见 [`../CONVENTIONS.md`](../CONVENTIONS.md)，不重复。

| 项 | 值 |
|---|---|
| 对应规范 | P1-8 |
| 设计版本 | v1（2026-12-03） |
| 新增文件 | `migrations/0009_xmp_synced_at.sql`、`src-tauri/src/xmp.rs` |
| 修改文件 | `db.rs`、`commands.rs`、`lib.rs`、`watcher.rs`（排除 .xmp）、前端开关 UI |
| 新增依赖 | 无（手写最小 XMP XML） |

---

## 1. 模块划分

| 文件 | 职责 | 可见性 |
|---|---|---|
| `migrations/0009_xmp_synced_at.sql` | 加列语句（守卫在 db.rs） | 文件级 |
| `xmp.rs::build_xmp` | 纯函数：标签+星级 → XMP XML 字符串 | `pub fn` |
| `xmp.rs::parse_xmp` | 纯函数：XMP XML → 标签+星级 | `pub fn` |
| `xmp.rs::sidecar_path_for` | 纯函数：原图路径 → sidecar 路径 | `pub fn` |
| `xmp.rs::write_core` / `import_core` / `status_core` | DB + 文件编排 | `pub(crate) fn` |
| `commands.rs` | 4 命令封装（confirm 门槛 + 开关检查） | `pub` |
| `watcher.rs` | 排除 `*.xmp` 文件（扩展 thumb_dir 排除） | 已有函数内改 |

## 2. 数据结构

XMP sidecar 命名规则（DESIGN 定稿，**实现后不可改**）：与原图同目录、同名、后缀 `.xmp`（例：`IMG_001.jpg` → `IMG_001.jpg.xmp`）。理由：完整保留原文件名，避免 `IMG_001.jpg` 与 `IMG_001.png` 撞名。

```xml
<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:dc="http://purl.org/dc/elements/1.1/"
    xmlns:xmp="http://ns.adobe.com/xap/1.0/">
   <dc:subject><rdf:Bag><rdf:li>海边</rdf:li><rdf:li>收藏</rdf:li></rdf:Bag></dc:subject>
   <xmp:Rating>4</xmp:Rating>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>
```

```rust
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XmpStatus {
    pub enabled: bool,             // 来自 settings
    pub sidecar_count: i64,        // 已有 sidecar 的照片数
    pub last_synced_at: Option<String>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XmpWriteResult { pub written: i64, pub skipped: i64, pub failed: i64 }

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XmpImportResult {
    pub tags_imported: i64, pub ratings_imported: i64,
    pub skipped: i64, pub failed: i64,
}
```

## 3. 关键流程

### 3.1 开关（`xmp_set_enabled`）

```
命令层:
  if confirm != true -> Err("更改 XMP 设置需二次确认")   // 不碰 DB
  settings.set("xmp_enabled", enabled ? "1" : "0")
  return { enabled }
```

### 3.2 写回（`xmp_write`）

```
命令层:
  if confirm != true -> Err("写回 XMP 需二次确认")
  if !settings.get("xmp_enabled") -> Err("XMP 写回未开启")
core:
  for photo in target_photos:
    path = sidecar_path_for(original_path)   // 原图同目录 + 原名 + .xmp
    1. 解析符号链接：canonicalize 原图所在目录，确认 sidecar 目标仍在该目录内
    2. 若 sidecar 已存在:
       existing = parse_xmp(read_to_string(path))
       合并: 保留已有未知字段，dc:subject 取并集，xmp:Rating 用库里的（若库有）
       合并失败(格式异常) -> failed，不覆盖
    3. tags = photo_tags where source='manual' 的 tag.name 列表
    4. xml = build_xmp(tags, rating)
    5. std::fs::write(path, xml)   // 只写 sidecar，绝不写原图
    6. UPDATE photos SET xmp_synced_at=now WHERE id=?
  return { written, skipped, failed }
```

### 3.3 导入（`xmp_import`）

```
命令层: confirm 校验 + 开关校验（导入也算隐私功能，需显式开启）
core:
  for photo:
    path = sidecar_path_for(...)
    if !exists -> skipped
    (tags, rating) = parse_xmp(read)  // 失败 -> failed
    调 P1-2 的 tag core 补齐标签（manual 来源），写星级到对应字段
    tags_imported += ..., ratings_imported += ...
```

### 3.4 watcher 排除

`watcher.rs` 的排除逻辑（现有 `thumb_dir` 防自触发）追加一条：sidecar 路径以 `.xmp` 结尾（大小写不敏感）时忽略，避免写回触发 `Upsert` 造成循环。这与 P0-6 的 `normalize` 事件归一化一致。

**线程与锁**：4 命令标 `#[tauri::command(async)]`（涉及文件 IO）；core 写文件时不持有 `state.conn` 锁——先读数据、释放锁、写文件、再短暂加锁更新 `xmp_synced_at`。这符合 CONVENTIONS §6「长任务不整段持有主连接锁」。

## 4. 核心算法 / 伪代码

```rust
pub fn sidecar_path_for(original: &Path) -> PathBuf {
    // 同目录 + 完整文件名 + ".xmp"
    let mut os = original.as_os_str().to_os_string();
    os.push(".xmp");
    PathBuf::from(os)
}

fn ensure_within_dir(original: &Path, sidecar: &Path) -> Result<(), String> {
    let dir = original.parent().ok_or("无法确定原图目录")?;
    let dir_canon = dir.canonicalize().map_err(|e| e.to_string())?;
    // sidecar 的父目录 canonicalize 后必须 == dir_canon
    let sc_parent = sidecar.parent().unwrap_or(dir).canonicalize().map_err(|e| e.to_string())?;
    if sc_parent != dir_canon { return Err("sidecar 路径越出原图目录".into()); }
    Ok(())
}
```

⚠️ XML 转义：标签名含 `< & > " '` 必须转义（`&lt; &amp; &gt; &quot; &apos;`），`build_xmp` 里用 `escape_xml`，`parse_xmp` 里反向解码。N4 单测注入特殊字符验证。

## 5. 完整 SQL

```sql
-- 迁移加列（db.rs 守卫内）
ALTER TABLE photos ADD COLUMN xmp_synced_at TEXT;

-- 写回取标签（只取人工标签）
SELECT t.name FROM tags t JOIN photo_tags pt ON pt.tag_id=t.id
WHERE pt.photo_id=?1 AND pt.source='manual' ORDER BY t.name;

-- 目标照片（全部或指定 id）
SELECT p.id, f.path FROM photos p JOIN files f ON f.photo_id=p.id
WHERE f.is_missing=0 [AND p.id IN (...)];

-- 更新同步时间
UPDATE photos SET xmp_synced_at=?1 WHERE id=?2;

-- status 聚合
SELECT COUNT(*) FROM photos WHERE xmp_synced_at IS NOT NULL;
```

## 6. 性能预算

| 操作 | 目标 | 测量方式 |
|---|---|---|
| 单张写回（含 XML 生成） | < 5ms | 单测 `Instant` |
| 266 张批量写回 | < 2s | 临时库实测 |
| XML 解析（导入） | < 2ms/张 | 单测 |

## 7. 失败模式与处置

| 现象 | 检测点 | 处置 | 用户可见 |
|---|---|---|---|
| 开关关闭 | 命令层 | Err「XMP 写回未开启」 | 是（引导开启） |
| 未确认 | 命令层 | Err，不产生文件 | 是 |
| 原图目录只读 | `fs::write` Err | 记 failed，继续 | 是（失败数） |
| 已有 sidecar 格式异常 | `parse_xmp` Err | 不覆盖，记 failed | 是 |
| 符号链接越界 | `ensure_within_dir` | Err，记 failed | 是 |
| 标签含特殊字符 | `escape_xml` | 正确转义 | 否 |

## 8. 实现顺序建议

1. 迁移 0009 + db.rs 守卫（schema 先落地）。
2. `xmp.rs` 纯函数 `build_xmp` / `parse_xmp` / `sidecar_path_for` + N4 单测（特殊字符、往返一致）。
3. `write_core` + N1/N3/N5 单测（confirm、开关、合并）。
4. `import_core` + N6 单测。
5. `commands.rs` 4 命令 + 注册 + watcher 排除。
6. 前端开关 + 确认弹窗 + N7 契约 + 全量回归。

为什么先纯函数：XML 生成/解析是本模块唯一有格式风险的部分，且 sidecar 一旦写出就要能读回（命名与格式不可朝令夕改），先用 N4 往返单测钉死格式再接文件 IO。
