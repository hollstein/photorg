use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn photorg(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_photorg"))
        .args(args)
        .output()
        .expect("run photorg")
}

fn stdout(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Build a minimal JPEG carrying an EXIF APP1 segment.
///
/// `original`/`digitized`/`modified` are EXIF datetime strings
/// (e.g. "2024:01:15 10:30:45"); `None` omits that tag.
fn jpeg_with_exif(
    original: Option<&str>,
    digitized: Option<&str>,
    modified: Option<&str>,
) -> Vec<u8> {
    // Collect (tag, value) pairs.
    let mut ifd0: Vec<(u16, TagValue)> = Vec::new();
    let mut exif_ifd: Vec<(u16, TagValue)> = Vec::new();
    if let Some(v) = modified {
        ifd0.push((0x0132, TagValue::Ascii(ascii_bytes(v))));
    }
    if let Some(v) = original {
        exif_ifd.push((0x9003, TagValue::Ascii(ascii_bytes(v))));
    }
    if let Some(v) = digitized {
        exif_ifd.push((0x9004, TagValue::Ascii(ascii_bytes(v))));
    }
    let has_exif_ifd = !exif_ifd.is_empty();
    if has_exif_ifd {
        ifd0.push((0x8769, TagValue::Long)); // offset patched below
    }
    ifd0.sort_by_key(|(tag, _)| *tag);
    exif_ifd.sort_by_key(|(tag, _)| *tag);

    // Layout (little-endian TIFF): header(8) | IFD0 | EXIF IFD | string data
    let ifd0_size = 2 + ifd0.len() * 12 + 4;
    let exif_start = 8 + ifd0_size;
    let exif_size = if has_exif_ifd {
        2 + exif_ifd.len() * 12 + 4
    } else {
        0
    };
    let mut data_start = (exif_start + exif_size) as u32;

    let mut strings: Vec<u8> = Vec::new();
    let mut alloc = |bytes: &[u8]| -> u32 {
        let offset = data_start;
        strings.extend_from_string(bytes);
        data_start += bytes.len() as u32;
        offset
    };

    // Pre-assign string offsets in entry order (IFD0 first, then EXIF IFD).
    let ifd0_offsets: Vec<Option<u32>> = ifd0
        .iter()
        .map(|(_, v)| match v {
            TagValue::Ascii(b) => Some(alloc(b)),
            TagValue::Long => None,
        })
        .collect();
    let exif_offsets: Vec<Option<u32>> = exif_ifd
        .iter()
        .map(|(_, v)| match v {
            TagValue::Ascii(b) => Some(alloc(b)),
            TagValue::Long => None,
        })
        .collect();

    let mut tiff: Vec<u8> = Vec::new();
    tiff.extend_from_slice(b"II");
    tiff.extend_from_slice(&42u16.to_le_bytes());
    tiff.extend_from_slice(&8u32.to_le_bytes()); // first IFD offset

    let write_ifd = |tiff: &mut Vec<u8>, entries: &[(u16, TagValue)], offsets: &[Option<u32>]| {
        tiff.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        for (i, (tag, value)) in entries.iter().enumerate() {
            tiff.extend_from_slice(&tag.to_le_bytes());
            match value {
                TagValue::Ascii(bytes) => {
                    tiff.extend_from_slice(&2u16.to_le_bytes()); // ASCII
                    tiff.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
                    let off = offsets[i].expect("ascii offset");
                    tiff.extend_from_slice(&off.to_le_bytes());
                }
                TagValue::Long => {
                    tiff.extend_from_slice(&4u16.to_le_bytes()); // LONG
                    tiff.extend_from_slice(&1u32.to_le_bytes());
                    let val = if *tag == 0x8769 { exif_start as u32 } else { 0 };
                    tiff.extend_from_slice(&val.to_le_bytes());
                }
            }
        }
        tiff.extend_from_slice(&0u32.to_le_bytes()); // next IFD
    };

    write_ifd(&mut tiff, &ifd0, &ifd0_offsets);
    if has_exif_ifd {
        write_ifd(&mut tiff, &exif_ifd, &exif_offsets);
    }
    tiff.extend_from_slice(&strings);

    // Wrap TIFF in a minimal JPEG: SOI + APP1("Exif\0\0" + TIFF) + EOI.
    let mut app1: Vec<u8> = Vec::new();
    app1.extend_from_slice(b"Exif\x00\x00");
    app1.extend_from_slice(&tiff);
    let seg_len = (app1.len() + 2) as u16;

    let mut jpeg: Vec<u8> = Vec::new();
    jpeg.extend_from_slice(&[0xFF, 0xD8]);
    jpeg.extend_from_slice(&[0xFF, 0xE1]);
    jpeg.extend_from_slice(&seg_len.to_be_bytes()); // JPEG segment lengths are big-endian
    jpeg.extend_from_slice(&app1);
    jpeg.extend_from_slice(&[0xFF, 0xD9]);
    jpeg
}

enum TagValue {
    Ascii(Vec<u8>),
    Long,
}

trait ExtendFromString {
    fn extend_from_string(&mut self, bytes: &[u8]);
}
impl ExtendFromString for Vec<u8> {
    fn extend_from_string(&mut self, bytes: &[u8]) {
        self.extend_from_slice(bytes);
    }
}

fn ascii_bytes(s: &str) -> Vec<u8> {
    let mut v = s.as_bytes().to_vec();
    v.push(0);
    v
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, bytes).expect("write fixture");
    path
}

