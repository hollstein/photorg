//! `photorg organize [--apply] <input>` — see SPECS.md.
//!
//! Moves the target folder's photos into a new `original/` subdir and
//! copies each into one or more category folders (`great/`, `bad/`,
//! `duplicates/`, `panoramas/`, `people/`, `portraits/`) based on
//! cached vision features (YuNet faces, YOLO persons, FaceMesh eyes,
//! MUSIQ sharpness) and deterministic rules. Dry-run by default.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use chrono::NaiveDateTime;
use sha2::{Digest, Sha256};

use crate::classify::{self, Category};
use crate::features::{
    OrganizeCache, OrganizeManifest, OrganizeMeta, PhotoFeatures, FEATURE_VERSION,
};
use crate::naming;
use crate::scan;
use crate::vision;

/// Extensions `organize` can decode with the `image` crate. Others
/// (HEIC/AVIF/RAW) are skipped with a reason.
const DECODABLE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "bmp", "tif", "tiff"];

fn is_decodable(path: &Path) -> bool {
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => DECODABLE_EXTENSIONS
            .iter()
            .any(|allowed| ext.eq_ignore_ascii_case(allowed)),
        None => false,
    }
}

struct Item {
    /// Current location of the photo.
    path: PathBuf,
    file_name: String,
    /// True when the photo already lives in `original/` (resume after an
    /// interrupted --apply): no move needed, only category copies.
    in_original: bool,
    /// Set when this photo was found only in a category folder during
    /// reconcile: copy it into `original/` first (on --apply).
    adopt_from: Option<PathBuf>,
    sha256: Option<String>,
    features: Option<PhotoFeatures>,
}

const CATEGORY_DIRS: [Category; 6] = [
    Category::Great,
    Category::Bad,
    Category::Duplicates,
    Category::Panoramas,
    Category::People,
    Category::Portraits,
];

