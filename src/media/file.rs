// SPDX-License-Identifier: MPL-2.0

//! The in-memory representation of a discovered video file.

use cosmic::iced::Length;
use cosmic::widget::Icon;
use cosmic::widget::icon;
use cosmic::widget::table::{ItemCategory, ItemInterface};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use std::borrow::Cow;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Shown in place of a modification time that is unavailable.
const UNKNOWN_TIME: &str = "\u{2014}";

/// A video file found by a scan.
///
/// Display strings are computed once at scan time rather than on every frame,
/// since `view` runs for each redraw and a media library can hold thousands of
/// files.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MediaFile {
    /// Absolute path to the file.
    pub path: PathBuf,
    /// File name including extension.
    pub file_name: String,
    /// Lowercased extension without the leading dot.
    pub extension: String,
    /// Directory holding the file, relative to the scan root.
    pub relative_dir: String,
    /// Size on disk in bytes.
    pub size: u64,
    /// Last modification time, when the platform reports one.
    pub modified: Option<SystemTime>,
    /// Whether the user has ticked this row for editing.
    ///
    /// The authoritative set of ticked files lives in the application model;
    /// this mirrors it so the table widget, which only sees the row, can draw
    /// the right checkbox.
    pub checked: bool,

    /// Pre-rendered size, e.g. `1.4 GiB`.
    size_display: String,
    /// Pre-rendered modification time, e.g. `2026-12-06 14:03`.
    modified_display: String,
    /// Lowercased file name, kept for case-insensitive sorting.
    sort_key: String,
    /// Lowercased `relative_dir/file_name`, matched against the filter so a
    /// keystroke costs one substring search and no allocation.
    search_key: String,
}

impl MediaFile {
    /// Builds a [`MediaFile`] from a path and its metadata.
    ///
    /// `root` is the directory the scan started from and is used to derive the
    /// relative directory shown in the table.
    #[must_use]
    pub fn new(path: PathBuf, root: &Path, size: u64, modified: Option<SystemTime>) -> Self {
        let file_name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();

        let extension = path
            .extension()
            .map(|ext| ext.to_string_lossy().to_lowercase())
            .unwrap_or_default();

        let relative_dir = path
            .parent()
            .and_then(|parent| parent.strip_prefix(root).ok())
            .map(|relative| relative.to_string_lossy().into_owned())
            .unwrap_or_default();

        let sort_key = file_name.to_lowercase();
        let search_key = if relative_dir.is_empty() {
            sort_key.clone()
        } else {
            format!("{}/{}", relative_dir.to_lowercase(), sort_key)
        };

        Self {
            size_display: format_size(size),
            modified_display: modified.map_or_else(|| UNKNOWN_TIME.to_owned(), format_timestamp),
            sort_key,
            search_key,
            path,
            file_name,
            extension,
            relative_dir,
            size,
            modified,
            checked: false,
        }
    }

    /// Returns `true` when the lowercased `query` matches the file name or its
    /// directory. An empty query matches everything.
    #[must_use]
    pub fn matches(&self, query: &str) -> bool {
        query.is_empty() || self.search_key.contains(query)
    }

    /// The directory shown in the table: `.` for files directly in the root.
    #[must_use]
    pub fn location_display(&self) -> &str {
        if self.relative_dir.is_empty() {
            "."
        } else {
            &self.relative_dir
        }
    }
}

/// The sortable columns of the file table.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum Column {
    /// The tick box deciding whether a file is edited.
    Checked,
    #[default]
    Name,
    Location,
    Kind,
    Size,
    Modified,
}

impl Column {
    /// Every column, in display order.
    pub const ALL: [Self; 6] = [
        Self::Checked,
        Self::Name,
        Self::Location,
        Self::Kind,
        Self::Size,
        Self::Modified,
    ];
}

impl std::fmt::Display for Column {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let label = match self {
            // The tick column's meaning is carried by the boxes themselves; a
            // heading would only crowd them.
            Self::Checked => String::new(),
            Self::Name => crate::fl!("column-name"),
            Self::Location => crate::fl!("column-location"),
            Self::Kind => crate::fl!("column-kind"),
            Self::Size => crate::fl!("column-size"),
            Self::Modified => crate::fl!("column-modified"),
        };

        formatter.write_str(&label)
    }
}

impl ItemCategory for Column {
    fn width(&self) -> Length {
        match self {
            Self::Checked => Length::Fixed(28.0),
            Self::Name => Length::FillPortion(6),
            Self::Location => Length::FillPortion(4),
            Self::Kind => Length::FillPortion(1),
            Self::Size => Length::FillPortion(2),
            Self::Modified => Length::FillPortion(3),
        }
    }
}

impl ItemInterface<Column> for MediaFile {
    fn get_icon(&self, category: Column) -> Option<Icon> {
        match category {
            Column::Checked => {
                let name = if self.checked {
                    "checkbox-checked-symbolic"
                } else {
                    "checkbox-symbolic"
                };

                Some(icon::from_name(name).size(16).icon())
            }
            Column::Name => Some(icon::from_name("video-x-generic-symbolic").size(16).icon()),
            _ => None,
        }
    }

