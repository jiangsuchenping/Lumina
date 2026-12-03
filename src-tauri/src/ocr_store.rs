//! OCR 存储层：ocr_docs（内容表）+ ocr_fts（FTS5 外部内容影子表）读写。
//!
//! ## 中文分词方案（实测踩坑后定稿）
//!
//! SQLite FTS5 默认的 `unicode61` 分词器把**连续中文当作一个词**
//! （"本地照片管理" 是一个整词），导致中文子串检索完全失效：
//! 查 "照片" / "管理" / "语义" 都命中不了，只有完整词才能匹配。
//! 换 `trigram` 也无效（单字查不到，且需要 SQLite ≥ 3.34）。
//!
//! 定稿方案：**bigram（二元组）索引**
//! - 入库时把文本切成二元组序列写入 `ocr_fts`：
//!   "本地照片管理" → `本地 地照 照片 片管 管理`
//! - 查询时同样切二元组，用 `AND` 连接所有二元组：
//!   查 "照片管理" → `"照片" AND "片管" AND "管理"`
//! - 效果：任意 ≥2 字的中文词组都能命中，且天然支持子串。
//! - ASCII 词（Lumina、Invoice、2026-0530）整体小写入索引，精确匹配。
//!
//! ## FTS5 外部内容表维护
//!
//! `ocr_fts` 是 FTS5 **外部内容表**（content='ocr_docs'），索引必须手工维护：
//! - 插入用 `INSERT INTO ocr_fts(rowid, text)`，rowid 与 ocr_docs 对齐；
//! - 删除必须用 `INSERT INTO ocr_fts(ocr_fts, rowid, text) VALUES('delete', ?, ?)`
//!   并带上被删行的**旧索引文本**，否则 FTS 索引无法正确移除。
//!
//! `ocr_docs.photo_id` 是主键（每张照片一条记录），换引擎重跑即覆盖。
//! 索引是纯衍生数据：删掉 ocr_docs/ocr_fts 后可从原图重新 OCR 完整重建。

use crate::ocr::OcrImageResult;
use rusqlite::{Connection, Result};

/// 把文本切成 bigram 索引序列（供 FTS5 索引与查询共用）。
///
/// 规则：
/// - 连续 CJK 段（U+4E00..U+9FFF）切二元组；单字段落为一个词
/// - ASCII 字母数字段整体保留并转小写（如 "Lumina" → "lumina"）
/// - 其他字符（标点、空白）作为分隔符丢弃
///
/// 返回的词元用空格连接后存入 FTS5（unicode61 以空格为界）。
pub fn bigram_terms(text: &str) -> Vec<String> {
    let mut terms: Vec<String> = Vec::new();
    let mut cjk = String::new();
    let mut ascii = String::new();

    let flush_cjk = |cjk: &mut String, terms: &mut Vec<String>| {
        let chars: Vec<char> = cjk.chars().collect();
        if chars.len() == 1 {
            terms.push(chars[0].to_string());
        } else {
            for w in chars.windows(2) {
                terms.push(w.iter().collect());
            }
        }
        cjk.clear();
    };
    let flush_ascii = |ascii: &mut String, terms: &mut Vec<String>| {
        if !ascii.is_empty() {
            terms.push(ascii.to_lowercase());
            ascii.clear();
        }
    };

    for ch in text.chars() {
        if ('\u{4e00}'..='\u{9fff}').contains(&ch) {
            flush_ascii(&mut ascii, &mut terms);
            cjk.push(ch);
        } else if ch.is_ascii_alphanumeric() {
            flush_cjk(&mut cjk, &mut terms);
            ascii.push(ch);
        } else {
            // 标点/空白：结束当前两个缓冲
            flush_cjk(&mut cjk, &mut terms);
            flush_ascii(&mut ascii, &mut terms);
        }
    }
    flush_cjk(&mut cjk, &mut terms);
    flush_ascii(&mut ascii, &mut terms);
    terms
}

/// 生成写入 FTS5 的索引文本（词元以空格连接）。
pub fn build_index_text(text: &str) -> String {
    bigram_terms(text).join(" ")
}

