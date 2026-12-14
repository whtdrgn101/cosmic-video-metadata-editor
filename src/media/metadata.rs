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

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use super::Genre;
use super::edit::EditFields;
use super::mkv::MkvIo;
use super::mp4::Mp4Io;
use super::naming::{self, Patterns};
use super::nfo::{self, Nfo};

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
    /// Every file that moved, as it was and as it now is.
    ///
    /// The caller needs this to keep its own view of the library honest: the
    /// grid and the ticks are both keyed by path.
    pub renamed: Vec<(PathBuf, PathBuf)>,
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

    for outcome in outcomes {
        // A move that happened is reported whatever else went wrong. The
        // outcome only carries a destination once `fs::rename` returned
        // success, so this still never claims a rename that did not happen —
        // but a sidecar failing afterwards must not hide one that did.
        if let Some(destination) = &outcome.renamed_to {
            report
                .renamed
                .push((outcome.path.clone(), destination.clone()));
        }

        match &outcome.result {
            Ok(()) => {
                report.written += 1;
            }
            Err(error) => {
                let name = outcome
                    .path
                    .file_name()
                    .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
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
            Self::UnsupportedContainer(detail) | Self::Io(detail) | Self::Refused(detail) => detail,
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
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// Why a file cannot be given the name its pattern produced.
///
/// Every one of these is caught while planning, so the preview can show the
/// reason and the file can be skipped rather than attempted.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NameProblem {
    /// The expanded pattern is not usable as a file name.
    Unusable(String),
    /// Another file in this same selection wants that name.
    Duplicate(String),
    /// A file outside this selection already has that name.
    Taken(String),
}

impl NameProblem {
    /// The name that caused the problem, for the message shown to the user.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Unusable(name) | Self::Duplicate(name) | Self::Taken(name) => name,
        }
    }
}

/// What writing the editor's values to one file would do.
///
/// This is the whole description of the change: the title has already been
/// composed from the pattern and the episode number already assigned, so
/// applying the plan cannot produce anything the preview did not show.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlannedChange {
    /// The file the change applies to.
    pub path: PathBuf,
    /// The tags the file holds now, or why they could not be read.
    pub current: Result<MediaTags, MetadataError>,
    /// The title that will be written, composed from the title pattern.
    ///
    /// `None` leaves the file's existing title alone.
    pub new_title: Option<String>,
    /// The name the file will be renamed to, when that differs from its own.
    pub rename_to: Option<String>,
    /// Why this file cannot be renamed, when renaming was asked for.
    pub problem: Option<NameProblem>,
    /// The sidecar to write, as the path it goes to and what it will say.
    ///
    /// Already rendered, because the plan is the instruction and not a hint:
    /// what reaches the disk is what the confirmation was built from. The path
    /// is the one the file will have *after* any rename, since that is the
    /// name Jellyfin matches the sidecar by.
    pub nfo: Option<(PathBuf, String)>,
    /// Why the sidecar cannot be written, when one was asked for.
    pub nfo_problem: Option<nfo::Problem>,
}

impl PlannedChange {
    /// Whether this file can be written at all.
    ///
    /// A file whose tags cannot even be read, or whose new name is unusable or
    /// already taken, is reported in the preview rather than attempted, so the
    /// user is not told a write will happen that will not.
    pub fn is_writable(&self) -> bool {
        self.current.is_ok() && self.problem.is_none() && self.nfo_problem.is_none()
    }

    /// What this file's sidecar will be called, for display.
    pub fn nfo_name(&self) -> Option<String> {
        let (path, _) = self.nfo.as_ref()?;

        Some(
            path.file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
        )
    }

    /// The name this file will end up with, for display.
    pub fn new_name(&self) -> Option<&str> {
        self.rename_to.as_deref()
    }

    /// The file's name, for display.
    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
    }
}

/// Read the current tags of every path and work out what each file becomes,
/// so the user can be shown the whole change before any of it happens.
///
/// `paths` order is what drives episode numbering: the first path gets the
/// starting episode, the next the one after it. Pass them in the order the
/// user sees them.
///
/// Blocking: call it off the user interface thread.
pub fn plan(paths: &[PathBuf], fields: &EditFields, patterns: &Patterns) -> Vec<PlannedChange> {
    // Read first, then number. A file whose tags cannot be read is not going
    // to be written, so it must not consume an episode number and leave a gap
    // in the middle of a season.
    let mut changes: Vec<PlannedChange> = paths
        .iter()
        .map(|path| PlannedChange {
            path: path.clone(),
            current: read(path),
            new_title: None,
            rename_to: None,
            problem: None,
            nfo: None,
            nfo_problem: None,
        })
        .collect();

    let mut offset = 0;
    for change in &mut changes {
        if change.current.is_err() {
            continue;
        }

        let composed = compose(&change.path, offset, fields, patterns);
        change.new_title = composed.new_title;
        change.rename_to = composed.rename_to;
        change.problem = composed.problem;

        if let Some(sidecar) = composed.nfo {
            // Against the name the file will end up with, because that is
            // what Jellyfin pairs the sidecar with.
            let final_path = change
                .rename_to
                .as_deref()
                .and_then(|name| destination_of(&change.path, name))
                .unwrap_or_else(|| change.path.clone());

            match nfo::plan_for(&sidecar, &change.path, &final_path) {
                Some(Ok(planned)) => change.nfo = Some(planned),
                Some(Err(problem)) => change.nfo_problem = Some(problem),
                None => {}
            }
        }

        offset += 1;
    }

    flag_name_clashes(&mut changes, paths);
    flag_sidecar_clashes(&mut changes);
    changes
}

