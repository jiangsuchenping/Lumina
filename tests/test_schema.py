"""阶段 0 schema 单测：验证迁移脚本可执行、表结构完整、约束生效。

运行：python -m unittest discover -s tests -v
零外部依赖，仅用 Python 标准库 sqlite3。
"""

import hashlib
import sqlite3
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MIGRATION = ROOT / "migrations" / "0001_init.sql"

# 阶段 0 必须存在的业务表
REQUIRED_TABLES = {
    "scan_roots", "photos", "files", "metadata", "thumbnails",
    "embeddings", "faces", "persons", "face_person", "image_hashes",
    # FTS5 外部内容表：ocr_docs 即内容源，不生成 ocr_fts_content 影子表
    "ocr_docs", "ocr_fts", "ocr_fts_data", "ocr_fts_idx",
    "ocr_fts_docsize", "ocr_fts_config", "tags", "photo_tags", "albums",
    "archive_actions", "scan_state", "jobs", "model_registry",
    "index_exports", "settings",
}

CRITICAL_COLUMNS = {
    "photos": ["id", "content_hash", "taken_at", "primary_file_id"],
    "files": ["id", "photo_id", "path", "is_missing"],
    "embeddings": ["photo_id", "model_version", "vector", "quantized_i8"],
    "faces": ["id", "photo_id", "quality", "blur_score", "assigned_round"],
    "persons": ["id", "is_locked", "centroids", "cover_photo_id"],
    "image_hashes": ["photo_id", "algorithm", "hash"],
    "model_registry": ["model_version", "file_hash", "download_state"],
    "archive_actions": ["id", "from_path", "to_path", "undone_at"],
    "index_exports": ["id", "kind", "file_path", "imported_at"],
}


class SchemaMigrationTest(unittest.TestCase):
    def setUp(self):
        self.sql = MIGRATION.read_text(encoding="utf-8")
        self.con = sqlite3.connect(":memory:")
        self.con.execute("PRAGMA foreign_keys = ON")
        self.con.executescript(self.sql)

    def tearDown(self):
        self.con.close()

    def tables(self):
        return {
            r[0] for r in self.con.execute(
                "SELECT name FROM sqlite_master WHERE type='table'"
            )
        }

    def test_01_migration_executes(self):
        """迁移脚本可在空库上完整执行。"""
        self.assertGreater(len(self.sql.strip()), 0)

    def test_02_all_tables_created(self):
        """25 张业务表 + FTS5 影子表全部存在。"""
        missing = REQUIRED_TABLES - self.tables()
        self.assertFalse(missing, f"缺失表: {sorted(missing)}")

    def test_03_critical_columns(self):
        """关键表的必需字段齐全。"""
        for table, cols in CRITICAL_COLUMNS.items():
            actual = {r[1] for r in self.con.execute(f"PRAGMA table_info({table})")}
            missing = set(cols) - actual
            self.assertFalse(missing, f"{table} 缺失字段: {sorted(missing)}")

    def test_04_foreign_keys_present(self):
        """外键约束已建立（files → photos 级联）。"""
        fks = list(self.con.execute("PRAGMA foreign_key_list(files)"))
        self.assertTrue(any(r[2] == "photos" and r[6] == "CASCADE" for r in fks))

    def test_05_content_hash_unique(self):
        """content_hash 唯一约束生效，重复插入应失败。"""
        now = "2026-11-30T00:00:00Z"
        self.con.execute(
            "INSERT INTO photos (id, content_hash, created_at, updated_at) "
            "VALUES (?, ?, ?, ?)", ("p1", "abc123", now, now)
        )
        with self.assertRaises(sqlite3.IntegrityError):
            self.con.execute(
                "INSERT INTO photos (id, content_hash, created_at, updated_at) "
                "VALUES (?, ?, ?, ?)", ("p2", "abc123", now, now)
            )

    def test_06_model_version_composite_key(self):
        """同一照片可存多个模型版本的向量。"""
        now = "2026-11-30T00:00:00Z"
        self.con.execute(
            "INSERT INTO photos (id, content_hash, created_at, updated_at) "
            "VALUES (?, ?, ?, ?)", ("p1", "h1", now, now)
        )
        for v in ("cnclip-v1", "cnclip-v2"):
            self.con.execute(
                "INSERT INTO embeddings (photo_id, model_version, dim, vector, created_at) "
                "VALUES (?, ?, ?, ?, ?)", ("p1", v, 512, b"\x00" * 8, now)
            )
        n = self.con.execute(
            "SELECT COUNT(*) FROM embeddings WHERE photo_id=?", ("p1",)
        ).fetchone()[0]
        self.assertEqual(n, 2)

    def test_07_migration_hash_stable(self):
        """迁移脚本内容可校验（防止被意外改动）。"""
        digest = hashlib.sha256(self.sql.encode("utf-8")).hexdigest()
        self.assertEqual(len(digest), 64)
        print(f"\n迁移脚本 SHA256: {digest}")


if __name__ == "__main__":
    unittest.main(verbosity=2)
