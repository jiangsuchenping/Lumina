//! 向量存储与检索：VectorStore trait + 暴力扫描基准 + USearch HNSW 实现。
//!
//! 设计（ADR-002 + 方案 v2.0）：
//! - 暴力扫描：正确性基准，小库（<1万）默认，无额外依赖。
//! - USearch：Apache-2.0，HNSW + i8 量化，10万级主力，索引可持久化。
//! - 两者共用同一套 embeddings 表（vector BLOB，f32 小端），可互相校验。
//! - 向量均为 L2 归一化，相似度 = 点积，Top-K 用最小堆。

use serde::Serialize;

/// 检索结果。
// rename_all 与前端 App.vue 的 `interface SearchHit { photoId; score }` 契约一致，
// 缺了它 photo_id 会序列化成 snake_case，前端读到 undefined（见 STATUS.md 已知坑）。
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub photo_id: String,
    pub score: f32,
}

/// 向量记录：photo_id + 512 维归一化向量。
#[derive(Debug, Clone)]
pub struct VecRecord {
    pub photo_id: String,
    pub vector: Vec<f32>,
}

/// 向量存储抽象。
pub trait VectorStore {
    /// 构建/加载索引。
    fn build(&mut self, records: &[VecRecord]) -> Result<(), String>;
    /// 检索 Top-K（按余弦相似度降序）。
    fn search(&self, query: &[f32], top_k: usize) -> Result<Vec<SearchHit>, String>;
    /// 实现名称（用于日志/前端显示）。
    fn name(&self) -> &'static str;
}

/// 暴力扫描实现：精度 100%，作为正确性基准与小库默认。
pub struct BruteForceStore {
    records: Vec<VecRecord>,
}

impl Default for BruteForceStore {
    fn default() -> Self {
        Self { records: Vec::new() }
    }
}

impl VectorStore for BruteForceStore {
    fn build(&mut self, records: &[VecRecord]) -> Result<(), String> {
        self.records = records.to_vec();
        Ok(())
    }

    fn search(&self, query: &[f32], top_k: usize) -> Result<Vec<SearchHit>, String> {
        if query.is_empty() {
            return Err("查询向量为空".to_string());
        }
        if top_k == 0 {
            return Ok(Vec::new());
        }
        let mut scored: Vec<SearchHit> = self
            .records
            .iter()
            .map(|r| {
                // L2 归一化向量 → 点积即余弦相似度
                let score: f32 = r.vector.iter().zip(query.iter()).map(|(a, b)| a * b).sum();
                SearchHit { photo_id: r.photo_id.clone(), score }
            })
            .collect();
        // 降序，score 相同时按 id 稳定排序（保证可复现）
        scored.sort_by(|a, b| {
            b.score.total_cmp(&a.score).then_with(|| a.photo_id.cmp(&b.photo_id))
        });
        scored.truncate(top_k);
        Ok(scored)
    }

    fn name(&self) -> &'static str {
        "brute-force"
    }
}

/// USearch HNSW 索引实现（Apache-2.0）。
///
/// 向量已 L2 归一化，用 Cos 度量（距离=1-cos相似度），score = 1 - distance。
/// i8 标量量化（内存降到 1/4，10 万×512 维约 50MB）。
/// key 为 u64 序号，通过 keys 向量映射回 photo_id（索引重建时持久化映射）。
pub struct USearchStore {
    index: usearch::Index,
    keys: Vec<String>, // key(u64 下标) → photo_id
}

impl USearchStore {
    /// 新建一个空索引（dim 必须与向量维度一致）。
    pub fn new(dim: usize, quantized: bool) -> Result<Self, String> {
        use usearch::{IndexOptions, MetricKind, ScalarKind};
        let options = IndexOptions {
            dimensions: dim,
            metric: MetricKind::Cos,
            quantization: if quantized { ScalarKind::I8 } else { ScalarKind::F32 },
            connectivity: 16,
            expansion_add: 128,
            expansion_search: 64,
            multi: false,
        };
        let index = usearch::Index::new(&options)
            .map_err(|e| format!("创建 USearch 索引失败: {}", e))?;
        Ok(Self { index, keys: Vec::new() })
    }