    fn get_text(&self, category: Column) -> Cow<'static, str> {
        match category {
            Column::Checked => Cow::Borrowed(""),
            Column::Name => Cow::Owned(self.file_name.clone()),
            Column::Location => Cow::Owned(self.location_display().to_string()),
            Column::Kind => Cow::Owned(self.extension.to_uppercase()),
            Column::Size => Cow::Owned(self.size_display.clone()),
            Column::Modified => Cow::Owned(self.modified_display.clone()),
        }
    }

    fn compare(&self, other: &Self, category: Column) -> Ordering {
        match category {
            // Ascending puts unticked first, so one more click gathers every
            // ticked file at the top.
            Column::Checked => self
                .checked
                .cmp(&other.checked)
                .then_with(|| self.sort_key.cmp(&other.sort_key)),
            Column::Name => self.sort_key.cmp(&other.sort_key),
            Column::Location => self
                .relative_dir
                .to_lowercase()
                .cmp(&other.relative_dir.to_lowercase())
                .then_with(|| self.sort_key.cmp(&other.sort_key)),
            Column::Kind => self
                .extension
                .cmp(&other.extension)
                .then_with(|| self.sort_key.cmp(&other.sort_key)),
            Column::Size => self.size.cmp(&other.size),
            Column::Modified => self.modified.cmp(&other.modified),
        }
    }
}

/// Formats a byte count using binary units.
#[must_use]
fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    const STEP: f64 = 1024.0;

    if bytes < 1024 {
        return format!("{bytes} B");
    }

    // Precision is lost only above 4 PiB, far beyond any single video file.
    #[allow(clippy::cast_precision_loss)]
    let mut value = bytes as f64;
    let mut unit = 0;

    while value >= STEP && unit + 1 < UNITS.len() {
        value /= STEP;
        unit += 1;
    }

    format!("{value:.1} {}", UNITS[unit])
}

