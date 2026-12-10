// SPDX-License-Identifier: MPL-2.0

//! The metadata providers Jellyfin will accept an identifier for.
//!
//! Jellyfin identifies a film or a series by searching for the title it parses
//! out of the name, which is where a wrong match comes from. An identifier in
//! the name removes the search: Jellyfin's documentation says identifiers may
//! be given "in your movie/show file or folder name", so putting one in the
//! file name is enough, and renaming is something this application already
//! does safely.
//!
//! Provider names and identifier formats are **not** localized. They are
//! values a media server parses, so they must stay exactly as Jellyfin
//! expects regardless of the interface language.

use std::fmt;

/// A metadata provider whose identifier Jellyfin recognizes in a file name.
///
/// Jellyfin's documentation lists exactly these three. `Imdb` is reached
/// through the OMDb provider rather than IMDb itself, which is why Jellyfin's
/// own guidance prefers TMDb: an IMDb identifier is translated by TMDb before
/// it is used, so it is one more thing to go wrong.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Provider {
    /// The Movie Database. The one Jellyfin recommends, so it is the default.
    #[default]
    Tmdb,
    /// The TV Database, for series.
    Tvdb,
    /// IMDb, reached through Jellyfin's OMDb provider.
    Imdb,
}

impl Provider {
    /// Every provider, in the order shown in the dropdown.
    ///
    /// TMDb first because it is both the default and the one Jellyfin's
    /// documentation steers users towards.
    pub const ALL: [Self; 3] = [Self::Tmdb, Self::Tvdb, Self::Imdb];

    /// Every provider's label, in the same order as [`Provider::ALL`].
    ///
    /// Held as a slice so the dropdown can borrow it rather than rebuild the
    /// list on every redraw, exactly as `Genre::LABELS` is.
    pub const LABELS: [&'static str; 3] = ["TMDb", "TVDb", "IMDb"];

    /// The name shown in the interface.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Tmdb => "TMDb",
            Self::Tvdb => "TVDb",
            Self::Imdb => "IMDb",
        }
    }

    /// The prefix Jellyfin matches in a file name, without the identifier.
    ///
    /// Jellyfin accepts both `tmdbid-` and the shorter `tmdb-`; the long form
    /// is used because it is the one the documentation's own examples show and
    /// it cannot be mistaken for part of a title.
    #[must_use]
    pub const fn tag_prefix(self) -> &'static str {
        match self {
            Self::Tmdb => "tmdbid",
            Self::Tvdb => "tvdbid",
            Self::Imdb => "imdbid",
        }
    }

    /// The `type` attribute of an NFO `<uniqueid>` element for this provider.
    ///
    /// Shorter than [`Provider::tag_prefix`] and deliberately separate from
    /// it: Jellyfin's NFO reader keys on the provider's name, while a file
    /// name carries the name with `id` appended. Conflating the two would put
    /// `tmdbid` in the attribute, which is not what the reader looks for.
    #[allow(dead_code, reason = "used once the NFO sidecar lands")]
    #[must_use]
    pub const fn nfo_type(self) -> &'static str {
        match self {
            Self::Tmdb => "tmdb",
            Self::Tvdb => "tvdb",
            Self::Imdb => "imdb",
        }
    }

    /// The provider at `index` in [`Provider::ALL`], for the dropdown widget.
    #[must_use]
    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }

    /// This provider's position in [`Provider::ALL`].
    #[must_use]
    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|provider| *provider == self)
            .unwrap_or_default()
    }

    /// Whether `id` is shaped like one of this provider's identifiers.
    ///
    /// TMDb and TVDb number their entries; IMDb prefixes a number with `tt`.
    /// Checked because an identifier that is wrong in this way cannot work:
    /// Jellyfin would read it, fail to resolve it, and fall back to exactly
    /// the title search the identifier was added to avoid — which looks like
    /// the application having done nothing.
    #[must_use]
    pub fn accepts(self, id: &str) -> bool {
        let id = id.trim();

        match self {
            Self::Tmdb | Self::Tvdb => {
                !id.is_empty() && id.chars().all(|digit| digit.is_ascii_digit())
            }
            Self::Imdb => {
                let digits = id
                    .strip_prefix("tt")
                    .or_else(|| id.strip_prefix("TT"))
                    .unwrap_or_default();

                !digits.is_empty() && digits.chars().all(|digit| digit.is_ascii_digit())
            }
        }
    }

    /// The identifier as it should be written, or `None` when `id` is unusable.
    ///
    /// An IMDb identifier keeps its `tt` and is lowercased, because that is
    /// the spelling IMDb itself uses and the one every example shows.
    #[must_use]
    pub fn normalize(self, id: &str) -> Option<String> {
        let id = id.trim();

        if !self.accepts(id) {
            return None;
        }

        Some(match self {
            Self::Tmdb | Self::Tvdb => id.to_owned(),
            Self::Imdb => id.to_ascii_lowercase(),
        })
    }

    /// The whole tag for a file name, such as `tmdbid-680`.
    ///
    /// The brackets are **not** included. They belong to the naming pattern,
    /// the same way the parentheses around `%Year%` do: Jellyfin accepts `[]`,
    /// `()` and `{}`, so which to use is the user's choice and not this
    /// module's.
    #[must_use]
    pub fn tag_for(self, id: &str) -> Option<String> {
        let id = self.normalize(id)?;

        Some(format!("{}-{id}", self.tag_prefix()))
    }
}

