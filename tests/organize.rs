//! Integration tests for `photorg organize`.
//!
//! The vision models must not be downloaded during tests, so these
//! cover (a) the offline missing-model error path and (b) the full
//! dry-run/apply flow driven by a pre-seeded feature cache (which is
//! also how re-runs work: cached features, no inference).

use std::fs;
use std::path::Path;
use std::process::Command;

/// A tiny valid 16x16 JPEG (generated with PIL at authoring time).
const TINY_JPEG_B64: &str = "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAMCAgMCAgMDAwMEAwMEBQgFBQQEBQoHBwYIDAoMDAsKCwsNDhIQDQ4RDgsLEBYQERMUFRUVDA8XGBYUGBIUFRT/2wBDAQMEBAUEBQkFBQkUDQsNFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBT/wAARCAAQABADASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwDxKiiivzc+9P/Z";

fn decode_b64(s: &str) -> Vec<u8> {
    // Minimal standard-alphabet Base64 decoder (test fixture only).
    fn val(c: u8) -> u8 {
        match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => 0,
        }
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.chunks(4) {
        let n: u32 = chunk
            .iter()
            .fold(0u32, |acc, &c| (acc << 6) | val(c) as u32);
        let pad = chunk.iter().filter(|&&c| c == b'=').count();
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    out
}

fn write_photo(dir: &Path, name: &str) -> std::path::PathBuf {
    let path = dir.join(name);
    fs::write(&path, decode_b64(TINY_JPEG_B64)).expect("write photo");
    path
}

fn stat_key(path: &Path) -> (u64, u64) {
    let m = fs::metadata(path).expect("metadata");
    let modified = m
        .modified()
        .expect("modified")
        .duration_since(std::time::UNIX_EPOCH)
        .expect("epoch")
        .as_secs();
    (m.len(), modified)
}

/// Build one cache entry JSON for `path` with the given face spec.
fn cache_entry(path: &Path, faces_json: &str, taken: Option<&str>) -> String {
    let (size, modified) = stat_key(path);
    let name = path.file_name().unwrap().to_string_lossy();
    let taken_json = match taken {
        Some(t) => format!("\"{t}\""),
        None => "null".to_string(),
    };
    format!(
        "{{\"file_name\":\"{name}\",\"size\":{size},\"modified_unix\":{modified},\
         \"version\":1,\"width_px\":4000,\"height_px\":3000,\"taken\":{taken_json},\
         \"faces\":[{faces_json}],\"persons\":[],\"global_lap\":800.0,\"dhash\":0}}"
    )
}

fn seed_cache(dir: &Path, entries: &[String]) {
    let cache_dir = dir.join(".photorg");
    fs::create_dir_all(&cache_dir).expect("cache dir");
    let json = format!("{{\"version\":1,\"entries\":[{}]}}", entries.join(","));
    fs::write(cache_dir.join("organize-cache.json"), json).expect("write cache");
}

fn run_organize(dir: &Path, extra: &[&str]) -> std::process::Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_photorg"));
    cmd.env("PHOTORG_MODEL_DIR", dir.join("no-models"))
        .env("PHOTORG_OFFLINE", "1")
        .arg("organize");
    for a in extra {
        cmd.arg(a);
    }
    cmd.arg(dir.to_str().expect("dir utf8"));
    cmd.output().expect("run photorg")
}

fn stdout(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn missing_models_offline_is_error_and_touches_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let photo = write_photo(dir.path(), "a.jpg");
    let before = fs::read(&photo).expect("read");

    let out = run_organize(dir.path(), &[]);
    assert!(
        !out.status.success(),
        "expected failure, got: {}",
        stdout(&out)
    );
    let stderr = stderr(&out);
    assert!(
        stderr.contains("missing vision model"),
        "stderr should explain missing models, got: {stderr}"
    );
    assert_eq!(fs::read(&photo).expect("read after"), before);
    assert!(!dir.path().join("original").exists());
}

#[test]
fn dry_run_with_cache_prints_plan_and_changes_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let good = write_photo(dir.path(), "good.jpg");
    let bad = write_photo(dir.path(), "bad.jpg");
    // Good: one sharp frontal face. Bad: same face, eyes closed + low MUSIQ.
    let face_good = "{\"x\":0.4,\"y\":0.3,\"w\":0.05,\"h\":0.07,\"score\":0.9,\"frontal\":true,\
                     \"ear_left\":0.25,\"ear_right\":0.25,\"lap_var\":1000.0,\"musiq\":55.0}";
    let face_bad = "{\"x\":0.4,\"y\":0.3,\"w\":0.05,\"h\":0.07,\"score\":0.9,\"frontal\":true,\
                    \"ear_left\":0.05,\"ear_right\":0.06,\"lap_var\":1000.0,\"musiq\":22.0}";
    seed_cache(
        dir.path(),
        &[
            cache_entry(&good, face_good, None),
            cache_entry(&bad, face_bad, None),
        ],
    );

    let out = run_organize(dir.path(), &[]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let stdout = stdout(&out);
    assert!(
        stdout.contains("good.jpg -> original/, great/, people"),
        "got: {stdout}"
    );
    assert!(
        stdout.contains("bad.jpg -> original/, bad"),
        "got: {stdout}"
    );
    assert!(stdout.contains("Would organize 2"), "got: {stdout}");
    // Dry-run: no moves/copies happened.
    assert!(good.exists() && bad.exists());
    assert!(!dir.path().join("original").exists());
    assert!(!dir.path().join("great").exists());
}

