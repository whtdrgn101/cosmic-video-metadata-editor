// SPDX-License-Identifier: MPL-2.0

//! Composing metadata titles and file names from user-editable patterns.
//!
//! A pattern is plain text with `%Token%` placeholders. Keeping the patterns as
//! text rather than as a fixed format is what lets the user match whatever
//! convention their media server expects — `%Title% - S%Season% - E%Episode%`
//! and the Plex-style `S%Season%E%Episode% - %Title%` are the same feature.
//!
//! Nothing here touches the filesystem; it turns values into strings and says
//! when a string would be unusable as a file name. Deciding what to do about
//! that is [`crate::media::metadata`]'s job.

/// The title the user typed.
pub const TOKEN_TITLE: &str = "Title";

/// The season number, zero-padded.
pub const TOKEN_SEASON: &str = "Season";

/// The episode number, zero-padded.
pub const TOKEN_EPISODE: &str = "Episode";

/// The original file's extension, without a leading dot.
pub const TOKEN_EXTENSION: &str = "FileExtension";

/// Every token a pattern may use, for the settings page to list.
pub const TOKENS: &[&str] = &[TOKEN_TITLE, TOKEN_SEASON, TOKEN_EPISODE, TOKEN_EXTENSION];

/// The metadata title of a film: just the title as typed.
pub const DEFAULT_MOVIE_TITLE: &str = "%Title%";

/// The metadata title of an episode.
pub const DEFAULT_EPISODE_TITLE: &str = "%Title% - S%Season% - E%Episode%";

/// The file name of a film.
pub const DEFAULT_MOVIE_FILE: &str = "%Title%.%FileExtension%";

/// The file name of an episode.
pub const DEFAULT_EPISODE_FILE: &str = "%Title% - S%Season% - E%Episode%.%FileExtension%";

/// How many digits a season or episode number is padded to.
///
/// Two, so that a directory listing sorts `01, 02, …, 10` correctly instead of
/// `1, 10, 2`. A number already wider than this keeps its own width.
pub const NUMBER_WIDTH: usize = 2;

/// The largest season or episode number accepted.
pub const MAX_NUMBER: u16 = 999;

/// Characters that cannot appear in a file name.
///
/// This is the union of what Windows and POSIX forbid, not just what Linux
/// rejects: these files are destined for a media server that may well be read
/// over SMB, and a title such as `Face/Off` would otherwise be a path rather
/// than a name.
const RESERVED: &[char] = &['/', '\\', ':', '*', '?', '"', '<', '>', '|'];

/// The four patterns in force, read from the configuration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Patterns {
    /// The metadata title written when the selection is not a series.
    pub movie_title: String,
    /// The metadata title written when the selection is sequenced as a series.
    pub episode_title: String,
    /// The file name used when the selection is not a series.
    pub movie_file: String,
    /// The file name used when the selection is sequenced as a series.
    pub episode_file: String,
}

impl Default for Patterns {
    fn default() -> Self {
        Self {
            movie_title: DEFAULT_MOVIE_TITLE.to_owned(),
            episode_title: DEFAULT_EPISODE_TITLE.to_owned(),
            movie_file: DEFAULT_MOVIE_FILE.to_owned(),
            episode_file: DEFAULT_EPISODE_FILE.to_owned(),
        }
    }
}

impl Patterns {
    /// The title pattern to use, by whether this is an episode.
    #[must_use]
    pub fn title_pattern(&self, episodic: bool) -> &str {
        if episodic {
            &self.episode_title
        } else {
            &self.movie_title
        }
    }

    /// The file name pattern to use, by whether this is an episode.
    #[must_use]
    pub fn file_pattern(&self, episodic: bool) -> &str {
        if episodic {
            &self.episode_file
        } else {
            &self.movie_file
        }
    }
}

/// What one file's tokens stand for.
#[derive(Clone, Copy, Debug)]
pub struct Values<'a> {
    /// The title, already sanitized when it is headed for a file name.
    pub title: &'a str,
    /// This file's season, when the selection is sequenced as a series.
    pub season: Option<u16>,
    /// This file's episode, when the selection is sequenced as a series.
    pub episode: Option<u16>,
    /// The original file's extension, so a rename never changes the container.
    pub extension: &'a str,
}

/// Expands every recognized `%Token%` in `pattern`.
///
/// Token names are matched case-insensitively, because the patterns are
/// hand-editable configuration. An unrecognized token is left exactly as
/// written rather than silently dropped, so a typo is visible in the preview
/// instead of quietly producing a shorter name. A recognized token with no
/// value expands to nothing.
#[must_use]
pub fn render(pattern: &str, values: &Values<'_>) -> String {
    let mut out = String::with_capacity(pattern.len() + TOKENS.len() * NUMBER_WIDTH);
    let mut rest = pattern;

    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];

        // An unterminated `%` is literal text, not the start of a token.
        let Some(end) = after.find('%') else {
            out.push_str(&rest[start..]);
            return out;
        };

        let name = &after[..end];
        if let Some(value) = substitute(name, values) {
            out.push_str(&value);
        } else {
            // Includes `%%`, where `name` is empty: kept as typed.
            out.push('%');
            out.push_str(name);
            out.push('%');
        }

        rest = &after[end + 1..];
    }

    out.push_str(rest);
    out
}

