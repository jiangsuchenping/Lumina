//! EXIF 提取：从图片读取拍摄时间、相机、GPS 等元数据。
//! 任何字段解析失败都不阻断照片入库——EXIF 是增强信息，不是身份。

use exif::{Exif, In, Tag};
use serde_json::{json, Map, Value};
use std::path::Path;

/// 从文件提取的精简元数据（写入 photos 关键字段 + metadata.exif_json）
#[derive(Debug, Default, Clone)]
pub struct PhotoMeta {
    pub taken_at: Option<String>,   // ISO 8601，从 DateTimeOriginal 转换
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens_model: Option<String>,
    pub iso: Option<i64>,
    pub aperture: Option<f64>,
    pub shutter: Option<String>,
    pub focal_length: Option<f64>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

impl PhotoMeta {
    /// 序列化为 JSON 存入 metadata.exif_json
    pub fn to_json(&self) -> String {
        let mut m = Map::new();
        if let Some(v) = &self.camera_make { m.insert("make".into(), json!(v)); }
        if let Some(v) = &self.camera_model { m.insert("model".into(), json!(v)); }
        if let Some(v) = &self.lens_model { m.insert("lens".into(), json!(v)); }
        if let Some(v) = self.iso { m.insert("iso".into(), json!(v)); }
        if let Some(v) = self.aperture { m.insert("aperture".into(), json!(v)); }
        if let Some(v) = &self.shutter { m.insert("shutter".into(), json!(v)); }
        if let Some(v) = self.focal_length { m.insert("focal_length".into(), json!(v)); }
        if let Some(v) = self.width { m.insert("width".into(), json!(v)); }
        if let Some(v) = self.height { m.insert("height".into(), json!(v)); }
        serde_json::to_string(&Value::Object(m)).unwrap_or_else(|_| "{}".into())
    }
}

/// 读取文件 EXIF。解析失败返回默认值（不报错）。
pub fn read_meta(path: &Path) -> PhotoMeta {
    let mut result = PhotoMeta::default();
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(_) => return result,
    };
    let mut buf = std::io::BufReader::new(file);
    let exif = match exif::Reader::new().read_from_container(&mut buf) {
        Ok(e) => e,
        Err(_) => return result,
    };

    result.taken_at = text_field(&exif, Tag::DateTimeOriginal)
        .and_then(|s| normalize_datetime(&s));
    result.camera_make = text_field(&exif, Tag::Make);
    result.camera_model = text_field(&exif, Tag::Model);
    result.lens_model = text_field(&exif, Tag::LensModel);
    // kamadak-exif 0.6 将 ISOSpeedRatings 改名为 PhotographicSensitivity
    result.iso = rational_field(&exif, Tag::PhotographicSensitivity)
        .or_else(|| rational_field(&exif, Tag::ISOSpeed))
        .map(|v| v as i64);
    result.aperture = rational_field(&exif, Tag::FNumber);
    result.shutter = text_field(&exif, Tag::ExposureTime);
    result.focal_length = rational_field(&exif, Tag::FocalLength);
    result.width = uint_field(&exif, Tag::ImageWidth);
    result.height = uint_field(&exif, Tag::ImageLength);

    if let (Some(lat), Some(lon)) = (gps_value(&exif, true), gps_value(&exif, false)) {
        result.latitude = Some(lat);
        result.longitude = Some(lon);
    }
    result
}

fn text_field(exif: &Exif, tag: Tag) -> Option<String> {
    exif.get_field(tag, In::PRIMARY)
        .map(|f| f.display_value().to_string().trim().to_string())
        .filter(|s| !s.is_empty())
}

fn rational_field(exif: &Exif, tag: Tag) -> Option<f64> {
    use exif::Value;
    match exif.get_field(tag, In::PRIMARY).map(|f| &f.value) {
        Some(Value::Rational(r)) => r.first().map(|x| x.to_f64()),
        Some(Value::SRational(r)) => r.first().map(|x| x.to_f64()),
        Some(Value::Short(v)) => v.first().map(|x| *x as f64),
        Some(Value::Long(v)) => v.first().map(|x| *x as f64),
        _ => None,
    }
}