impl fmt::Display for Provider {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_provider_has_a_distinct_label_prefix_and_nfo_type() {
        for field in [
            Provider::ALL.map(Provider::label),
            Provider::ALL.map(Provider::tag_prefix),
            Provider::ALL.map(Provider::nfo_type),
        ] {
            let mut values = field.to_vec();
            let total = values.len();

            values.sort_unstable();
            values.dedup();

            assert_eq!(values.len(), total, "must be unique: {field:?}");
            assert!(values.iter().all(|value| !value.is_empty()));
        }
    }

    #[test]
    fn a_provider_round_trips_through_its_index() {
        for provider in Provider::ALL {
            assert_eq!(Provider::from_index(provider.index()), Some(provider));
        }
    }

    #[test]
    fn an_index_past_the_list_has_no_provider() {
        assert_eq!(Provider::from_index(Provider::ALL.len()), None);
    }

    #[test]
    fn the_label_slice_matches_the_variant_labels() {
        assert_eq!(Provider::LABELS.len(), Provider::ALL.len());

        for (provider, label) in Provider::ALL.iter().zip(Provider::LABELS) {
            assert_eq!(provider.label(), label);
        }
    }

    #[test]
    fn tmdb_is_the_default_because_jellyfin_prefers_it() {
        assert_eq!(Provider::default(), Provider::Tmdb);
        assert_eq!(Provider::ALL[0], Provider::Tmdb);
    }

    #[test]
    fn a_numbered_provider_takes_only_digits() {
        for provider in [Provider::Tmdb, Provider::Tvdb] {
            assert!(provider.accepts("680"));
            assert!(provider.accepts(" 680 "), "surrounding space is trimmed");

            assert!(!provider.accepts(""));
            assert!(!provider.accepts("tt0379786"));
            assert!(!provider.accepts("680a"));
            assert!(!provider.accepts("-680"));
        }
    }

    #[test]
    fn an_imdb_identifier_keeps_its_tt() {
        assert!(Provider::Imdb.accepts("tt0379786"));
        assert!(Provider::Imdb.accepts("TT0379786"), "case is ignored");

        assert!(!Provider::Imdb.accepts("0379786"), "tt is not optional");
        assert!(!Provider::Imdb.accepts("tt"));
        assert!(!Provider::Imdb.accepts(""));
        assert!(!Provider::Imdb.accepts("ttx"));
    }

    #[test]
    fn an_imdb_identifier_is_normalized_to_lower_case() {
        assert_eq!(
            Provider::Imdb.normalize("TT0379786").as_deref(),
            Some("tt0379786")
        );
        assert_eq!(
            Provider::Tmdb.normalize("  680 ").as_deref(),
            Some("680"),
            "a number is only trimmed"
        );
        assert_eq!(Provider::Tmdb.normalize("nonsense"), None);
    }

    #[test]
    fn a_tag_is_the_prefix_and_the_identifier_without_brackets() {
        // The brackets belong to the pattern, so a user can pick [], () or {}.
        assert_eq!(Provider::Tmdb.tag_for("680").as_deref(), Some("tmdbid-680"));
        assert_eq!(
            Provider::Tvdb.tag_for("266189").as_deref(),
            Some("tvdbid-266189")
        );
        assert_eq!(
            Provider::Imdb.tag_for("TT0379786").as_deref(),
            Some("imdbid-tt0379786")
        );
    }

    #[test]
    fn an_unusable_identifier_has_no_tag() {
        assert_eq!(Provider::Tmdb.tag_for(""), None);
        assert_eq!(Provider::Tmdb.tag_for("abc"), None);
        assert_eq!(Provider::Imdb.tag_for("0379786"), None);
    }

    #[test]
    fn a_tag_is_safe_to_put_in_a_file_name() {
        // Nothing a provider produces may need sanitizing away, or the
        // identifier would be corrupted on its way to the disk.
        for provider in Provider::ALL {
            let tag = provider
                .tag_for(if provider == Provider::Imdb {
                    "tt0379786"
                } else {
                    "680"
                })
                .expect("a valid identifier");

            assert_eq!(
                crate::media::naming::sanitize_title(&tag).as_deref(),
                Some(tag.as_str()),
                "{provider} must survive sanitizing unchanged"
            );
        }
    }

    #[test]
    fn display_matches_the_label() {
        assert_eq!(Provider::Tmdb.to_string(), "TMDb");
        assert_eq!(Provider::Imdb.to_string(), "IMDb");
    }
}
