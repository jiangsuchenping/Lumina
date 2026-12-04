//! 规则归档与可撤销移动（P2-1，ADR-006 落地载体）。
//!
//! 红线（SPEC §6）：
//! - 移动文件必须 `confirm=true`；撤销、删规则同样二次确认，门槛在 core（命令层薄封装）。
//! - 同名冲突只跳过：**绝不覆盖目标、绝不改名**。
//! - 原图字节永不改变：跨盘 copy 必须 SHA256 双向校验通过才删源。
//! - 只更新 `files.path`（不重索引）；`archive_action_targets` 逐文件落库，中途崩溃可恢复。
//!
//! 错误文案按 CONTRACT §3 冻结，不得改写。
//! 锁模型（DESIGN §4）：execute/undo 是分钟级文件 IO + 逐条短事务，由命令层用
//! **独立连接**调用（同 `open_scan_conn` 模式），不整段占用主连接 Mutex。

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::dedupe::photo_visible_where;

/// 单次 resolve 上限（CONTRACT §3 冻结文案）。
pub const MAX_BATCH: usize = 5000;

// ---------------------------------------------------------------------------
// 契约类型（CONTRACT §2，camelCase，键名由 contract.test.mjs 钉死）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveRule {
    pub id: String,
    pub name: String,
    pub taken_from: Option<String>,
    pub taken_to: Option<String>,
    pub min_rating: i64,
    pub tag_ids: Vec<String>,
    pub target_root: String,
    pub by_month: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchivePreviewItem {
    pub file_id: String,
    pub photo_id: String,
    pub file_name: String,
    pub src_path: String,
    pub dst_path: String,
    pub taken_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchivePreview {
    pub items: Vec<ArchivePreviewItem>,
    pub total: i64,
    pub target_root: String,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveExecResult {
    pub moved: i64,
    pub skipped: i64,
    pub failed: i64,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveUndoResult {
    pub restored: i64,
    pub skipped: i64,
    pub failed: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveAction {
    pub id: String,
    pub rule_id: Option<String>,
    pub rule_name: String,
    pub created_at: String,
    pub undone_at: Option<String>,
    pub moved: i64,
    pub skipped: i64,
    pub failed: i64,
}

// ---------------------------------------------------------------------------
// 内部类型
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(crate) struct Target {
    file_id: String,
    photo_id: String,
    src_path: PathBuf,
    dst_path: PathBuf,
    file_name: String,
    taken_at: Option<String>,
}

/// 已确认的执行计划：action 行在 prepare 时落库（空 action 兜底，部分执行也可查）。
#[derive(Debug)]
pub(crate) struct Plan {
    action_id: String,
    targets: Vec<Target>,
}

/// 测试注入位（O6/O8，同 P1-8 `fail_before_replace` 手法）。
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct MoveOpts {
    /// 强制走 copy 分支（模拟 rename 跨盘失败）。
    force_copy: bool,
    /// copy 后篡改 dst 制造校验不一致（模拟磁盘故障）。
    tamper_verify: bool,
    /// 第 N 个（0 起）文件移动失败。
    fail_at: Option<usize>,
}

enum ItemOutcome {
    Moved,
    Skipped,
    Failed,
}

// ---------------------------------------------------------------------------
// 规则 CRUD（O1）
// ---------------------------------------------------------------------------

fn clean_opt(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// trim / 去空 / 去重保序（tag_ids 上限在 validate 里卡）。
fn normalize_rule(rule: &mut ArchiveRule) {
    rule.name = rule.name.trim().to_string();
    rule.taken_from = clean_opt(rule.taken_from.clone());
    rule.taken_to = clean_opt(rule.taken_to.clone());
    rule.target_root = rule.target_root.trim().to_string();
    let mut seen: HashSet<String> = HashSet::new();
    rule.tag_ids.retain(|t| {
        let t = t.trim();
        !t.is_empty() && seen.insert(t.to_string())
    });
}

/// O1 校验：任一失败零写入；文案冻结（CONTRACT §3）。
fn validate_rule(rule: &ArchiveRule) -> Result<(), String> {
    if rule.name.trim().is_empty() {
        return Err("规则名称不能为空".into());
    }
    if !(0..=5).contains(&rule.min_rating) {
        return Err("星级取值范围为 0-5".into());
    }
    for s in [&rule.taken_from, &rule.taken_to].into_iter().flatten() {
        if !crate::filter::validate_date(s) {
            return Err("归档日期范围无效".into());
        }
    }
    if let (Some(f), Some(t)) = (&rule.taken_from, &rule.taken_to) {
        if f > t {
            return Err("归档日期范围无效".into());
        }
    }
    if rule.tag_ids.len() > 500 {
        return Err("标签最多 500 个".into());
    }
    if !Path::new(&rule.target_root).is_dir() {
        return Err("归档目标目录无效".into());
    }
    Ok(())
}

fn row_to_rule(r: &rusqlite::Row<'_>) -> rusqlite::Result<ArchiveRule> {
    let tag_ids_json: String = r.get(5)?;
    Ok(ArchiveRule {
        id: r.get(0)?,
        name: r.get(1)?,
        taken_from: r.get(2)?,
        taken_to: r.get(3)?,
        min_rating: r.get(4)?,
        // 宽容解析：坏数据当空标签集，不让单行脏数据卡死整个列表。
        tag_ids: serde_json::from_str(&tag_ids_json).unwrap_or_default(),
        target_root: r.get(6)?,
        by_month: r.get::<_, i64>(7)? != 0,
        created_at: r.get(8)?,
        updated_at: r.get(9)?,
    })
}

const RULE_COLS: &str =
    "id, name, taken_from, taken_to, min_rating, tag_ids, target_root, by_month, created_at, updated_at";

pub fn list_rules(conn: &Connection) -> Result<Vec<ArchiveRule>, String> {
    let sql = format!("SELECT {} FROM archive_rules ORDER BY created_at DESC", RULE_COLS);
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], row_to_rule)
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

fn load_rule(conn: &Connection, id: &str) -> Result<ArchiveRule, String> {
    let sql = format!("SELECT {} FROM archive_rules WHERE id = ?1", RULE_COLS);
    conn.query_row(&sql, [id], row_to_rule)
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "归档规则不存在".to_string())
}

/// id 为空 = 新建（生成 ULID 回填）；否则按 id 覆盖更新（不存在 → Err）。
pub fn save_rule(conn: &Connection, mut rule: ArchiveRule) -> Result<ArchiveRule, String> {
    normalize_rule(&mut rule);
    validate_rule(&rule)?;
    let now = chrono::Utc::now().to_rfc3339();
    if rule.id.trim().is_empty() {
        rule.id = ulid::Ulid::new().to_string();
        rule.created_at = now.clone();
        rule.updated_at = now;
        conn.execute(
            "INSERT INTO archive_rules (id, name, taken_from, taken_to, min_rating, tag_ids,
                                        target_root, by_month, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                rule.id,
                rule.name,
                rule.taken_from,
                rule.taken_to,
                rule.min_rating,
                serde_json::to_string(&rule.tag_ids).unwrap_or_else(|_| "[]".into()),
                rule.target_root,
                rule.by_month as i64,
                rule.created_at,
                rule.updated_at,
            ],
        )
        .map_err(|e| format!("保存归档规则失败: {}", e))?;
    } else {
        let n = conn
            .execute(
                "UPDATE archive_rules SET name = ?2, taken_from = ?3, taken_to = ?4,
                         min_rating = ?5, tag_ids = ?6, target_root = ?7, by_month = ?8,
                         updated_at = ?9
                 WHERE id = ?1",
                params![
                    rule.id,
                    rule.name,
                    rule.taken_from,
                    rule.taken_to,
                    rule.min_rating,
                    serde_json::to_string(&rule.tag_ids).unwrap_or_else(|_| "[]".into()),
                    rule.target_root,
                    rule.by_month as i64,
                    now,
                ],
            )
            .map_err(|e| format!("更新归档规则失败: {}", e))?;
        if n == 0 {
            return Err("归档规则不存在".into());
        }
        rule.updated_at = now;
    }
    Ok(rule)
}

/// 删规则（confirm 硬门槛）；历史 action 保留（rule_name 已冗余快照）。
pub fn delete_rule_checked(conn: &Connection, id: &str, confirm: bool) -> Result<(), String> {
    if !confirm {
        return Err("删除归档规则需二次确认".into());
    }
    let n = conn
        .execute("DELETE FROM archive_rules WHERE id = ?1", [id])
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Err("归档规则不存在".into());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 目标路径与 resolve（O2/O3；preview 与 execute 共用，唯一匹配源）
// ---------------------------------------------------------------------------

/// `dst = root / [YYYY-MM | undated] / 文件名`。
/// taken_at 无效（空/非 YYYY-MM-DD 起始）→ `undated/`，不丢弃不阻塞（O3）。
pub(crate) fn target_path_for(
    root: &Path,
    taken_at: Option<&str>,
    name: &str,
    by_month: bool,
) -> PathBuf {
    let mut p = root.to_path_buf();
    if by_month {
        let ym = taken_at.and_then(|t| {
            if t.len() >= 10
                && t.is_char_boundary(7)
                && t.is_char_boundary(10)
                && t.as_bytes()[4] == b'-'
                && t.as_bytes()[7] == b'-'
            {
                Some(&t[..7])
            } else {
                None
            }
        });
        p.push(ym.unwrap_or("undated"));
    }
    p.push(name);
    p
}

/// 按规则匹配可见照片的主文件并算好目标路径。
/// 条件间「且」、tag_ids 内部「或」、空条件=全部可见（SPEC §5.3）。
pub(crate) fn resolve(conn: &Connection, rule: &ArchiveRule) -> Result<Vec<Target>, String> {
    if !Path::new(&rule.target_root).is_dir() {
        return Err("归档目标目录无效".into());
    }
    let mut sql = format!(
        "SELECT f.id, f.path, p.id, p.taken_at \
         FROM files f JOIN photos p ON p.id = f.photo_id \
         WHERE {} AND f.dedupe_removed = 0",
        photo_visible_where("p")
    );
    let mut args: Vec<&dyn rusqlite::ToSql> = Vec::new();
    if rule.taken_from.is_some() {
        sql.push_str(" AND substr(p.taken_at, 1, 10) >= ?");
        args.push(&rule.taken_from);
    }
    if rule.taken_to.is_some() {
        sql.push_str(" AND substr(p.taken_at, 1, 10) <= ?");
        args.push(&rule.taken_to);
    }
    if rule.min_rating > 0 {
        sql.push_str(" AND p.rating >= ?");
        args.push(&rule.min_rating);
    }
    if !rule.tag_ids.is_empty() {
        let ph = vec!["?"; rule.tag_ids.len()].join(",");
        sql.push_str(&format!(
            " AND EXISTS (SELECT 1 FROM photo_tags pt \
                          WHERE pt.photo_id = p.id AND pt.tag_id IN ({}))",
            ph
        ));
        for t in &rule.tag_ids {
            args.push(t);
        }
    }
    sql.push_str(" ORDER BY p.id, f.id");

    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(args.iter()), |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })
        .map_err(|e| e.to_string())?;

    let root = Path::new(&rule.target_root);
    let mut targets = Vec::new();
    for row in rows {
        let (file_id, src, photo_id, taken_at) = row.map_err(|e| e.to_string())?;
        let src_path = PathBuf::from(&src);
        let file_name = src_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let dst_path = target_path_for(root, taken_at.as_deref(), &file_name, rule.by_month);
        targets.push(Target {
            file_id,
            photo_id,
            src_path,
            dst_path,
            file_name,
            taken_at,
        });
    }
    if targets.len() > MAX_BATCH {
        return Err("单次最多归档 5000 张照片".into());
    }
    Ok(targets)
}

// ---------------------------------------------------------------------------
// 预览 / 执行准备 / 执行
// ---------------------------------------------------------------------------

pub fn prepare_preview(conn: &Connection, rule_id: &str) -> Result<ArchivePreview, String> {
    let rule = load_rule(conn, rule_id)?;
    let targets = resolve(conn, &rule)?;
    Ok(ArchivePreview {
        total: targets.len() as i64,
        target_root: rule.target_root.clone(),
        items: targets
            .iter()
            .map(|t| ArchivePreviewItem {
                file_id: t.file_id.clone(),
                photo_id: t.photo_id.clone(),
                file_name: t.file_name.clone(),
                src_path: t.src_path.to_string_lossy().to_string(),
                dst_path: t.dst_path.to_string_lossy().to_string(),
                taken_at: t.taken_at.clone(),
            })
            .collect(),
    })
}

/// confirm 硬门槛 → 载入规则 → resolve（含目标目录校验与 5000 上限）→ 预建 action 行。
pub(crate) fn prepare_execute(
    conn: &Connection,
    rule_id: &str,
    confirm: bool,
) -> Result<Plan, String> {
    if !confirm {
        return Err("归档需二次确认".into());
    }
    let rule = load_rule(conn, rule_id)?;
    let targets = resolve(conn, &rule)?;
    let action_id = ulid::Ulid::new().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    // 先建 action（哪怕一个文件都没动，历史里也能查到这批的空结果）。
    conn.execute(
        "INSERT INTO archive_actions (id, rule_id, rule_name, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![action_id, rule.id, rule.name, now],
    )
    .map_err(|e| format!("创建归档记录失败: {}", e))?;
    Ok(Plan {
        action_id,
        targets,
    })
}

fn record(
    conn: &Connection,
    action_id: &str,
    t: &Target,
    status: &str,
    error: Option<&str>,
) -> Result<(), String> {
    crate::db::with_retry(|| {
        conn.execute(
            "INSERT INTO archive_action_targets
                 (action_id, file_id, photo_id, src_path, dst_path, status, error_msg)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                action_id,
                t.file_id,
                t.photo_id,
                t.src_path.to_string_lossy(),
                t.dst_path.to_string_lossy(),
                status,
                error,
            ],
        )?;
        Ok(())
    })
    .map_err(|e| e.to_string())
}