/// Mark every pair of files that would write the same sidecar.
///
/// Separate from [`flag_name_clashes`] because the clash is a different one: a
/// sidecar is named from the video's *stem*, so `Film.mkv` and `Film.mp4` want
/// one sidecar even though their own names never collide. Both halves are
/// reported, for the same reason a duplicate rename reports both — the user
/// has to see every name involved, not just the second one to ask for it.
fn flag_sidecar_clashes(changes: &mut [PlannedChange]) {
    let mut claimed: HashMap<PathBuf, usize> = HashMap::new();
    let mut problems: Vec<(usize, nfo::Problem)> = Vec::new();

    for (index, change) in changes.iter().enumerate() {
        let Some((target, _)) = change.nfo.as_ref() else {
            continue;
        };

        if let Some(first) = claimed.insert(target.clone(), index) {
            let name = target
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());

            problems.push((first, nfo::Problem::Duplicate(name.clone())));
            problems.push((index, nfo::Problem::Duplicate(name)));
        }
    }

    for (index, problem) in problems {
        if let Some(change) = changes.get_mut(index) {
            change.nfo = None;
            change.nfo_problem = Some(problem);
        }
    }
}

/// What composing the editor's values against the patterns produced for one
/// file.
///
/// A struct rather than a tuple because there are now four answers, and three
/// of them are `Option`s of similar shapes — a tuple would be a trap at every
/// call site.
struct Composed {
    /// The title to write, or `None` to leave the file's own alone.
    new_title: Option<String>,
    /// The name to rename to, when it differs from the file's own.
    rename_to: Option<String>,
    /// Why the file cannot be renamed.
    problem: Option<NameProblem>,
    /// The sidecar's values, before its path has been decided.
    nfo: Option<Nfo>,
}

/// Work out what the editor's values mean for one file.
fn compose(path: &Path, offset: usize, fields: &EditFields, patterns: &Patterns) -> Composed {
    let episodic = fields.is_episodic();
    let season = fields.season().filter(|_| episodic);
    let episode = fields.episode_at(offset);

    // Held here so every rendering can borrow it: the tag is owned by the
    // editor's fields, not by any one pattern.
    let provider_tag = fields.provider_tag();
    let provider_tag = provider_tag.as_deref();

    // Bound once rather than per rendering, so a `Values` can borrow it.
    let extension = extension_of(path);

    // The metadata title keeps the title as typed: a colon is perfectly fine
    // inside a tag, and only a file name has to be sanitized. With no title
    // typed there is nothing to compose, and the other fields may still be
    // written.
    let new_title = fields
        .title()
        .map(|typed| {
            naming::render(
                patterns.title_pattern(episodic),
                &naming::Values {
                    title: typed,
                    year: fields.year(),
                    season,
                    episode,
                    extension: &extension,
                    provider_tag,
                },
            )
        })
        .filter(|composed| !composed.trim().is_empty());

    // Built whether or not a title was typed, because a sidecar carrying only
    // a plot and an identifier is still worth writing.
    let nfo = fields.write_nfo.then(|| Nfo {
        kind: Some(nfo::Kind::for_episodic(episodic)),
        title: new_title.clone(),
        sort_title: fields.sort_title().map(str::to_owned),
        year: fields.year(),
        plot: fields.plot().map(str::to_owned),
        genre: fields.genre,
        provider: fields.provider_id().map(|id| (fields.provider, id)),
        season,
        episode,
    });

    let (rename_to, problem) = match (fields.rename_files, fields.title()) {
        // Renaming with no title is already blocked by
        // `EditFields::title_is_required`, so there is nothing to report.
        (false, _) | (true, None) => (None, None),
        (true, Some(typed)) => match naming::sanitize_title(typed) {
            None => (None, Some(NameProblem::Unusable(typed.to_owned()))),
            Some(safe_title) => judge_name(
                path,
                naming::render(
                    patterns.file_pattern(episodic),
                    &naming::Values {
                        title: &safe_title,
                        year: fields.year(),
                        season,
                        episode,
                        extension: &extension,
                        provider_tag,
                    },
                ),
            ),
        },
    };

    Composed {
        new_title,
        rename_to,
        problem,
        nfo,
    }
}

/// Whether `rendered` can be this file's new name, or why it cannot.
fn judge_name(path: &Path, rendered: String) -> (Option<String>, Option<NameProblem>) {
    if !naming::is_safe_file_name(&rendered) {
        return (None, Some(NameProblem::Unusable(rendered)));
    }

    // A file already correctly named is not a rename, so re-running the same
    // operation is a no-op rather than a reported conflict.
    let unchanged = path
        .file_name()
        .is_some_and(|current| current.to_string_lossy() == rendered);

    ((!unchanged).then_some(rendered), None)
}