#[test]
fn apply_with_cache_moves_to_original_and_copies_categories() {
    let dir = tempfile::tempdir().expect("tempdir");
    let good = write_photo(dir.path(), "good.jpg");
    let person_face = "{\"x\":0.4,\"y\":0.3,\"w\":0.05,\"h\":0.07,\"score\":0.9,\"frontal\":true,\
                       \"ear_left\":0.25,\"ear_right\":0.25,\"lap_var\":1000.0,\"musiq\":55.0}";
    seed_cache(dir.path(), &[cache_entry(&good, person_face, None)]);

    let out = run_organize(dir.path(), &["--apply"]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let stdout = stdout(&out);
    assert!(stdout.contains("Organized 1"), "got: {stdout}");

    assert!(!good.exists(), "original must be moved away from top level");
    assert!(dir.path().join("original/good.jpg").exists());
    assert!(dir.path().join("great/good.jpg").exists());
    assert!(dir.path().join("people/good.jpg").exists());

    // Re-running must not duplicate or overwrite: the photo now lives in
    // original/ and is reported as already-in-original with no changes
    // to mtimes of the copies.
    let great_mtime = fs::metadata(dir.path().join("great/good.jpg"))
        .expect("great meta")
        .modified()
        .expect("mtime");
    let _ = Command::new("true");
    let out2 = run_organize(dir.path(), &["--apply"]);
    assert!(out2.status.success(), "stderr: {}", stderr(&out2));
    assert_eq!(
        fs::metadata(dir.path().join("great/good.jpg"))
            .expect("meta2")
            .modified()
            .expect("mtime2"),
        great_mtime
    );
    assert!(!dir.path().join("great/good-2.jpg").exists());
}

const GOOD_FACE: &str =
    "{\"x\":0.4,\"y\":0.3,\"w\":0.05,\"h\":0.07,\"score\":0.9,\"frontal\":true,\
                         \"ear_left\":0.25,\"ear_right\":0.25,\"lap_var\":1000.0,\"musiq\":55.0}";

#[test]
fn second_run_with_same_stamp_skips() {
    let dir = tempfile::tempdir().expect("tempdir");
    let good = write_photo(dir.path(), "good.jpg");
    seed_cache(dir.path(), &[cache_entry(&good, GOOD_FACE, None)]);

    let out = run_organize(dir.path(), &["--apply"]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    // Stamp + manifest written by the successful apply.
    let meta =
        fs::read_to_string(dir.path().join(".photorg/organize-meta.json")).expect("meta written");
    assert!(
        meta.contains(env!("CARGO_PKG_VERSION")),
        "meta should carry current version, got: {meta}"
    );
    assert!(dir.path().join(".photorg/organize-manifest.json").exists());

    // Same version again: explicit skip, exit 0.
    let out2 = run_organize(dir.path(), &[]);
    assert!(out2.status.success(), "stderr: {}", stderr(&out2));
    assert!(
        stdout(&out2).contains("Already organized"),
        "got: {}",
        stdout(&out2)
    );
}

#[test]
fn stale_stamp_reconciles_category_only_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    // keep.jpg already in original/; extra.jpg only in great/ (different
    // bytes = different content hash).
    let original = dir.path().join("original");
    let great = dir.path().join("great");
    fs::create_dir_all(&original).expect("original dir");
    fs::create_dir_all(&great).expect("great dir");
    let keep = write_photo(&original, "keep.jpg");
    let mut extra_bytes = decode_b64(TINY_JPEG_B64);
    for b in extra_bytes.iter_mut().skip(300).take(16) {
        *b ^= 0xFF;
    }
    let extra = great.join("extra.jpg");
    fs::write(&extra, &extra_bytes).expect("write extra");

    seed_cache(
        dir.path(),
        &[
            cache_entry(&keep, GOOD_FACE, None),
            cache_entry(&extra, GOOD_FACE, None),
        ],
    );
    // Stale stamp from an older tool version.
    fs::write(
        dir.path().join(".photorg/organize-meta.json"),
        "{\"tool_version\":\"0.1.0\",\"feature_version\":1,\"rules_version\":1,\"organized_at_unix\":1}",
    )
    .expect("write stale meta");

    // Dry-run: adoption is planned, nothing copied yet.
    let dry = run_organize(dir.path(), &[]);
    assert!(dry.status.success(), "stderr: {}", stderr(&dry));
    let out = stdout(&dry);
    assert!(out.contains("ADOPT"), "got: {out}");
    assert!(!original.join("extra.jpg").exists());

    // Apply: extra.jpg adopted into original/, stamp updated.
    let applied = run_organize(dir.path(), &["--apply"]);
    assert!(applied.status.success(), "stderr: {}", stderr(&applied));
    assert!(original.join("extra.jpg").exists());
    assert!(extra.exists(), "source category copy must be retained");
    let meta = fs::read_to_string(dir.path().join(".photorg/organize-meta.json")).expect("meta");
    assert!(
        meta.contains(env!("CARGO_PKG_VERSION")),
        "meta should be updated to current version, got: {meta}"
    );

    // And now the folder counts as organized.
    let again = run_organize(dir.path(), &[]);
    assert!(again.status.success());
    assert!(stdout(&again).contains("Already organized"));
}
