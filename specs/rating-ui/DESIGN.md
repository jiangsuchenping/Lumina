# DESIGN · 照片星级设置（P1-10）

> 纯增量能力：复用 `photos.rating` 列，无迁移、无新依赖、不改既有契约。
> 关键取舍：**只做查看器内的评分**，不碰 `list_photos_page` 的 JSON 与 `FilterInput`，
> 把契约风险压到最低；网格角标与按星级筛选另立规范。

---

## 1. 模块划分

| 文件 | 职责 |
|---|---|
| `src-tauri/src/rating.rs`（新增） | `get_rating` / `set_rating` 两个 core + 3 单测 |
| `src-tauri/src/commands.rs` | `photo_rating`（sync）/ `set_photo_rating`（async）薄封装 |
| `src-tauri/src/lib.rs` | `mod rating;` + 2 命令注册 |
| `src/ratingLogic.ts`（新增） | `nextRating` / `starStates` / `ratingLabel` 纯函数 |
| `src/App.vue` | 查看器星级控件、读取与写入、失败回滚 |
| `tests/ratingLogic.test.mjs`（新增） | Q3 的纯逻辑用例 |

后端 core 独立成模块而不是塞进 `commands.rs`：与 `tags.rs` / `dedupe.rs` 一致，
单测可以直接 `use crate::rating::*` 在内存库上跑，不必构造 `State<AppState>`。

---

## 2. 后端

### 2.1 core

```rust
/// 读星级：无行 → Err("照片不存在")；NULL → 0。
pub fn get_rating(conn: &Connection, photo_id: &str) -> Result<i64, String> {
    conn.query_row(
        "SELECT COALESCE(rating, 0) FROM photos WHERE id=?1",
        params![photo_id],
        |r| r.get(0),
    )
    .map_err(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => "照片不存在".to_string(),
        other => other.to_string(),
    })
}

/// 写星级：范围校验 → UPDATE，用 rows_affected 判存在性（少一次查询，也避免 TOCTOU）。
pub fn set_rating(conn: &Connection, photo_id: &str, rating: i64) -> Result<i64, String> {
    if !(0..=5).contains(&rating) {
        return Err("星级只能是 0 到 5".into());
    }
    let n = conn
        .execute("UPDATE photos SET rating=?2 WHERE id=?1", params![photo_id, rating])
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Err("照片不存在".into());
    }
    Ok(rating)
}
```

为什么用 `UPDATE` 的行数判存在性而不是先 `SELECT`：
两次查询之间存在删除窗口（TOCTOU），且多一次往返；`rows_affected == 0` 本身就是「目标不存在」的准确答案。

为什么**不**同时更新 `updated_at`：该列在别处被用作「记录变更时间」，但评分是纯元数据，
不涉及内容/路径变化；写它会让「最近更新」类查询产生噪声。若后续需要审计评分变更，
应加独立的 `rating_updated_at`，而不是复用 `updated_at`。

### 2.2 命令

```rust
#[tauri::command]
pub fn photo_rating(state: State<'_, AppState>, photo_id: String) -> Result<i64, String> {
    let c = state.conn.lock().map_err(|e| e.to_string())?;
    crate::rating::get_rating(&c, &photo_id)
}

#[tauri::command(async)]
pub fn set_photo_rating(
    state: State<'_, AppState>,
    photo_id: String,
    rating: i64,
) -> Result<RatingResult, String> {
    let c = state.conn.lock().map_err(|e| e.to_string())?;
    let rating = crate::rating::set_rating(&c, &photo_id, rating)?;
    crate::log_debug!("set_rating photo_id={} rating={}", photo_id, rating);
    Ok(RatingResult { photo_id, rating })
}
```

`RatingResult` 带 `#[serde(rename_all = "camelCase")]`，前端按 `{ photoId, rating }` 读。
命令是 async 但内部只是短 UPDATE，与 `tags.rs` 的写命令保持一致（避免阻塞主线程）。

### 2.3 单测（内存库）

1. `rating_roundtrip_all_values`：0..=5 逐个写入再读回；每次断言另一张照片的 rating 未变、
   该照片的 `display_name` / `taken_at` 未变（只改一列的证据）。
2. `rating_rejects_out_of_range_and_missing`：`-1` / `6` 返回范围错误且库里仍是旧值；
   不存在的 id 返回「照片不存在」。
3. `rating_feeds_archive_min_rating`：写 3 星 → 构造 `ArchiveRule{min_rating:3}` →
   `archive::resolve` 命中该照片；改成 2 星后不再命中（Q5）。

---

## 3. 前端

### 3.1 纯逻辑 `ratingLogic.ts`

```ts
export const MAX_RATING = 5;

/** 点第 clicked 颗星：与当前相同则清零（toggle），否则设为 clicked。 */
export function nextRating(current: number, clicked: number): number;

/** 5 颗星的状态：'on' | 'off'（on 表示 index < rating）。 */
export function starStates(rating: number): ("on" | "off")[];

/** 无障碍/提示文案：「未评分」/「3 星」。 */
export function ratingLabel(rating: number): string;
```

`nextRating` 必须做输入夹取：`clicked` 超出 1..=5 或非整数时返回 `current` 不变，
避免 UI 误传把库写坏（后端还有一道范围校验，这是第二道）。

### 3.2 查看器控件

放在 `viewer-caption` 的标签 chips 同一行区域（下方独立一行），结构：

```vue
<span class="viewer-rating" :title="ratingLabel(viewerRating)">
  <button v-for="(s, i) in starStates(viewerRating)" :key="i"
          class="star" :class="s" @click.stop="ratePhoto(i + 1)">★</button>
</span>
```

- 打开照片：`watch(viewerPhoto)` → 若缓存无该 id 则 `photo_rating` 拉取；失败按 0 显示（不打扰）。
- 点击：`const old = viewerRating; const next = nextRating(old, i+1); viewerRating = next;`
  然后 `invoke("set_photo_rating", { photoId, rating: next })`；`catch` 时 `viewerRating = old` 并
  `message = "设置星级失败: ..."`。
- 缓存：`Record<photoId, number>`，与 `viewerTags` 同策略；写入成功后更新缓存，不必重拉。

### 3.3 样式

星星用纯字符 `★`，`on` 为 `#f5b301`、`off` 为 `rgba(255,255,255,.35)`（查看器是深色遮罩底）。
`pointer-events: auto`（caption 整体是 `none`），hover 放大 1.1 倍给反馈。

---

## 4. 数据流

```
打开照片 ──► photo_rating ──► viewerRating（缓存）
点击第 N 星 ──► nextRating(current,N) ──► 本地立即更新（乐观）
                       │
                       └──► set_photo_rating ──失败──► 回滚 + 提示
```

---

## 5. 与既有功能的边界

| 功能 | 关系 |
|---|---|
| 归档规则（P2-1） | 读 `p.rating`，评分后规则立刻生效；评分**不触发**归档 |
| XMP 写回（P1-8） | 把 rating 写进 sidecar，仍需用户在面板显式确认 |
| XMP 导入（P1-8） | 会覆盖 rating（后写者生效），属预期行为 |
| 多维筛选（P1-4） | 暂不支持按星级筛（非目标），后续规范扩展 `minRating` |
| 去重（P1-6） | 无交互；隐藏的照片仍可评分，但不影响可见性 |

---

## 6. 性能

单次读/写都是一条主键定位 SQL（`photos.id` 是主键），< 1ms；不触发缩略图、不触发索引重建。
查看器切图时最多一次 IPC，且有缓存，快速翻页不会放大请求量。