    /// 保存索引 + key 映射到目录（两个文件）。
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("创建索引目录失败: {}", e))?;
        let index_path = dir.join("hnsw.usearch");
        let keys_path = dir.join("keys.json");
        self.index
            .save(&index_path.to_string_lossy())
            .map_err(|e| format!("保存 USearch 索引失败: {}", e))?;
        let keys_json = serde_json::to_string(&self.keys)
            .map_err(|e| format!("序列化 key 映射失败: {}", e))?;
        std::fs::write(&keys_path, keys_json)
            .map_err(|e| format!("写入 key 映射失败: {}", e))?;
        Ok(())
    }

    /// 从目录加载索引 + key 映射。
    pub fn load(dir: &Path) -> Result<Self, String> {
        let index_path = dir.join("hnsw.usearch");
        let keys_path = dir.join("keys.json");
        if !index_path.is_file() || !keys_path.is_file() {
            return Err(format!("索引文件缺失: {}", dir.display()));
        }
        use usearch::IndexOptions;
        // Index::load 是实例方法：先按元数据构造空索引，再 load 覆盖
        let options = IndexOptions::default();
        let index = usearch::Index::new(&options)
            .map_err(|e| format!("创建索引容器失败: {}", e))?;
        index
            .load(&index_path.to_string_lossy())
            .map_err(|e| format!("加载 USearch 索引失败: {}", e))?;
        let keys_json = std::fs::read_to_string(&keys_path)
            .map_err(|e| format!("读取 key 映射失败: {}", e))?;
        let keys: Vec<String> = serde_json::from_str(&keys_json)
            .map_err(|e| format!("解析 key 映射失败: {}", e))?;
        Ok(Self { index, keys })
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

impl VectorStore for USearchStore {
    fn build(&mut self, records: &[VecRecord]) -> Result<(), String> {
        self.keys.clear();
        if records.is_empty() {
            return Ok(());
        }
        let dim = records[0].vector.len();
        self.index.reserve(records.len()).map_err(|e| format!("预留索引容量失败: {}", e))?;
        for (key, rec) in records.iter().enumerate() {
            if rec.vector.len() != dim {
                return Err(format!("向量维度不一致: {} vs {}", rec.vector.len(), dim));
            }
            self.index
                .add(key as u64, &rec.vector)
                .map_err(|e| format!("添加向量失败 (key={}): {}", key, e))?;
            self.keys.push(rec.photo_id.clone());
        }
        Ok(())
    }

    fn search(&self, query: &[f32], top_k: usize) -> Result<Vec<SearchHit>, String> {
        if query.is_empty() || top_k == 0 {
            return Ok(Vec::new());
        }
        let matches = self
            .index
            .search(query, top_k)
            .map_err(|e| format!("USearch 检索失败: {}", e))?;
        let hits = matches
            .keys
            .iter()
            .zip(matches.distances.iter())
            .filter_map(|(&key, &distance)| {
                let photo_id = self.keys.get(key as usize)?.clone();
                // USearch Cos 返回距离 = 1 - cos相似度；转回相似度
                Some(SearchHit { photo_id, score: 1.0 - distance })
            })
            .collect();
        Ok(hits)
    }

    fn name(&self) -> &'static str {
        "usearch-hnsw-i8"
    }
}

use std::path::Path;

/// 从 embeddings 表读取指定模型版本的所有向量。
pub fn load_embeddings(
    conn: &rusqlite::Connection,
    model_version: &str,
) -> Result<Vec<VecRecord>, String> {
    let mut stmt = conn
        .prepare("SELECT photo_id, vector FROM embeddings WHERE model_version=?1")
        .map_err(|e| format!("查询 embeddings 失败: {}", e))?;
    let rows = stmt
        .query_map([model_version], |row| {
            let id: String = row.get(0)?;
            let blob: Vec<u8> = row.get(1)?;
            Ok((id, blob))
        })
        .map_err(|e| format!("读取 embeddings 失败: {}", e))?;

    let mut records = Vec::new();
    for row in rows {
        let (id, blob) = row.map_err(|e| format!("解析 embedding 失败: {}", e))?;
        if blob.len() % 4 != 0 {
            return Err(format!("向量 BLOB 长度非法: {}（应为 4 的倍数）", blob.len()));
        }
        let vector: Vec<f32> = blob
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        records.push(VecRecord { photo_id: id, vector });
    }
    Ok(records)
}

/// 将 f32 向量序列化为小端 BLOB。
pub fn vector_to_blob(vector: &[f32]) -> Vec<u8> {
    let mut blob = Vec::with_capacity(vector.len() * 4);
    for &v in vector {
        blob.extend_from_slice(&v.to_le_bytes());
    }
    blob
}

/// 写入/更新一条 embedding（带 model_version，主键去重）。
pub fn upsert_embedding(
    conn: &rusqlite::Connection,
    photo_id: &str,
    model_version: &str,
    vector: &[f32],
) -> Result<(), String> {
    let blob = vector_to_blob(vector);
    conn.execute(
        "INSERT INTO embeddings (photo_id, model_version, dim, vector, normalized, created_at) \
         VALUES (?1, ?2, ?3, ?4, 1, ?5) \
         ON CONFLICT(photo_id, model_version) DO UPDATE SET vector=excluded.vector, created_at=excluded.created_at",
        rusqlite::params![photo_id, model_version, vector.len() as i64, blob, chrono::Utc::now().to_rfc3339()],
    )
    .map_err(|e| format!("写入 embedding 失败: {}", e))?;
    Ok(())
}