/// Formats a modification time in the local time zone.
///
/// A time the platform cannot represent yields the same dash as a file with no
/// modification time at all: a timestamp column is not worth failing a scan
/// over. `TimeZone::system()` falls back to UTC rather than failing when no
/// time zone database is readable.
#[must_use]
fn format_timestamp(time: SystemTime) -> String {
    let Ok(timestamp) = Timestamp::try_from(time) else {
        return UNKNOWN_TIME.to_owned();
    };

    timestamp
        .to_zoned_datetime(TimeZone::system())
        .strftime("%Y-%m-%d %H:%M")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_modification_time_is_rendered_to_the_minute_in_local_time() {
        let formatted =
            format_timestamp(SystemTime::UNIX_EPOCH + Duration::from_secs(1_765_000_000));

        // The actual value depends on the machine's time zone, so the shape is
        // what gets pinned: `YYYY-MM-DD HH:MM`.
        let bytes = formatted.as_bytes();
        assert_eq!(formatted.len(), 16, "unexpected rendering: {formatted}");
        assert_eq!(bytes[4], b'-', "{formatted}");
        assert_eq!(bytes[7], b'-', "{formatted}");
        assert_eq!(bytes[10], b' ', "{formatted}");
        assert_eq!(bytes[13], b':', "{formatted}");
        assert_eq!(
            formatted.chars().filter(char::is_ascii_digit).count(),
            12,
            "{formatted}"
        );
    }

    #[test]
    fn a_time_the_calendar_cannot_represent_shows_the_same_dash_as_no_time() {
        // Roughly the year 14650, past the end of the representable range.
        let far_future = SystemTime::UNIX_EPOCH + Duration::from_secs(400_000_000_000);

        assert_eq!(format_timestamp(far_future), UNKNOWN_TIME);
        assert_eq!(
            MediaFile::new(PathBuf::from("/media/a.mkv"), Path::new("/media"), 1, None)
                .modified_display,
            UNKNOWN_TIME,
        );
    }

    #[test]
    fn formats_sizes_in_binary_units() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(1024), "1.0 KiB");
        assert_eq!(format_size(1_572_864), "1.5 MiB");
        assert_eq!(format_size(3 * 1024 * 1024 * 1024), "3.0 GiB");
    }

    #[test]
    fn derives_relative_directory_from_scan_root() {
        let root = Path::new("/media/tv");
        let file = MediaFile::new(
            PathBuf::from("/media/tv/Show/Season 01/ep1.mkv"),
            root,
            1024,
            None,
        );

        assert_eq!(file.file_name, "ep1.mkv");
        assert_eq!(file.extension, "mkv");
        assert_eq!(file.relative_dir, "Show/Season 01");
    }

    #[test]
    fn files_in_the_root_report_a_dot_location() {
        let root = Path::new("/media/movies");
        let file = MediaFile::new(PathBuf::from("/media/movies/film.mp4"), root, 1024, None);

        assert_eq!(file.relative_dir, "");
        assert_eq!(file.location_display(), ".");
    }

    #[test]
    fn columns_sort_by_their_own_field() {
        let root = Path::new("/media/tv");
        let small = MediaFile::new(root.join("b.mkv"), root, 10, None);
        let large = MediaFile::new(root.join("a.mp4"), root, 20, None);

        assert_eq!(small.compare(&large, Column::Name), Ordering::Greater);
        assert_eq!(small.compare(&large, Column::Size), Ordering::Less);
        assert_eq!(small.compare(&large, Column::Kind), Ordering::Less);
    }

    #[test]
    fn location_and_kind_fall_back_to_the_name_on_a_tie() {
        let root = Path::new("/media/tv");
        let first = MediaFile::new(root.join("Season 01/b.mkv"), root, 10, None);
        let second = MediaFile::new(root.join("Season 01/a.mkv"), root, 10, None);

        assert_eq!(first.location_display(), "Season 01");
        assert_eq!(first.compare(&second, Column::Location), Ordering::Greater);
        assert_eq!(first.compare(&second, Column::Kind), Ordering::Greater);
    }

    #[test]
    fn location_sorts_before_the_name() {
        let root = Path::new("/media/tv");
        let early = MediaFile::new(root.join("Season 01/z.mkv"), root, 10, None);
        let late = MediaFile::new(root.join("Season 02/a.mkv"), root, 10, None);

        assert_eq!(early.compare(&late, Column::Location), Ordering::Less);
    }

    #[test]
    fn every_column_renders_text_for_a_row() {
        let root = Path::new("/media/tv");
        let file = MediaFile::new(
            root.join("Season 01/ep1.mkv"),
            root,
            2048,
            Some(SystemTime::UNIX_EPOCH),
        );

        assert_eq!(file.get_text(Column::Name), "ep1.mkv");
        assert_eq!(file.get_text(Column::Location), "Season 01");
        assert_eq!(file.get_text(Column::Kind), "MKV");
        assert_eq!(file.get_text(Column::Size), "2.0 KiB");
        assert!(!file.get_text(Column::Modified).is_empty());
    }

    #[test]
    fn a_file_without_a_modification_time_shows_a_dash() {
        let root = Path::new("/media/tv");
        let file = MediaFile::new(root.join("ep1.mkv"), root, 1, None);

        assert_eq!(file.get_text(Column::Modified), "\u{2014}");
    }

    #[test]
    fn only_the_name_column_carries_an_icon() {
        let root = Path::new("/media/tv");
        let file = MediaFile::new(root.join("ep1.mkv"), root, 1, None);

        assert!(file.get_icon(Column::Name).is_some());
        for column in [
            Column::Location,
            Column::Kind,
            Column::Size,
            Column::Modified,
        ] {
            assert!(file.get_icon(column).is_none());
        }
    }

    #[test]
    fn every_column_has_a_non_zero_width() {
        for column in Column::ALL {
            assert_ne!(column.width(), Length::FillPortion(0), "{column:?}");
            assert_ne!(column.width(), Length::Fixed(0.0), "{column:?}");
        }
    }

    #[test]
    fn every_column_but_the_tick_box_has_a_heading() {
        for column in Column::ALL {
            if column == Column::Checked {
                assert!(
                    column.to_string().is_empty(),
                    "the tick column is labelled by its boxes"
                );
            } else {
                assert!(!column.to_string().is_empty(), "{column:?}");
            }
        }
    }

    #[test]
    fn the_tick_column_shows_a_box_reflecting_the_row() {
        let root = Path::new("/media/tv");
        let mut file = MediaFile::new(root.join("ep1.mkv"), root, 1, None);

        assert!(!file.checked, "rows start unticked");
        assert!(file.get_icon(Column::Checked).is_some());
        assert_eq!(file.get_text(Column::Checked), "");

        file.checked = true;
        assert!(file.get_icon(Column::Checked).is_some());
    }

    #[test]
    fn the_tick_column_sorts_unticked_first_then_by_name() {
        let root = Path::new("/media/tv");
        let mut ticked = MediaFile::new(root.join("z.mkv"), root, 1, None);
        ticked.checked = true;
        let unticked = MediaFile::new(root.join("a.mkv"), root, 1, None);

        assert_eq!(unticked.compare(&ticked, Column::Checked), Ordering::Less);

        let mut other = MediaFile::new(root.join("b.mkv"), root, 1, None);
        other.checked = true;
        assert_eq!(other.compare(&ticked, Column::Checked), Ordering::Less);
    }

    #[test]
    fn matching_is_case_insensitive_over_name_and_location() {
        let root = Path::new("/media/tv");
        let file = MediaFile::new(
            PathBuf::from("/media/tv/Firefly/Season 01/Serenity.mkv"),
            root,
            1024,
            None,
        );

        assert!(file.matches(""));
        assert!(file.matches("serenity"));
        assert!(file.matches("firefly"));
        assert!(!file.matches("bebop"));
    }
}
