use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use chrono::NaiveDateTime;
use exif::{Exif, In, Reader, Tag, Value};

/// Extract the "date taken" (wall-clock, as stored) from image metadata.
///
/// Priority: EXIF DateTimeOriginal -> DateTimeDigitized -> DateTime.
/// Returns `None` when the file cannot be parsed or carries no valid date —
/// callers treat that as "skip the file", never as a hard error.
pub fn date_taken(path: &Path) -> Option<NaiveDateTime> {
    let exif = read_exif(path)?;

    for tag in [Tag::DateTimeOriginal, Tag::DateTimeDigitized, Tag::DateTime] {
        if let Some(field) = exif.get_field(tag, In::PRIMARY) {
            if let Some(parsed) = parse_exif_datetime(&field_value_string(field)) {
                return Some(parsed);
            }
        }
    }
    None
}

/// EXIF orientation tag (1..=8); defaults to 1 (as stored) when absent.
pub fn exif_orientation(path: &Path) -> u32 {
    let Some(exif) = read_exif(path) else {
        return 1;
    };
    let Some(field) = exif.get_field(Tag::Orientation, In::PRIMARY) else {
        return 1;
    };
    match &field.value {
        Value::Short(v) => v.first().copied().unwrap_or(1) as u32,
        Value::Long(v) => v.first().copied().unwrap_or(1),
        other => other
            .display_as(field.tag)
            .to_string()
            .trim()
            .parse()
            .unwrap_or(1),
    }
}

/// Parse EXIF from a file, tolerating non-fatal defects (partial result).
fn read_exif(path: &Path) -> Option<Exif> {
    let file = File::open(path).ok()?;
    let mut reader = Reader::new();
    reader.continue_on_error(true);
    reader
        .read_from_container(&mut BufReader::new(&file))
        .or_else(|e| e.distill_partial_result(|_errors| {}))
        .ok()
}

/// Render an EXIF field value as a plain string (ASCII values only matter
/// for the datetime tags we read).
fn field_value_string(field: &exif::Field) -> String {
    match &field.value {
        Value::Ascii(strings) => strings
            .first()
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .unwrap_or_default(),
        Value::Undefined(bytes, _) => String::from_utf8_lossy(bytes).into_owned(),
        other => other.display_as(field.tag).to_string(),
    }
}

/// Parse an EXIF datetime string into a validated `NaiveDateTime`.
///
/// Accepts the standard `YYYY-MM-DD HH:MM:SS` form (and `YYYY:MM:DD …`
/// variants, optional fractional seconds). Rejects nonsense such as
/// `0000-00-00 00:00:00` — `chrono` rejects out-of-range fields, and we
/// additionally reject year 0.
pub fn parse_exif_datetime(raw: &str) -> Option<NaiveDateTime> {
    let cleaned: String = raw.trim().trim_matches('\0').trim().to_string();
    if cleaned.is_empty() {
        return None;
    }
    for fmt in [
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S",
        "%Y:%m:%d %H:%M:%S%.f",
        "%Y:%m:%d %H:%M:%S",
    ] {
        if let Ok(dt) = NaiveDateTime::parse_from_str(&cleaned, fmt) {
            if dt.format("%Y").to_string() == "0000" {
                return None;
            }
            return Some(dt);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_exif_datetime() {
        let dt = parse_exif_datetime("2024-01-15 10:30:45").expect("parse");
        assert_eq!(
            dt.format("%Y%m%d-%H:%M:%S").to_string(),
            "20240115-10:30:45"
        );
    }

    #[test]
    fn parses_colon_separated_date() {
        let dt = parse_exif_datetime("2024:01:15 10:30:45").expect("parse");
        assert_eq!(
            dt.format("%Y%m%d-%H:%M:%S").to_string(),
            "20240115-10:30:45"
        );
    }

    #[test]
    fn rejects_zero_date() {
        assert!(parse_exif_datetime("0000-00-00 00:00:00").is_none());
        assert!(parse_exif_datetime("0000:00:00 00:00:00").is_none());
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse_exif_datetime("").is_none());
        assert!(parse_exif_datetime("not a date").is_none());
        assert!(parse_exif_datetime("2024-13-40 25:61:61").is_none());
    }

    #[test]
    fn date_taken_on_non_image_is_none() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("x.jpg");
        std::fs::write(&file, b"not an image").expect("write");
        assert!(date_taken(&file).is_none());
    }
}
