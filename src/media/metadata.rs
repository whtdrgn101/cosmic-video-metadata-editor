// SPDX-License-Identifier: MPL-2.0

//! Container-agnostic metadata reading and writing.
//!
//! The user interface never learns what a container is. It asks this module
//! for the tags a file holds, and hands it an [`EditFields`] to write; the
//! choice of backend follows from the file's extension.
//!
//! Writes go through [`replace_via_temp`] so that a failure part-way cannot
//! damage the original. That matters more here than the doubled disk use: the
//! files being edited are the author's media library, and a half-written
//! container is worse than an unchanged one.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use super::Genre;
use super::edit::EditFields;
use super::mkv::MkvIo;
use super::mp4::Mp4Io;

/// The suffix given to the working copy a write is staged in.
const TEMP_SUFFIX: &str = "vme-tmp";

/// The metadata fields this application reads and writes.
///
/// Every field is optional because a container may simply not carry it, which
/// is not an error.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MediaTags {
    /// The title the file declares.
    pub title: Option<String>,
    /// The year the title was released.
    pub year: Option<u16>,
    /// The genre, if it is one this application knows.
    pub genre: Option<Genre>,
    /// A genre string the file holds that is not in [`Genre`].
    ///
    /// Kept so a preview can show the user what is there now rather than
    /// silently reporting no genre at all.
    pub unknown_genre: Option<String>,
}

impl MediaTags {
    /// The genre to show the user: the known one, else whatever string the
    /// file holds.
    pub fn genre_text(&self) -> Option<&str> {
        self.genre
            .map(Genre::label)
            .or(self.unknown_genre.as_deref())
    }

    /// A compact one-line rendering of the tags, for a preview.
    ///
    /// `None` when the file carries none of them. The parts are joined with
    /// punctuation rather than words so that nothing here needs translating:
    /// every piece is a value out of the file.
    pub fn summary(&self) -> Option<String> {
        let mut parts: Vec<&str> = Vec::with_capacity(3);
        if let Some(title) = self.title.as_deref() {
            parts.push(title);
        }
        let year = self.year.map(|year| year.to_string());
        if let Some(year) = year.as_deref() {
            parts.push(year);
        }
        if let Some(genre) = self.genre_text() {
            parts.push(genre);
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(" \u{b7} "))
        }
    }
}

/// What a write actually did, reduced for reporting to the user.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WriteReport {
    /// How many files were written without complaint.
    pub written: usize,
    /// The files that could not be written, each with the reason.
    pub failures: Vec<(String, MetadataError)>,
}

impl WriteReport {
    /// Whether every file was written.
    pub fn is_clean(&self) -> bool {
        self.failures.is_empty()
    }

    /// Whether the write touched nothing at all.
    pub fn is_empty(&self) -> bool {
        self.written == 0 && self.failures.is_empty()
    }
}

/// Reduce per-file write outcomes to a single report.
///
/// Failures keep the file name rather than the whole path, because the report
/// is shown beside the list the user ticked the files in.
pub fn summarize(outcomes: &[WriteOutcome]) -> WriteReport {
    let mut report = WriteReport::default();
    for (path, outcome) in outcomes {
        match outcome {
            Ok(()) => report.written += 1,
            Err(error) => {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                report.failures.push((name, error.clone()));
            }
        }
    }
    report
}

/// Why a read or a write could not be completed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MetadataError {
    /// The extension is not one of the containers this application can edit.
    UnsupportedContainer(String),
    /// The file could not be opened, read, written, or replaced.
    Io(String),
    /// The backend understood the file but declined the edit, with its reason.
    Refused(String),
}

impl MetadataError {
    /// The backend's own description of the problem.
    ///
    /// Not localized: it comes from a library or from the operating system.
    pub fn detail(&self) -> &str {
        match self {
            Self::UnsupportedContainer(detail)
            | Self::Io(detail)
            | Self::Refused(detail) => detail,
        }
    }
}

impl fmt::Display for MetadataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.detail())
    }
}

impl From<std::io::Error> for MetadataError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