/// 生成 FTS5 MATCH 查询串：所有词元用 AND 连接。
///
/// 这样 "照片管理" 会被拆成 `"照片" AND "片管" AND "管理"`，
/// 既能命中完整词组，也能命中子串（因为索引里存了所有二元组）。
/// 词元已由 bigram_terms 做过字符白名单过滤，无注入风险；
/// 额外加引号是双保险。
pub fn build_match_query(query: &str) -> Option<String> {
    let terms = bigram_terms(query);
    if terms.is_empty() {
        return None;
    }
    Some(
        terms
            .iter()
            .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join(" AND "),
    )
}

/// 写入一条 OCR 记录（ocr_docs + ocr_fts 同步）。
pub fn write_ocr_doc(
    conn: &Connection,
    photo_id: &str,
    ocr: &OcrImageResult,
    engine_version: &str,
) -> Result<()> {
    let now = chrono::Utc::now().to_rfc3339();
    let index_text = build_index_text(&ocr.full_text);

    // 若已有旧记录，先从 FTS 索引中删除（外部内容表需显式 'delete' 命令，
    // 且必须带上旧索引文本）
    let old: Option<(i64, String)> = conn
        .query_row(
            "SELECT rowid, text FROM ocr_docs WHERE photo_id=?1",
            rusqlite::params![photo_id],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
        )
        .ok();
    if let Some((old_rowid, old_text)) = old {
        let old_index = build_index_text(&old_text);
        conn.execute(
            "INSERT INTO ocr_fts(ocr_fts, rowid, text) VALUES('delete', ?1, ?2)",
            rusqlite::params![old_rowid, old_index],
        )?;
        conn.execute(
            "DELETE FROM ocr_docs WHERE photo_id=?1",
            rusqlite::params![photo_id],
        )?;
    }

    // 插入新记录（ocr_docs 存原文，用于展示与高亮）
    conn.execute(
        "INSERT INTO ocr_docs (photo_id, text, engine_version, created_at) VALUES (?1,?2,?3,?4)",
        rusqlite::params![photo_id, ocr.full_text, engine_version, now],
    )?;
    // 同步 FTS5 索引（外部内容表：rowid 与 ocr_docs 对齐，text 存 bigram 索引）
    let rowid: i64 = conn.query_row(
        "SELECT rowid FROM ocr_docs WHERE photo_id=?1",
        rusqlite::params![photo_id],
        |r| r.get(0),
    )?;
    conn.execute(
        "INSERT INTO ocr_fts(rowid, text) VALUES (?1, ?2)",
        rusqlite::params![rowid, index_text],
    )?;
    Ok(())
}

/// 一条全文检索命中结果。
// rename_all 与前端 App.vue 的 `interface TextHit { photoId; text; snippet; score }` 契约一致，
// 缺了它 photo_id 会序列化成 snake_case，前端读到 undefined（见 STATUS.md 已知坑）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextSearchHit {
    pub photo_id: String,
    pub text: String,
    /// 带 `<b>` 标记的高亮片段（基于原文）。
    pub snippet: String,
    /// bm25 相关度分值（越小越相关）。
    pub score: f64,
}

/// 在原文中定位关键词并生成高亮片段。
///
/// FTS5 的 `snippet()` 只能作用于索引内容（bigram 序列），无法在原文上定位。
/// 这里直接在原文上做高亮：找到查询词（不区分大小写）首次出现的位置，
/// 截取上下文窗口并插入 `<b>` 标记。
fn highlight(original: &str, query: &str, window: usize) -> String {
    let q = query.trim();
    if q.is_empty() {
        return original.chars().take(window * 2).collect();
    }
    let lower_orig = original.to_lowercase();
    let lower_q = q.to_lowercase();
    match lower_orig.find(&lower_q) {
        Some(byte_pos) => {
            // byte_pos 是 UTF-8 字节偏移，转换为字符偏移
            let char_pos = lower_orig[..byte_pos].chars().count();
            let chars: Vec<char> = original.chars().collect();
            let start = char_pos.saturating_sub(window / 2);
            let end = (char_pos + q.chars().count() + window / 2).min(chars.len());
            let prefix = if start > 0 { "…" } else { "" };
            let suffix = if end < chars.len() { "…" } else { "" };
            let head: String = chars[start..char_pos].iter().collect();
            let hit: String = chars[char_pos..char_pos + q.chars().count()].iter().collect();
            let tail: String = chars[char_pos + q.chars().count()..end].iter().collect();
            format!("{}{}<b>{}</b>{}{}", prefix, head, hit, tail, suffix)
        }
        None => {
            // 原文里没有连续匹配（可能是跨词组查询），取开头片段
            let chars: Vec<char> = original.chars().collect();
            let end = window.min(chars.len());
            chars[..end].iter().collect()
        }
    }
}