/// Mark every planned rename that two files would both claim, or that a file
/// outside the selection already holds.
///
/// Both are refused rather than resolved. Renaming `E01` to `E02` while `E02`
/// is itself being renamed would need an ordered, temp-file dance to be safe,
/// and quietly overwriting one of the user's rips is not an option.
fn flag_name_clashes(changes: &mut [PlannedChange], paths: &[PathBuf]) {
    let mut claimed: HashMap<PathBuf, usize> = HashMap::new();
    let sources: HashSet<&PathBuf> = paths.iter().collect();
    let mut problems: Vec<(usize, NameProblem)> = Vec::new();

    for (index, change) in changes.iter().enumerate() {
        let Some(name) = change.rename_to.as_deref() else {
            continue;
        };
        let Some(parent) = change.path.parent() else {
            continue;
        };
        let target = parent.join(name);

        if let Some(first) = claimed.insert(target.clone(), index) {
            // Report both files: the user has to see every name in the clash,
            // not only the second one to ask for it.
            problems.push((first, NameProblem::Duplicate(name.to_owned())));
            problems.push((index, NameProblem::Duplicate(name.to_owned())));
            continue;
        }

        if target.exists() && !sources.contains(&target) {
            problems.push((index, NameProblem::Taken(name.to_owned())));
        }
    }

    for (index, problem) in problems {
        if let Some(change) = changes.get_mut(index) {
            change.problem = Some(problem);
        }
    }
}

/// What happened to one file.
///
/// A tuple of path and result used to be enough. It is not any more: a write
/// may move the file, and the caller has to learn the new path or its view of
/// the library silently goes stale.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WriteOutcome {
    /// The file as it was when the plan was made.
    pub path: PathBuf,
    /// Where the file ended up, when the write renamed it.
    pub renamed_to: Option<PathBuf>,
    /// Whether the write succeeded.
    pub result: Result<(), MetadataError>,
}

/// Carry out a confirmed plan, reporting each file's outcome separately.
///
/// The plan is the instruction, not a hint: the title written and the name
/// given are the ones [`plan`] already worked out, so what happens is exactly
/// what the user confirmed. Changes that are not writable are skipped, since
/// the preview already told the user why.
///
/// One file failing does not stop the rest: a bulk edit over a season should
/// not abandon nine episodes because one is read-only.
///
/// Blocking: call it off the user interface thread.
pub fn apply(changes: &[PlannedChange], fields: &EditFields) -> Vec<WriteOutcome> {
    changes
        .iter()
        .filter(|change| change.is_writable())
        .map(|change| {
            // `apply_one` reports the move itself, rather than it being
            // inferred from the plan, because a step after the rename can
            // fail: the file has still moved, and the caller's view of the
            // library is keyed by path.
            let (renamed_to, result) = apply_one(change, fields);

            WriteOutcome {
                path: change.path.clone(),
                renamed_to,
                result,
            }
        })
        .collect()
}

/// Where renaming `path` to `new_name` puts it.
fn destination_of(path: &Path, new_name: &str) -> Option<PathBuf> {
    Some(path.parent()?.join(new_name))
}

/// Write one file's tags, rename it if asked, then write its sidecar.
///
/// Returns where the file ended up as well as whether every step succeeded.
/// The two are separate answers: the sidecar is written after the rename, so a
/// sidecar failure has to report a move that already happened or the library
/// would be left pointing at a path that no longer exists.
///
/// Tags first: that write is staged and atomic, and it is the one most likely
/// to be refused. Failing there leaves the file's name untouched, which is a
/// far less confusing state to recover from than a renamed file with stale
/// metadata. The sidecar is last because its name is the one the rename just
/// gave the file, and because it is the only step a user could redo by hand.
fn apply_one(
    change: &PlannedChange,
    fields: &EditFields,
) -> (Option<PathBuf>, Result<(), MetadataError>) {
    let mut per_file = fields.clone();

    // The typed title was only ever the input to the pattern; the composed
    // title is what belongs in the file. An absent one leaves the tag alone.
    per_file.title = change.new_title.clone().unwrap_or_default();

    if let Err(error) = write(&change.path, &per_file) {
        return (None, Err(error));
    }

    let mut moved = None;
    if let Some(name) = change.rename_to.as_deref() {
        if let Err(error) = rename(&change.path, name) {
            return (None, Err(error));
        }

        moved = destination_of(&change.path, name);
    }

    if let Some((target, contents)) = change.nfo.as_ref()
        && let Err(error) = nfo::write(target, contents)
    {
        return (moved, Err(MetadataError::Io(error.to_string())));
    }

    (moved, Ok(()))
}

