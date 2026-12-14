// SPDX-License-Identifier: MPL-2.0

//! Kodi-style `.nfo` sidecars, which is what Jellyfin actually reads.
//!
//! Embedded Matroska tags are very nearly a dead end for Jellyfin: the library
//! it parses with does not support them, what little arrives comes through
//! `ffprobe`, and "prefer embedded titles over filenames" has a long history
//! of doing nothing for films. A sidecar has none of those problems — the
//! documentation says local `.nfo` metadata cannot be disabled and takes
//! priority over remote providers like TMDb.
//!
//! So this is where the fields no container can carry usefully belong: the
//! plot, the sort title, and the provider identifier that stops Jellyfin
//! guessing from a file name at all.
//!
//! Nothing here reads a sidecar. Writing one is the whole job; what a user
//! already has beside their media is theirs, and [`plan_for`] refuses rather
//! than replaces it.

use std::fs;
use std::path::{Path, PathBuf};

use super::Genre;
use super::provider::Provider;

/// The extension a sidecar is given, without the leading dot.
pub const EXTENSION: &str = "nfo";

/// Which root element a sidecar uses, which is how Jellyfin tells a film from
/// an episode.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    /// A film: `<movie>`.
    Movie,
    /// One episode of a series: `<episodedetails>`.
    Episode,
}

impl Kind {
    /// The root element's name.
    #[must_use]
    pub const fn element(self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Episode => "episodedetails",
        }
    }

    /// The kind a selection produces, by whether it is sequenced as a series.
    #[must_use]
    pub const fn for_episodic(episodic: bool) -> Self {
        if episodic { Self::Episode } else { Self::Movie }
    }
}

/// What one sidecar will say.
///
/// Held as resolved values rather than as rendered XML so that the
/// confirmation can show the user the fields themselves, and so a test can
/// assert on them without parsing. Every field is optional because a blank
/// editor field writes nothing, exactly as it does for a container tag.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Nfo {
    /// Film or episode, deciding the root element.
    pub kind: Option<Kind>,
    /// The composed title, the same one written to the container.
    pub title: Option<String>,
    /// A title to sort under, when it differs from the title.
    pub sort_title: Option<String>,
    /// The release year.
    pub year: Option<u16>,
    /// The plot summary.
    pub plot: Option<String>,
    /// The genre.
    pub genre: Option<Genre>,
    /// The provider and its identifier, which is what stops Jellyfin guessing.
    pub provider: Option<(Provider, String)>,
    /// This episode's season.
    pub season: Option<u16>,
    /// This episode's number within the season.
    pub episode: Option<u16>,
}

impl Nfo {
    /// Whether this sidecar would say anything at all.
    ///
    /// A sidecar holding only a root element is worse than no sidecar: local
    /// metadata takes priority over TMDb, so an empty one would actively stop
    /// Jellyfin filling the gaps in.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.title.is_none()
            && self.sort_title.is_none()
            && self.year.is_none()
            && self.plot.is_none()
            && self.genre.is_none()
            && self.provider.is_none()
            && self.season.is_none()
            && self.episode.is_none()
    }

    /// The sidecar as the XML Jellyfin's reader expects.
    ///
    /// Element names are the ones the reader documents: `title`, `sorttitle`,
    /// `year`, `plot`, `genre`, `uniqueid` with a `type` attribute, and
    /// `season` and `episode` for an episode. They are not translated — they
    /// are parsed by a media server, not read by a person.
    #[must_use]
    pub fn render(&self) -> String {
        let root = self.kind.unwrap_or(Kind::Movie).element();
        let mut out = String::with_capacity(256);

        out.push_str("<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>\n");
        out.push('<');
        out.push_str(root);
        out.push_str(">\n");

        if let Some(title) = self.title.as_deref() {
            push_element(&mut out, "title", title);
        }
        if let Some(sort_title) = self.sort_title.as_deref() {
            push_element(&mut out, "sorttitle", sort_title);
        }
        if let Some(year) = self.year {
            push_element(&mut out, "year", &year.to_string());
        }
        if let Some(plot) = self.plot.as_deref() {
            push_element(&mut out, "plot", plot);
        }
        if let Some(genre) = self.genre {
            push_element(&mut out, "genre", genre.label());
        }
        if let Some(season) = self.season {
            push_element(&mut out, "season", &season.to_string());
        }
        if let Some(episode) = self.episode {
            push_element(&mut out, "episode", &episode.to_string());
        }
        if let Some((provider, id)) = self.provider.as_ref() {
            // The attribute carries the provider's own name, not the longer
            // form a file name uses: the reader keys on `tmdb`, not `tmdbid`.
            out.push_str("  <uniqueid type=\"");
            push_escaped(&mut out, provider.nfo_type());
            out.push_str("\">");
            push_escaped(&mut out, id);
            out.push_str("</uniqueid>\n");
        }

        out.push_str("</");
        out.push_str(root);
        out.push_str(">\n");
        out
    }
}