pub fn run(input: &Path, apply: bool) -> u8 {
    let started = std::time::Instant::now();
    let top_files = match scan::collect_files(input) {
        Ok(files) => files,
        Err(e) => {
            eprintln!("error: {e}");
            return 1;
        }
    };
    let target_dir: PathBuf = if input.is_file() {
        input
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."))
    } else {
        input.to_path_buf()
    };

    let mut skipped = 0u32;
    let mut errors = 0u32;

    // Collect candidates: top-level photos + photos already in
    // original/ (resume), skipping unsupported extensions.
    let mut items: Vec<Item> = Vec::new();
    let mut unsupported: Vec<String> = Vec::new();
    for path in &top_files {
        let name = display_name(path);
        if is_decodable(path) {
            items.push(Item {
                path: path.clone(),
                file_name: name,
                in_original: false,
                adopt_from: None,
                sha256: None,
                features: None,
            });
        } else {
            unsupported.push(name);
        }
    }
    let top_names: HashSet<String> = items.iter().map(|i| i.file_name.clone()).collect();
    let original_dir = target_dir.join("original");
    if original_dir.is_dir() {
        if let Ok(entries) = fs::read_dir(&original_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                    continue;
                }
                let name = display_name(&path);
                if top_names.contains(&name) || !is_decodable(&path) {
                    continue;
                }
                items.push(Item {
                    path,
                    file_name: name,
                    in_original: true,
                    adopt_from: None,
                    sha256: None,
                    features: None,
                });
            }
        }
    }
    items.sort_by(|a, b| a.file_name.cmp(&b.file_name));

    // Content hashes (manifest identity + reconcile matching).
    for item in &mut items {
        item.sha256 = file_sha256(&item.path);
    }

    // Organizer stamp: decide fresh / already-organized / stale.
    let photorg_dir = target_dir.join(".photorg");
    let meta_path = photorg_dir.join("organize-meta.json");
    let manifest_path = photorg_dir.join("organize-manifest.json");
    let old_manifest = OrganizeManifest::load(&manifest_path);
    let meta = OrganizeMeta::load(&meta_path);
    let current = current_stamp();
    #[derive(PartialEq)]
    enum Mode {
        Fresh,
        Current,
        Stale,
    }
    let category_files = scan_category_files(&target_dir);
    let mode = match &meta {
        Some(m) if stamp_eq(m, &current) => Mode::Current,
        Some(m) if stamp_newer(m, &current) => {
            eprintln!(
                "error: this folder was organized by photorg {} (newer than this photorg {}); refusing to touch it",
                m.tool_version, current.tool_version
            );
            return 1;
        }
        Some(_) => Mode::Stale,
        None => {
            if items.iter().any(|i| i.in_original) || !category_files.is_empty() {
                Mode::Stale
            } else {
                Mode::Fresh
            }
        }
    };
    if mode == Mode::Current {
        let has_new_top = items.iter().any(|i| !i.in_original);
        let has_originals = items.iter().any(|i| i.in_original);
        if !has_new_top && (has_originals || category_files.is_empty()) {
            println!(
                "Already organized with photorg {} — nothing to do. Add new photos to the top level to organize them.",
                current.tool_version
            );
            eprintln!("Done in {:.1}s", started.elapsed().as_secs_f64());
            return 0;
        }
        // Same stamp but new top-level photos: only those are processed
        // below (existing originals keep their categories).
    }

    // Reconcile (stale stamp): photos that exist only in a category
    // folder are adopted — copied back into original/ on --apply — so
    // original/ is again the complete source set for re-classification.
    let mut category_file_hashes: Vec<(Category, PathBuf, Option<String>)> = Vec::new();
    if mode == Mode::Stale {
        let original_hashes: HashSet<String> =
            items.iter().filter_map(|i| i.sha256.clone()).collect();
        let mut adopted_hashes: HashSet<String> = HashSet::new();
        for (cat, path) in &category_files {
            let hash = file_sha256(path);
            category_file_hashes.push((*cat, path.clone(), hash.clone()));
            let Some(hash) = hash else { continue };
            if original_hashes.contains(&hash) || !adopted_hashes.insert(hash.clone()) {
                continue;
            }
            items.push(Item {
                path: path.clone(),
                file_name: display_name(path),
                in_original: true,
                adopt_from: Some(path.clone()),
                sha256: Some(hash),
                features: None,
            });
        }
        items.sort_by(|a, b| a.file_name.cmp(&b.file_name));
    }
    let process_all = mode != Mode::Current;

    // Load feature cache.
    let cache_path = target_dir.join(".photorg").join("organize-cache.json");
    let mut cache = OrganizeCache::load(&cache_path).unwrap_or_default();
    if cache_path.exists() && cache.entries.is_empty() {
        eprintln!(
            "warning: ignoring unreadable/old feature cache at {}",
            cache_path.display()
        );
    }

    // Fill features from cache; collect misses for model inference.
    struct Miss {
        item_idx: usize,
        size: u64,
        modified_unix: u64,
    }
    let mut misses: Vec<Miss> = Vec::new();
    for (idx, item) in items.iter_mut().enumerate() {
        let (size, modified_unix) = stat_key(&item.path);
        if let Some(f) = cache.find(&item.file_name, size, modified_unix) {
            item.features = Some(f.clone());
        } else {
            misses.push(Miss {
                item_idx: idx,
                size,
                modified_unix,
            });
        }
    }

    if !misses.is_empty() {
        eprintln!(
            "Analyzing {} photo(s) with local vision models (this can take a while; results are cached)…",
            misses.len()
        );
        match vision::ensure_models().and_then(|dir| vision::Models::load(&dir)) {
            Ok(mut models) => {
                let total = misses.len();
                for (done, miss) in misses.iter().enumerate() {
                    let item = &mut items[miss.item_idx];
                    eprintln!("  [{}/{}] {}", done + 1, total, item.file_name);
                    match models.extract(&item.path) {
                        Ok(mut feats) => {
                            feats.size = miss.size;
                            feats.modified_unix = miss.modified_unix;
                            item.features = Some(feats);
                        }
                        Err(e) => {
                            errors += 1;
                            eprintln!("ERROR {}: could not analyze ({e})", item.file_name);
                        }
                    }
                }
            }
            Err(e) => {
                eprintln!("error: {e}");
                return 1;
            }
        }
    }

    // Prune + persist cache (also on dry-run: analysis is expensive and
    // re-running must not redo it; the cache is not a photo operation).
    let keep: HashSet<&str> = items.iter().map(|i| i.file_name.as_str()).collect();
    cache
        .entries
        .retain(|e| keep.contains(e.file_name.as_str()));
    for item in &items {
        if let Some(f) = &item.features {
            if !cache
                .entries
                .iter()
                .any(|e| e.matches(&f.file_name, f.size, f.modified_unix))
            {
                cache.entries.push(f.clone());
            }
        }
    }
    cache.version = crate::features::FEATURE_VERSION;
    if let Err(e) = cache.save(&cache_path) {
        eprintln!(
            "warning: could not write feature cache {}: {e}",
            cache_path.display()
        );
    }

    // Duplicate grouping over all analyzed items.
    let timed: Vec<(usize, Option<i64>, u64)> = items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let taken = item
                .features
                .as_ref()
                .and_then(|f| f.taken.as_deref())
                .and_then(parse_taken)
                .or_else(|| naming::parse_renamed_prefix(Path::new(&item.file_name)));
            (
                i,
                taken.map(|d| d.and_utc().timestamp()),
                item.features.as_ref().map(|f| f.dhash).unwrap_or(0),
            )
        })
        .collect();
    let analyzed: Vec<(usize, Option<i64>, u64)> = items
        .iter()
        .enumerate()
        .filter(|(i, item)| item.features.is_some() && timed[*i].1.is_some())
        .map(|(i, _)| timed[i])
        .collect();
    let groups = classify::duplicate_groups(&analyzed);
    let mut loser_of: HashMap<usize, usize> = HashMap::new(); // loser idx -> winner idx
    for group in &groups {
        let winner = *group
            .iter()
            .max_by_key(|&&i| {
                items[i]
                    .features
                    .as_ref()
                    .map(classify::quality_score)
                    .unwrap_or(i64::MIN)
            })
            .unwrap_or(&group[0]);
        for &i in group {
            if i != winner {
                loser_of.insert(i, winner);
            }
        }
    }

    // Plan + execute.
    let mut organized = 0u32;
    let mut planned_targets: HashSet<(String, String)> = HashSet::new(); // (dir, lowercase name)
    for name in &unsupported {
        skipped += 1;
        println!("SKIP {name} (unsupported by organize)");
    }
    let mut cats_by_idx: HashMap<usize, Vec<Category>> = HashMap::new();
    let mut moved_names: HashMap<usize, String> = HashMap::new();
    for (idx, item) in items.iter().enumerate() {
        if !process_all && item.in_original {
            continue; // same-stamp run: existing originals keep categories
        }
        let Some(features) = &item.features else {
            continue; // already counted as error above
        };
        let is_loser = loser_of.contains_key(&idx);
        let cats = classify::categories(features, is_loser);
        let cat_names: Vec<&str> = cats.iter().map(|c| c.dir_name()).collect();
        let reason = if is_loser {
            format!("duplicate of {}", items[loser_of[&idx]].file_name)
        } else {
            let d = classify::defects(features);
            if d.is_empty() {
                String::new()
            } else {
                format!("bad: {}", d.join(", "))
            }
        };
        let suffix = if reason.is_empty() {
            String::new()
        } else {
            format!(" ({reason})")
        };
        cats_by_idx.insert(idx, cats.clone());

        if apply {
            // Progress heartbeat on stderr (the plan/result line follows
            // on stdout once this photo is done).
            eprintln!("organizing {item_name}…", item_name = item.file_name);
        }

        if !apply {
            organized += 1;
            if let Some(from) = &item.adopt_from {
                println!(
                    "ADOPT {} -> original/ (only found in a category folder)",
                    from.display()
                );
            }
            if item.in_original && item.adopt_from.is_none() {
                println!(
                    "{} -> {}{suffix} (already in original/)",
                    item.file_name,
                    cat_names.join("/, ")
                );
            } else {
                println!(
                    "{} -> original/, {}{suffix}",
                    item.file_name,
                    cat_names.join("/, ")
                );
            }
            continue;
        }

        // --apply: move to original/ first (unless already there).
        let (src_path, moved_name) = if let Some(from) = &item.adopt_from {
            match copy_to_original(&target_dir, from, &item.file_name, &mut planned_targets) {
                Ok(name) => {
                    println!(
                        "ADOPT {} -> original/ (only found in a category folder)",
                        from.display()
                    );
                    let p = original_dir.join(&name);
                    moved_names.insert(idx, name.clone());
                    (p, name)
                }
                Err(e) => {
                    errors += 1;
                    eprintln!("ERROR {}: {e}", item.file_name);
                    continue;
                }
            }
        } else if item.in_original {
            (item.path.clone(), item.file_name.clone())
        } else {
            match move_to_original(
                &target_dir,
                &item.path,
                &item.file_name,
                &mut planned_targets,
            ) {
                Ok(name) => {
                    let p = original_dir.join(&name);
                    moved_names.insert(idx, name.clone());
                    (p, name)
                }
                Err(e) => {
                    errors += 1;
                    eprintln!("ERROR {}: {e}", item.file_name);
                    continue;
                }
            }
        };

        // Copy into each category folder (never overwrite).
        let mut copy_failed = false;
        for cat in &cats {
            let cat_dir = target_dir.join(cat.dir_name());
            if let Err(e) = fs::create_dir_all(&cat_dir) {
                errors += 1;
                copy_failed = true;
                eprintln!("ERROR {} -> {}: {e}", item.file_name, cat.dir_name());
                continue;
            }
            // Resume after an interrupted --apply: a copy with the same
            // name already in the category folder means this category
            // was already done for this photo — skip it (idempotent).
            if item.in_original && cat_dir.join(&moved_name).symlink_metadata().is_ok() {
                continue;
            }
            let dest_name =
                resolve_collision_in(&cat_dir, &moved_name, &planned_targets, cat.dir_name());
            let dest = cat_dir.join(&dest_name);
            if dest.symlink_metadata().is_ok() {
                errors += 1;
                copy_failed = true;
                eprintln!(
                    "ERROR {} -> {}: target already exists",
                    item.file_name,
                    dest.display()
                );
                continue;
            }
            if let Err(e) = fs::copy(&src_path, &dest) {
                errors += 1;
                copy_failed = true;
                eprintln!("ERROR {} -> {}: {e}", item.file_name, dest.display());
            } else {
                planned_targets.insert((cat.dir_name().to_string(), dest_name.to_lowercase()));
            }
        }
        if !copy_failed {
            organized += 1;
        }
        if item.in_original && item.adopt_from.is_none() {
            println!(
                "{} -> {}{suffix} (already in original/)",
                item.file_name,
                cat_names.join("/, ")
            );
        } else {
            println!(
                "{} -> original/, {}{suffix}",
                item.file_name,
                cat_names.join("/, ")
            );
        }
    }

    // Stale-copy warnings (stale-stamp runs only): category copies that
    // the current rules would no longer place there. Never deleted.
    if mode == Mode::Stale {
        for (cat, path, hash) in &category_file_hashes {
            let Some(hash) = hash else { continue };
            let Some(idx) = items
                .iter()
                .position(|i| i.sha256.as_deref() == Some(hash.as_str()))
            else {
                continue;
            };
            if let Some(cats) = cats_by_idx.get(&idx) {
                if !cats.contains(cat) {
                    let names: Vec<&str> = cats.iter().map(|c| c.dir_name()).collect();
                    eprintln!(
                        "STALE {}/{} — current rules place this photo in {} (left untouched)",
                        cat.dir_name(),
                        display_name(path),
                        names.join(", ")
                    );
                }
            }
        }
    }

    // Successful --apply stamps the folder and writes the manifest, so
    // the next run can skip / reconcile precisely. Partial failures
    // leave the old stamp in place so a re-run reconciles.
    if apply && errors == 0 {
        let mut entries = Vec::new();
        for (idx, item) in items.iter().enumerate() {
            let Some(hash) = &item.sha256 else { continue };
            let cats: Vec<String> = if let Some(c) = cats_by_idx.get(&idx) {
                c.iter().map(|c| c.dir_name().to_string()).collect()
            } else if let Some(old) = old_manifest.by_hash(hash) {
                old.categories.clone()
            } else {
                Vec::new()
            };
            entries.push(crate::features::ManifestEntry {
                file_name: moved_names
                    .get(&idx)
                    .cloned()
                    .unwrap_or_else(|| item.file_name.clone()),
                sha256: hash.clone(),
                size: item
                    .features
                    .as_ref()
                    .map(|f| f.size)
                    .unwrap_or_else(|| stat_key(&item.path).0),
                categories: cats,
            });
        }
        let manifest = OrganizeManifest {
            version: 1,
            entries,
        };
        if let Err(e) = manifest.save(&manifest_path) {
            eprintln!(
                "warning: could not write manifest {}: {e}",
                manifest_path.display()
            );
        }
        let now_unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let new_meta = OrganizeMeta {
            tool_version: current.tool_version.clone(),
            feature_version: FEATURE_VERSION,
            rules_version: classify::RULES_VERSION,
            organized_at_unix: now_unix,
        };
        if let Err(e) = new_meta.save(&meta_path) {
            eprintln!(
                "warning: could not write organizer stamp {}: {e}",
                meta_path.display()
            );
        }
    }

    if apply {
        println!("Organized {organized}, skipped {skipped}, errors {errors}");
    } else {
        println!("Would organize {organized}, skipped {skipped}, errors {errors}");
    }
    eprintln!("Done in {:.1}s", started.elapsed().as_secs_f64());
    if errors > 0 {
        1
    } else {
        0
    }
}

