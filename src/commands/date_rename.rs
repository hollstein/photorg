use std::collections::HashSet;
use std::fs;
use std::path::Path;

use crate::metadata;
use crate::naming::{self, NameOutcome};
use crate::scan;

/// `photorg date-rename [--apply] <input>` — see SPECS.md.
///
/// Dry-run by default: prints the plan and changes nothing unless
/// `apply` is set. Returns the process exit code.
pub fn run(input: &Path, apply: bool) -> u8 {
    let files = match scan::collect_files(input) {
        Ok(files) => files,
        Err(e) => {
            eprintln!("error: {e}");
            return 1;
        }
    };

    let mut renamed = 0u32;
    let mut skipped = 0u32;
    let mut errors = 0u32;
    // Lowercase target file names already claimed during this run.
    let mut planned: HashSet<String> = HashSet::new();

    for path in &files {
        let display_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());

        if !naming::is_allowed_extension(path) {
            skipped += 1;
            println!("SKIP {display_name} (unsupported extension)");
            continue;
        }

        // Already renamed by photorg: skip before even looking at metadata.
        if naming::has_renamed_prefix(path) {
            skipped += 1;
            println!("SKIP {display_name} (already renamed)");
            continue;
        }

        let Some(taken) = metadata::date_taken(path) else {
            skipped += 1;
            println!("SKIP {display_name} (no usable date in metadata)");
            continue;
        };

        let dir = path.parent().unwrap_or_else(|| Path::new("."));
        let target = match naming::target_name(path, &taken) {
            NameOutcome::AlreadyRenamed => {
                skipped += 1;
                println!("SKIP {display_name} (already renamed)");
                continue;
            }
            NameOutcome::UnusableName => {
                skipped += 1;
                println!("SKIP {display_name} (unusable file name)");
                continue;
            }
            NameOutcome::Target(name) => name,
        };
        let target = naming::resolve_collision(dir, &target, &planned);

        if !apply {
            planned.insert(target.to_lowercase());
            renamed += 1; // "would rename" counter
            println!("{display_name} -> {target}");
            continue;
        }

        let target_path = naming::target_path(dir, &target);
        // Re-check right before renaming: never overwrite.
        if target_path.symlink_metadata().is_ok() {
            errors += 1;
            eprintln!("ERROR {display_name} -> {target}: target already exists");
            continue;
        }
        match fs::rename(path, &target_path) {
            Ok(()) => {
                planned.insert(target.to_lowercase());
                renamed += 1;
                println!("{display_name} -> {target}");
            }
            Err(e) => {
                errors += 1;
                eprintln!("ERROR {display_name} -> {target}: {e}");
            }
        }
    }

    if apply {
        println!("Renamed {renamed}, skipped {skipped}, errors {errors}");
    } else {
        println!("Would rename {renamed}, skipped {skipped}, errors {errors}");
    }

    if errors > 0 {
        1
    } else {
        0
    }
}