/// 图片内文字检索：FTS5 全文检索 OCR 文本。
///
/// 查询串经 bigram 切分 + AND 连接（见模块文档），中文任意子串可命中。
pub fn search_text_in_image(
    conn: &Connection,
    query: &str,
    limit: usize,
) -> Result<Vec<TextSearchHit>> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let match_query = match build_match_query(q) {
        Some(mq) => mq,
        None => return Ok(Vec::new()),
    };

    // P1-6：关联 photos 走统一可见性规则，隐藏照片的 OCR 命中不返回。
    let visible = crate::dedupe::photo_visible_where("p");
    let mut stmt = conn.prepare(&format!(
        "SELECT d.photo_id, d.text, bm25(ocr_fts) AS score \
         FROM ocr_fts JOIN ocr_docs d ON d.rowid = ocr_fts.rowid \
         JOIN photos p ON p.id = d.photo_id \
         WHERE ocr_fts MATCH ?1 AND {visible} \
         ORDER BY score LIMIT ?2",
    ))?;
    let rows = stmt.query_map(rusqlite::params![match_query, limit.clamp(1, 200)], |r| {
        let photo_id: String = r.get(0)?;
        let text: String = r.get(1)?;
        let score: f64 = r.get(2)?;
        Ok(TextSearchHit {
            snippet: highlight(&text, q, 16),
            photo_id,
            text,
            score,
        })
    })?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

/// 统计指定 engine_version 的 OCR 记录数。
pub fn count_ocr_docs(conn: &Connection, engine_version: &str) -> Result<i64> {
    conn.query_row(
        "SELECT COUNT(*) FROM ocr_docs WHERE engine_version=?1",
        rusqlite::params![engine_version],
        |r| r.get(0),
    )
}

/// 读取单张照片的 OCR 文本。
pub fn get_ocr_text(
    conn: &Connection,
    photo_id: &str,
    engine_version: &str,
) -> Result<Option<(String, String, String)>> {
    let mut stmt = conn.prepare(
        "SELECT text, engine_version, created_at FROM ocr_docs \
         WHERE photo_id=?1 AND engine_version=?2",
    )?;
    let mut rows = stmt.query(rusqlite::params![photo_id, engine_version])?;
    match rows.next()? {
        Some(row) => Ok(Some((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))),
        None => Ok(None),
    }
}