fn current_stamp() -> OrganizeMeta {
    OrganizeMeta {
        tool_version: env!("CARGO_PKG_VERSION").to_string(),
        feature_version: FEATURE_VERSION,
        rules_version: classify::RULES_VERSION,
        organized_at_unix: 0,
    }
}

fn stamp_eq(a: &OrganizeMeta, b: &OrganizeMeta) -> bool {
    a.tool_version == b.tool_version
        && a.feature_version == b.feature_version
        && a.rules_version == b.rules_version
}

fn version_tuple(v: &str) -> (u64, u64, u64) {
    let mut parts = v.split('.').map(|p| p.trim().parse::<u64>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

/// True when the stored stamp comes from a newer photorg (or a newer
/// feature/rules format) than this binary.
fn stamp_newer(stored: &OrganizeMeta, current: &OrganizeMeta) -> bool {
    let (s, c) = (
        version_tuple(&stored.tool_version),
        version_tuple(&current.tool_version),
    );
    if s != c {
        return s > c;
    }
    stored.feature_version > current.feature_version || stored.rules_version > current.rules_version
}

fn file_sha256(path: &Path) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(
        hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    )
}

/// All decodable files sitting directly in any category folder.
fn scan_category_files(target_dir: &Path) -> Vec<(Category, PathBuf)> {
    let mut out = Vec::new();
    for cat in CATEGORY_DIRS {
        let dir = target_dir.join(cat.dir_name());
        if !dir.is_dir() {
            continue;
        }
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if entry.file_type().map(|t| t.is_file()).unwrap_or(false) && is_decodable(&path) {
                    out.push((cat, path));
                }
            }
        }
    }
    out
}

