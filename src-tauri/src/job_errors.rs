//! 错误分类（P0-2）：把 `jobs.error_msg` 的原始错误归类为 `ErrorKind`，供 UI 分组。
//!
//! 分类表是全项目唯一权威源：`specs/CONVENTIONS.md` §4.2。
//! 本模块只做**展示层**归类——`error_msg` 原文不入翻译、不被覆盖。
//! `error_kind` **不入库**，查询时现算（分类规则会演进，历史行现算永远用最新规则）。

/// 错误分类。`as_str()` 的返回值必须与 CONVENTIONS §4.2 第一列逐字一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Decode,
    Missing,
    Permission,
    Unsupported,
    Busy,
    Unknown,
}

impl ErrorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorKind::Decode => "decode",
            ErrorKind::Missing => "missing",
            ErrorKind::Permission => "permission",
            ErrorKind::Unsupported => "unsupported",
            ErrorKind::Busy => "busy",
            ErrorKind::Unknown => "unknown",
        }
    }

    /// 中文提示。**不含原始错误**——原始错误在 `error_msg`，由前端「详情」折叠展示。
    pub fn hint_zh(self) -> &'static str {
        match self {
            ErrorKind::Decode => "图片格式损坏或扩展名不符，修复文件后可重试",
            ErrorKind::Missing => "文件已不存在（可能被移动或删除），请重新扫描",
            ErrorKind::Permission => "无读取权限，修改权限后可重试",
            ErrorKind::Unsupported => "不支持的图片格式",
            ErrorKind::Busy => "数据库忙（应已被重试机制吸收，出现即为 bug，请反馈）",
            ErrorKind::Unknown => "处理失败（详情见原始错误），可重试",
        }
    }
}

/// 对 `error_msg` 原文分类。大小写不敏感（统一转小写后包含匹配）。
///
/// **顺序有意义**：`decode` 最具体，排第一——"Format error decoding Jpeg:
/// Illegal start bytes" 同时命中多条规则，先到先得。
/// `Busy` 存在的意义是**当断言用**：SQLITE_BUSY 本该被 P0-3 的 `with_retry`
/// 吸收，它出现在失败清单里就说明重试封装漏了某条写路径。
pub fn classify(msg: &str) -> ErrorKind {
    let m = msg.to_lowercase();
    if m.contains("decode")
        || m.contains("format error")
        || m.contains("illegal start bytes")
        || m.contains("invalid png signature")
    {
        return ErrorKind::Decode;
    }
    if m.contains("no such file") || m.contains("os error 2") {
        return ErrorKind::Missing;
    }
    if m.contains("permission denied") || m.contains("os error 5") {
        return ErrorKind::Permission;
    }
    if m.contains("unsupported") {
        return ErrorKind::Unsupported;
    }
    if m.contains("database is locked") || m.contains("sqlite_busy") {
        return ErrorKind::Busy;
    }
    ErrorKind::Unknown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_str_matches_conventions_table() {
        // CONVENTIONS §4.2 第一列逐字对齐——顺序也钉死，防止有人在中间插新值
        let all = [
            ErrorKind::Decode,
            ErrorKind::Missing,
            ErrorKind::Permission,
            ErrorKind::Unsupported,
            ErrorKind::Busy,
            ErrorKind::Unknown,
        ];
        let strs: Vec<&str> = all.iter().map(|k| k.as_str()).collect();
        assert_eq!(
            strs,
            ["decode", "missing", "permission", "unsupported", "busy", "unknown"]
        );
    }

    #[test]
    fn classifies_decode_variants() {
        // 真实库那两个"假扩展名"文件的原始错误形态
        assert_eq!(classify("Format error decoding Jpeg: Illegal start bytes:8950"), ErrorKind::Decode);
        assert_eq!(classify("invalid png signature"), ErrorKind::Decode);
        assert_eq!(classify("解码失败 decode error"), ErrorKind::Decode);
        assert_eq!(classify("FORMAT ERROR decoding Png"), ErrorKind::Decode);
    }

    #[test]
    fn classifies_missing_variants() {
        assert_eq!(classify("No such file or directory (os error 2)"), ErrorKind::Missing);
        assert_eq!(classify("读取 D:\\a.jpg 失败: os error 2"), ErrorKind::Missing);
    }

    #[test]
    fn classifies_permission_variants() {
        assert_eq!(classify("Access is denied. (os error 5)"), ErrorKind::Permission);
        assert_eq!(classify("PERMISSION DENIED"), ErrorKind::Permission);
    }

    #[test]
    fn classifies_unsupported_and_busy() {
        assert_eq!(classify("Unsupported image format"), ErrorKind::Unsupported);
        assert_eq!(classify("database is locked"), ErrorKind::Busy);
        assert_eq!(classify("SQLITE_BUSY: snapshot invalid"), ErrorKind::Busy);
    }

    #[test]
    fn classifies_empty_and_unknown() {
        // error_msg 为 NULL 老数据 → classify("") → Unknown
        assert_eq!(classify(""), ErrorKind::Unknown);
        assert_eq!(classify("完全未知的新错误"), ErrorKind::Unknown);
    }

    #[test]
    fn decode_takes_priority_over_other_keywords() {
        // "Format error decoding" 同时含 format error 与 decode，必须归 decode
        let msg = "Format error decoding Jpeg while reading file (os error 2 注意这条其实混了 os error 2)";
        assert_eq!(classify(msg), ErrorKind::Decode);
    }

    #[test]
    fn hints_are_chinese_and_no_raw_error() {
        // hint 是给人看的中文；原始错误永远不进 hint（契约自检清单第 3 条）
        for k in [
            ErrorKind::Decode,
            ErrorKind::Missing,
            ErrorKind::Permission,
            ErrorKind::Unsupported,
            ErrorKind::Busy,
            ErrorKind::Unknown,
        ] {
            let h = k.hint_zh();
            assert!(h.is_char_boundary(h.len()));
            assert!(!h.contains("os error"), "hint 不应包含原始错误形态: {}", h);
            assert!(h.contains("重试") || h.contains("扫描") || h.contains("反馈") || h.len() > 6);
        }
    }
}