/// The text one token stands for, or `None` when the name is not a token.
fn substitute(name: &str, values: &Values<'_>) -> Option<String> {
    if name.eq_ignore_ascii_case(TOKEN_TITLE) {
        return Some(values.title.to_owned());
    }
    if name.eq_ignore_ascii_case(TOKEN_SEASON) {
        return Some(values.season.map_or_default(pad));
    }
    if name.eq_ignore_ascii_case(TOKEN_EPISODE) {
        return Some(values.episode.map_or_default(pad));
    }
    if name.eq_ignore_ascii_case(TOKEN_EXTENSION) {
        return Some(values.extension.to_owned());
    }

    None
}

/// A number zero-padded to [`NUMBER_WIDTH`], so a listing sorts correctly.
#[must_use]
pub fn pad(number: u16) -> String {
    format!("{number:0NUMBER_WIDTH$}")
}

/// A title reduced to something that can sit inside a file name.
///
/// Reserved characters become spaces rather than being deleted, so `Face/Off`
/// reads as `Face Off` and not `FaceOff`. Runs of whitespace then collapse, and
/// trailing dots go, because a name ending in a dot is invalid on Windows and
/// would otherwise produce `Title..mkv`.
///
/// Returns `None` when nothing usable is left, which is the caller's signal to
/// refuse the rename rather than invent a name.
#[must_use]
pub fn sanitize_title(title: &str) -> Option<String> {
    let replaced: String = title
        .chars()
        .map(|character| {
            if RESERVED.contains(&character) || character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();

    let collapsed = replaced.split_whitespace().collect::<Vec<&str>>().join(" ");
    let trimmed = collapsed.trim_end_matches('.').trim_end();

    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Whether `name` is safe to rename a file to.
///
/// Checked after the pattern has been expanded, not only on the title, because
/// the patterns themselves are user-editable: this is the last gate before a
/// name reaches the filesystem, and a pattern containing a slash would
/// otherwise move the file somewhere else entirely.
#[must_use]
pub fn is_safe_file_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains('\0')
        && !name.starts_with('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The values for a film, where no number applies.
    fn movie<'a>(title: &'a str, extension: &'a str) -> Values<'a> {
        Values {
            title,
            season: None,
            episode: None,
            extension,
        }
    }

    #[test]
    fn the_defaults_are_the_patterns_the_author_asked_for() {
        let patterns = Patterns::default();

        assert_eq!(patterns.title_pattern(false), "%Title%");
        assert_eq!(
            patterns.title_pattern(true),
            "%Title% - S%Season% - E%Episode%"
        );
        assert_eq!(patterns.file_pattern(false), "%Title%.%FileExtension%");
        assert_eq!(
            patterns.file_pattern(true),
            "%Title% - S%Season% - E%Episode%.%FileExtension%"
        );
    }

    #[test]
    fn an_episode_name_is_zero_padded_so_a_listing_sorts() {
        let values = Values {
            title: "Firefly",
            season: Some(1),
            episode: Some(2),
            extension: "mkv",
        };

        assert_eq!(
            render(DEFAULT_EPISODE_FILE, &values),
            "Firefly - S01 - E02.mkv"
        );
        assert_eq!(
            render(DEFAULT_EPISODE_TITLE, &values),
            "Firefly - S01 - E02"
        );
    }

    #[test]
    fn a_number_wider_than_the_pad_keeps_its_own_width() {
        assert_eq!(pad(0), "00");
        assert_eq!(pad(9), "09");
        assert_eq!(pad(10), "10");
        assert_eq!(pad(100), "100");
        assert_eq!(pad(MAX_NUMBER), "999");
    }

    #[test]
    fn a_film_uses_the_title_alone() {
        assert_eq!(
            render(DEFAULT_MOVIE_FILE, &movie("Serenity", "mp4")),
            "Serenity.mp4"
        );
        assert_eq!(
            render(DEFAULT_MOVIE_TITLE, &movie("Serenity", "mp4")),
            "Serenity"
        );
    }

    #[test]
    fn token_names_are_matched_whatever_their_case() {
        let values = Values {
            title: "Firefly",
            season: Some(3),
            episode: Some(4),
            extension: "mkv",
        };

        assert_eq!(
            render("%title% s%SEASON% e%ePiSoDe% %fileextension%", &values),
            "Firefly s03 e04 mkv"
        );
    }

    #[test]
    fn a_plex_style_pattern_works_from_the_same_tokens() {
        let values = Values {
            title: "Firefly",
            season: Some(1),
            episode: Some(11),
            extension: "mkv",
        };

        assert_eq!(
            render("S%Season%E%Episode% - %Title%.%FileExtension%", &values),
            "S01E11 - Firefly.mkv"
        );
    }

    #[test]
    fn an_unknown_token_is_left_as_typed_rather_than_dropped() {
        // A typo must be visible in the preview, not silently swallowed.
        assert_eq!(
            render("%Title% %Studio%.%FileExtension%", &movie("Alien", "mkv")),
            "Alien %Studio%.mkv"
        );
    }

    #[test]
    fn a_literal_or_unterminated_percent_survives() {
        assert_eq!(render("100%% sure", &movie("x", "mkv")), "100%% sure");
        assert_eq!(render("50% off", &movie("x", "mkv")), "50% off");
        assert_eq!(render("%Title% 50%", &movie("Alien", "mkv")), "Alien 50%");
    }

    #[test]
    fn a_pattern_with_no_tokens_is_returned_unchanged() {
        assert_eq!(
            render("fixed name.mkv", &movie("x", "mkv")),
            "fixed name.mkv"
        );
        assert_eq!(render("", &movie("x", "mkv")), "");
    }

    #[test]
    fn a_number_token_with_no_number_expands_to_nothing() {
        // Reached only by a hand-edited pattern that names a season while the
        // selection is not a series.
        assert_eq!(
            render("%Title% S%Season%.%FileExtension%", &movie("Alien", "mkv")),
            "Alien S.mkv"
        );
    }

    #[test]
    fn a_path_separator_in_a_title_becomes_a_space() {
        assert_eq!(sanitize_title("Face/Off").as_deref(), Some("Face Off"));
        assert_eq!(
            sanitize_title("Alien: Resurrection").as_deref(),
            Some("Alien Resurrection")
        );
        assert_eq!(
            sanitize_title("a\\b*c?d\"e<f>g|h").as_deref(),
            Some("a b c d e f g h")
        );
    }

    #[test]
    fn sanitizing_collapses_the_whitespace_it_creates() {
        assert_eq!(
            sanitize_title("Mission:  Impossible").as_deref(),
            Some("Mission Impossible")
        );
        assert_eq!(sanitize_title("  padded  ").as_deref(), Some("padded"));
        assert_eq!(sanitize_title("tab\there").as_deref(), Some("tab here"));
    }

    #[test]
    fn a_trailing_dot_is_removed_so_the_extension_reads_normally() {
        assert_eq!(sanitize_title("Doctor Who.").as_deref(), Some("Doctor Who"));
        assert_eq!(sanitize_title("Etc...").as_deref(), Some("Etc"));

        let sanitized = sanitize_title("Doctor Who.").unwrap_or_default();
        assert_eq!(
            render(DEFAULT_MOVIE_FILE, &movie(&sanitized, "mkv")),
            "Doctor Who.mkv"
        );
    }

    #[test]
    fn a_title_of_nothing_usable_has_no_sanitized_form() {
        assert_eq!(sanitize_title(""), None);
        assert_eq!(sanitize_title("   "), None);
        assert_eq!(sanitize_title("///"), None);
        assert_eq!(sanitize_title("..."), None);
    }

    #[test]
    fn an_inner_dot_is_kept() {
        assert_eq!(sanitize_title("S.W.A.T").as_deref(), Some("S.W.A.T"));
    }

    #[test]
    fn a_name_that_would_escape_its_directory_is_not_safe() {
        assert!(is_safe_file_name("Firefly - S01 - E02.mkv"));

        assert!(!is_safe_file_name(""));
        assert!(!is_safe_file_name("."));
        assert!(!is_safe_file_name(".."));
        assert!(!is_safe_file_name("../escaped.mkv"));
        assert!(!is_safe_file_name("sub/dir.mkv"));
        assert!(!is_safe_file_name("back\\slash.mkv"));
        assert!(!is_safe_file_name(".hidden.mkv"));
    }

    #[test]
    fn a_hand_edited_pattern_cannot_smuggle_in_a_directory() {
        // The title is clean, but the pattern is not: this is why the whole
        // expanded name is checked and not only the title.
        let rendered = render("../%Title%.%FileExtension%", &movie("Alien", "mkv"));

        assert_eq!(rendered, "../Alien.mkv");
        assert!(!is_safe_file_name(&rendered));
    }

    #[test]
    fn every_token_is_listed_for_the_settings_page() {
        for token in TOKENS {
            let rendered = render(
                &format!("%{token}%"),
                &Values {
                    title: "T",
                    season: Some(1),
                    episode: Some(1),
                    extension: "mkv",
                },
            );

            assert_ne!(rendered, format!("%{token}%"), "{token} did not expand");
        }
    }
}