/// Copy a category-only photo back into `original/` (reconcile).
/// Returns the final file name inside `original/`.
fn copy_to_original(
    target_dir: &Path,
    from: &Path,
    file_name: &str,
    planned: &mut HashSet<(String, String)>,
) -> Result<String, String> {
    let dir = target_dir.join("original");
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let dest_name = resolve_collision_in(&dir, file_name, planned, "original");
    let dest = dir.join(&dest_name);
    if dest.symlink_metadata().is_ok() {
        return Err("target already exists in original/".into());
    }
    // Same content already adopted in this run under another name?
    fs::copy(from, &dest).map_err(|e| format!("copy into original/ failed: {e}"))?;
    planned.insert(("original".to_string(), dest_name.to_lowercase()));
    Ok(dest_name)
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn stat_key(path: &Path) -> (u64, u64) {
    match fs::metadata(path) {
        Ok(m) => {
            let modified = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            (m.len(), modified)
        }
        Err(_) => (0, 0),
    }
}

fn parse_taken(s: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").ok()
}

/// Move `path` into `<target_dir>/original/`, applying collision
/// suffixes. Returns the final file name inside `original/`.
/// Re-checks existence immediately before renaming: never overwrites.
fn move_to_original(
    target_dir: &Path,
    path: &Path,
    file_name: &str,
    planned: &mut HashSet<(String, String)>,
) -> Result<String, String> {
    let dir = target_dir.join("original");
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let dest_name = resolve_collision_in(&dir, file_name, planned, "original");
    let dest = dir.join(&dest_name);
    if dest.symlink_metadata().is_ok() {
        return Err("target already exists in original/".into());
    }
    fs::rename(path, &dest).map_err(|e| format!("rename failed: {e}"))?;
    planned.insert(("original".to_string(), dest_name.to_lowercase()));
    Ok(dest_name)
}

fn resolve_collision_in(
    dir: &Path,
    file_name: &str,
    planned: &HashSet<(String, String)>,
    dir_key: &str,
) -> String {
    let is_free = |candidate: &str| -> bool {
        !planned.contains(&(dir_key.to_string(), candidate.to_lowercase()))
            && dir.join(candidate).symlink_metadata().is_err()
    };
    if is_free(file_name) {
        return file_name.to_string();
    }
    let (stem, ext) = match file_name.rsplit_once('.') {
        Some((s, e)) => (s, Some(e)),
        None => (file_name, None),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(tool: &str, feature: u32, rules: u32) -> OrganizeMeta {
        OrganizeMeta {
            tool_version: tool.to_string(),
            feature_version: feature,
            rules_version: rules,
            organized_at_unix: 0,
        }
    }

    #[test]
    fn stamp_equality_needs_all_parts() {
        let cur = current_stamp();
        assert!(stamp_eq(&cur.clone(), &cur));
        assert!(!stamp_eq(
            &meta(
                &cur.tool_version.clone(),
                cur.feature_version + 1,
                cur.rules_version
            ),
            &cur
        ));
        assert!(!stamp_eq(
            &meta("0.0.1", cur.feature_version, cur.rules_version),
            &cur
        ));
    }

    #[test]
    fn newer_tool_stamp_is_newer() {
        let cur = meta("0.1.1", 1, 1);
        assert!(stamp_newer(&meta("0.2.0", 1, 1), &cur));
        assert!(stamp_newer(&meta("1.0.0", 1, 1), &cur));
        assert!(!stamp_newer(&meta("0.1.0", 1, 1), &cur));
        assert!(!stamp_newer(&meta("0.1.1", 1, 1), &cur));
    }

    #[test]
    fn newer_format_stamp_is_newer_even_same_tool() {
        let cur = meta("0.1.1", 1, 1);
        assert!(stamp_newer(&meta("0.1.1", 2, 1), &cur));
        assert!(stamp_newer(&meta("0.1.1", 1, 9), &cur));
        assert!(!stamp_newer(&meta("0.1.1", 1, 0), &cur));
    }
}
