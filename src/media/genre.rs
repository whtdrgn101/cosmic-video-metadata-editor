// SPDX-License-Identifier: MPL-2.0

//! The genre vocabulary offered when editing metadata.

use std::fmt;

/// A genre that can be written to a video file's metadata.
///
/// The variants mirror the list the author's earlier tool used, so files tagged
/// by either program agree.
///
/// Genre names are **not** localized: they are values written into the file's
/// metadata and read back by media servers, so they must stay stable regardless
/// of the interface language.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Genre {
    Action,
    Adventure,
    Animated,
    Anime,
    Comedy,
    Drama,
    Fantasy,
    Horror,
    Musical,
    Mystery,
    Romance,
    ScienceFiction,
    Sports,
    Thriller,
    Western,
}

impl Genre {
    /// Every genre, in the order shown in the dropdown.
    pub const ALL: [Self; 15] = [
        Self::Action,
        Self::Adventure,
        Self::Animated,
        Self::Anime,
        Self::Comedy,
        Self::Drama,
        Self::Fantasy,
        Self::Horror,
        Self::Musical,
        Self::Mystery,
        Self::Romance,
        Self::ScienceFiction,
        Self::Sports,
        Self::Thriller,
        Self::Western,
    ];

    /// Every genre's label, in the same order as [`Genre::ALL`].
    ///
    /// Held as a slice so the dropdown can borrow it instead of rebuilding the
    /// list on every redraw.
    pub const LABELS: [&'static str; 15] = [
        "Action",
        "Adventure",
        "Animated",
        "Anime",
        "Comedy",
        "Drama",
        "Fantasy",
        "Horror",
        "Musical",
        "Mystery",
        "Romance",
        "Science Fiction",
        "Sports",
        "Thriller",
        "Western",
    ];

    /// The name stored in file metadata and shown in the interface.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Action => "Action",
            Self::Adventure => "Adventure",
            Self::Animated => "Animated",
            Self::Anime => "Anime",
            Self::Comedy => "Comedy",
            Self::Drama => "Drama",
            Self::Fantasy => "Fantasy",
            Self::Horror => "Horror",
            Self::Musical => "Musical",
            Self::Mystery => "Mystery",
            Self::Romance => "Romance",
            Self::ScienceFiction => "Science Fiction",
            Self::Sports => "Sports",
            Self::Thriller => "Thriller",
            Self::Western => "Western",
        }
    }

    /// The genre at `index` in [`Genre::ALL`], used by the dropdown widget.
    #[must_use]
    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }

    /// This genre's position in [`Genre::ALL`].
    #[must_use]
    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|genre| *genre == self)
            .unwrap_or_default()
    }

    /// Parses a stored genre name, ignoring case and surrounding whitespace.
    ///
    /// The parse half of the round trip with [`Genre::label`]; it is what will
    /// read a genre back out of an existing file, so it is kept and tested
    /// ahead of the reader that will call it.
    #[allow(dead_code, reason = "used once metadata reading lands")]
    #[must_use]
    pub fn from_label(label: &str) -> Option<Self> {
        let label = label.trim();

        Self::ALL
            .iter()
            .copied()
            .find(|genre| genre.label().eq_ignore_ascii_case(label))
    }
}

impl fmt::Display for Genre {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_genre_has_a_distinct_non_empty_label() {
        let mut labels: Vec<&str> = Genre::ALL.iter().map(|genre| genre.label()).collect();
        let total = labels.len();

        labels.sort_unstable();
        labels.dedup();

        assert_eq!(labels.len(), total, "labels must be unique");
        assert!(labels.iter().all(|label| !label.is_empty()));
    }

    #[test]
    fn a_genre_round_trips_through_its_index() {
        for genre in Genre::ALL {
            assert_eq!(Genre::from_index(genre.index()), Some(genre));
        }
    }

    #[test]
    fn an_index_past_the_list_has_no_genre() {
        assert_eq!(Genre::from_index(Genre::ALL.len()), None);
    }

    #[test]
    fn a_genre_round_trips_through_its_label() {
        for genre in Genre::ALL {
            assert_eq!(Genre::from_label(genre.label()), Some(genre));
        }
    }

    #[test]
    fn parsing_a_label_ignores_case_and_whitespace() {
        assert_eq!(
            Genre::from_label("  science fiction "),
            Some(Genre::ScienceFiction)
        );
        assert_eq!(Genre::from_label("HORROR"), Some(Genre::Horror));
    }

    #[test]
    fn an_unknown_label_has_no_genre() {
        assert_eq!(Genre::from_label("Documentary"), None);
        assert_eq!(Genre::from_label(""), None);
    }

    #[test]
    fn the_label_slice_matches_the_variant_labels() {
        assert_eq!(Genre::LABELS.len(), Genre::ALL.len());

        for (genre, label) in Genre::ALL.iter().zip(Genre::LABELS) {
            assert_eq!(genre.label(), label);
        }
    }

    #[test]
    fn display_matches_the_label() {
        assert_eq!(Genre::ScienceFiction.to_string(), "Science Fiction");
    }
}