#[test]
fn dry_run_prints_plan_and_changes_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = write(
        dir.path(),
        "IMG_0001.jpg",
        &jpeg_with_exif(Some("2024:01:15 10:30:45"), None, None),
    );
    write(dir.path(), "notes.txt", b"hello");
    let sub = dir.path().join("sub");
    fs::create_dir(&sub).expect("subdir");
    write(
        &sub,
        "IMG_0002.jpg",
        &jpeg_with_exif(Some("2024:01:15 10:30:45"), None, None),
    );

    let out = photorg(&["date-rename", dir.path().to_str().unwrap()]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = stdout(&out);
    assert!(
        text.contains("IMG_0001.jpg -> 20240115-10:30:45-IMG_0001.jpg"),
        "got: {text}"
    );
    assert!(text.contains("Would rename 1"), "got: {text}");
    assert!(src.exists(), "dry-run must not rename");
    assert!(!dir.path().join("20240115-10:30:45-IMG_0001.jpg").exists());
}

#[test]
fn apply_renames_and_is_idempotent() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = write(
        dir.path(),
        "IMG_0001.jpg",
        &jpeg_with_exif(Some("2024:01:15 10:30:45"), None, None),
    );

    let out = photorg(&["date-rename", "--apply", dir.path().to_str().unwrap()]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let target = dir.path().join("20240115-10:30:45-IMG_0001.jpg");
    assert!(target.exists());
    assert!(!src.exists());

    // Second run: already renamed, nothing changes, exit 0.
    let out2 = photorg(&["date-rename", "--apply", dir.path().to_str().unwrap()]);
    assert!(out2.status.success());
    let text2 = stdout(&out2);
    assert!(text2.contains("Renamed 0"), "got: {text2}");
    assert!(target.exists());
    assert!(!dir
        .path()
        .join("20240115-10:30:45-20240115-10:30:45-IMG_0001.jpg")
        .exists());
}

#[test]
fn missing_and_invalid_dates_are_skipped() {
    let dir = tempfile::tempdir().expect("tempdir");
    // Minimal JPEG without any EXIF.
    let no_exif = write(dir.path(), "noexif.jpg", &[0xFF, 0xD8, 0xFF, 0xD9]);
    let bad_date = write(
        dir.path(),
        "bad.jpg",
        &jpeg_with_exif(Some("0000:00:00 00:00:00"), None, None),
    );

    let out = photorg(&["date-rename", "--apply", dir.path().to_str().unwrap()]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(no_exif.exists() && bad_date.exists());
    let text = stdout(&out);
    assert!(text.contains("Renamed 0"), "got: {text}");
}

#[test]
fn falls_back_to_digitized_then_modified() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(
        dir.path(),
        "digitized.jpg",
        &jpeg_with_exif(None, Some("2023:06:01 08:00:00"), None),
    );
    write(
        dir.path(),
        "modified.jpg",
        &jpeg_with_exif(None, None, Some("2022:12:24 18:15:00")),
    );

    let out = photorg(&["date-rename", "--apply", dir.path().to_str().unwrap()]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(dir.path().join("20230601-08:00:00-digitized.jpg").exists());
    assert!(dir.path().join("20221224-18:15:00-modified.jpg").exists());
}

#[test]
fn single_file_input_and_uppercase_extension_and_spaces() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = write(
        dir.path(),
        "My Photo.JPG",
        &jpeg_with_exif(Some("2024:01:15 10:30:45"), None, None),
    );

    let out = photorg(&["date-rename", "--apply", src.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(dir.path().join("20240115-10:30:45-My Photo.JPG").exists());
    assert!(!src.exists());
}

#[test]
fn collision_with_existing_target_gets_suffix() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(
        dir.path(),
        "IMG.jpg",
        &jpeg_with_exif(Some("2024:01:15 10:30:45"), None, None),
    );
    // Occupies the natural target name (no EXIF itself => skipped, but blocks).
    write(dir.path(), "20240115-10:30:45-IMG.jpg", b"occupier");

    let out = photorg(&["date-rename", "--apply", dir.path().to_str().unwrap()]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(dir.path().join("20240115-10:30:45-IMG-2.jpg").exists());
    // Occupier untouched.
    assert_eq!(
        fs::read(dir.path().join("20240115-10:30:45-IMG.jpg")).unwrap(),
        b"occupier"
    );
}

#[test]
fn already_renamed_files_are_skipped_even_if_timestamp_differs() {
    let dir = tempfile::tempdir().expect("tempdir");
    // Wrong/stale prefix timestamp, but EXIF says 2024 — must NOT be renamed.
    let renamed = write(
        dir.path(),
        "19990101-00:00:00-old.jpg",
        &jpeg_with_exif(Some("2024:01:15 10:30:45"), None, None),
    );
    // Already-renamed prefix and no EXIF at all — still skipped as renamed.
    let renamed_no_exif = write(
        dir.path(),
        "20200101-01:02:03-noexif.jpg",
        &[0xFF, 0xD8, 0xFF, 0xD9],
    );

    let out = photorg(&["date-rename", "--apply", dir.path().to_str().unwrap()]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = stdout(&out);
    assert!(
        text.contains("19990101-00:00:00-old.jpg (already renamed)"),
        "got: {text}"
    );
    assert!(text.contains("Renamed 0"), "got: {text}");
    assert!(renamed.exists() && renamed_no_exif.exists());
    assert!(!dir.path().join("20240115-10:30:45-old.jpg").exists());
}

#[test]
fn missing_input_fails() {
    let out = photorg(&["date-rename", "/definitely/not/here"]);
    assert_eq!(out.status.code(), Some(1));
}