/// 统计已向量化数量。
pub fn count_embeddings(conn: &rusqlite::Connection, model_version: &str) -> Result<i64, String> {
    conn.query_row(
        "SELECT COUNT(*) FROM embeddings WHERE model_version=?1",
        [model_version],
        |r| r.get(0),
    )
    .map_err(|e| format!("统计 embeddings 失败: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: &str, v: Vec<f32>) -> VecRecord {
        VecRecord { photo_id: id.to_string(), vector: v }
    }

    #[test]
    fn search_hit_json_keys_match_frontend_contract() {
        // 前端 App.vue 依赖 camelCase 键名（photoId），缺 rename_all 会导致
        // 搜索结果一张卡片都不渲染（键名断裂只有运行时才暴露，vue-tsc 查不出）。
        let hit = SearchHit { photo_id: "p1".into(), score: 0.9 };
        let v = serde_json::to_value(&hit).unwrap();
        assert_eq!(
            v.as_object().unwrap().keys().collect::<Vec<_>>(),
            vec!["photoId", "score"],
            "SearchHit JSON 键名必须与前端 interface SearchHit 一致"
        );
    }

    #[test]
    fn brute_force_returns_top_k_sorted() {
        let mut store = BruteForceStore::default();
        store.build(&[
            rec("a", vec![1.0, 0.0]),
            rec("b", vec![0.0, 1.0]),
            rec("c", vec![0.7, 0.7]),
        ]).unwrap();
        let hits = store.search(&[1.0, 0.0], 2).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].photo_id, "a");
        assert!(hits[0].score >= hits[1].score);
    }

    #[test]
    fn brute_force_empty_query_rejected() {
        let store = BruteForceStore::default();
        assert!(store.search(&[], 5).is_err());
    }

    #[test]
    fn brute_force_top_k_zero() {
        let mut store = BruteForceStore::default();
        store.build(&[rec("a", vec![1.0])]).unwrap();
        assert!(store.search(&[1.0], 0).unwrap().is_empty());
    }

    #[test]
    fn blob_roundtrip() {
        let v = vec![1.0f32, -2.5, 0.0, 3.14159];
        let blob = vector_to_blob(&v);
        assert_eq!(blob.len(), 16);
        let back: Vec<f32> = blob
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        assert_eq!(back, v);
    }

    #[test]
    fn usearch_matches_brute_force_top1() {
        // 用归一化向量验证 HNSW 检索与暴力扫描一致
        let records = vec![
            rec("a", vec![1.0, 0.0, 0.0]),
            rec("b", vec![0.0, 1.0, 0.0]),
            rec("c", vec![0.0, 0.0, 1.0]),
            rec("d", vec![0.577, 0.577, 0.577]),
        ];
        let mut brute = BruteForceStore::default();
        brute.build(&records).unwrap();
        let mut usearch = USearchStore::new(3, false).unwrap();
        usearch.build(&records).unwrap();

        let queries = [vec![1.0, 0.0, 0.0], vec![0.0, 1.0, 0.0], vec![0.6, 0.6, 0.5]];
        for q in queries {
            let b = brute.search(&q, 1).unwrap();
            let u = usearch.search(&q, 1).unwrap();
            assert_eq!(b[0].photo_id, u[0].photo_id, "暴力与 HNSW Top-1 应一致 (query={:?})", q);
        }
    }

    #[test]
    fn usearch_quantized_i8_build_and_search() {
        let records = vec![rec("a", vec![1.0, 0.0]), rec("b", vec![0.0, 1.0])];
        let mut store = USearchStore::new(2, true).unwrap();
        store.build(&records).unwrap();
        let hits = store.search(&[1.0, 0.0], 2).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].photo_id, "a");
    }

    #[test]
    fn upsert_and_load_embeddings() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        // 只建测试需要的最小表
        conn.execute_batch(
            "CREATE TABLE photos (id TEXT PRIMARY KEY, content_hash TEXT, display_name TEXT, width INT, height INT, taken_at TEXT, primary_file_id TEXT, updated_at TEXT, created_at TEXT); \
             CREATE TABLE embeddings (photo_id TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE, model_version TEXT NOT NULL, dim INTEGER NOT NULL, vector BLOB NOT NULL, quantized_i8 BLOB, normalized INTEGER DEFAULT 1, created_at TEXT NOT NULL, PRIMARY KEY (photo_id, model_version));"
        ).unwrap();
        conn.execute("INSERT INTO photos (id) VALUES ('p1')", []).unwrap();
        upsert_embedding(&conn, "p1", "v1", &[1.0, 0.0]).unwrap();
        upsert_embedding(&conn, "p1", "v1", &[0.5, 0.5]).unwrap(); // 覆盖
        let rows = load_embeddings(&conn, "v1").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].vector, vec![0.5, 0.5]);
        assert_eq!(count_embeddings(&conn, "v1").unwrap(), 1);
    }
}