/// 按引擎批量删除 OCR 记录（P0-5 T2.1 / E3）。
///
/// 关键约束（DESIGN §0.1，最易出错处）：`ocr_fts` 是 FTS5 **外部内容表**，
/// 索引存的是 **bigram 文本**（`build_index_text`），不是原文。
/// 因此删除必须逐行 `INSERT INTO ocr_fts(ocr_fts,rowid,text) VALUES('delete',?,<bigram>)`
/// 再 `DELETE FROM ocr_docs`，且 `text` 必须是被删行的 **bigram 索引文本**——
/// **严禁**改用 FTS 单参数 rebuild 命令（会用 `ocr_docs` 原文重建索引，
/// 破坏 bigram 且不报错，T2.3 反例测试会钉死这一点）。
///
/// 每 500 行包一个事务（T2.1）。返回实际删除的 `ocr_docs` 行数。
pub fn delete_ocr_docs_by_engine(
    conn: &Connection,
    engine_version: &str,
) -> Result<usize> {
    // 先取出该引擎全部待删行的 (rowid, 原文)，原文用于现算 bigram 索引文本
    let rows: Vec<(i64, String)> = {
        let mut stmt = conn.prepare(
            "SELECT rowid, text FROM ocr_docs WHERE engine_version=?1",
        )?;
        let mut out = Vec::new();
        let r = stmt.query_map(rusqlite::params![engine_version], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })?;
        for row in r {
            out.push(row?);
        }
        out
    };

    let mut deleted = 0usize;
    for chunk in rows.chunks(500) {
        conn.execute_batch("BEGIN")?;
        for &(rowid, ref text) in chunk {
            // ① 先从 FTS 索引移除（带 bigram 索引文本，外部内容表必须）
            let index_text = build_index_text(text);
            conn.execute(
                "INSERT INTO ocr_fts(ocr_fts, rowid, text) VALUES('delete', ?1, ?2)",
                rusqlite::params![rowid, index_text],
            )?;
            // ② 再删内容表对应行（按 rowid，与本批事务精确配对）
            conn.execute(
                "DELETE FROM ocr_docs WHERE rowid=?1",
                rusqlite::params![rowid],
            )?;
        }
        conn.execute_batch("COMMIT")?;
        deleted += chunk.len();
    }
    Ok(deleted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    /// 造一张最小的照片记录（photos + files 满足外键约束）。
    fn seed_photo(conn: &Connection, id: &str) {
        let now = "2026-01-01T00:00:00Z";
        conn.execute(
            "INSERT INTO photos (id, content_hash, created_at, updated_at) VALUES (?1,?2,?3,?4)",
            rusqlite::params![id, format!("hash-{}", id), now, now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO files (id, photo_id, path, size_bytes, mtime, file_type) \
             VALUES (?1,?2,?3,?4,?5,?6)",
            rusqlite::params![
                format!("file-{}", id),
                id,
                format!("/photos/{}.jpg", id),
                100i64,
                now,
                "image/jpeg"
            ],
        )
        .unwrap();
    }

    fn result_with(text: &str) -> OcrImageResult {
        OcrImageResult {
            lines: vec![],
            full_text: text.to_string(),
            mean_score: 0.99,
        }
    }

    #[test]
    fn text_search_hit_json_keys_match_frontend_contract() {
        // 前端 App.vue 依赖 camelCase 键名（photoId/snippet），缺 rename_all 会导致
        // 文字检索结果一张卡片都不渲染（键名断裂只有运行时才暴露，vue-tsc 查不出）。
        let hit = TextSearchHit {
            photo_id: "p1".into(),
            text: "全文".into(),
            snippet: "<b>全文</b>".into(),
            score: 1.0,
        };
        let v = serde_json::to_value(&hit).unwrap();
        let mut keys: Vec<_> = v.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec!["photoId", "score", "snippet", "text"],
            "TextSearchHit JSON 键名必须与前端 interface TextHit 一致"
        );
    }

    #[test]
    fn bigram_terms_splits_chinese_and_keeps_ascii() {
        assert_eq!(
            bigram_terms("本地照片管理"),
            vec!["本地", "地照", "照片", "片管", "管理"]
        );
        assert_eq!(bigram_terms("Lumina"), vec!["lumina"]);
        assert_eq!(bigram_terms("Invoice 2026"), vec!["invoice", "2026"]);
        // 单个汉字保留
        assert_eq!(bigram_terms("中"), vec!["中"]);
        // 标点作为分隔符
        assert_eq!(bigram_terms("你好，世界"), vec!["你好", "世界"]);
    }

    #[test]
    fn match_query_uses_and_of_bigrams() {
        let q = build_match_query("照片管理").unwrap();
        assert_eq!(q, "\"照片\" AND \"片管\" AND \"管理\"");
        // 无有效字符返回 None
        assert!(build_match_query("  !!!  ").is_none());
    }

    #[test]
    fn write_then_search_finds_chinese_text() {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        seed_photo(&conn, "p1");

        write_ocr_doc(
            &conn,
            "p1",
            &result_with("Lumina 本地照片管理\n语义搜索与文字识别"),
            "v1",
        )
        .unwrap();

        // 完整词组
        let hits = search_text_in_image(&conn, "照片管理", 10).unwrap();
        assert_eq!(hits.len(), 1, "应命中 1 条，实际 {}", hits.len());
        assert_eq!(hits[0].photo_id, "p1");
        assert!(
            hits[0].snippet.contains("<b>"),
            "高亮片段应含 <b> 标记: {}",
            hits[0].snippet
        );

        // 中文子串（这是 unicode61 分词器做不到的关键能力）
        for sub in ["照片", "管理", "语义", "搜索", "本地"] {
            let hits = search_text_in_image(&conn, sub, 10).unwrap();
            assert_eq!(hits.len(), 1, "中文子串 {:?} 应命中", sub);
        }

        // ASCII 词
        let hits = search_text_in_image(&conn, "Lumina", 10).unwrap();
        assert_eq!(hits.len(), 1, "ASCII 词应命中");
    }

    #[test]
    fn chinese_substring_across_word_boundary_matches() {
        // 关键回归：unicode61 分词下「照片管理」是整词，查「照片」查不到。
        // bigram 方案必须能查到。
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        seed_photo(&conn, "p1");
        write_ocr_doc(
            &conn,
            "p1",
            &result_with("本地照片管理工具是一个很好用的软件"),
            "v1",
        )
        .unwrap();

        assert_eq!(search_text_in_image(&conn, "照片", 10).unwrap().len(), 1);
        assert_eq!(search_text_in_image(&conn, "管理工具", 10).unwrap().len(), 1);
        assert_eq!(search_text_in_image(&conn, "很好用", 10).unwrap().len(), 1);
        // 不存在的词不应命中
        assert_eq!(search_text_in_image(&conn, "不存在", 10).unwrap().len(), 0);
    }

    #[test]
    fn rewrite_replaces_old_text_in_fts_index() {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        seed_photo(&conn, "p1");

        write_ocr_doc(&conn, "p1", &result_with("旧内容 OLDWORD"), "v1").unwrap();
        assert_eq!(search_text_in_image(&conn, "OLDWORD", 10).unwrap().len(), 1);

        // 重跑覆盖：旧词必须查不到，新词能查到
        write_ocr_doc(&conn, "p1", &result_with("新内容 NEWORD"), "v1").unwrap();
        assert_eq!(
            search_text_in_image(&conn, "OLDWORD", 10).unwrap().len(),
            0,
            "覆盖后旧文本不应再命中"
        );
        assert_eq!(search_text_in_image(&conn, "NEWORD", 10).unwrap().len(), 1);
        // ocr_docs 只有一行（photo_id 是主键）
        assert_eq!(count_ocr_docs(&conn, "v1").unwrap(), 1);
    }

    #[test]
    fn search_escapes_dangerous_query_syntax() {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        seed_photo(&conn, "p1");
        write_ocr_doc(&conn, "p1", &result_with("正常文本"), "v1").unwrap();

        // 这些输入会破坏 FTS5 MATCH 语法，必须被安全转义而不是报错
        for q in ["foo OR bar", "\"", "a AND b", "NEAR(", "*"] {
            let r = search_text_in_image(&conn, q, 10);
            assert!(r.is_ok(), "查询 {:?} 不应报错: {:?}", q, r.err());
        }
        // 空查询返回空
        assert!(search_text_in_image(&conn, "   ", 10).unwrap().is_empty());
    }

    #[test]
    fn fts_index_stays_in_sync_with_content_table() {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        seed_photo(&conn, "p1");
        seed_photo(&conn, "p2");

        write_ocr_doc(&conn, "p1", &result_with("共享词"), "v1").unwrap();
        write_ocr_doc(&conn, "p2", &result_with("共享词"), "v1").unwrap();

        // FTS 行数必须等于内容表行数（外部内容表索引一致性）
        let fts: i64 = conn
            .query_row("SELECT COUNT(*) FROM ocr_fts", [], |r| r.get(0))
            .unwrap();
        let docs: i64 = conn
            .query_row("SELECT COUNT(*) FROM ocr_docs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(fts, docs, "FTS 索引行数应与内容表一致");
        assert_eq!(fts, 2);
    }

    /// T2.2 往返单测（DESIGN §0.1 必过）：
    /// 写 2 条 OCR（引擎 e1）→ 搜到 → 按引擎删除 → **搜不到** → 再写 1 条 → **又能搜到**。
    /// 同时验证 FTS 索引行数与内容表始终一致（外部内容表未被破坏）。
    #[test]
    fn delete_by_engine_roundtrip() {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        seed_photo(&conn, "p1");
        seed_photo(&conn, "p2");
        seed_photo(&conn, "p3");

        write_ocr_doc(&conn, "p1", &result_with("ALPHAONE document"), "e1").unwrap();
        write_ocr_doc(&conn, "p2", &result_with("BETATWO document"), "e1").unwrap();

        // 删除前：两条都能搜到
        assert_eq!(search_text_in_image(&conn, "ALPHAONE", 10).unwrap().len(), 1);
        assert_eq!(search_text_in_image(&conn, "BETATWO", 10).unwrap().len(), 1);
        assert_eq!(count_ocr_docs(&conn, "e1").unwrap(), 2);

        // 按引擎删除
        let removed = delete_ocr_docs_by_engine(&conn, "e1").unwrap();
        assert_eq!(removed, 2, "应删除该引擎全部 2 条");
        assert_eq!(count_ocr_docs(&conn, "e1").unwrap(), 0, "内容表该引擎清零");

        // 删除后：搜不到（若 FTS 没清干净，索引残留会让旧词仍命中 → 破坏 bigram 一致性）
        assert_eq!(search_text_in_image(&conn, "ALPHAONE", 10).unwrap().len(), 0);
        assert_eq!(search_text_in_image(&conn, "BETATWO", 10).unwrap().len(), 0);

        // FTS 行数与内容表保持一致（都不含该引擎）
        let fts: i64 = conn.query_row("SELECT COUNT(*) FROM ocr_fts", [], |r| r.get(0)).unwrap();
        let docs: i64 = conn.query_row("SELECT COUNT(*) FROM ocr_docs", [], |r| r.get(0)).unwrap();
        assert_eq!(fts, docs, "删除后 FTS 索引行数应与内容表一致");

        // 再写 1 条新引擎 → 又能搜到（证明删除没把 FTS 索引搞坏）
        write_ocr_doc(&conn, "p3", &result_with("GAMMATHREE document"), "e2").unwrap();
        assert_eq!(search_text_in_image(&conn, "GAMMATHREE", 10).unwrap().len(), 1);
        assert_eq!(search_text_in_image(&conn, "document", 10).unwrap().len(), 1, "新引擎共享词仍可命中");
    }

    /// T2.2 边界：按引擎删除不误删其它引擎的同名文本。
    #[test]
    fn delete_by_engine_only_removes_target_engine() {
        let conn = Connection::open_in_memory().unwrap();
        db::run_migrations(&conn).unwrap();
        seed_photo(&conn, "p1");
        seed_photo(&conn, "p2");
        // p1 用 e1，p2 用 e2，文本都含 SHAREDWORD
        write_ocr_doc(&conn, "p1", &result_with("SHAREDWORD"), "e1").unwrap();
        write_ocr_doc(&conn, "p2", &result_with("SHAREDWORD"), "e2").unwrap();

        let removed = delete_ocr_docs_by_engine(&conn, "e1").unwrap();
        assert_eq!(removed, 1, "只删 e1 的 1 条");
        assert_eq!(count_ocr_docs(&conn, "e1").unwrap(), 0);
        assert_eq!(count_ocr_docs(&conn, "e2").unwrap(), 1, "e2 不受影响");
        // SHAREDWORD 仍能被 e2 那条命中
        assert_eq!(search_text_in_image(&conn, "SHAREDWORD", 10).unwrap().len(), 1);
    }

    /// T2.3 反例断言（DESIGN §0.1 红线）：生产代码里**不得**出现「外部内容表
    /// FTS 的单参数 rebuild 命令」。外部内容表 rebuild 会用 `ocr_docs` 的原文
    /// （而非 bigram 索引文本）重建索引，静默破坏中文检索且不报错。
    /// 用 `include_str!` 读本文件源码自动化钉死。
    ///
    /// 说明：危险片段是完整命令 `VALUES(` + `'rebuild'` + `)`。测试里用拼接构造
    /// 该串，使字面量在源码中不连续出现（`"VALUES('"` 与 `"rebuild')"` 分开写），
    /// 避免"搜到了自己"。真正的生产删除路径 `delete_ocr_docs_by_engine` 用的是
    /// `'delete'` 命令（带 bigram 文本），不会命中。
    #[test]
    fn no_fts_rebuild_command_in_source() {
        let src = std::include_str!("./ocr_store.rs");
        // 完整危险命令片段：单参数 rebuild 命令（上面用拼接构造，字面量不连续）
        let bad_frag = format!("VALUES('{}", "rebuild')");
        assert!(
            !src.contains(&bad_frag),
            "ocr_store.rs 出现了 FTS 单参数 rebuild 命令，会用原文重建并破坏 bigram 索引（T2.3 红线）"
        );
    }
}
