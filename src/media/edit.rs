// SPDX-License-Identifier: MPL-2.0

//! The metadata fields being edited, and the rules for what counts as valid.

use crate::media::naming::{self, MAX_NUMBER};
use crate::media::{Genre, Provider};

/// The earliest plausible release year: Louis Le Prince's Roundhay Garden Scene.
pub const MIN_YEAR: u16 = 1888;

/// The latest year accepted, loose enough for announced-but-unreleased titles.
pub const MAX_YEAR: u16 = 2999;

/// How many digits a year may have.
const YEAR_DIGITS: usize = 4;

/// How many digits a season or episode number may have.
const NUMBER_DIGITS: usize = 3;

/// How many characters a provider identifier may have.
///
/// Generous: TMDb is into seven digits and an IMDb identifier is `tt` plus
/// seven or eight, so this is room to spare rather than a limit anyone will
/// meet. It exists so a stray paste cannot fill the field with a document.
const PROVIDER_ID_CHARS: usize = 16;

/// The values typed into the metadata editor.
///
/// `year` is held as the raw text the user typed rather than a number, so a
/// half-typed year such as `19` neither vanishes nor becomes `0019`. Use
/// [`EditFields::year`] for the value to write.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct EditFields {
    /// The title as it should appear in the file's metadata.
    pub title: String,
    /// The year as typed; digits only, at most four.
    pub year_input: String,
    /// The chosen genre, if any.
    pub genre: Option<Genre>,
    /// Whether the ticked files are numbered as consecutive episodes.
    pub sequence_as_series: bool,
    /// The season as typed; digits only.
    pub season_input: String,
    /// The episode the sequence starts at, as typed; digits only.
    pub episode_input: String,
    /// Whether each file is renamed to match the title being written.
    pub rename_files: bool,
    /// Which metadata provider `provider_id_input` belongs to.
    pub provider: Provider,
    /// Whether a `.nfo` sidecar is written beside each file.
    pub write_nfo: bool,
    /// The plot summary, which only a sidecar can carry usefully.
    pub plot: String,
    /// A title to sort under, when it differs from the title.
    pub sort_title: String,
    /// The provider's identifier for this title, as typed.
    ///
    /// Held as text rather than parsed because the three providers do not
    /// agree on a shape: TMDb and TVDb number their entries and IMDb prefixes
    /// a number with `tt`. [`EditFields::provider_id`] is the value to use.
    pub provider_id_input: String,
}