/// moved 落库：`files.path` 更新 + target 记录在同一短事务（崩溃时二者一致）。
fn persist_moved(conn: &Connection, action_id: &str, t: &Target) -> Result<(), String> {
    crate::db::with_retry(|| -> Result<(), rusqlite::Error> {
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE files SET path = ?2, is_missing = 0 WHERE id = ?1",
            params![t.file_id, t.dst_path.to_string_lossy()],
        )?;
        tx.execute(
            "INSERT INTO archive_action_targets
                 (action_id, file_id, photo_id, src_path, dst_path, status, error_msg)
             VALUES (?1, ?2, ?3, ?4, ?5, 'moved', NULL)",
            params![
                action_id,
                t.file_id,
                t.photo_id,
                t.src_path.to_string_lossy(),
                t.dst_path.to_string_lossy(),
            ],
        )?;
        tx.commit()?;
        Ok(())
    })
    .map_err(|e| e.to_string())
}

/// 移动单个文件：rename 优先，失败（含跨盘）回退 copy → SHA256 双向校验 → 删源。
/// 校验不一致：删 dst 保源；删源失败：清 dst 保源（SPEC §10「失败清 dst 保源」）。
fn move_one(src: &Path, dst: &Path, opts: MoveOpts) -> Result<(), String> {
    if !opts.force_copy {
        if std::fs::rename(src, dst).is_ok() {
            return Ok(());
        }
        // rename 失败（跨盘/其他）→ copy 分支：同盘 copy 同样合法，覆盖两种情况。
    }
    std::fs::copy(src, dst).map_err(|e| format!("复制失败: {}", e))?;
    if opts.tamper_verify {
        // O6 注入：篡改 dst 模拟校验不一致（磁盘故障等价结果）。
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(dst)
            .map_err(|e| format!("注入篡改失败: {}", e))?;
        f.write_all(b"x").map_err(|e| format!("注入篡改失败: {}", e))?;
    }
    let h1 = crate::hash::file_sha256(src).map_err(|e| format!("计算源哈希失败: {}", e))?;
    let h2 = crate::hash::file_sha256(dst).map_err(|e| format!("计算目标哈希失败: {}", e))?;
    if h1 != h2 {
        let _ = std::fs::remove_file(dst);
        return Err("跨盘校验不一致".into());
    }
    if let Err(e) = std::fs::remove_file(src) {
        let _ = std::fs::remove_file(dst);
        return Err(format!("删除源文件失败: {}", e));
    }
    Ok(())
}

