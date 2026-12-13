use std::collections::HashSet;
use std::path::{Path, PathBuf};

use chrono::NaiveDateTime;

/// Extensions treated as potential image files with metadata (lowercase).
pub const ALLOWED_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "webp", "avif", "bmp", "tif", "tiff", "heic",
    "heif", // photos
    "cr2", "nef", "arw", "dng", "raf", "orf", "rw2", // RAW
];

pub fn is_allowed_extension(path: &Path) -> bool {
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => ALLOWED_EXTENSIONS
            .iter()
            .any(|allowed| ext.eq_ignore_ascii_case(allowed)),
        None => false,
    }
}

/// Length of the `YYYYMMDD-HH:MM:SS-` prefix we prepend.
const PREFIX_LEN: usize = 18; // 8 + 1 + 2+1+2+1+2 + 1

fn format_timestamp(dt: &NaiveDateTime) -> String {
    dt.format("%Y%m%d-%H:%M:%S").to_string()
}

/// Does `stem` start with a `YYYYMMDD-HH:MM:SS-` prefix (i.e. was this file
/// already renamed by photorg)?
fn stem_has_renamed_prefix(stem: &str) -> bool {
    let bytes = stem.as_bytes();
    if bytes.len() < PREFIX_LEN {
        return false;
    }
    let digit = |b: u8| b.is_ascii_digit();
    let pattern_ok = bytes[0..8].iter().all(|&b| digit(b))
        && bytes[8] == b'-'
        && digit(bytes[9])
        && digit(bytes[10])
        && bytes[11] == b':'
        && digit(bytes[12])
        && digit(bytes[13])
        && bytes[14] == b':'
        && digit(bytes[15])
        && digit(bytes[16])
        && bytes[17] == b'-';
    pattern_ok
}

/// Parse a leading `YYYYMMDD-HH:MM:SS-` prefix into a timestamp, if the
/// stem is validly prefixed (used as a taken-time fallback by `organize`).
pub fn parse_renamed_prefix(path: &Path) -> Option<NaiveDateTime> {
    let stem = path.file_stem().and_then(|s| s.to_str())?;
    if !stem_has_renamed_prefix(stem) {
        return None;
    }
    NaiveDateTime::parse_from_str(&stem[..PREFIX_LEN - 1], "%Y%m%d-%H:%M:%S").ok()
}

/// Does this path's file stem already carry a `YYYYMMDD-HH:MM:SS-` prefix?
pub fn has_renamed_prefix(path: &Path) -> bool {
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(stem_has_renamed_prefix)
        .unwrap_or(false)
}

pub enum NameOutcome {
    /// Target file name (not path) to rename to.
    Target(String),
    /// Already carries a `YYYYMMDD-HH:MM:SS-` prefix — skip, never touch again.
    AlreadyRenamed,
    /// Cannot build a name (non-UTF-8 stem/extension) — caller skips.
    UnusableName,
}

/// Build the target file name for `path` given its date taken.
pub fn target_name(path: &Path, taken: &NaiveDateTime) -> NameOutcome {
    let (Some(stem), Some(ext)) = (
        path.file_stem().and_then(|s| s.to_str()),
        path.extension().and_then(|e| e.to_str()),
    ) else {
        return NameOutcome::UnusableName;
    };
    if stem.is_empty() {
        return NameOutcome::UnusableName;
    }

    // Already renamed by us (any such prefix, whatever its timestamp):
    // skip the file — never rename it again.
    if stem_has_renamed_prefix(stem) {
        return NameOutcome::AlreadyRenamed;
    }

    let timestamp = format_timestamp(taken);
    NameOutcome::Target(format!("{timestamp}-{stem}.{ext}"))
}

/// Resolve collisions: if `target` is taken on disk in `dir` or already
/// planned (`planned` holds lowercase full file names), append `-2`, `-3`, …
/// before the extension. Never returns an existing name.
pub fn resolve_collision(dir: &Path, target: &str, planned: &HashSet<String>) -> String {
    let is_free = |candidate: &str| -> bool {
        !planned.contains(&candidate.to_lowercase())
            && dir.join(candidate).symlink_metadata().is_err()
    };
    if is_free(target) {
        return target.to_string();
    }
    let (stem, ext) = match target.rsplit_once('.') {
        Some((s, e)) => (s, Some(e)),
        None => (target, None),
    };
    for n in 2.. {
        let candidate = match ext {
            Some(e) => format!("{stem}-{n}.{e}"),
            None => format!("{stem}-{n}"),
        };
        if is_free(&candidate) {
            return candidate;
        }
    }
    unreachable!("suffix counter always finds a free name")
}

pub fn target_path(dir: &Path, file_name: &str) -> PathBuf {
    dir.join(file_name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDateTime;

    fn dt(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").expect("test datetime")
    }

    #[test]
    fn builds_standard_name_preserving_case() {
        let out = target_name(Path::new("IMG_1234.JPG"), &dt("2024-01-15 10:30:45"));
        match out {
            NameOutcome::Target(name) => {
                assert_eq!(name, "20240115-10:30:45-IMG_1234.JPG");
            }
            _ => panic!("expected Target"),
        }
    }

    #[test]
    fn already_prefixed_with_same_timestamp_is_idempotent() {
        let out = target_name(
            Path::new("20240115-10:30:45-IMG_1234.jpg"),
            &dt("2024-01-15 10:30:45"),
        );
        assert!(matches!(out, NameOutcome::AlreadyRenamed));
    }

    #[test]
    fn any_existing_prefix_is_skipped_even_if_timestamp_differs() {
        let out = target_name(
            Path::new("19990101-00:00:00-IMG_1234.jpg"),
            &dt("2024-01-15 10:30:45"),
        );
        assert!(matches!(out, NameOutcome::AlreadyRenamed));
        assert!(has_renamed_prefix(Path::new(
            "19990101-00:00:00-IMG_1234.jpg"
        )));
        assert!(!has_renamed_prefix(Path::new("IMG_1234.jpg")));
    }

    #[test]
    fn extension_allowlist() {
        assert!(is_allowed_extension(Path::new("a.JPG")));
        assert!(is_allowed_extension(Path::new("a.heic")));
        assert!(is_allowed_extension(Path::new("a.CR2")));
        assert!(!is_allowed_extension(Path::new("notes.txt")));
        assert!(!is_allowed_extension(Path::new("noext")));
    }

    #[test]
    fn collision_suffixes_against_planned_and_disk() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("20240115-10:30:45-IMG.jpg"), b"x").expect("write");
        let planned = HashSet::new();
        let resolved = resolve_collision(dir.path(), "20240115-10:30:45-IMG.jpg", &planned);
        assert_eq!(resolved, "20240115-10:30:45-IMG-2.jpg");

        // `-3` when `-2` is also planned.
        let mut planned = HashSet::new();
        planned.insert("20240115-10:30:45-img-2.jpg".to_string());
        let resolved = resolve_collision(dir.path(), "20240115-10:30:45-IMG.jpg", &planned);
        assert_eq!(resolved, "20240115-10:30:45-IMG-3.jpg");
    }
}