impl EditFields {
    /// Replaces the title.
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = title.into();
    }

    /// Accepts a year as typed, keeping only the first four digits.
    ///
    /// Filtering here rather than rejecting on submit means the field simply
    /// cannot hold something that is not a year.
    pub fn set_year(&mut self, input: &str) {
        self.year_input = input
            .chars()
            .filter(char::is_ascii_digit)
            .take(YEAR_DIGITS)
            .collect();
    }

    /// Accepts a season as typed, keeping only digits.
    pub fn set_season(&mut self, input: &str) {
        self.season_input = Self::digits(input);
    }

    /// Accepts a starting episode as typed, keeping only digits.
    pub fn set_episode(&mut self, input: &str) {
        self.episode_input = Self::digits(input);
    }

    /// The leading digits of `input`, bounded by [`NUMBER_DIGITS`].
    fn digits(input: &str) -> String {
        input
            .chars()
            .filter(char::is_ascii_digit)
            .take(NUMBER_DIGITS)
            .collect()
    }

    /// Turns series sequencing on or off.
    pub fn set_sequence_as_series(&mut self, sequence: bool) {
        self.sequence_as_series = sequence;
    }

    /// Turns renaming on or off.
    pub fn set_rename_files(&mut self, rename: bool) {
        self.rename_files = rename;
    }

    /// Turns sidecar writing on or off.
    pub fn set_write_nfo(&mut self, write: bool) {
        self.write_nfo = write;
    }

    /// Replaces the plot summary.
    pub fn set_plot(&mut self, plot: impl Into<String>) {
        self.plot = plot.into();
    }

    /// Replaces the sort title.
    pub fn set_sort_title(&mut self, sort_title: impl Into<String>) {
        self.sort_title = sort_title.into();
    }

    /// Selects the provider at `index` in [`Provider::ALL`].
    ///
    /// The identifier is deliberately left alone. Switching provider with an
    /// identifier already typed is how a mistake gets corrected, and wiping
    /// the field would punish exactly that.
    pub fn set_provider_index(&mut self, index: usize) {
        if let Some(provider) = Provider::from_index(index) {
            self.provider = provider;
        }
    }

    /// Accepts a provider identifier as typed.
    ///
    /// Only letters and digits are kept, which quietly removes the brackets
    /// and the `[tmdbid-...]` wrapper someone may copy in along with the
    /// number. Whether what is left is a usable identifier is
    /// [`Provider::accepts`]'s decision, not this one's.
    pub fn set_provider_id(&mut self, input: &str) {
        self.provider_id_input = input
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(PROVIDER_ID_CHARS)
            .collect();
    }

    /// The season to write, or `None` when empty or out of range.
    ///
    /// Season `0` is accepted: media servers use it for specials.
    #[must_use]
    pub fn season(&self) -> Option<u16> {
        Self::number(&self.season_input)
    }

    /// The episode the sequence starts at, or `None` when empty or too large.
    #[must_use]
    pub fn episode(&self) -> Option<u16> {
        Self::number(&self.episode_input)
    }

    /// A season or episode number parsed from its field.
    fn number(input: &str) -> Option<u16> {
        let number = input.parse::<u16>().ok()?;

        (number <= MAX_NUMBER).then_some(number)
    }

    /// The episode number `offset` files into the sequence.
    ///
    /// `None` when the selection is not a series, or when the sequence would
    /// run past [`MAX_NUMBER`] rather than silently wrapping.
    #[must_use]
    pub fn episode_at(&self, offset: usize) -> Option<u16> {
        if !self.sequence_as_series {
            return None;
        }

        let start = self.episode()?;
        let offset = u16::try_from(offset).ok()?;

        start
            .checked_add(offset)
            .filter(|episode| *episode <= MAX_NUMBER)
    }

    /// Selects the genre at `index` in [`Genre::ALL`].
    pub fn set_genre_index(&mut self, index: usize) {
        self.genre = Genre::from_index(index);
    }

    /// The year to write, or `None` when the field is empty or out of range.
    #[must_use]
    pub fn year(&self) -> Option<u16> {
        let year = self.year_input.parse::<u16>().ok()?;

        (MIN_YEAR..=MAX_YEAR).contains(&year).then_some(year)
    }

    /// The plot to write, trimmed, or `None` when only whitespace was typed.
    ///
    /// Kept as typed otherwise, newlines included: a plot is prose, and a
    /// sidecar carries it verbatim.
    #[must_use]
    pub fn plot(&self) -> Option<&str> {
        let plot = self.plot.trim();

        (!plot.is_empty()).then_some(plot)
    }

    /// The sort title to write, trimmed, or `None` when nothing was typed.
    #[must_use]
    pub fn sort_title(&self) -> Option<&str> {
        let sort_title = self.sort_title.trim();

        (!sort_title.is_empty()).then_some(sort_title)
    }

    /// The provider identifier to use, or `None` when it is empty or unusable.
    #[must_use]
    pub fn provider_id(&self) -> Option<String> {
        self.provider.normalize(&self.provider_id_input)
    }

    /// The identifier as it belongs in a file name, such as `tmdbid-680`.
    #[must_use]
    pub fn provider_tag(&self) -> Option<String> {
        self.provider.tag_for(&self.provider_id_input)
    }

    /// Whether the identifier field holds something this provider cannot use.
    ///
    /// An empty field is not an error; `tt680` under TMDb is. Reported rather
    /// than silently dropped, because an identifier that does not resolve
    /// sends Jellyfin straight back to the title search it was meant to
    /// replace — which looks like the application having done nothing.
    #[must_use]
    pub fn provider_id_is_invalid(&self) -> bool {
        !self.provider_id_input.is_empty() && self.provider_id().is_none()
    }

    /// The title to write, trimmed, or `None` when only whitespace was typed.
    #[must_use]
    pub fn title(&self) -> Option<&str> {
        let title = self.title.trim();

        (!title.is_empty()).then_some(title)
    }

    /// Whether the year field holds something that is not a usable year.
    ///
    /// An empty field is not an error; a year of `19` or `0012` is.
    #[must_use]
    pub fn year_is_invalid(&self) -> bool {
        !self.year_input.is_empty() && self.year().is_none()
    }

    /// Whether the season or episode field is unusable.
    ///
    /// Only meaningful while sequencing: a stale number left in a hidden field
    /// is not an error the user can see, so it must not block the button.
    #[must_use]
    pub fn series_is_invalid(&self) -> bool {
        self.sequence_as_series && (self.season().is_none() || self.episode().is_none())
    }

    /// Whether the sequence would run past [`MAX_NUMBER`] over `count` files.
    #[must_use]
    pub fn sequence_overflows(&self, count: usize) -> bool {
        self.sequence_as_series && count > 0 && self.episode_at(count - 1).is_none()
    }

    /// Whether a title is needed but missing.
    ///
    /// Both composing an episode title and renaming a file start from the
    /// title, so neither can proceed without one.
    #[must_use]
    pub fn title_is_required(&self) -> bool {
        (self.sequence_as_series || self.rename_files) && self.title().is_none()
    }

    /// Whether the title would survive being put into a file name.
    ///
    /// A title of only reserved characters, such as `///`, leaves nothing to
    /// name the file after.
    #[must_use]
    pub fn title_is_unusable_as_a_name(&self) -> bool {
        self.rename_files
            && self
                .title()
                .is_some_and(|title| naming::sanitize_title(title).is_none())
    }

    /// Whether no field has been filled in.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.title().is_none()
            && self.year_input.is_empty()
            && self.genre.is_none()
            && !self.sequence_as_series
            && !self.rename_files
            && !self.write_nfo
    }

    /// Whether these fields could be written as they stand.
    ///
    /// At least one field must be filled in, and nothing may be invalid. The
    /// file count is needed because a sequence that would run off the end of
    /// the numbering is only invalid for a selection long enough to reach it.
    #[must_use]
    pub fn is_applicable_to(&self, count: usize) -> bool {
        !self.is_empty()
            && !self.year_is_invalid()
            && !self.provider_id_is_invalid()
            && !self.series_is_invalid()
            && !self.title_is_required()
            && !self.title_is_unusable_as_a_name()
            && !self.sequence_overflows(count)
    }

    /// Whether the title written to a file is composed from a pattern rather
    /// than used as typed.
    #[must_use]
    pub fn is_episodic(&self) -> bool {
        self.sequence_as_series
    }

    /// Empties every field.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod provider_tests {
    use super::*;

    /// Fields carrying a TMDb identifier.
    fn with_id(provider: Provider, id: &str) -> EditFields {
        let mut fields = EditFields::default();
        fields.set_provider_index(provider.index());
        fields.set_provider_id(id);
        fields
    }

    #[test]
    fn the_identifier_field_keeps_only_letters_and_digits() {
        let fields = with_id(Provider::Tmdb, "[tmdbid-16320]");

        // The wrapper someone pastes in with the number is simply dropped.
        assert_eq!(fields.provider_id_input, "tmdbid16320");
    }

    #[test]
    fn a_pasted_number_is_taken_as_it_is() {
        let fields = with_id(Provider::Tmdb, "16320");

        assert_eq!(fields.provider_id(), Some("16320".to_owned()));
        assert_eq!(fields.provider_tag(), Some("tmdbid-16320".to_owned()));
        assert!(!fields.provider_id_is_invalid());
    }

    #[test]
    fn an_imdb_identifier_survives_the_field_and_is_lowercased() {
        let fields = with_id(Provider::Imdb, "TT0379786");

        assert_eq!(fields.provider_tag(), Some("imdbid-tt0379786".to_owned()));
    }

    #[test]
    fn an_identifier_the_provider_cannot_use_is_reported() {
        let fields = with_id(Provider::Tmdb, "tt0379786");

        assert!(fields.provider_id_is_invalid());
        assert_eq!(fields.provider_id(), None);
        assert_eq!(fields.provider_tag(), None);
    }

    #[test]
    fn an_empty_identifier_is_not_an_error() {
        let fields = EditFields::default();

        assert!(!fields.provider_id_is_invalid());
        assert_eq!(fields.provider_id(), None);
    }

    #[test]
    fn switching_provider_keeps_what_was_typed() {
        // Which is how a mistake gets corrected: the number was right and the
        // provider was wrong.
        let mut fields = with_id(Provider::Tmdb, "tt0379786");
        assert!(fields.provider_id_is_invalid());

        fields.set_provider_index(Provider::Imdb.index());

        assert_eq!(fields.provider_id_input, "tt0379786");
        assert!(!fields.provider_id_is_invalid());
    }

    #[test]
    fn an_index_past_the_providers_changes_nothing() {
        let mut fields = with_id(Provider::Imdb, "tt1");
        fields.set_provider_index(Provider::ALL.len());

        assert_eq!(fields.provider, Provider::Imdb);
    }

    #[test]
    fn an_overlong_paste_is_cut_rather_than_kept() {
        let fields = with_id(Provider::Tmdb, &"1".repeat(40));

        assert_eq!(fields.provider_id_input.len(), PROVIDER_ID_CHARS);
    }

    #[test]
    fn a_malformed_identifier_blocks_a_write_like_a_bad_year_does() {
        let mut fields = with_id(Provider::Tmdb, "tt0379786");
        fields.set_title("Serenity");

        assert!(!fields.is_applicable_to(1));

        fields.set_provider_index(Provider::Imdb.index());
        assert!(fields.is_applicable_to(1));
    }

    #[test]
    fn an_identifier_alone_does_not_count_as_a_filled_field() {
        // Like the season and episode boxes, it only means something through
        // a switch and a pattern, so on its own there is nothing to write.
        let fields = with_id(Provider::Tmdb, "16320");

        assert!(fields.is_empty());
    }

    #[test]
    fn clearing_the_fields_resets_the_provider_too() {
        let mut fields = with_id(Provider::Imdb, "tt0379786");
        fields.clear();

        assert_eq!(fields.provider, Provider::default());
        assert_eq!(fields.provider_id_input, "");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_set_of_fields_is_empty_and_not_applicable() {
        let fields = EditFields::default();

        assert!(fields.is_empty());
        assert!(!fields.is_applicable_to(1));
        assert!(!fields.year_is_invalid());
        assert_eq!(fields.title(), None);
        assert_eq!(fields.year(), None);
    }

    #[test]
    fn the_year_field_keeps_only_digits() {
        let mut fields = EditFields::default();
        fields.set_year("1a9b9c9");

        assert_eq!(fields.year_input, "1999");
        assert_eq!(fields.year(), Some(1999));
    }

    #[test]
    fn the_year_field_stops_at_four_digits() {
        let mut fields = EditFields::default();
        fields.set_year("20260101");

        assert_eq!(fields.year_input, "2026");
    }

    #[test]
    fn a_year_outside_the_accepted_range_has_no_value() {
        let mut fields = EditFields::default();

        fields.set_year("1887");
        assert_eq!(fields.year(), None);
        assert!(fields.year_is_invalid());

        fields.set_year("1888");
        assert_eq!(fields.year(), Some(MIN_YEAR));
        assert!(!fields.year_is_invalid());

        fields.set_year("2999");
        assert_eq!(fields.year(), Some(MAX_YEAR));
    }

    #[test]
    fn a_half_typed_year_is_kept_but_not_yet_usable() {
        let mut fields = EditFields::default();
        fields.set_year("19");

        assert_eq!(fields.year_input, "19");
        assert_eq!(fields.year(), None);
        assert!(fields.year_is_invalid());
        assert!(
            !fields.is_applicable_to(1),
            "an invalid year blocks applying"
        );
    }

    #[test]
    fn clearing_the_year_is_not_an_error() {
        let mut fields = EditFields::default();
        fields.set_year("1999");
        fields.set_year("");

        assert_eq!(fields.year_input, "");
        assert!(!fields.year_is_invalid());
    }

    #[test]
    fn a_title_of_only_whitespace_counts_as_absent() {
        let mut fields = EditFields::default();
        fields.set_title("   ");

        assert_eq!(fields.title(), None);
        assert!(fields.is_empty());
    }

    #[test]
    fn a_title_is_trimmed_for_writing() {
        let mut fields = EditFields::default();
        fields.set_title("  Serenity  ");

        assert_eq!(fields.title(), Some("Serenity"));
        assert!(fields.is_applicable_to(1));
    }

    #[test]
    fn selecting_a_genre_by_index_fills_the_field() {
        let mut fields = EditFields::default();
        fields.set_genre_index(Genre::Western.index());

        assert_eq!(fields.genre, Some(Genre::Western));
        assert!(fields.is_applicable_to(1));
    }

    #[test]
    fn selecting_a_genre_past_the_list_clears_it() {
        let mut fields = EditFields::default();
        fields.set_genre_index(Genre::Horror.index());
        fields.set_genre_index(Genre::ALL.len());

        assert_eq!(fields.genre, None);
        assert!(fields.is_empty());
    }

    #[test]
    fn any_single_filled_field_makes_the_set_applicable() {
        let mut only_year = EditFields::default();
        only_year.set_year("2001");
        assert!(only_year.is_applicable_to(1));

        let mut only_genre = EditFields::default();
        only_genre.set_genre_index(0);
        assert!(only_genre.is_applicable_to(1));

        let mut only_title = EditFields::default();
        only_title.set_title("Alien");
        assert!(only_title.is_applicable_to(1));
    }

    #[test]
    fn clearing_returns_the_fields_to_empty() {
        let mut fields = EditFields::default();
        fields.set_title("Alien");
        fields.set_year("1979");
        fields.set_genre_index(Genre::Horror.index());
        assert!(!fields.is_empty());

        fields.clear();

        assert_eq!(fields, EditFields::default());
        assert!(fields.is_empty());
    }

    #[test]
    fn sequencing_needs_a_season_an_episode_and_a_title() {
        let mut fields = EditFields::default();
        fields.set_sequence_as_series(true);

        // The switch alone is not a filled-in form, but it is not "empty"
        // either: it has to report *why* it cannot be applied.
        assert!(!fields.is_empty());
        assert!(fields.series_is_invalid());
        assert!(fields.title_is_required());
        assert!(!fields.is_applicable_to(1));

        fields.set_title("Firefly");
        assert!(!fields.title_is_required());
        assert!(fields.series_is_invalid(), "still no numbers");
        assert!(!fields.is_applicable_to(1));

        fields.set_season("1");
        assert!(fields.series_is_invalid(), "still no episode");

        fields.set_episode("1");
        assert!(!fields.series_is_invalid());
        assert!(fields.is_applicable_to(1));
    }

    #[test]
    fn the_episode_number_advances_one_per_file() {
        let mut fields = EditFields::default();
        fields.set_sequence_as_series(true);
        fields.set_season("1");
        fields.set_episode("1");

        assert_eq!(fields.episode_at(0), Some(1));
        assert_eq!(fields.episode_at(1), Some(2));
        assert_eq!(fields.episode_at(12), Some(13));
    }

    #[test]
    fn a_sequence_can_start_anywhere_in_a_season() {
        // Ripping the second half of a season is the ordinary case for this.
        let mut fields = EditFields::default();
        fields.set_sequence_as_series(true);
        fields.set_season("2");
        fields.set_episode("7");

        assert_eq!(fields.episode_at(0), Some(7));
        assert_eq!(fields.episode_at(3), Some(10));
        assert_eq!(fields.season(), Some(2));
    }

    #[test]
    fn season_zero_is_accepted_for_specials() {
        let mut fields = EditFields::default();
        fields.set_season("0");
        fields.set_episode("0");

        assert_eq!(fields.season(), Some(0));
        assert_eq!(fields.episode(), Some(0));
    }

    #[test]
    fn the_number_fields_keep_only_digits_and_stop_at_three() {
        let mut fields = EditFields::default();

        fields.set_season("s0a1");
        assert_eq!(fields.season_input, "01");
        assert_eq!(fields.season(), Some(1));

        fields.set_episode("12345");
        assert_eq!(fields.episode_input, "123");
        assert_eq!(fields.episode(), Some(123));
    }

    #[test]
    fn a_number_past_the_maximum_is_not_usable() {
        let mut fields = EditFields::default();
        fields.set_season("999");
        assert_eq!(fields.season(), Some(MAX_NUMBER));

        // Four digits cannot be typed, so the only way past the maximum is a
        // sequence that runs off the end.
        fields.set_sequence_as_series(true);
        fields.set_title("Firefly");
        fields.set_episode("999");

        assert_eq!(fields.episode_at(0), Some(MAX_NUMBER));
        assert_eq!(fields.episode_at(1), None);
    }

    #[test]
    fn a_sequence_that_would_run_past_the_maximum_is_refused() {
        let mut fields = EditFields::default();
        fields.set_sequence_as_series(true);
        fields.set_title("Firefly");
        fields.set_season("1");
        fields.set_episode("998");

        // 998, 999 fits; a third file does not.
        assert!(!fields.sequence_overflows(2));
        assert!(fields.is_applicable_to(2));

        assert!(fields.sequence_overflows(3));
        assert!(
            !fields.is_applicable_to(3),
            "a sequence must not wrap or clamp silently"
        );
    }

    #[test]
    fn an_empty_selection_never_overflows() {
        let mut fields = EditFields::default();
        fields.set_sequence_as_series(true);
        fields.set_episode("999");

        assert!(!fields.sequence_overflows(0));
    }

    #[test]
    fn episode_numbers_are_only_produced_while_sequencing() {
        let mut fields = EditFields::default();
        fields.set_season("1");
        fields.set_episode("1");

        assert!(!fields.is_episodic());
        assert_eq!(fields.episode_at(0), None, "a film has no episode number");

        fields.set_sequence_as_series(true);
        assert!(fields.is_episodic());
        assert_eq!(fields.episode_at(0), Some(1));
    }

    #[test]
    fn renaming_needs_a_title_that_can_become_a_file_name() {
        let mut fields = EditFields::default();
        fields.set_rename_files(true);

        assert!(!fields.is_empty());
        assert!(fields.title_is_required());
        assert!(!fields.is_applicable_to(1));

        // A title made only of reserved characters sanitizes away to nothing.
        fields.set_title("///");
        assert!(!fields.title_is_required());
        assert!(fields.title_is_unusable_as_a_name());
        assert!(!fields.is_applicable_to(1));

        fields.set_title("Serenity");
        assert!(!fields.title_is_unusable_as_a_name());
        assert!(fields.is_applicable_to(1));
    }

    #[test]
    fn a_stale_number_in_a_hidden_field_does_not_block_a_write() {
        // The user sequenced, changed their mind, and switched it off. The
        // numbers are still in the fields but no longer on screen, so they
        // must not veto a plain title write.
        let mut fields = EditFields::default();
        fields.set_sequence_as_series(true);
        fields.set_season("1");
        fields.set_episode("");
        fields.set_title("Serenity");
        assert!(!fields.is_applicable_to(1));

        fields.set_sequence_as_series(false);

        assert!(!fields.series_is_invalid());
        assert!(fields.is_applicable_to(1));
    }

    #[test]
    fn clearing_also_resets_the_switches_and_numbers() {
        let mut fields = EditFields::default();
        fields.set_sequence_as_series(true);
        fields.set_rename_files(true);
        fields.set_season("3");
        fields.set_episode("4");
        fields.set_title("Firefly");

        fields.clear();

        assert_eq!(fields, EditFields::default());
        assert!(fields.is_empty());
        assert!(!fields.sequence_as_series);
        assert!(!fields.rename_files);
        assert_eq!(fields.season_input, "");
        assert_eq!(fields.episode_input, "");
    }
}
