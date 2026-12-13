use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Collect the files to process for `input`.
///
/// - A file input yields just that file.
/// - A folder input yields its direct regular files only (no recursion,
///   symlinks are not followed, subdirectories are ignored), sorted by
///   file name for deterministic output.
pub fn collect_files(input: &Path) -> io::Result<Vec<PathBuf>> {
    if input.is_file() {
        return Ok(vec![input.to_path_buf()]);
    }
    if !input.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "input does not exist or is not a file/folder: {}",
                input.display()
            ),
        ));
    }

    let mut files = Vec::new();
    for entry in fs::read_dir(input)? {
        let entry = entry?;
        // `file_type()` does not follow symlinks: symlinks and directories
        // are skipped, only regular files are collected.
        if entry.file_type()?.is_file() {
            files.push(entry.path());
        }
    }
    files.sort_by(|a, b| {
        a.file_name()
            .unwrap_or_default()
            .cmp(b.file_name().unwrap_or_default())
    });
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_yields_only_direct_regular_files_sorted() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("b.jpg"), b"x").expect("write b");
        fs::write(dir.path().join("a.jpg"), b"x").expect("write a");
        let sub = dir.path().join("sub");
        fs::create_dir(&sub).expect("subdir");
        fs::write(sub.join("c.jpg"), b"x").expect("write c");

        let files = collect_files(dir.path()).expect("collect");
        let names: Vec<String> = files
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["a.jpg".to_string(), "b.jpg".to_string()]);
    }

    #[test]
    fn single_file_input_yields_itself() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("one.jpg");
        fs::write(&file, b"x").expect("write");
        assert_eq!(collect_files(&file).expect("collect"), vec![file]);
    }

    #[test]
    fn missing_input_is_an_error() {
        let missing = Path::new("/definitely/not/here/photorg-test");
        assert!(collect_files(missing).is_err());
    }
}