/// One container format's reading and writing.
///
/// Implementors live one per module (`mkv`, `mp4`) so that a new container is
/// a new file rather than another branch in the user interface.
pub trait ContainerIo: Send + Sync {
    /// Read the tags the file at `path` currently holds.
    fn read(&self, path: &Path) -> Result<MediaTags, MetadataError>;

    /// Write every field `fields` supplies into the file at `path`, leaving
    /// the fields it does not supply as they are.
    fn write(&self, path: &Path, fields: &EditFields) -> Result<(), MetadataError>;
}

/// The backend for a file, chosen by extension, or `None` if this application
/// cannot edit that container.
///
/// Extensions are matched case-insensitively because a ripped file may carry
/// any spelling.
pub fn backend_for(path: &Path) -> Option<&'static dyn ContainerIo> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "mkv" | "webm" => Some(&MkvIo),
        "mp4" | "m4v" => Some(&Mp4Io),
        _ => None,
    }
}

/// Whether this application can edit the container at `path`.
pub fn is_editable(path: &Path) -> bool {
    backend_for(path).is_some()
}

/// Read the tags a file holds, dispatching on its extension.
pub fn read(path: &Path) -> Result<MediaTags, MetadataError> {
    backend_for(path)
        .ok_or_else(|| MetadataError::UnsupportedContainer(extension_of(path)))?
        .read(path)
}

/// Write `fields` into a file, dispatching on its extension.
pub fn write(path: &Path, fields: &EditFields) -> Result<(), MetadataError> {
    backend_for(path)
        .ok_or_else(|| MetadataError::UnsupportedContainer(extension_of(path)))?
        .write(path, fields)
}