/// Rename a file within its own directory.
///
/// The existence check is a last guard against a file that appeared since the
/// plan was built. It cannot close the race completely, but it does mean that
/// winning the race is the only way to lose data, rather than the usual way.
fn rename(path: &Path, new_name: &str) -> Result<(), MetadataError> {
    let Some(parent) = path.parent() else {
        return Err(MetadataError::Refused(new_name.to_owned()));
    };

    let target = parent.join(new_name);
    if target == path {
        return Ok(());
    }

    if target.exists() {
        return Err(MetadataError::Refused(new_name.to_owned()));
    }

    std::fs::rename(path, &target)?;

    Ok(())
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
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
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
            let dir =
                std::env::temp_dir().join(format!("vme-{label}-{}-{unique}", std::process::id()));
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
            assert_ne!(error.detail(), "");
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

    /// An outcome for a file that was written and not moved.
    fn wrote(path: &str, result: Result<(), MetadataError>) -> WriteOutcome {
        WriteOutcome {
            path: PathBuf::from(path),
            renamed_to: None,
            result,
        }
    }

    #[test]
    fn a_report_counts_successes_and_keeps_each_failure_by_name() {
        let outcomes = vec![
            wrote("/media/a.mkv", Ok(())),
            wrote(
                "/media/b.mkv",
                Err(MetadataError::Refused("no room".to_owned())),
            ),
            wrote("/media/c.mp4", Ok(())),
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
        let outcomes = vec![wrote("/media/a.mkv", Ok(()))];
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

        let changes = plan(
            &[mkv.clone(), mp4.clone()],
            &all_fields(),
            &Patterns::default(),
        );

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

        let changes = plan(&[unsupported, missing], &all_fields(), &Patterns::default());

        assert!(changes.iter().all(|change| !change.is_writable()));
        assert!(matches!(
            changes[0].current,
            Err(MetadataError::UnsupportedContainer(_))
        ));
        assert!(changes[1].current.is_err());
    }

    #[test]
    fn a_plan_of_nothing_is_empty() {
        let changes = plan(&[], &all_fields(), &Patterns::default());
        assert!(changes.is_empty(), "{changes:?}");
    }

    #[test]
    fn applying_reports_every_file_separately_and_does_not_stop_at_a_failure() {
        let scratch = Scratch::new("apply-mixed");
        let good = scratch.copy_in("sample.mkv");
        let bad = scratch.path("home-movie.avi");
        let also_good = scratch.copy_in("sample.mp4");

        // Hand-built: planning would mark the unsupported file unwritable and
        // skip it, so claiming it was readable is the only way to reach the
        // failure inside `apply` and prove it does not abandon the rest.
        let changes = vec![
            pretend_readable(&good, Some("Blade Runner")),
            pretend_readable(&bad, Some("Blade Runner")),
            pretend_readable(&also_good, Some("Blade Runner")),
        ];

        let outcomes = apply(&changes, &all_fields());

        assert_eq!(outcomes.len(), 3);
        assert_eq!(outcomes[0].result, Ok(()));
        assert!(
            outcomes[1].result.is_err(),
            "the unsupported file should fail"
        );
        assert_eq!(
            outcomes[2].result,
            Ok(()),
            "a failure must not stop the rest"
        );

        for path in [good, also_good] {
            let tags = read(&path).expect("read back");
            assert_eq!(tags.title.as_deref(), Some("Blade Runner"));
        }
    }

    #[test]
    fn applying_nothing_writes_nothing() {
        let outcomes = apply(&[], &all_fields());
        assert!(outcomes.is_empty(), "{outcomes:?}");
    }

    #[test]
    fn a_change_the_preview_refused_is_never_attempted() {
        let scratch = Scratch::new("apply-skips-refused");
        let path = scratch.copy_in("sample.mkv");

        let mut change = pretend_readable(&path, Some("Blade Runner"));
        change.problem = Some(NameProblem::Taken("taken.mkv".to_owned()));

        let outcomes = apply(&[change], &all_fields());

        assert!(outcomes.is_empty(), "{outcomes:?}");
        assert_eq!(read(&path).expect("read back").title, None);
    }

    // ---------- series sequencing ----------

    /// Fields that sequence a season starting at a given episode.
    fn series_fields(title: &str, season: &str, episode: &str) -> EditFields {
        let mut fields = EditFields::default();
        fields.set_title(title);
        fields.set_sequence_as_series(true);
        fields.set_season(season);
        fields.set_episode(episode);
        fields
    }

    /// A change claiming `path` was readable, so `apply` will attempt it.
    fn pretend_readable(path: &Path, title: Option<&str>) -> PlannedChange {
        PlannedChange {
            path: path.to_owned(),
            current: Ok(MediaTags::default()),
            new_title: title.map(str::to_owned),
            rename_to: None,
            problem: None,
            nfo: None,
            nfo_problem: None,
        }
    }

    #[test]
    fn a_sequence_numbers_the_files_in_the_order_given() {
        let scratch = Scratch::new("sequence-order");
        let first = scratch.copy_in("sample.mkv");
        let second = scratch.copy_in("sample.mp4");

        let changes = plan(
            &[first, second],
            &series_fields("Firefly", "1", "1"),
            &Patterns::default(),
        );

        assert_eq!(changes[0].new_title.as_deref(), Some("Firefly - S01 - E01"));
        assert_eq!(changes[1].new_title.as_deref(), Some("Firefly - S01 - E02"));
    }

    #[test]
    fn a_sequence_can_start_part_way_through_a_season() {
        let scratch = Scratch::new("sequence-offset");
        let only = scratch.copy_in("sample.mkv");

        let changes = plan(
            std::slice::from_ref(&only),
            &series_fields("Firefly", "2", "9"),
            &Patterns::default(),
        );

        assert_eq!(changes[0].new_title.as_deref(), Some("Firefly - S02 - E09"));
    }

    #[test]
    fn a_file_that_cannot_be_read_does_not_consume_an_episode_number() {
        let scratch = Scratch::new("sequence-gap");
        let first = scratch.copy_in("sample.mkv");
        let unsupported = scratch.path("home-movie.avi");
        let second = scratch.copy_in("sample.mp4");

        let changes = plan(
            &[first, unsupported, second],
            &series_fields("Firefly", "1", "1"),
            &Patterns::default(),
        );

        assert_eq!(changes[0].new_title.as_deref(), Some("Firefly - S01 - E01"));
        assert_eq!(changes[1].new_title, None, "skipped files take no number");
        assert_eq!(
            changes[2].new_title.as_deref(),
            Some("Firefly - S01 - E02"),
            "the episode numbers must not leave a gap"
        );
    }

    #[test]
    fn the_composed_episode_title_is_what_reaches_the_file() {
        let scratch = Scratch::new("sequence-write");
        let first = scratch.copy_in("sample.mkv");
        let second = scratch.copy_in("sample.mp4");
        let fields = series_fields("Firefly", "1", "1");

        let changes = plan(
            &[first.clone(), second.clone()],
            &fields,
            &Patterns::default(),
        );
        let outcomes = apply(&changes, &fields);

        assert!(
            outcomes.iter().all(|outcome| outcome.result.is_ok()),
            "{outcomes:?}"
        );
        assert_eq!(
            read(&first).expect("read back").title.as_deref(),
            Some("Firefly - S01 - E01")
        );
        assert_eq!(
            read(&second).expect("read back").title.as_deref(),
            Some("Firefly - S01 - E02")
        );
    }

    #[test]
    fn without_sequencing_the_title_is_written_as_typed() {
        let scratch = Scratch::new("no-sequence");
        let path = scratch.copy_in("sample.mkv");
        let fields = all_fields();

        let changes = plan(std::slice::from_ref(&path), &fields, &Patterns::default());
        let outcomes = apply(&changes, &fields);

        assert!(
            outcomes.iter().all(|outcome| outcome.result.is_ok()),
            "{outcomes:?}"
        );
        assert_eq!(changes[0].rename_to, None, "renaming was not asked for");
        assert_eq!(
            read(&path).expect("read back").title.as_deref(),
            Some("Blade Runner")
        );
    }

    #[test]
    fn a_configured_pattern_changes_the_composed_title() {
        let scratch = Scratch::new("sequence-pattern");
        let path = scratch.copy_in("sample.mkv");

        let patterns = Patterns {
            episode_title: "S%Season%E%Episode% %Title%".to_owned(),
            ..Patterns::default()
        };
        let changes = plan(
            std::slice::from_ref(&path),
            &series_fields("Firefly", "1", "3"),
            &patterns,
        );

        assert_eq!(changes[0].new_title.as_deref(), Some("S01E03 Firefly"));
    }

    // ---------- renaming ----------

    /// Fields that rename as well as retag.
    ///
    /// A year is set because the default film pattern asks for one; without it
    /// every name here would come out as `Title ().mkv`, which is exactly what
    /// `AppModel::year_is_required` stops the user from reaching.
    fn renaming_fields(title: &str) -> EditFields {
        let mut fields = EditFields::default();
        fields.set_title(title);
        fields.set_year("1982");
        fields.set_rename_files(true);
        fields
    }

    #[test]
    fn renaming_moves_the_file_and_keeps_its_extension() {
        let scratch = Scratch::new("rename-movie");
        let path = scratch.copy_in("sample.mkv");
        let fields = renaming_fields("Blade Runner");

        let changes = plan(std::slice::from_ref(&path), &fields, &Patterns::default());
        assert_eq!(changes[0].new_name(), Some("Blade Runner (1982).mkv"));

        let outcomes = apply(&changes, &fields);
        assert_eq!(outcomes[0].result, Ok(()));

        let renamed = scratch.path("Blade Runner (1982).mkv");
        assert!(renamed.is_file(), "the new name should exist");
        assert!(!path.exists(), "the old name should be gone");
        assert_eq!(
            read(&renamed).expect("read back").title.as_deref(),
            Some("Blade Runner")
        );
    }

    #[test]
    fn a_sequenced_rename_numbers_each_file() {
        let scratch = Scratch::new("rename-series");
        let first = scratch.copy_in("sample.mkv");
        let second = scratch.copy_in("sample.mp4");

        let mut fields = series_fields("Firefly", "1", "1");
        fields.set_rename_files(true);

        let changes = plan(&[first, second], &fields, &Patterns::default());
        assert_eq!(changes[0].new_name(), Some("Firefly - S01 - E01.mkv"));
        assert_eq!(changes[1].new_name(), Some("Firefly - S01 - E02.mp4"));

        let outcomes = apply(&changes, &fields);

        assert!(
            outcomes.iter().all(|outcome| outcome.result.is_ok()),
            "{outcomes:?}"
        );
        assert!(scratch.path("Firefly - S01 - E01.mkv").is_file());
        assert!(scratch.path("Firefly - S01 - E02.mp4").is_file());
    }

    #[test]
    fn a_title_that_is_illegal_in_a_name_is_cleaned_for_the_file_only() {
        let scratch = Scratch::new("rename-sanitize");
        let path = scratch.copy_in("sample.mkv");
        let fields = renaming_fields("Face/Off: The Movie");

        let changes = plan(std::slice::from_ref(&path), &fields, &Patterns::default());

        // The tag keeps the punctuation; only the file name loses it.
        assert_eq!(changes[0].new_title.as_deref(), Some("Face/Off: The Movie"));
        assert_eq!(changes[0].new_name(), Some("Face Off The Movie (1982).mkv"));

        let outcomes = apply(&changes, &fields);
        assert_eq!(outcomes[0].result, Ok(()));

        let renamed = scratch.path("Face Off The Movie (1982).mkv");
        assert!(renamed.is_file());
        assert_eq!(
            read(&renamed).expect("read back").title.as_deref(),
            Some("Face/Off: The Movie")
        );
    }

    // ---------- sidecars ----------

    /// Fields that write a sidecar, with the things only a sidecar carries.
    fn sidecar_fields(title: &str) -> EditFields {
        let mut fields = EditFields::default();
        fields.set_title(title);
        fields.set_year("1982");
        fields.set_write_nfo(true);
        fields.set_plot("A blade runner hunts replicants.");
        fields.set_sort_title("Blade Runner");
        fields.set_provider_id("78");
        fields
    }

    #[test]
    fn a_sidecar_is_planned_beside_the_file_and_written_on_apply() {
        let scratch = Scratch::new("nfo-write");
        let path = scratch.copy_in("sample.mkv");
        let fields = sidecar_fields("Blade Runner");

        let changes = plan(std::slice::from_ref(&path), &fields, &Patterns::default());
        assert_eq!(changes[0].nfo_name().as_deref(), Some("sample.nfo"));
        assert!(changes[0].is_writable());

        let outcomes = apply(&changes, &fields);
        assert_eq!(outcomes[0].result, Ok(()));

        let sidecar = scratch.path("sample.nfo");
        let written = fs::read_to_string(&sidecar).expect("the sidecar should exist");

        assert!(written.contains("<movie>"), "{written}");
        assert!(written.contains("<title>Blade Runner</title>"), "{written}");
        assert!(
            written.contains("<sorttitle>Blade Runner</sorttitle>"),
            "{written}"
        );
        assert!(written.contains("<year>1982</year>"), "{written}");
        assert!(
            written.contains("<plot>A blade runner hunts replicants.</plot>"),
            "{written}"
        );
        assert!(
            written.contains("<uniqueid type=\"tmdb\">78</uniqueid>"),
            "{written}"
        );
    }

    #[test]
    fn a_sidecar_takes_the_name_the_rename_gives_the_file() {
        // It has to: Jellyfin pairs a sidecar with the video by name, so one
        // written under the old name would be read for nothing.
        let scratch = Scratch::new("nfo-renamed");
        let path = scratch.copy_in("sample.mkv");
        let mut fields = sidecar_fields("Blade Runner");
        fields.set_rename_files(true);

        let changes = plan(std::slice::from_ref(&path), &fields, &Patterns::default());
        assert_eq!(
            changes[0].nfo_name().as_deref(),
            Some("Blade Runner (1982).nfo")
        );

        let outcomes = apply(&changes, &fields);
        assert_eq!(outcomes[0].result, Ok(()));

        assert!(scratch.path("Blade Runner (1982).mkv").is_file());
        assert!(scratch.path("Blade Runner (1982).nfo").is_file());
        assert!(!scratch.path("sample.nfo").exists(), "not the old name");
    }

    #[test]
    fn a_sidecar_somebody_else_wrote_is_refused_rather_than_replaced() {
        // It may hold a hand-curated plot and a full cast. Replacing it with
        // this application's handful of fields would be a silent loss.
        let scratch = Scratch::new("nfo-taken");
        let path = scratch.copy_in("sample.mkv");
        let mut fields = sidecar_fields("Blade Runner");
        fields.set_rename_files(true);

        let occupied = scratch.path("Blade Runner (1982).nfo");
        fs::write(&occupied, b"<movie><plot>mine</plot></movie>").expect("occupy the name");

        let changes = plan(std::slice::from_ref(&path), &fields, &Patterns::default());

        assert!(!changes[0].is_writable());
        assert!(matches!(
            changes[0].nfo_problem,
            Some(nfo::Problem::Exists(_))
        ));

        let outcomes = apply(&changes, &fields);
        assert!(outcomes.is_empty(), "{outcomes:?}");
        assert_eq!(
            fs::read(&occupied).expect("still there"),
            b"<movie><plot>mine</plot></movie>",
            "an existing sidecar must never be overwritten"
        );
        assert!(path.is_file(), "and the video must not have moved either");
    }

    #[test]
    fn this_application_s_own_sidecar_is_replaced_without_complaint() {
        // Re-running the same edit has to work, or the feature would be
        // write-once. The sidecar beside the file as it stands is ours.
        let scratch = Scratch::new("nfo-rewrite");
        let path = scratch.copy_in("sample.mkv");
        let fields = sidecar_fields("Blade Runner");

        let first = plan(std::slice::from_ref(&path), &fields, &Patterns::default());
        assert_eq!(apply(&first, &fields)[0].result, Ok(()));

        let again = plan(std::slice::from_ref(&path), &fields, &Patterns::default());

        assert_eq!(again[0].nfo_problem, None);
        assert!(again[0].is_writable());
        assert_eq!(apply(&again, &fields)[0].result, Ok(()));
    }

    #[test]
    fn each_episode_sidecar_carries_that_episode_s_own_number() {
        let scratch = Scratch::new("nfo-episode");
        let first = scratch.copy_in("sample.mkv");
        let second = scratch.copy_in("silent.mp4");

        let mut fields = series_fields("Firefly", "1", "1");
        fields.set_write_nfo(true);

        let changes = plan(&[first, second], &fields, &Patterns::default());
        let outcomes = apply(&changes, &fields);
        assert!(
            outcomes.iter().all(|outcome| outcome.result.is_ok()),
            "{outcomes:?}"
        );

        let one = fs::read_to_string(scratch.path("sample.nfo")).expect("the first sidecar");
        assert!(one.contains("<episodedetails>"), "{one}");
        assert!(one.contains("<season>1</season>"), "{one}");
        assert!(one.contains("<episode>1</episode>"), "{one}");
        assert!(one.contains("<title>Firefly - S01 - E01</title>"), "{one}");

        // Numbered one further on, exactly as the sequence promises.
        let two = fs::read_to_string(scratch.path("silent.nfo")).expect("the second sidecar");
        assert!(two.contains("<episode>2</episode>"), "{two}");
    }

    #[test]
    fn two_rips_of_one_film_cannot_share_a_sidecar() {
        // `sample.mkv` and `sample.mp4` do not clash as videos, because the
        // extension keeps them apart. Their sidecars drop the extension, so
        // they do, and one would quietly overwrite the other.
        let scratch = Scratch::new("nfo-same-stem");
        let mkv = scratch.copy_in("sample.mkv");
        let mp4 = scratch.copy_in("sample.mp4");

        let fields = sidecar_fields("Blade Runner");
        let changes = plan(&[mkv.clone(), mp4.clone()], &fields, &Patterns::default());

        assert!(
            changes.iter().all(|change| !change.is_writable()),
            "both halves of the clash must be reported"
        );
        for change in &changes {
            assert!(matches!(
                change.nfo_problem,
                Some(nfo::Problem::Duplicate(_))
            ));
            assert_eq!(change.nfo, None, "and neither may still be planned");
        }

        let outcomes = apply(&changes, &fields);
        assert!(outcomes.is_empty(), "{outcomes:?}");
        assert!(!scratch.path("sample.nfo").exists());
    }

    #[test]
    fn renaming_separates_two_rips_that_would_otherwise_clash() {
        // The same two files, renamed: the pattern gives each its own name,
        // so each gets its own sidecar and nothing is refused.
        let scratch = Scratch::new("nfo-same-stem-renamed");
        let mkv = scratch.copy_in("sample.mkv");
        let mp4 = scratch.copy_in("sample.mp4");

        let mut fields = series_fields("Firefly", "1", "1");
        fields.set_write_nfo(true);
        fields.set_rename_files(true);

        let changes = plan(&[mkv, mp4], &fields, &Patterns::default());

        assert!(
            changes.iter().all(PlannedChange::is_writable),
            "{changes:?}"
        );
        assert_eq!(
            changes[0].nfo_name().as_deref(),
            Some("Firefly - S01 - E01.nfo")
        );
        assert_eq!(
            changes[1].nfo_name().as_deref(),
            Some("Firefly - S01 - E02.nfo")
        );
    }

    #[test]
    fn no_sidecar_is_written_when_the_switch_is_off() {
        let scratch = Scratch::new("nfo-off");
        let path = scratch.copy_in("sample.mkv");
        let fields = renaming_fields("Blade Runner");

        let changes = plan(std::slice::from_ref(&path), &fields, &Patterns::default());

        assert_eq!(changes[0].nfo, None);
        assert_eq!(changes[0].nfo_name(), None);

        let outcomes = apply(&changes, &fields);
        assert_eq!(outcomes[0].result, Ok(()));
        assert!(!scratch.path("Blade Runner (1982).nfo").exists());
    }

    #[test]
    fn a_sidecar_with_nothing_to_say_is_not_written() {
        // Local metadata outranks TMDb, so an empty sidecar would stop
        // Jellyfin filling the gaps rather than merely saying nothing.
        let scratch = Scratch::new("nfo-empty");
        let path = scratch.copy_in("sample.mkv");

        let mut fields = EditFields::default();
        fields.set_write_nfo(true);

        let changes = plan(std::slice::from_ref(&path), &fields, &Patterns::default());

        assert_eq!(changes[0].nfo, None);
        assert!(changes[0].is_writable());

        let _ = apply(&changes, &fields);
        assert!(!scratch.path("sample.nfo").exists());
    }

    #[test]
    fn a_sidecar_write_that_fails_still_reports_where_the_file_went() {
        // The rename happened. The caller's grid and ticks are keyed by path,
        // so hiding the move would leave a row pointing at nothing.
        let scratch = Scratch::new("nfo-fails-after-rename");
        let path = scratch.copy_in("sample.mkv");
        let mut fields = sidecar_fields("Blade Runner");
        fields.set_rename_files(true);

        let mut changes = plan(std::slice::from_ref(&path), &fields, &Patterns::default());

        // Aim the sidecar at a directory, which cannot be written as a file.
        let blocked = scratch.path("a-directory");
        fs::create_dir_all(&blocked).expect("a directory in the way");
        changes[0].nfo = Some((blocked, "<movie/>".to_owned()));

        let outcomes = apply(&changes, &fields);

        assert!(outcomes[0].result.is_err(), "{outcomes:?}");
        assert_eq!(
            outcomes[0].renamed_to.as_deref(),
            Some(scratch.path("Blade Runner (1982).mkv").as_path()),
            "the move has to be reported even though the sidecar failed"
        );

        let report = summarize(&outcomes);
        assert_eq!(report.written, 0);
        assert_eq!(report.renamed.len(), 1);
    }

    #[test]
    fn a_file_already_correctly_named_is_not_renamed() {
        let scratch = Scratch::new("rename-noop");
        let original = scratch.copy_in("sample.mkv");
        let path = scratch.path("Blade Runner (1982).mkv");
        fs::rename(&original, &path).expect("stage the file under its final name");

        let fields = renaming_fields("Blade Runner");
        let changes = plan(std::slice::from_ref(&path), &fields, &Patterns::default());

        assert_eq!(changes[0].rename_to, None, "no rename is needed");
        assert!(changes[0].is_writable());

        let outcomes = apply(&changes, &fields);
        assert_eq!(outcomes[0].result, Ok(()));
        assert!(path.is_file(), "the file must still be there");
    }

    #[test]
    fn two_files_wanting_one_name_are_both_refused() {
        let scratch = Scratch::new("rename-duplicate");
        let first = scratch.copy_in("sample.mkv");
        let second = scratch.path("other.mkv");
        fs::copy(&first, &second).expect("a second file in the same folder");

        // Renaming without sequencing gives every file the same name, which
        // would silently destroy all but one of them.
        let fields = renaming_fields("Blade Runner");
        let changes = plan(
            &[first.clone(), second.clone()],
            &fields,
            &Patterns::default(),
        );

        assert!(
            changes.iter().all(|change| !change.is_writable()),
            "both halves of a clash must be reported, not just the second"
        );
        for change in &changes {
            assert!(matches!(change.problem, Some(NameProblem::Duplicate(_))));
        }

        let outcomes = apply(&changes, &fields);
        assert!(outcomes.is_empty(), "{outcomes:?}");
        assert!(first.is_file() && second.is_file(), "nothing may be lost");
    }

    #[test]
    fn renaming_onto_a_file_that_is_not_in_the_selection_is_refused() {
        let scratch = Scratch::new("rename-taken");
        let path = scratch.copy_in("sample.mkv");
        let occupied = scratch.path("Blade Runner (1982).mkv");
        fs::write(&occupied, b"not a video, but it is in the way").expect("occupy the name");

        let fields = renaming_fields("Blade Runner");
        let changes = plan(std::slice::from_ref(&path), &fields, &Patterns::default());

        assert!(!changes[0].is_writable());
        assert!(matches!(changes[0].problem, Some(NameProblem::Taken(_))));

        let outcomes = apply(&changes, &fields);
        assert!(outcomes.is_empty(), "{outcomes:?}");
        assert_eq!(
            fs::read(&occupied).expect("still there"),
            b"not a video, but it is in the way",
            "an existing file must never be overwritten by a rename"
        );
    }

    #[test]
    fn a_title_that_sanitizes_away_entirely_is_refused() {
        let scratch = Scratch::new("rename-unusable");
        let path = scratch.copy_in("sample.mkv");
        let fields = renaming_fields("///");

        let changes = plan(std::slice::from_ref(&path), &fields, &Patterns::default());

        assert!(!changes[0].is_writable());
        assert!(matches!(changes[0].problem, Some(NameProblem::Unusable(_))));
        assert!(path.is_file());
    }

    #[test]
    fn a_pattern_that_points_outside_the_folder_is_refused() {
        let scratch = Scratch::new("rename-escape");
        let path = scratch.copy_in("sample.mkv");
        let fields = renaming_fields("Blade Runner");

        let patterns = Patterns {
            movie_file: "../%Title%.%FileExtension%".to_owned(),
            ..Patterns::default()
        };
        let changes = plan(std::slice::from_ref(&path), &fields, &patterns);

        assert!(
            !changes[0].is_writable(),
            "a pattern must not move a file out"
        );
        assert!(matches!(changes[0].problem, Some(NameProblem::Unusable(_))));
        assert_eq!(scratch.entry_count(), 1, "nothing may be written anywhere");
    }

    #[test]
    fn a_name_problem_carries_the_name_that_caused_it() {
        assert_eq!(NameProblem::Unusable("a.mkv".to_owned()).name(), "a.mkv");
        assert_eq!(NameProblem::Duplicate("b.mkv".to_owned()).name(), "b.mkv");
        assert_eq!(NameProblem::Taken("c.mkv".to_owned()).name(), "c.mkv");
    }

    #[test]
    fn a_report_carries_the_renames_so_the_caller_can_follow_them() {
        let outcomes = vec![
            WriteOutcome {
                path: PathBuf::from("/media/raw_t00.mkv"),
                renamed_to: Some(PathBuf::from("/media/Firefly - S01 - E01.mkv")),
                result: Ok(()),
            },
            wrote("/media/already-named.mkv", Ok(())),
        ];

        let report = summarize(&outcomes);

        assert_eq!(report.written, 2);
        assert_eq!(
            report.renamed,
            [(
                PathBuf::from("/media/raw_t00.mkv"),
                PathBuf::from("/media/Firefly - S01 - E01.mkv"),
            )],
            "only the file that moved should be listed"
        );
    }

    #[test]
    fn a_rename_that_failed_is_never_reported_as_having_happened() {
        let outcomes = vec![WriteOutcome {
            path: PathBuf::from("/media/raw_t00.mkv"),
            renamed_to: None,
            result: Err(MetadataError::Refused("no room".to_owned())),
        }];

        let report = summarize(&outcomes);

        assert_eq!(report.written, 0);
        assert_eq!(report.renamed, [], "a failed write moved nothing");
    }

    #[test]
    fn applying_a_rename_reports_where_the_file_went() {
        let scratch = Scratch::new("outcome-rename");
        let path = scratch.copy_in("sample.mkv");
        let fields = renaming_fields("Blade Runner");

        let changes = plan(std::slice::from_ref(&path), &fields, &Patterns::default());
        let outcomes = apply(&changes, &fields);

        assert_eq!(outcomes[0].result, Ok(()));
        assert_eq!(
            outcomes[0].renamed_to.as_deref(),
            Some(scratch.path("Blade Runner (1982).mkv").as_path())
        );

        let report = summarize(&outcomes);
        assert_eq!(report.renamed.len(), 1);
        assert_eq!(report.renamed[0].0, path);
    }

    #[test]
    fn a_write_without_a_rename_reports_no_move() {
        let scratch = Scratch::new("outcome-no-rename");
        let path = scratch.copy_in("sample.mkv");

        let changes = plan(
            std::slice::from_ref(&path),
            &all_fields(),
            &Patterns::default(),
        );
        let outcomes = apply(&changes, &all_fields());

        assert_eq!(outcomes[0].result, Ok(()));
        assert_eq!(outcomes[0].renamed_to, None);
        let report = summarize(&outcomes);
        assert_eq!(report.renamed, [], "nothing was renamed");
    }
}