fn move_item(
    conn: &Connection,
    action_id: &str,
    t: &Target,
    opts: MoveOpts,
    idx: usize,
) -> ItemOutcome {
    // O8 注入：指定序号直接失败（不碰文件）。
    if opts.fail_at == Some(idx) {
        let _ = record(conn, action_id, t, "failed", Some("注入失败"));
        return ItemOutcome::Failed;
    }
    if !t.src_path.exists() {
        let _ = record(conn, action_id, t, "skipped", Some("源文件不存在"));
        return ItemOutcome::Skipped;
    }
    if let Some(parent) = t.dst_path.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            let _ = record(conn, action_id, t, "failed", Some(&format!("创建目标目录失败: {}", e)));
            return ItemOutcome::Failed;
        }
    }
    if t.dst_path.exists() {
        // 红线：绝不覆盖、绝不改名。
        let _ = record(conn, action_id, t, "skipped", Some("目标已存在同名文件"));
        return ItemOutcome::Skipped;
    }
    match move_one(&t.src_path, &t.dst_path, opts) {
        Ok(()) => {
            if let Err(e) = persist_moved(conn, action_id, t) {
                // 文件已移动但 DB 不可写：把文件移回原位，保持「现实=记录」一致。
                crate::log_error!("[archive] 落库失败回滚移动 {}: {}", t.file_id, e);
                let _ = move_one(&t.dst_path, &t.src_path, MoveOpts::default());
                let _ = record(conn, action_id, t, "failed", Some("落库失败，已回滚移动"));
                return ItemOutcome::Failed;
            }
            ItemOutcome::Moved
        }
        Err(e) => {
            // 半成品清理（copy 分支可能留下残余 dst）。
            let _ = std::fs::remove_file(&t.dst_path);
            let _ = record(conn, action_id, t, "failed", Some(&e));
            ItemOutcome::Failed
        }
    }
}

/// 逐文件「移动 → 短事务落库」；进度回调按 20 条 / 100ms 节流（CONVENTIONS §3）。
pub(crate) fn execute_plan(
    conn: &Connection,
    plan: &Plan,
    progress: Option<&dyn Fn(usize, usize)>,
    opts: MoveOpts,
) -> ArchiveExecResult {
    let total = plan.targets.len();
    let mut res = ArchiveExecResult {
        moved: 0,
        skipped: 0,
        failed: 0,
    };
    let mut emitted = 0usize;
    let mut last_at = Instant::now();
    for (i, t) in plan.targets.iter().enumerate() {
        match move_item(conn, &plan.action_id, t, opts, i) {
            ItemOutcome::Moved => res.moved += 1,
            ItemOutcome::Skipped => res.skipped += 1,
            ItemOutcome::Failed => res.failed += 1,
        }
        if let Some(cb) = progress {
            let done = i + 1;
            if done - emitted >= 20 || last_at.elapsed().as_millis() >= 100 || done == total {
                cb(done, total);
                emitted = done;
                last_at = Instant::now();
            }
        }
    }
    res
}

// ---------------------------------------------------------------------------
// 撤销与历史
// ---------------------------------------------------------------------------

