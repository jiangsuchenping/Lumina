//! 内容哈希：文件的稳定身份（content_hash）。
//! 路径只是当前位置，内容相同 = 同一张照片（SKILL.md schema 原则 1）。

use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

const CHUNK: usize = 1024 * 1024; // 1 MiB 流式读取，避免大文件占满内存

/// 计算文件 SHA-256，返回 64 位小写十六进制。
pub fn file_sha256(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn hash_known_content() {
        let dir = std::env::temp_dir().join(format!("lumina-hash-test-{}", ulid::Ulid::new()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("a.bin");
        let mut w = File::create(&f).unwrap();
        w.write_all(b"abc").unwrap();
        drop(w);

        // SHA-256("abc") 已知值
        assert_eq!(
            file_sha256(&f).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