/// Append `<name>value</name>`, indented, with `value` escaped.
fn push_element(out: &mut String, name: &str, value: &str) {
    out.push_str("  <");
    out.push_str(name);
    out.push('>');
    push_escaped(out, value);
    out.push_str("</");
    out.push_str(name);
    out.push_str(">\n");
}

/// Append `text` with the five XML metacharacters replaced by entities.
///
/// Escaped rather than stripped, because a title such as `Fire & Ice` is
/// perfectly legitimate and must survive to be read back. An unescaped `&`
/// would make the whole sidecar unparseable, and Jellyfin would then ignore
/// every field in it rather than just that one.
fn push_escaped(out: &mut String, text: &str) {
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(character),
        }
    }
}

/// Where the sidecar for `video` belongs.
///
/// Jellyfin accepts `<filename of the movie>.nfo` beside the video, which is
/// the form that works for a film and an episode alike without depending on
/// how the folders are arranged. The extension is replaced rather than
/// appended, so `Serenity (2005).mkv` yields `Serenity (2005).nfo`.
///
/// `None` when the path has no file name, which a file being edited never has.
#[must_use]
pub fn path_for(video: &Path) -> Option<PathBuf> {
    let parent = video.parent()?;
    let stem = video.file_stem()?;
    let mut name = stem.to_os_string();
    name.push(".");
    name.push(EXTENSION);

    Some(parent.join(name))
}

/// Why a sidecar cannot be written.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Problem {
    /// Two files in this selection want the same sidecar.
    ///
    /// A sidecar drops the video's extension, so `Film.mkv` and `Film.mp4`
    /// both want `Film.nfo` — a clash the video names themselves do not have.
    /// Refused rather than resolved, exactly as a name clash is: one of the
    /// two would silently overwrite the other.
    Duplicate(String),
    /// Something is already at that path, and it is not ours to replace.
    ///
    /// Reported rather than overwritten for the same reason a rename is:
    /// a sidecar written by another tool may hold a hand-curated plot and a
    /// full cast, and replacing it with this application's handful of fields
    /// would be a silent loss. The user can delete it and write again.
    Exists(String),
    /// The video's path yields no usable sidecar path.
    Unusable,
}

impl Problem {
    /// The sidecar name the problem is about, for the message shown.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Duplicate(name) | Self::Exists(name) => name,
            Self::Unusable => "",
        }
    }
}