/// The file's extension, for an error message; the file name when it has none.
fn extension_of(path: &Path) -> String {
    path.extension()
        .or_else(|| path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// What writing the editor's values to one file would do.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlannedChange {
    /// The file the change applies to.
    pub path: PathBuf,
    /// The tags the file holds now, or why they could not be read.
    pub current: Result<MediaTags, MetadataError>,
}

impl PlannedChange {
    /// Whether this file can be written at all.
    ///
    /// A file whose tags cannot even be read is reported in the preview rather
    /// than attempted, so the user is not told a write will happen that will
    /// not.
    pub fn is_writable(&self) -> bool {
        self.current.is_ok()
    }

    /// The file's name, for display.
    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

/// Read the current tags of every path, so the user can be shown what a write
/// would change before it happens.
///
/// Blocking: call it off the user interface thread.
pub fn plan(paths: &[PathBuf]) -> Vec<PlannedChange> {
    paths
        .iter()
        .map(|path| PlannedChange {
            path: path.clone(),
            current: read(path),
        })
        .collect()
}

/// The result of writing to one file.
pub type WriteOutcome = (PathBuf, Result<(), MetadataError>);

/// Write `fields` to every path, reporting each file's outcome separately.
///
/// One file failing does not stop the rest: a bulk edit over a season should
/// not abandon nine episodes because one is read-only.
///
/// Blocking: call it off the user interface thread.
pub fn apply(paths: &[PathBuf], fields: &EditFields) -> Vec<WriteOutcome> {
    paths
        .iter()
        .map(|path| (path.clone(), write(path, fields)))
        .collect()
}

/// Stage a write in a sibling temporary file and rename it over the original.
///
/// `edit` is given the path of a byte-for-byte copy of `path` and may modify it
/// freely. Only if it succeeds is the copy moved into place, which on a single
/// filesystem is atomic. The copy is a sibling rather than in the system
/// temporary directory precisely so that the rename stays on one filesystem and
/// cannot degrade into a second full-file copy.
///
/// The temporary file is removed if `edit` fails, so a failed write leaves
/// nothing behind.
pub(super) fn replace_via_temp(
    path: &Path,
    edit: impl FnOnce(&Path) -> Result<(), MetadataError>,
) -> Result<(), MetadataError> {
    let temp = temp_path(path)?;
    fs::copy(path, &temp)?;
    match edit(&temp).and_then(|()| fs::rename(&temp, path).map_err(MetadataError::from)) {
        Ok(()) => Ok(()),
        Err(error) => {
            // Best effort: the write already failed, and a leftover temporary
            // file must not mask the real reason.
            drop(fs::remove_file(&temp));
            Err(error)
        }
    }
}

/// Stage a write that must create its own file, rather than modify a copy.
///
/// `build` is given a path that does not exist and must write a complete file
/// there; it is then renamed over the original. Matroska reseating needs this,
/// because it rebuilds the container instead of patching it.
pub(super) fn build_via_temp(
    path: &Path,
    build: impl FnOnce(&Path) -> Result<(), MetadataError>,
) -> Result<(), MetadataError> {
    let temp = temp_path(path)?;
    match build(&temp).and_then(|()| fs::rename(&temp, path).map_err(MetadataError::from)) {
        Ok(()) => Ok(()),
        Err(error) => {
            drop(fs::remove_file(&temp));
            Err(error)
        }
    }
}

/// A sibling path to stage a write in, guaranteed not to exist.
///
/// The process id and a counter keep two runs, and two files in one run, from
/// colliding.
fn temp_path(path: &Path) -> Result<PathBuf, MetadataError> {
    let parent = path.parent().unwrap_or(Path::new("."));
    let stem = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let pid = std::process::id();
    for attempt in 0..u16::MAX {
        let candidate = parent.join(format!(".{stem}.{pid}.{attempt}.{TEMP_SUFFIX}"));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err(MetadataError::Io(format!(
        "no free temporary file name beside {stem}"
    )))
}

/// The leading four-digit year of a date string, if it has one.
///
/// Both containers store a release date as text, and it may be a bare year, an
/// ISO 8601 date, or a full timestamp; only the year is of interest here. A
/// value that does not begin with exactly four digits is reported as no year
/// rather than guessed at.
pub(super) fn parse_year(value: &str) -> Option<u16> {
    let digits: String = value
        .trim()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    if digits.len() == 4 {
        digits.parse().ok()
    } else {
        None
    }
}

#[cfg(test)]
pub(crate) mod scratch {
    //! A throwaway directory for tests that write to real container files.
    //!
    //! Every test that writes works on a copy in here, never on the committed
    //! fixture, so the repository stays clean and tests do not interfere.

    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    /// Distinguishes two scratch directories made in the same process.
    static COUNTER: AtomicU32 = AtomicU32::new(0);

    /// A temporary directory that removes itself, even if a test panics.
    pub struct Scratch {
        /// The directory being held.
        dir: PathBuf,
    }

    impl Scratch {
        /// Make an empty directory named after the test using it.
        pub fn new(label: &str) -> Self {
            let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "vme-{label}-{}-{unique}",
                std::process::id()
            ));
            drop(fs::remove_dir_all(&dir));
            fs::create_dir_all(&dir).expect("create scratch directory");
            Self { dir }
        }

        /// A path inside the directory, which need not exist.
        pub fn path(&self, name: &str) -> PathBuf {
            self.dir.join(name)
        }

        /// Copy a committed fixture in, returning the writable copy's path.
        pub fn copy_in(&self, fixture: &str) -> PathBuf {
            let source = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("fixtures")
                .join(fixture);
            let destination = self.dir.join(fixture);
            fs::copy(&source, &destination)
                .unwrap_or_else(|why| panic!("copy fixture {fixture}: {why}"));
            destination
        }

        /// How many entries the directory holds, to prove a write left no
        /// temporary file behind.
        pub fn entry_count(&self) -> usize {
            fs::read_dir(&self.dir)
                .expect("read scratch directory")
                .count()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            drop(fs::remove_dir_all(&self.dir));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::edit::EditFields;
    use scratch::Scratch;

    /// Editor values covering all three fields.
    fn all_fields() -> EditFields {
        let mut fields = EditFields::default();
        fields.set_title("Blade Runner");
        fields.set_year("1982");
        fields.set_genre_index(Genre::ScienceFiction.index());
        fields
    }

    // ---------- backend dispatch ----------

    #[test]
    fn every_editable_extension_resolves_to_a_backend() {
        for name in ["a.mkv", "a.webm", "a.mp4", "a.m4v"] {
            assert!(
                backend_for(Path::new(name)).is_some(),
                "{name} should have a backend"
            );
            assert!(is_editable(Path::new(name)));
        }
    }

    #[test]
    fn extension_matching_ignores_case() {
        assert!(is_editable(Path::new("A.MKV")));
        assert!(is_editable(Path::new("A.Mp4")));
    }

    #[test]
    fn a_container_without_a_backend_is_not_editable() {
        for name in ["a.avi", "a.mov", "a.ts", "a.txt", "noextension"] {
            assert!(
                backend_for(Path::new(name)).is_none(),
                "{name} should have no backend"
            );
            assert!(!is_editable(Path::new(name)));
        }
    }

    #[test]
    fn reading_and_writing_an_unsupported_container_says_so() {
        let path = Path::new("/media/tv/episode.avi");
        let fields = all_fields();

        assert_eq!(
            read(path),
            Err(MetadataError::UnsupportedContainer("avi".to_owned()))
        );
        assert_eq!(
            write(path, &fields),
            Err(MetadataError::UnsupportedContainer("avi".to_owned()))
        );
    }

    #[test]
    fn a_file_with_no_extension_is_named_in_the_error() {
        assert_eq!(
            read(Path::new("/media/tv/README")),
            Err(MetadataError::UnsupportedContainer("README".to_owned()))
        );
    }

    #[test]
    fn extension_of_falls_back_to_the_whole_name_then_to_nothing() {
        assert_eq!(extension_of(Path::new("a/b.mkv")), "mkv");
        assert_eq!(extension_of(Path::new("a/b")), "b");
        assert_eq!(extension_of(Path::new("/")), String::new());
    }

    // ---------- year parsing ----------

    #[test]
    fn a_bare_year_and_a_full_date_both_yield_the_year() {
        assert_eq!(parse_year("1982"), Some(1982));
        assert_eq!(parse_year("1982-06-25"), Some(1982));
        assert_eq!(parse_year("1982-06-25T00:00:00Z"), Some(1982));
        assert_eq!(parse_year("  1982  "), Some(1982));
    }

    #[test]
    fn a_date_that_does_not_start_with_four_digits_yields_no_year() {
        for value in ["", "82", "198", "19825", "abcd", "-1982", "'82"] {
            assert_eq!(parse_year(value), None, "{value:?} should not parse");
        }
    }

    // ---------- tag summaries ----------

    #[test]
    fn a_summary_joins_every_field_that_is_present() {
        let tags = MediaTags {
            title: Some("Blade Runner".to_owned()),
            year: Some(1982),
            genre: Some(Genre::ScienceFiction),
            unknown_genre: None,
        };

        assert_eq!(
            tags.summary().as_deref(),
            Some("Blade Runner \u{b7} 1982 \u{b7} Science Fiction")
        );
    }

    #[test]
    fn a_summary_of_one_field_holds_no_separator() {
        let tags = MediaTags {
            year: Some(1999),
            ..MediaTags::default()
        };

        assert_eq!(tags.summary().as_deref(), Some("1999"));
    }

    #[test]
    fn a_file_carrying_nothing_has_no_summary() {
        assert_eq!(MediaTags::default().summary(), None);
    }

    #[test]
    fn a_genre_the_application_does_not_know_is_still_shown() {
        let tags = MediaTags {
            unknown_genre: Some("Film Noir".to_owned()),
            ..MediaTags::default()
        };

        assert_eq!(tags.genre_text(), Some("Film Noir"));
        assert_eq!(tags.summary().as_deref(), Some("Film Noir"));
    }

    #[test]
    fn a_known_genre_wins_over_an_unknown_one() {
        let tags = MediaTags {
            genre: Some(Genre::Horror),
            unknown_genre: Some("ignored".to_owned()),
            ..MediaTags::default()
        };

        assert_eq!(tags.genre_text(), Some("Horror"));
    }

    #[test]
    fn tags_with_no_genre_at_all_report_none() {
        assert_eq!(MediaTags::default().genre_text(), None);
    }

    // ---------- errors ----------

    #[test]
    fn every_error_variant_exposes_its_detail() {
        let cases = [
            MetadataError::UnsupportedContainer("avi".to_owned()),
            MetadataError::Io("permission denied".to_owned()),
            MetadataError::Refused("not matroska".to_owned()),
        ];

        for error in cases {
            assert!(!error.detail().is_empty());
            assert_eq!(error.to_string(), error.detail());
        }
    }

    #[test]
    fn an_io_failure_converts_into_an_io_error() {
        let error: MetadataError =
            std::io::Error::new(std::io::ErrorKind::PermissionDenied, "nope").into();

        assert!(matches!(error, MetadataError::Io(_)));
        assert!(error.detail().contains("nope"));
    }

    // ---------- reporting ----------

    #[test]
    fn a_report_counts_successes_and_keeps_each_failure_by_name() {
        let outcomes: Vec<WriteOutcome> = vec![
            (PathBuf::from("/media/a.mkv"), Ok(())),
            (
                PathBuf::from("/media/b.mkv"),
                Err(MetadataError::Refused("no room".to_owned())),
            ),
            (PathBuf::from("/media/c.mp4"), Ok(())),
        ];

        let report = summarize(&outcomes);

        assert_eq!(report.written, 2);
        assert_eq!(report.failures.len(), 1);
        assert_eq!(report.failures[0].0, "b.mkv");
        assert!(!report.is_clean());
        assert!(!report.is_empty());
    }

    #[test]
    fn a_report_of_only_successes_is_clean() {
        let outcomes: Vec<WriteOutcome> = vec![(PathBuf::from("/media/a.mkv"), Ok(()))];
        let report = summarize(&outcomes);

        assert!(report.is_clean());
        assert!(!report.is_empty());
        assert_eq!(report.written, 1);
    }

    #[test]
    fn a_report_of_nothing_is_both_clean_and_empty() {
        let report = summarize(&[]);

        assert!(report.is_clean());
        assert!(report.is_empty());
    }

    // ---------- staging writes ----------

    #[test]
    fn a_successful_staged_write_replaces_the_original_and_leaves_no_temporary() {
        let scratch = Scratch::new("stage-ok");
        let path = scratch.copy_in("sample.mkv");

        let result = replace_via_temp(&path, |temp| {
            fs::write(temp, b"replaced").map_err(MetadataError::from)
        });

        assert_eq!(result, Ok(()));
        assert_eq!(fs::read(&path).expect("read back"), b"replaced");
        assert_eq!(
            scratch.entry_count(),
            1,
            "the temporary copy should be gone"
        );
    }

    #[test]
    fn a_failed_staged_write_leaves_the_original_untouched() {
        let scratch = Scratch::new("stage-fail");
        let path = scratch.copy_in("sample.mkv");
        let before = fs::read(&path).expect("read fixture");

        let result = replace_via_temp(&path, |_| {
            Err(MetadataError::Refused("declined".to_owned()))
        });

        assert_eq!(result, Err(MetadataError::Refused("declined".to_owned())));
        assert_eq!(fs::read(&path).expect("read back"), before);
        assert_eq!(
            scratch.entry_count(),
            1,
            "the temporary copy should have been removed"
        );
    }

    #[test]
    fn staging_a_write_for_a_missing_file_fails_before_touching_anything() {
        let scratch = Scratch::new("stage-missing");
        let path = scratch.path("absent.mkv");

        let result = replace_via_temp(&path, |_| Ok(()));

        assert!(matches!(result, Err(MetadataError::Io(_))));
        assert_eq!(scratch.entry_count(), 0);
    }

    #[test]
    fn a_built_file_is_renamed_over_the_original() {
        let scratch = Scratch::new("build-ok");
        let path = scratch.copy_in("sample.mkv");

        let result = build_via_temp(&path, |temp| {
            assert!(!temp.exists(), "the destination must not exist");
            fs::write(temp, b"rebuilt").map_err(MetadataError::from)
        });

        assert_eq!(result, Ok(()));
        assert_eq!(fs::read(&path).expect("read back"), b"rebuilt");
        assert_eq!(scratch.entry_count(), 1);
    }

    #[test]
    fn a_failed_build_removes_its_partial_file() {
        let scratch = Scratch::new("build-fail");
        let path = scratch.copy_in("sample.mkv");
        let before = fs::read(&path).expect("read fixture");

        let result = build_via_temp(&path, |temp| {
            fs::write(temp, b"half").map_err(MetadataError::from)?;
            Err(MetadataError::Refused("gave up".to_owned()))
        });

        assert!(matches!(result, Err(MetadataError::Refused(_))));
        assert_eq!(fs::read(&path).expect("read back"), before);
        assert_eq!(
            scratch.entry_count(),
            1,
            "the partial file should have been removed"
        );
    }

    #[test]
    fn two_temporary_paths_for_one_file_do_not_collide() {
        let scratch = Scratch::new("temp-unique");
        let path = scratch.copy_in("sample.mkv");

        let first = temp_path(&path).expect("first temporary path");
        fs::write(&first, b"taken").expect("occupy the first path");
        let second = temp_path(&path).expect("second temporary path");

        assert_ne!(first, second);
        assert!(!second.exists());
        assert_eq!(first.parent(), path.parent(), "staging stays a sibling");
    }

    #[test]
    fn a_temporary_path_is_a_sibling_even_for_a_bare_file_name() {
        let temp = temp_path(Path::new("film.mkv")).expect("temporary path");

        assert_eq!(temp.parent(), Some(Path::new("")));
        assert!(
            temp.to_string_lossy().contains(TEMP_SUFFIX),
            "staged files should be recognizable"
        );
    }

    // ---------- planning and applying ----------

    #[test]
    fn a_plan_reads_what_each_file_holds_now() {
        let scratch = Scratch::new("plan");
        let mkv = scratch.copy_in("sample.mkv");
        let mp4 = scratch.copy_in("sample.mp4");

        let changes = plan(&[mkv.clone(), mp4.clone()]);

        assert_eq!(changes.len(), 2);
        assert!(changes.iter().all(PlannedChange::is_writable));
        assert_eq!(changes[0].path, mkv);
        assert_eq!(changes[0].file_name(), "sample.mkv");
        assert_eq!(changes[1].file_name(), "sample.mp4");
    }

    #[test]
    fn a_plan_marks_a_file_it_cannot_read_as_not_writable() {
        let scratch = Scratch::new("plan-bad");
        let unsupported = scratch.path("home-movie.avi");
        let missing = scratch.path("gone.mkv");

        let changes = plan(&[unsupported, missing]);

        assert!(changes.iter().all(|change| !change.is_writable()));
        assert!(matches!(
            changes[0].current,
            Err(MetadataError::UnsupportedContainer(_))
        ));
        assert!(changes[1].current.is_err());
    }

    #[test]
    fn a_plan_of_nothing_is_empty() {
        assert!(plan(&[]).is_empty());
    }

    #[test]
    fn applying_reports_every_file_separately_and_does_not_stop_at_a_failure() {
        let scratch = Scratch::new("apply-mixed");
        let good = scratch.copy_in("sample.mkv");
        let bad = scratch.path("home-movie.avi");
        let also_good = scratch.copy_in("sample.mp4");

        let outcomes = apply(&[good.clone(), bad, also_good.clone()], &all_fields());

        assert_eq!(outcomes.len(), 3);
        assert_eq!(outcomes[0].1, Ok(()));
        assert!(outcomes[1].1.is_err(), "the unsupported file should fail");
        assert_eq!(outcomes[2].1, Ok(()), "a failure must not stop the rest");

        for path in [good, also_good] {
            let tags = read(&path).expect("read back");
            assert_eq!(tags.title.as_deref(), Some("Blade Runner"));
        }
    }

    #[test]
    fn applying_nothing_writes_nothing() {
        assert!(apply(&[], &all_fields()).is_empty());
    }
}
