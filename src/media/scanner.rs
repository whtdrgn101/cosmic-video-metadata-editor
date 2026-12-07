// SPDX-License-Identifier: MPL-2.0

//! Recursive discovery of video files beneath a directory.

use crate::config::Config;
use crate::media::MediaFile;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// Directory names skipped during a scan.
///
/// These hold extras rather than the media itself, and a media server would not
/// index them either.
const IGNORED_DIRECTORIES: &[&str] = &[".git", ".Trash-1000", "@eaDir", "lost+found"];

/// The result of scanning one directory.
#[derive(Clone, Debug, Default)]
pub struct ScanOutcome {
    /// The directory the scan started from.
    pub root: PathBuf,
    /// Video files found, sorted by name.
    pub files: Vec<MediaFile>,
    /// Entries that could not be read, e.g. due to permissions.
    pub errors: Vec<String>,
}

/// Walks `root` and collects every file matching the configured extensions.
///
/// This performs blocking filesystem I/O and must be called off the UI thread.
/// Symbolic links are not followed, so a loop in the directory tree cannot hang
/// the scan.
#[must_use]
pub fn scan_directory(root: &Path, config: &Config) -> ScanOutcome {
    let mut outcome = ScanOutcome {
        root: root.to_path_buf(),
        ..ScanOutcome::default()
    };

    if !root.is_dir() {
        outcome
            .errors
            .push(format!("{} is not a directory", root.display()));
        return outcome;
    }

    let max_depth = if config.scan_recursive { usize::MAX } else { 1 };

    let walker = WalkDir::new(root)
        .max_depth(max_depth)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| !is_ignored(entry));

    for entry in walker {
        let entry = match entry {
            Ok(entry) => entry,
            Err(why) => {
                outcome.errors.push(why.to_string());
                continue;
            }
        };

        if !entry.file_type().is_file() || !config.is_media_file(entry.path()) {
            continue;
        }

        let (size, modified) = match entry.metadata() {
            Ok(metadata) => (metadata.len(), metadata.modified().ok()),
            Err(why) => {
                outcome.errors.push(why.to_string());
                (0, None)
            }
        };

        outcome
            .files
            .push(MediaFile::new(entry.into_path(), root, size, modified));
    }

    outcome
}

/// Returns `true` for hidden files and directories and for known non-media
/// directories.
///
/// The scan root itself is never ignored, so scanning a hidden directory the
/// user explicitly picked still works.
fn is_ignored(entry: &walkdir::DirEntry) -> bool {
    if entry.depth() == 0 {
        return false;
    }

    let Some(name) = entry.file_name().to_str() else {
        return false;
    };

    name.starts_with('.') || IGNORED_DIRECTORIES.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Builds a throwaway directory tree and returns its root.
    fn fixture(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("vme-scanner-{name}"));
        let _ = fs::remove_dir_all(&root);

        fs::create_dir_all(root.join("Season 01")).unwrap();
        fs::create_dir_all(root.join(".hidden")).unwrap();

        fs::write(root.join("movie.mkv"), b"a").unwrap();
        fs::write(root.join("notes.txt"), b"b").unwrap();
        fs::write(root.join("Season 01/ep1.mp4"), b"cc").unwrap();
        fs::write(root.join("Season 01/ep2.MKV"), b"ddd").unwrap();
        fs::write(root.join(".hidden/secret.mp4"), b"e").unwrap();

        root
    }

    #[test]
    fn recursive_scan_finds_nested_media_and_skips_other_files() {
        let root = fixture("recursive");
        let outcome = scan_directory(&root, &Config::default());

        let mut names: Vec<_> = outcome.files.iter().map(|f| f.file_name.clone()).collect();
        names.sort();

        assert_eq!(names, ["ep1.mp4", "ep2.MKV", "movie.mkv"]);
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn non_recursive_scan_stays_in_the_root() {
        let root = fixture("shallow");
        let config = Config {
            scan_recursive: false,
            ..Config::default()
        };

        let outcome = scan_directory(&root, &config);
        let names: Vec<_> = outcome.files.iter().map(|f| f.file_name.clone()).collect();

        assert_eq!(names, ["movie.mkv"]);

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn extension_matching_ignores_case() {
        let root = fixture("case");
        let outcome = scan_directory(&root, &Config::default());

        assert!(outcome.files.iter().any(|f| f.file_name == "ep2.MKV"));
        assert!(
            outcome
                .files
                .iter()
                .all(|f| f.extension == "mkv" || f.extension == "mp4")
        );

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_unreadable_subdirectory_is_reported_without_losing_other_files() {
        use std::os::unix::fs::PermissionsExt;

        let root = fixture("unreadable");
        let locked = root.join("locked");
        fs::create_dir_all(&locked).unwrap();
        fs::write(locked.join("hidden.mkv"), b"x").unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();

        let outcome = scan_directory(&root, &Config::default());

        // Restore access before cleanup, whatever the assertions do next.
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();

        assert!(
            !outcome.errors.is_empty(),
            "the unreadable directory should be reported"
        );
        assert!(
            outcome.files.iter().any(|f| f.file_name == "movie.mkv"),
            "readable files should still be found"
        );

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_file_name_that_is_not_utf8_does_not_stop_the_scan() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let root = fixture("non-utf8");
        let odd = root.join(OsStr::from_bytes(b"bad\xff.mkv"));
        fs::write(&odd, b"x").unwrap();

        let outcome = scan_directory(&root, &Config::default());

        assert!(outcome.files.iter().any(|f| f.file_name == "movie.mkv"));
        assert!(
            outcome.files.iter().any(|f| f.path == odd),
            "a non-UTF-8 name is still a media file"
        );

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn scanning_a_file_reports_an_error_instead_of_panicking() {
        let root = fixture("not-a-dir");
        let outcome = scan_directory(&root.join("movie.mkv"), &Config::default());

        assert!(outcome.files.is_empty(), "{:?}", outcome.files);
        assert_eq!(outcome.errors.len(), 1);

        fs::remove_dir_all(&root).unwrap();
    }
}