/// Work out the sidecar for a file that is about to be written.
///
/// `final_path` is where the video will be **after** any rename, because the
/// sidecar has to match the name Jellyfin will see. Returns `None` when there
/// is nothing worth writing, so a selection with no sidecar fields does not
/// litter the folder with near-empty files.
///
/// `source` is the video's current path, and a sidecar already sitting beside
/// it under its current name is not a conflict: that is this application's own
/// previous run, which the rename is about to make stale anyway.
pub fn plan_for(
    nfo: &Nfo,
    source: &Path,
    final_path: &Path,
) -> Option<Result<(PathBuf, String), Problem>> {
    if nfo.is_empty() {
        return None;
    }

    let Some(target) = path_for(final_path) else {
        return Some(Err(Problem::Unusable));
    };

    // The sidecar beside the file as it stands now is the one this run is
    // replacing, whether or not the video is being renamed.
    let own = path_for(source);

    if target.exists() && own.as_deref() != Some(target.as_path()) {
        let name = target
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());

        return Some(Err(Problem::Exists(name)));
    }

    Some(Ok((target, nfo.render())))
}

/// Write `contents` to `path`, replacing whatever is there.
///
/// Staged in a sibling temporary file and renamed into place, so an
/// interrupted write cannot leave a half-written sidecar that Jellyfin would
/// then read in preference to TMDb. The sibling keeps the rename on one
/// filesystem, exactly as the container writes do.
pub fn write(path: &Path, contents: &str) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or(Path::new("."));
    let stem = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let pid = std::process::id();

    for attempt in 0..u16::MAX {
        let temp = parent.join(format!(".{stem}.{pid}.{attempt}.vme-nfo"));
        if temp.exists() {
            continue;
        }

        return match fs::write(&temp, contents).and_then(|()| fs::rename(&temp, path)) {
            Ok(()) => Ok(()),
            Err(error) => {
                drop(fs::remove_file(&temp));
                Err(error)
            }
        };
    }

    Err(std::io::Error::other(format!(
        "no free temporary file name beside {stem}"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sidecar with every field filled in.
    fn full() -> Nfo {
        Nfo {
            kind: Some(Kind::Movie),
            title: Some("Serenity".to_owned()),
            sort_title: Some("Serenity".to_owned()),
            year: Some(2005),
            plot: Some("The crew take on a passenger.".to_owned()),
            genre: Some(Genre::ScienceFiction),
            provider: Some((Provider::Tmdb, "16320".to_owned())),
            season: None,
            episode: None,
        }
    }

    #[test]
    fn a_film_uses_the_movie_element_and_the_documented_field_names() {
        let rendered = full().render();

        assert!(rendered.starts_with("<?xml version=\"1.0\""));
        assert!(rendered.contains("<movie>"));
        assert!(rendered.contains("</movie>"));
        assert!(rendered.contains("<title>Serenity</title>"));
        assert!(rendered.contains("<sorttitle>Serenity</sorttitle>"));
        assert!(rendered.contains("<year>2005</year>"));
        assert!(rendered.contains("<plot>The crew take on a passenger.</plot>"));
        assert!(rendered.contains("<genre>Science Fiction</genre>"));
        assert!(rendered.contains("<uniqueid type=\"tmdb\">16320</uniqueid>"));
    }

    #[test]
    fn an_episode_uses_its_own_element_and_carries_its_numbers() {
        let nfo = Nfo {
            kind: Some(Kind::Episode),
            title: Some("Serenity".to_owned()),
            season: Some(1),
            episode: Some(1),
            ..Nfo::default()
        };

        let rendered = nfo.render();

        assert!(rendered.contains("<episodedetails>"));
        assert!(rendered.contains("</episodedetails>"));
        assert!(rendered.contains("<season>1</season>"));
        assert!(rendered.contains("<episode>1</episode>"));
        assert!(!rendered.contains("<movie>"));
    }

    #[test]
    fn a_number_is_written_unpadded_because_this_is_not_a_file_name() {
        let nfo = Nfo {
            kind: Some(Kind::Episode),
            season: Some(1),
            episode: Some(2),
            ..Nfo::default()
        };

        let rendered = nfo.render();

        assert!(rendered.contains("<season>1</season>"), "{rendered}");
        assert!(rendered.contains("<episode>2</episode>"), "{rendered}");
    }

    #[test]
    fn a_blank_field_writes_no_element_at_all() {
        let nfo = Nfo {
            kind: Some(Kind::Movie),
            title: Some("Serenity".to_owned()),
            ..Nfo::default()
        };

        let rendered = nfo.render();

        assert!(rendered.contains("<title>Serenity</title>"));
        assert!(!rendered.contains("<year>"));
        assert!(!rendered.contains("<plot>"));
        assert!(!rendered.contains("<genre>"));
        assert!(!rendered.contains("<uniqueid"));
        assert!(!rendered.contains("<season>"));
    }

    #[test]
    fn the_xml_metacharacters_are_escaped_rather_than_dropped() {
        // One unescaped `&` would make Jellyfin discard the whole sidecar, so
        // this is the difference between six fields and none.
        let nfo = Nfo {
            kind: Some(Kind::Movie),
            title: Some("Fire & Ice <\"the\" 'one'>".to_owned()),
            ..Nfo::default()
        };

        let rendered = nfo.render();

        assert!(
            rendered
                .contains("<title>Fire &amp; Ice &lt;&quot;the&quot; &apos;one&apos;&gt;</title>"),
            "{rendered}"
        );
        assert!(
            !rendered.contains("& "),
            "a bare ampersand must not survive"
        );
    }

    #[test]
    fn a_sidecar_with_nothing_in_it_is_never_written() {
        // Local metadata outranks TMDb, so an empty sidecar would stop
        // Jellyfin filling the gaps rather than merely saying nothing.
        assert!(Nfo::default().is_empty());
        assert!(
            Nfo {
                kind: Some(Kind::Movie),
                ..Nfo::default()
            }
            .is_empty(),
            "a root element alone is still nothing"
        );

        assert!(!full().is_empty());
    }

    #[test]
    fn every_single_field_is_enough_to_be_worth_writing() {
        let filled = [
            Nfo {
                title: Some("t".to_owned()),
                ..Nfo::default()
            },
            Nfo {
                sort_title: Some("t".to_owned()),
                ..Nfo::default()
            },
            Nfo {
                year: Some(2005),
                ..Nfo::default()
            },
            Nfo {
                plot: Some("p".to_owned()),
                ..Nfo::default()
            },
            Nfo {
                genre: Some(Genre::Drama),
                ..Nfo::default()
            },
            Nfo {
                provider: Some((Provider::Tmdb, "1".to_owned())),
                ..Nfo::default()
            },
            Nfo {
                season: Some(1),
                ..Nfo::default()
            },
            Nfo {
                episode: Some(1),
                ..Nfo::default()
            },
        ];

        for nfo in filled {
            assert!(!nfo.is_empty(), "{nfo:?}");
        }
    }

    #[test]
    fn the_kind_follows_whether_the_selection_is_a_series() {
        assert_eq!(Kind::for_episodic(true), Kind::Episode);
        assert_eq!(Kind::for_episodic(false), Kind::Movie);
        assert_eq!(Kind::Movie.element(), "movie");
        assert_eq!(Kind::Episode.element(), "episodedetails");
    }

    #[test]
    fn the_sidecar_replaces_the_extension_rather_than_appending_to_it() {
        assert_eq!(
            path_for(Path::new("/media/Serenity (2005).mkv")),
            Some(PathBuf::from("/media/Serenity (2005).nfo"))
        );
        // A dotted title keeps its dots: only the last component is the
        // extension, which is what `file_stem` already means.
        assert_eq!(
            path_for(Path::new("/media/S.W.A.T.mp4")),
            Some(PathBuf::from("/media/S.W.A.T.nfo"))
        );
    }

    #[test]
    fn a_path_with_no_file_name_has_no_sidecar() {
        assert_eq!(path_for(Path::new("/")), None);
    }

    #[test]
    fn a_problem_names_the_sidecar_it_is_about() {
        assert_eq!(Problem::Exists("a.nfo".to_owned()).name(), "a.nfo");
        assert_eq!(Problem::Duplicate("a.nfo".to_owned()).name(), "a.nfo");
        assert_eq!(Problem::Unusable.name(), "");
    }
}