fn uint_field(exif: &Exif, tag: Tag) -> Option<u32> {
    rational_field(exif, tag).map(|v| v as u32)
}

/// GPS 度分秒 → 十进制度。is_lat=true 取纬度，false 取经度。
fn gps_value(exif: &Exif, is_lat: bool) -> Option<f64> {
    use exif::Value;
    let (coord_tag, ref_tag) = if is_lat {
        (Tag::GPSLatitude, Tag::GPSLatitudeRef)
    } else {
        (Tag::GPSLongitude, Tag::GPSLongitudeRef)
    };
    let coords = match exif.get_field(coord_tag, In::PRIMARY).map(|f| &f.value) {
        Some(Value::Rational(r)) if r.len() >= 3 => r,
        _ => return None,
    };
    let deg = coords[0].to_f64();
    let min = coords[1].to_f64() / 60.0;
    let sec = coords[2].to_f64() / 3600.0;
    let mut value = deg + min + sec;

    if let Some(Value::Ascii(refs)) = exif.get_field(ref_tag, In::PRIMARY).map(|f| &f.value) {
        if let Some(r) = refs.first().and_then(|b| std::str::from_utf8(b).ok()) {
            if r.eq_ignore_ascii_case("S") || r.eq_ignore_ascii_case("W") {
                value = -value;
            }
        }
    }
    Some(value)
}

/// "2024:01:15 10:30:00" → "2024-01-15T10:30:00"（SQLite 友好 ISO 8601）。
///
/// 严格校验：EXIF DateTimeOriginal 标准形如 `YYYY:MM:DD HH:MM:SS`。
/// 任何带引号、残缺日期、非数字的脏值（如 `'"2026-03-0T 11:14:3'`）一律拒绝，
/// 返回 None，避免脏时间戳入库污染前端年份导航。
fn normalize_datetime(s: &str) -> Option<String> {
    let s = s.trim();
    if s.len() < 19 {
        return None;
    }
    // EXIF 标准形：YYYY:MM:DD HH:MM:SS（固定 19 字符，定长无时区）
    let ok_shape = s.len() == 19
        && s.as_bytes()[4] == b':'
        && s.as_bytes()[7] == b':'
        && s.as_bytes()[10] == b' '
        && s.as_bytes()[13] == b':'
        && s.as_bytes()[16] == b':'
        && s[0..4].chars().all(|c| c.is_ascii_digit())
        && s[5..7].chars().all(|c| c.is_ascii_digit())
        && s[8..10].chars().all(|c| c.is_ascii_digit())
        && s[11..13].chars().all(|c| c.is_ascii_digit())
        && s[14..16].chars().all(|c| c.is_ascii_digit())
        && s[17..19].chars().all(|c| c.is_ascii_digit());
    if !ok_shape {
        return None;
    }
    let date = &s[0..10].replace(':', "-");
    let time = &s[11..19];
    Some(format!("{}T{}", date, time))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datetime_normalization() {
        assert_eq!(
            normalize_datetime("2024:01:15 10:30:00"),
            Some("2024-01-15T10:30:00".into())
        );
        assert_eq!(normalize_datetime("bad"), None);
    }

    #[test]
    fn datetime_rejects_dirty_values() {
        // 带引号 + 残缺日期的脏值（实机取证发现的真实坏例）
        assert_eq!(normalize_datetime("\"2026-03-0T 11:14:3"), None);
        assert_eq!(normalize_datetime("'2024:01:15 10:30:00'"), None);
        // 含时区后缀（非常规定长）也拒绝
        assert_eq!(normalize_datetime("2024:01:15 10:30:00+08:00"), None);
        // 非数字月份
        assert_eq!(normalize_datetime("2024:XX:15 10:30:00"), None);
    }
}
