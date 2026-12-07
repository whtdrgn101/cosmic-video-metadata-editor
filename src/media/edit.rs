// SPDX-License-Identifier: MPL-2.0

//! The metadata fields being edited, and the rules for what counts as valid.

use crate::media::Genre;

/// The earliest plausible release year: Louis Le Prince's Roundhay Garden Scene.
pub const MIN_YEAR: u16 = 1888;

/// The latest year accepted, loose enough for announced-but-unreleased titles.
pub const MAX_YEAR: u16 = 2999;

/// How many digits a year may have.
const YEAR_DIGITS: usize = 4;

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

    /// Whether no field has been filled in.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.title().is_none() && self.year_input.is_empty() && self.genre.is_none()
    }

    /// Whether these fields could be written as they stand.
    ///
    /// At least one field must be filled in, and nothing may be invalid.
    #[must_use]
    pub fn is_applicable(&self) -> bool {
        !self.is_empty() && !self.year_is_invalid()
    }

    /// Empties every field.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_set_of_fields_is_empty_and_not_applicable() {
        let fields = EditFields::default();

        assert!(fields.is_empty());
        assert!(!fields.is_applicable());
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
        assert!(!fields.is_applicable(), "an invalid year blocks applying");
    }

    #[test]
    fn clearing_the_year_is_not_an_error() {
        let mut fields = EditFields::default();
        fields.set_year("1999");
        fields.set_year("");

        assert!(fields.year_input.is_empty());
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
        assert!(fields.is_applicable());
    }

    #[test]
    fn selecting_a_genre_by_index_fills_the_field() {
        let mut fields = EditFields::default();
        fields.set_genre_index(Genre::Western.index());

        assert_eq!(fields.genre, Some(Genre::Western));
        assert!(fields.is_applicable());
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
        assert!(only_year.is_applicable());

        let mut only_genre = EditFields::default();
        only_genre.set_genre_index(0);
        assert!(only_genre.is_applicable());

        let mut only_title = EditFields::default();
        only_title.set_title("Alien");
        assert!(only_title.is_applicable());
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
}