/// confirm → action 存在且活跃 → 逐 moved 目标反向移回 → 全部成功才写 undone_at（O7）。
pub fn undo_checked(
    conn: &Connection,
    action_id: &str,
    confirm: bool,
) -> Result<ArchiveUndoResult, String> {
    if !confirm {
        return Err("撤销归档需二次确认".into());
    }
    let undone_at: Option<String> = conn
        .query_row(
            "SELECT undone_at FROM archive_actions WHERE id = ?1",
            [action_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "归档记录不存在".to_string())?;
    if undone_at.is_some() {
        return Err("该归档已撤销".into());
    }

    let mut stmt = conn
        .prepare(
            "SELECT file_id, src_path, dst_path FROM archive_action_targets
             WHERE action_id = ?1 AND status = 'moved'",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([action_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut items = Vec::new();
    for row in rows {
        items.push(row.map_err(|e| e.to_string())?);
    }
    drop(stmt);

    let mut res = ArchiveUndoResult {
        restored: 0,
        skipped: 0,
        failed: 0,
    };
    for (file_id, src, dst) in items {
        let src_p = PathBuf::from(&src);
        let dst_p = PathBuf::from(&dst);
        if !dst_p.exists() {
            // 已被外部移走 / 首轮撤销已处理 → 幂等跳过。
            res.skipped += 1;
            continue;
        }
        if src_p.exists() {
            // 红线：绝不覆盖原位同名。
            res.failed += 1;
            continue;
        }
        match move_one(&dst_p, &src_p, MoveOpts::default()) {
            Ok(()) => {
                let r = crate::db::with_retry(|| -> Result<(), rusqlite::Error> {
                    conn.execute(
                        "UPDATE files SET path = ?2, is_missing = 0 WHERE id = ?1",
                        params![file_id, src],
                    )?;
                    Ok(())
                });
                match r {
                    Ok(()) => res.restored += 1,
                    Err(e) => {
                        // DB 不可写：把文件移回 dst 保持一致，计 failed 可重试。
                        crate::log_error!("[archive] 撤销落库失败回滚 {}: {}", file_id, e);
                        let _ = move_one(&src_p, &dst_p, MoveOpts::default());
                        res.failed += 1;
                    }
                }
            }
            Err(_) => res.failed += 1,
        }
    }
    if res.failed == 0 {
        let now = chrono::Utc::now().to_rfc3339();
        conn.execute(
            "UPDATE archive_actions SET undone_at = ?2 WHERE id = ?1",
            params![action_id, now],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(res)
}

/// 历史：action 行 + targets 聚合计数（LEFT JOIN，空批 = 0）。
pub fn history(conn: &Connection) -> Result<Vec<ArchiveAction>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT a.id, a.rule_id, a.rule_name, a.created_at, a.undone_at,
                    COALESCE(SUM(CASE WHEN t.status='moved'   THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN t.status='skipped' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN t.status='failed'  THEN 1 ELSE 0 END), 0)
             FROM archive_actions a
             LEFT JOIN archive_action_targets t ON t.action_id = a.id
             GROUP BY a.id
             ORDER BY a.created_at DESC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(ArchiveAction {
                id: r.get(0)?,
                rule_id: r.get(1)?,
                rule_name: r.get(2)?,
                created_at: r.get(3)?,
                undone_at: r.get(4)?,
                moved: r.get(5)?,
                skipped: r.get(6)?,
                failed: r.get(7)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// 单测（O1–O9 + T3.2；临时目录真实 PNG + 内存库 v10，绝不碰真实库/真实照片）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tags::{create_tag, tag_photos};

    fn mem_conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::run_migrations(&conn).unwrap();
        conn
    }

    fn tmp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lumina-archive-{}-{}", tag, ulid::Ulid::new()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 造真实 PNG + photos/files 行（可指定 taken_at/rating），返回 (photo_id, 文件路径)。
    fn seed_photo(
        conn: &Connection,
        dir: &Path,
        name: &str,
        taken_at: Option<&str>,
        rating: i64,
    ) -> (String, PathBuf) {
        let path = dir.join(name);
        image::DynamicImage::new_rgb8(1, 1).save(&path).unwrap();
        let photo_id = ulid::Ulid::new().to_string();
        let now = chrono::Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO photos(id, content_hash, created_at, updated_at, taken_at, rating)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
            params![photo_id, ulid::Ulid::new().to_string(), now, now, taken_at, rating],
        )
        .unwrap();
        let size = std::fs::metadata(&path).unwrap().len() as i64;
        conn.execute(
            "INSERT INTO files(id, photo_id, path, size_bytes, mtime, file_type)
             VALUES(?1, ?2, ?3, ?4, ?5, 'image')",
            params![ulid::Ulid::new().to_string(), photo_id, path.to_string_lossy(), size, now],
        )
        .unwrap();
        (photo_id, path)
    }

    /// 挂标签并返回 tag_id（规则的 tag_ids 按 CONTRACT 语义存 ID 而非名字）。
    fn add_tag(conn: &Connection, photo_id: &str, name: &str) -> String {
        // create_tag 同名报错 → 幂等复用已有标签（P1-2 语义）。
        let existing: Option<String> = conn
            .query_row("SELECT id FROM tags WHERE name = ?1", [name], |r| r.get(0))
            .optional()
            .unwrap();
        let tag_id = match existing {
            Some(id) => id,
            None => create_tag(conn, name, "manual").unwrap().id,
        };
        tag_photos(conn, &[photo_id.to_string()], &tag_id, "manual").unwrap();
        tag_id
    }

    fn new_rule(target_root: &Path, name: &str) -> ArchiveRule {
        ArchiveRule {
            id: String::new(),
            name: name.into(),
            taken_from: None,
            taken_to: None,
            min_rating: 0,
            tag_ids: vec![],
            target_root: target_root.to_string_lossy().to_string(),
            by_month: true,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    fn execute(conn: &Connection, rule_id: &str, opts: MoveOpts) -> ArchiveExecResult {
        let plan = prepare_execute(conn, rule_id, true).unwrap();
        execute_plan(conn, &plan, None, opts)
    }

    fn file_row_path(conn: &Connection, file_id: &str) -> (String, i64) {
        conn.query_row(
            "SELECT path, is_missing FROM files WHERE id = ?1",
            [file_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    }

    /// O1：规则校验——每种非法输入 Err 且零写入；合法规则可存可读。
    #[test]
    fn archive_rule_validation() {
        let conn = mem_conn();
        let root = tmp_dir("rule-root");
        let src = tmp_dir("rule-src");
        let _ = src;

        // 名称空
        let mut r = new_rule(&root, "  ");
        assert_eq!(save_rule(&conn, r.clone()).unwrap_err(), "规则名称不能为空");
        // 星级越界
        r.name = "ok".into();
        r.min_rating = 6;
        assert_eq!(save_rule(&conn, r.clone()).unwrap_err(), "星级取值范围为 0-5");
        // 日期格式错
        r.min_rating = 0;
        r.taken_from = Some("2024-13-99".into());
        assert_eq!(save_rule(&conn, r.clone()).unwrap_err(), "归档日期范围无效");
        // from > to
        r.taken_from = Some("2024-06-01".into());
        r.taken_to = Some("2024-01-01".into());
        assert_eq!(save_rule(&conn, r.clone()).unwrap_err(), "归档日期范围无效");
        // 目标目录不存在
        r.taken_from = None;
        r.taken_to = None;
        r.target_root = src.join("no-such-dir").to_string_lossy().to_string();
        assert_eq!(save_rule(&conn, r.clone()).unwrap_err(), "归档目标目录无效");

        assert_eq!(list_rules(&conn).unwrap().len(), 0, "全部非法输入零写入");

        // 合法：新建 + 更新 + 删除门槛
        r.target_root = root.to_string_lossy().to_string();
        r.taken_from = Some("2023-01-01".into());
        r.taken_to = Some("2023-12-31".into());
        r.tag_ids = vec!["A".into(), "A".into(), " ".into(), "B".into()];
        let saved = save_rule(&conn, r.clone()).unwrap();
        assert!(!saved.id.is_empty(), "新建应回填 ULID");
        assert_eq!(saved.tag_ids, vec!["A".to_string(), "B".to_string()], "trim/去空/去重保序");
        let list = list_rules(&conn).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "ok");

        let mut upd = saved.clone();
        upd.name = "改名了".into();
        let saved2 = save_rule(&conn, upd).unwrap();
        assert_eq!(saved2.created_at, saved.created_at, "更新保留 created_at");
        assert_eq!(list_rules(&conn).unwrap().len(), 1, "更新不新增行");

        // 不存在的 id 更新 → Err
        let mut ghost = saved.clone();
        ghost.id = "nope".into();
        assert_eq!(save_rule(&conn, ghost).unwrap_err(), "归档规则不存在");
    }

    /// O2：时间/星级/标签「且」+ 标签内「或」+ 空条件=全部可见 + 可见性排除。
    #[test]
    fn archive_preview_matches_filters() {
        let conn = mem_conn();
        let src = tmp_dir("prev-src");
        let root = tmp_dir("prev-root");

        let (a, _) = seed_photo(&conn, &src, "a.png", Some("2023-06-15T00:00:00Z"), 1);
        let (b, _) = seed_photo(&conn, &src, "b.png", Some("2024-05-10T00:00:00Z"), 3);
        let (c, _) = seed_photo(&conn, &src, "c.png", Some("2024-05-11T00:00:00Z"), 5);
        let (_d, _) = seed_photo(&conn, &src, "d.png", None, 3);
        let (e, _) = seed_photo(&conn, &src, "e.png", Some("2024-03-01T00:00:00Z"), 5);
        let t1 = add_tag(&conn, &a, "T1");
        add_tag(&conn, &b, "T1");
        add_tag(&conn, &e, "T1");
        let t2 = add_tag(&conn, &c, "T2");
        // e 标记为去重排除（可见性应剔除）
        conn.execute("UPDATE photos SET dedupe_removed = 1 WHERE id = ?1", [&e]).unwrap();

        // 规则1：2024 起 + ≥3 星 + 标签 T1（tag_ids=ID）→ 仅 b（e 被排除）
        let mut r1 = new_rule(&root, "交集");
        r1.taken_from = Some("2024-01-01".into());
        r1.min_rating = 3;
        r1.tag_ids = vec![t1.clone()];
        let r1 = save_rule(&conn, r1).unwrap();
        let p1 = prepare_preview(&conn, &r1.id).unwrap();
        assert_eq!(p1.total, 1, "交集应恰好命中 b");
        assert!(p1.items[0].src_path.ends_with("b.png"));

        // 规则2：空条件 → 全部可见 4 张（a/b/c/d，e 排除）
        let r2 = save_rule(&conn, new_rule(&root, "全部")).unwrap();
        let p2 = prepare_preview(&conn, &r2.id).unwrap();
        assert_eq!(p2.total, 4, "空条件=全部可见");

        // 规则3：标签内「或」+ 星级下限
        let mut r3 = new_rule(&root, "或");
        r3.min_rating = 5;
        r3.tag_ids = vec![t1, t2];
        let r3 = save_rule(&conn, r3).unwrap();
        let p3 = prepare_preview(&conn, &r3.id).unwrap();
        let names: Vec<String> = p3.items.iter().map(|i| i.file_name.clone()).collect();
        // ≥5 星且 T1|T2：仅 c（b 是 3 星、e 已被去重排除）
        assert_eq!(names, vec!["c.png".to_string()]);

        // 目标目录被删 → Err（execute 与 preview 同源）
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(prepare_preview(&conn, &r2.id).unwrap_err(), "归档目标目录无效");
    }

    /// O3：目标路径三分支 + 同名冲突 skipped 不覆盖。
    #[test]
    fn archive_target_path_rules() {
        let root = Path::new("C:/out");
        // 正常 taken_at → YYYY/MM
        assert_eq!(
            target_path_for(root, Some("2024-05-17T10:00:00+08:00"), "a.png", true),
            Path::new("C:/out/2024-05/a.png")
        );
        // taken_at 缺失 → undated/
        assert_eq!(
            target_path_for(root, None, "b.png", true),
            Path::new("C:/out/undated/b.png")
        );
        // taken_at 脏数据 → undated/
        assert_eq!(
            target_path_for(root, Some("garbage"), "c.png", true),
            Path::new("C:/out/undated/c.png")
        );
        // by_month=false → 平铺
        assert_eq!(
            target_path_for(root, Some("2024-05-17T00:00:00Z"), "d.png", false),
            Path::new("C:/out/d.png")
        );

        // 冲突：目标已存在同名 → skipped 且目标字节不变
        let conn = mem_conn();
        let src = tmp_dir("path-src");
        let root = tmp_dir("path-root");
        let (_, p) = seed_photo(&conn, &src, "a.png", Some("2024-05-17T00:00:00Z"), 0);
        // 预放同名目标文件
        let month_dir = root.join("2024-05");
        std::fs::create_dir_all(&month_dir).unwrap();
        let dst = month_dir.join("a.png");
        std::fs::write(&dst, b"existing-content").unwrap();

        let r = save_rule(&conn, new_rule(&root, "冲突")).unwrap();
        let res = execute(&conn, &r.id, MoveOpts::default());
        assert_eq!(res.moved, 0);
        assert_eq!(res.skipped, 1, "同名冲突应跳过");
        assert_eq!(res.failed, 0);
        assert_eq!(std::fs::read(&dst).unwrap(), b"existing-content", "目标绝不被覆盖");
        assert!(p.exists(), "源文件保留");
    }

    /// O4：execute/undo/delete 未确认 → 冻结文案 Err + 零副作用。
    #[test]
    fn archive_commands_require_confirm() {
        let conn = mem_conn();
        let src = tmp_dir("cf-src");
        let root = tmp_dir("cf-root");
        seed_photo(&conn, &src, "a.png", None, 0);
        let r = save_rule(&conn, new_rule(&root, "规则")).unwrap();

        // execute confirm=false
        assert_eq!(
            prepare_execute(&conn, &r.id, false).unwrap_err(),
            "归档需二次确认"
        );
        let actions: i64 = conn
            .query_row("SELECT COUNT(*) FROM archive_actions", [], |x| x.get(0))
            .unwrap();
        assert_eq!(actions, 0, "未确认不得建 action");
        let files: i64 = conn
            .query_row("SELECT COUNT(*) FROM files WHERE is_missing = 1", [], |x| x.get(0))
            .unwrap();
        assert_eq!(files, 0, "未确认不得动文件状态");

        // delete confirm=false
        assert_eq!(
            delete_rule_checked(&conn, &r.id, false).unwrap_err(),
            "删除归档规则需二次确认"
        );
        assert_eq!(list_rules(&conn).unwrap().len(), 1, "规则仍在");

        // undo confirm=false（先造一条真实 action）
        let plan = prepare_execute(&conn, &r.id, true).unwrap();
        execute_plan(&conn, &plan, None, MoveOpts::default());
        assert_eq!(
            undo_checked(&conn, &plan.action_id, false).unwrap_err(),
            "撤销归档需二次确认"
        );
        assert!(
            conn.query_row(
                "SELECT undone_at FROM archive_actions WHERE id = ?1",
                [&plan.action_id],
                |x| x.get::<_, Option<String>>(0)
            )
            .unwrap()
            .is_none(),
            "未确认不得写 undone_at"
        );

        // confirm=true 走通
        assert!(delete_rule_checked(&conn, &r.id, true).is_ok());
        assert_eq!(list_rules(&conn).unwrap().len(), 0);
    }

    /// O5：执行移动 + files.path 更新 + is_missing 复位 + 原图 SHA256 前后一致。
    #[test]
    fn archive_execute_moves_and_updates_index() {
        let conn = mem_conn();
        let src = tmp_dir("ex-src");
        let root = tmp_dir("ex-root");
        let (pa, pa_path) = seed_photo(&conn, &src, "a.png", Some("2024-05-10T00:00:00Z"), 0);
        let (pb, pb_path) = seed_photo(&conn, &src, "b.png", Some("2024-03-11T00:00:00Z"), 0);
        let (pc, pc_path) = seed_photo(&conn, &src, "c.png", None, 0);
        let h_a = crate::hash::file_sha256(&pa_path).unwrap();
        let h_b = crate::hash::file_sha256(&pb_path).unwrap();
        let h_c = crate::hash::file_sha256(&pc_path).unwrap();

        let r = save_rule(&conn, new_rule(&root, "执行")).unwrap();
        let res = execute(&conn, &r.id, MoveOpts::default());
        assert_eq!((res.moved, res.skipped, res.failed), (3, 0, 0));

        for (pid, old, h, month, name) in [
            (pa, pa_path, h_a, "2024-05", "a.png"),
            (pb, pb_path, h_b, "2024-03", "b.png"),
            (pc, pc_path, h_c, "undated", "c.png"),
        ] {
            assert!(!old.exists(), "源文件已移动: {}", old.display());
            let dst = root.join(month).join(name);
            assert!(dst.exists(), "目标应在: {}", dst.display());
            assert_eq!(crate::hash::file_sha256(&dst).unwrap(), h, "移动不改字节");

            let fid: String = conn
                .query_row("SELECT id FROM files WHERE photo_id = ?1", [&pid], |x| x.get(0))
                .unwrap();
            let (path, missing) = file_row_path(&conn, &fid);
            assert_eq!(path, dst.to_string_lossy(), "files.path 应更新为 dst");
            assert_eq!(missing, 0, "is_missing 应复位 0");
        }
    }

    /// O6：跨盘回退（force_copy 注入）+ 校验不一致保源（tamper 注入）。
    #[test]
    fn archive_cross_device_move() {
        // 分支1：force_copy 正常校验通过 → copy 成功、删源、字节一致
        let conn = mem_conn();
        let src = tmp_dir("cd-src");
        let root = tmp_dir("cd-root");
        let (_, p1) = seed_photo(&conn, &src, "ok.png", None, 0);
        let h1 = crate::hash::file_sha256(&p1).unwrap();
        let r = save_rule(&conn, new_rule(&root, "跨盘")).unwrap();
        let plan = prepare_execute(&conn, &r.id, true).unwrap();
        let res = execute_plan(
            &conn,
            &plan,
            None,
            MoveOpts { force_copy: true, tamper_verify: false, fail_at: None },
        );
        assert_eq!((res.moved, res.failed), (1, 0), "copy 分支成功");
        let dst_ok = root.join("undated").join("ok.png");
        assert!(!p1.exists(), "校验通过后删源");
        assert_eq!(crate::hash::file_sha256(&dst_ok).unwrap(), h1, "copy 后字节一致");

        // 分支2：copy 后校验不一致（tamper 注入）→ failed、保源、清 dst
        let conn2 = mem_conn();
        let src2 = tmp_dir("cd-src2");
        let root2 = tmp_dir("cd-root2");
        let (_, p2) = seed_photo(&conn2, &src2, "bad.png", None, 0);
        let h2 = crate::hash::file_sha256(&p2).unwrap();
        let r2 = save_rule(&conn2, new_rule(&root2, "篡改")).unwrap();
        let plan2 = prepare_execute(&conn2, &r2.id, true).unwrap();
        let res2 = execute_plan(
            &conn2,
            &plan2,
            None,
            MoveOpts { force_copy: true, tamper_verify: true, fail_at: None },
        );
        assert_eq!(res2.failed, 1, "校验不一致计 failed");
        assert_eq!(res2.moved, 0);
        assert!(p2.exists(), "校验不一致必须保源");
        assert_eq!(crate::hash::file_sha256(&p2).unwrap(), h2, "源字节不变");
        assert!(
            !root2.join("undated").join("bad.png").exists(),
            "不一致时 dst 残余应清理"
        );
    }

    /// O7：撤销还原路径与 undone_at；重复撤销被拒；原位占用部分失败可重试。
    #[test]
    fn archive_undo_restores_and_is_idempotent() {
        let conn = mem_conn();
        let src = tmp_dir("un-src");
        let root = tmp_dir("un-root");
        let (_, pa) = seed_photo(&conn, &src, "a.png", Some("2024-01-01T00:00:00Z"), 0);
        let (_, pb) = seed_photo(&conn, &src, "b.png", None, 0);
        let (_, pc) = seed_photo(&conn, &src, "c.png", None, 0);

        let r = save_rule(&conn, new_rule(&root, "撤销")).unwrap();
        let plan = prepare_execute(&conn, &r.id, true).unwrap();
        let res = execute_plan(&conn, &plan, None, MoveOpts::default());
        assert_eq!(res.moved, 3);

        // 制造原位占用：把 a 的同名文件拷回 src（内容不同）
        std::fs::write(&pa, b"occupied").unwrap();

        // 撤销 #1：a 原位被占 → failed=1；b/c 成功 → undone_at 不写（可重试）
        let u1 = undo_checked(&conn, &plan.action_id, true).unwrap();
        assert_eq!(u1.restored, 2);
        assert_eq!(u1.failed, 1);
        assert_eq!(u1.skipped, 0);
        let undone: Option<String> = conn
            .query_row(
                "SELECT undone_at FROM archive_actions WHERE id = ?1",
                [&plan.action_id],
                |x| x.get(0),
            )
            .unwrap();
        assert!(undone.is_none(), "有失败保持活跃");
        assert!(pb.exists() && pc.exists(), "b/c 已回原位");
        assert!(!pa.exists() || std::fs::read(&pa).unwrap() == b"occupied");

        // 清掉占用 → 撤销 #2：a 成功移回，b/c 的 dst 已不在 → skipped；undone_at 写入
        std::fs::remove_file(&pa).unwrap();
        let u2 = undo_checked(&conn, &plan.action_id, true).unwrap();
        assert_eq!((u2.restored, u2.failed), (1, 0));
        assert_eq!(u2.skipped, 2, "已还原项幂等跳过");
        assert!(pa.exists(), "a 回原位");
        let undone: Option<String> = conn
            .query_row(
                "SELECT undone_at FROM archive_actions WHERE id = ?1",
                [&plan.action_id],
                |x| x.get(0),
            )
            .unwrap();
        assert!(undone.is_some(), "全部成功才写 undone_at");

        // 撤销 #3 → 冻结文案拒绝
        assert_eq!(
            undo_checked(&conn, &plan.action_id, true).unwrap_err(),
            "该归档已撤销"
        );
        // 文件都在原位，files.path 还原
        for p in [&pa, &pb, &pc] {
            assert!(p.exists());
        }
        let moved_back: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM files WHERE path LIKE ?1",
                [format!("{}%", src.to_string_lossy())],
                |x| x.get(0),
            )
            .unwrap();
        assert_eq!(moved_back, 3, "files.path 全部还原");
    }

    /// O8：注入中途失败——failed 计数、已移动记录完整、targets 全程可查。
    #[test]
    fn archive_partial_failure_keeps_records() {
        let conn = mem_conn();
        let src = tmp_dir("pf-src");
        let root = tmp_dir("pf-root");
        seed_photo(&conn, &src, "a.png", None, 0);
        seed_photo(&conn, &src, "b.png", None, 0);
        seed_photo(&conn, &src, "c.png", None, 0);

        let r = save_rule(&conn, new_rule(&root, "部分失败")).unwrap();
        let plan = prepare_execute(&conn, &r.id, true).unwrap();
        let res = execute_plan(
            &conn,
            &plan,
            None,
            MoveOpts { fail_at: Some(1), ..Default::default() },
        );
        assert_eq!((res.moved, res.skipped, res.failed), (2, 0, 1), "第 2 个注入失败");

        let (m, s, f): (i64, i64, i64) = conn
            .query_row(
                "SELECT
                    SUM(CASE WHEN status='moved' THEN 1 ELSE 0 END),
                    SUM(CASE WHEN status='skipped' THEN 1 ELSE 0 END),
                    SUM(CASE WHEN status='failed' THEN 1 ELSE 0 END)
                 FROM archive_action_targets WHERE action_id = ?1",
                [&plan.action_id],
                |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?)),
            )
            .unwrap();
        assert_eq!((m, s, f), (2, 0, 1), "targets 与结果计数一致");
        let err: String = conn
            .query_row(
                "SELECT error_msg FROM archive_action_targets
                 WHERE action_id = ?1 AND status = 'failed'",
                [&plan.action_id],
                |x| x.get(0),
            )
            .unwrap();
        assert_eq!(err, "注入失败", "失败原因入 error_msg");
    }

    /// O9：actions/targets 记录完整（src/dst/快照/聚合/undone_at）。
    #[test]
    fn archive_actions_record_paths() {
        let conn = mem_conn();
        let src = tmp_dir("hi-src");
        let root = tmp_dir("hi-root");
        let (_, pa) = seed_photo(&conn, &src, "a.png", Some("2024-07-01T00:00:00Z"), 0);
        seed_photo(&conn, &src, "b.png", None, 0);

        let r = save_rule(&conn, new_rule(&root, "历史")).unwrap();
        // 预放 b 的目标同名 → 1 moved + 1 skipped
        std::fs::create_dir_all(root.join("undated")).unwrap();
        std::fs::write(root.join("undated/b.png"), b"x").unwrap();
        let res = execute(&conn, &r.id, MoveOpts::default());
        assert_eq!((res.moved, res.skipped), (1, 1));

        // 删规则后历史仍可读（rule_name 快照）
        delete_rule_checked(&conn, &r.id, true).unwrap();
        let hist = history(&conn).unwrap();
        assert_eq!(hist.len(), 1);
        let a = &hist[0];
        assert_eq!(a.rule_name, "历史", "rule_name 冗余快照");
        assert!(a.rule_id.is_some());
        assert_eq!((a.moved, a.skipped, a.failed), (1, 1, 0));
        assert!(a.undone_at.is_none());

        // targets 逐行 src/dst 精确
        let (src_p, dst_p): (String, String) = conn
            .query_row(
                "SELECT src_path, dst_path FROM archive_action_targets
                 WHERE action_id = ?1 AND status = 'moved'",
                [&a.id],
                |x| Ok((x.get(0)?, x.get(1)?)),
            )
            .unwrap();
        assert_eq!(src_p, pa.to_string_lossy(), "src_path=操作前路径");
        assert_eq!(
            dst_p,
            root.join("2024-07").join("a.png").to_string_lossy(),
            "dst_path=操作后路径"
        );

        // 撤销后 undone_at 落库（占用场景已在 O7 覆盖；这里全成功）
        // b 被同名占位挡住是 skipped（不入 undo 范围），a 正常还原
        let u = undo_checked(&conn, &a.id, true).unwrap();
        assert_eq!(u.restored, 1);
        let undone: Option<String> = conn
            .query_row(
                "SELECT undone_at FROM archive_actions WHERE id = ?1",
                [&a.id],
                |x| x.get(0),
            )
            .unwrap();
        assert!(undone.is_some(), "全部 moved 还原成功 → undone_at 写入");
    }

    /// T3.2：进度回调按 20 条节流且末次必发 total。
    #[test]
    fn archive_progress_throttle() {
        let conn = mem_conn();
        let src = tmp_dir("pg-src");
        let root = tmp_dir("pg-root");
        for i in 0..21 {
            seed_photo(&conn, &src, &format!("p{:02}.png", i), None, 0);
        }
        let r = save_rule(&conn, new_rule(&root, "进度")).unwrap();
        let plan = prepare_execute(&conn, &r.id, true).unwrap();

        let calls: std::cell::RefCell<Vec<(usize, usize)>> = std::cell::RefCell::new(Vec::new());
        let cb = |done: usize, total: usize| calls.borrow_mut().push((done, total));
        let res = execute_plan(&conn, &plan, Some(&cb), MoveOpts::default());
        assert_eq!(res.moved, 21);

        let calls = calls.into_inner();
        assert!(calls.len() >= 2, "21 张至少 20 条节流 + 末次，实际 {:?}", calls);
        assert_eq!(*calls.last().unwrap(), (21, 21), "末次必发 total");
        assert!(calls.windows(2).all(|w| w[0].0 < w[1].0), "done 单调递增");
    }

    /// O11（TC-O11，真实 watcher e2e）：归档移动产生「旧路径 Remove + 新路径 Create」
    /// 事件，事件经防抖晚于我们的 `files.path` 更新到达——靠「UPDATE 复位 is_missing」
    /// +「mark_one_missing 按 path 精确匹配」+「index_one 幂等」三点保证索引一致：
    /// 已移动文件不得被误标缺失、不得产生重复 files 行。
    #[test]
    fn archive_watch_events_keep_index_consistent() {
        use crate::watcher::{start_watch, EmitFn, WatchConfig};
        use std::sync::{Arc, Mutex};

        let root = tmp_dir("watch");
        let data_dir = root.join("data");
        let thumb_dir = root.join("thumbs");
        let watch_root = root.join("src");
        let out = root.join("out");
        for d in [&data_dir, &thumb_dir, &watch_root, &out] {
            std::fs::create_dir_all(d).unwrap();
        }
        // 文件库（必须与 watcher worker 同一库文件：open_database 固定文件名）
        let conn = crate::db::open_database(&data_dir).unwrap();
        crate::db::run_migrations(&conn).unwrap();
        conn.pragma_update(None, "busy_timeout", 15_000).unwrap();

        let events: Arc<Mutex<Vec<serde_json::Value>>> = Arc::new(Mutex::new(Vec::new()));
        let emit: EmitFn = {
            let e = events.clone();
            Arc::new(move |name, payload| {
                if name == "watch-progress" {
                    e.lock().unwrap().push(payload);
                }
            })
        };
        let cfg = WatchConfig {
            data_dir: data_dir.clone(),
            thumb_dir: thumb_dir.clone(),
            roots: vec![watch_root.clone()],
            excludes: vec![],
            debounce_ms: 200,
            poll_interval_s: 2,
            face_enabled: false,
        };
        let handle = start_watch(cfg, emit).expect("start_watch 失败");
        std::thread::sleep(std::time::Duration::from_millis(400)); // worker 建 watch 就绪

        // 内容唯一的 PNG（不同字节 → 不同 content_hash，避免被去重合并）。
        // 必须在 watch 就绪后创建：watch 开始前已存在的文件不会产生 Create 事件。
        for i in 0..3u32 {
            let img = image::RgbImage::from_pixel(
                64,
                48,
                image::Rgb([(i % 256) as u8, ((i * 3) % 256) as u8, ((i * 7) % 256) as u8]),
            );
            img.save(watch_root.join(format!("w{}.png", i))).unwrap();
        }

        let wait_for = |pred: &dyn Fn() -> bool, ms: u64| -> bool {
            let deadline = Instant::now() + std::time::Duration::from_millis(ms);
            while Instant::now() < deadline {
                if pred() {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            pred()
        };
        let photo_count = |c: &Connection| -> i64 {
            c.query_row("SELECT COUNT(*) FROM photos", [], |r| r.get(0)).unwrap()
        };

        // 1. 等真实事件把 3 张图索引进库
        assert!(
            wait_for(&|| photo_count(&conn) == 3, 5000),
            "watcher 应把 3 张图索引入库，实际 {}",
            photo_count(&conn)
        );

        // 2. 归档执行（真实移动）
        let r = save_rule(&conn, new_rule(&out, "监听下归档")).unwrap();
        let plan = prepare_execute(&conn, &r.id, true).unwrap();
        let res = execute_plan(&conn, &plan, None, MoveOpts::default());
        assert_eq!((res.moved, res.skipped, res.failed), (3, 0, 0), "res={:?}", res);

        // 3. 等防抖事件全部处理完（debounce 200ms + worker 处理）
        std::thread::sleep(std::time::Duration::from_millis(1200));

        // 4. 断言索引一致：path=dst、is_missing 全 0、无重复行、照片不重复
        let (dst_rows, missing, total_files): (i64, i64, i64) = conn
            .query_row(
                "SELECT
                    SUM(CASE WHEN path LIKE ?1 THEN 1 ELSE 0 END),
                    SUM(CASE WHEN is_missing = 1 THEN 1 ELSE 0 END),
                    COUNT(*)
                 FROM files",
                [format!("{}%", out.to_string_lossy())],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(dst_rows, 3, "3 个文件行的 path 应已指向 dst");
        assert_eq!(missing, 0, "事件竞争下不得把已移动文件标缺失");
        assert_eq!(total_files, 3, "index_one 幂等：不得产生重复 files 行");
        assert_eq!(photo_count(&conn), 3, "不得产生重复 photos 行");

        // 5. 旧路径行不得残留（path 已全部更新为 dst）
        let stale: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM files WHERE path LIKE ?1",
                [format!("{}%", watch_root.to_string_lossy())],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stale, 0, "旧路径行应已全部更新");

        drop(handle);
        drop(conn);
        let _ = std::fs::remove_dir_all(&root);
    }
}
