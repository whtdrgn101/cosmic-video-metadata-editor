// SPDX-License-Identifier: MPL-2.0

//! MP4 and M4V metadata, through [`lofty`].
//!
//! Tags are written as iTunes-style `ilst` atoms, which is what media servers
//! and players read out of an MP4.

use std::fs::File;
use std::path::Path;

use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::{TaggedFile, TaggedFileExt};
use lofty::prelude::{Accessor, ItemKey, TagExt};
use lofty::probe::Probe;
use lofty::tag::Tag;

use super::Genre;
use super::edit::EditFields;
use super::metadata::{ContainerIo, MediaTags, MetadataError, parse_year, replace_via_temp};

/// The MP4 and M4V backend.
pub struct Mp4Io;

impl ContainerIo for Mp4Io {
    fn read(&self, path: &Path) -> Result<MediaTags, MetadataError> {
        let tagged = read_tagged(path)?;
        let Some(tag) = tagged.primary_tag() else {
            // No tag atom at all. The file is fine; it simply says nothing.
            return Ok(MediaTags::default());
        };
        let genre_text = tag.genre();
        let genre = genre_text.as_deref().and_then(Genre::from_label);
        Ok(MediaTags {
            title: tag.title().map(std::borrow::Cow::into_owned),
            // `lofty` maps the MP4 release-date atom `\u{a9}day` to this key,
            // and for an MP4 that is the only date key it maps at all.
            year: tag.get_string(ItemKey::RecordingDate).and_then(parse_year),
            genre,
            unknown_genre: match genre {
                Some(_) => None,
                None => genre_text.map(std::borrow::Cow::into_owned),
            },
        })
    }

    fn write(&self, path: &Path, fields: &EditFields) -> Result<(), MetadataError> {
        let mut tagged = read_tagged(path)?;
        let tag_type = tagged.primary_tag_type();
        if tagged.primary_tag_mut().is_none() {
            tagged.insert_tag(Tag::new(tag_type));
        }
        let Some(tag) = tagged.primary_tag_mut() else {
            // `insert_tag` with the file's own primary type just succeeded, so
            // this cannot happen; refusing beats unwrapping.
            return Err(MetadataError::Refused(
                "the file accepted no tag of its own primary type".to_owned(),
            ));
        };

        if let Some(title) = fields.title() {
            tag.set_title(title.to_owned());
        }
        if let Some(year) = fields.year() {
            // The MP4 release-date atom is a string, so a bare year is valid
            // and is what a ripped film usually carries.
            tag.insert_text(ItemKey::RecordingDate, year.to_string());
        }
        if let Some(genre) = fields.genre {
            tag.set_genre(genre.label().to_owned());
        }

        let tag = tag.clone();
        replace_via_temp(path, |temp| {
            tag.save_to_path(temp, WriteOptions::default())
                .map_err(|error| MetadataError::Refused(error.to_string()))
        })
    }
}

/// Open a file for tag work.
///
/// Properties are deliberately not parsed. `lofty` is primarily an audio
/// library and its MP4 property reader rejects a file that holds no audio
/// track with "file contains no audio tracks" — which a legitimate video-only
/// rip is. Tags are all this application wants, so skipping properties both
/// widens what can be edited and saves reading the sample tables.
fn read_tagged(path: &Path) -> Result<TaggedFile, MetadataError> {
    let mut file = File::open(path)?;
    Probe::new(&mut file)
        .options(ParseOptions::new().read_properties(false))
        .guess_file_type()
        .map_err(|error| MetadataError::Io(error.to_string()))?
        .read()
        .map_err(|error| MetadataError::Refused(error.to_string()))
}



#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::metadata::scratch::Scratch;

    /// Editor values covering all three fields.
    fn all_fields() -> EditFields {
        let mut fields = EditFields::default();
        fields.set_title("Blade Runner");
        fields.set_year("1982");
        fields.set_genre_index(Genre::ScienceFiction.index());
        fields
    }

    #[test]
    fn a_freshly_muxed_file_reports_no_metadata() {
        let scratch = Scratch::new("mp4-empty");
        let path = scratch.copy_in("sample.mp4");

        let tags = Mp4Io.read(&path).expect("read tags");

        assert_eq!(tags, MediaTags::default());
        assert_eq!(tags.summary(), None);
    }

    #[test]
    fn every_field_survives_a_write_and_a_read() {
        let scratch = Scratch::new("mp4-round-trip");
        let path = scratch.copy_in("sample.mp4");

        Mp4Io.write(&path, &all_fields()).expect("write tags");
        let tags = Mp4Io.read(&path).expect("read tags");

        assert_eq!(tags.title.as_deref(), Some("Blade Runner"));
        assert_eq!(tags.year, Some(1982));
        assert_eq!(tags.genre, Some(Genre::ScienceFiction));
        assert_eq!(tags.unknown_genre, None);
    }

    /// `lofty`'s MP4 property reader rejects a file with no audio track, which
    /// a legitimate video-only rip is. Properties are therefore skipped, and
    /// this is the test that keeps them skipped.
    #[test]
    fn a_video_only_file_can_still_be_tagged() {
        let scratch = Scratch::new("mp4-silent");
        let path = scratch.copy_in("silent.mp4");

        Mp4Io.write(&path, &all_fields()).expect("write tags");
        let tags = Mp4Io.read(&path).expect("read tags");

        assert_eq!(tags.title.as_deref(), Some("Blade Runner"));
        assert_eq!(tags.year, Some(1982));
    }

    #[test]
    fn a_blank_field_leaves_what_the_file_already_holds() {
        let scratch = Scratch::new("mp4-partial");
        let path = scratch.copy_in("sample.mp4");
        Mp4Io.write(&path, &all_fields()).expect("write everything");

        let mut genre_only = EditFields::default();
        genre_only.set_genre_index(Genre::Thriller.index());
        Mp4Io.write(&path, &genre_only).expect("write the genre");

        let tags = Mp4Io.read(&path).expect("read tags");

        assert_eq!(tags.genre, Some(Genre::Thriller), "the genre changed");
        assert_eq!(
            tags.title.as_deref(),
            Some("Blade Runner"),
            "the title was not supplied, so it should be untouched"
        );
        assert_eq!(tags.year, Some(1982), "the year should be untouched");
    }

    #[test]
    fn writing_no_fields_at_all_leaves_the_tags_alone() {
        let scratch = Scratch::new("mp4-noop");
        let path = scratch.copy_in("sample.mp4");
        Mp4Io.write(&path, &all_fields()).expect("write everything");

        Mp4Io
            .write(&path, &EditFields::default())
            .expect("write nothing");
        let tags = Mp4Io.read(&path).expect("read tags");

        assert_eq!(tags.title.as_deref(), Some("Blade Runner"));
        assert_eq!(tags.genre, Some(Genre::ScienceFiction));
    }

    #[test]
    fn a_genre_this_application_does_not_know_is_reported_as_unknown() {
        let scratch = Scratch::new("mp4-odd-genre");
        let path = scratch.copy_in("sample.mp4");

        // Written through `lofty` directly: the editor's dropdown cannot
        // produce a genre outside `Genre`, but a file tagged elsewhere can.
        let mut tagged = read_tagged(&path).expect("open for tagging");
        let tag_type = tagged.primary_tag_type();
        tagged.insert_tag(Tag::new(tag_type));
        let tag = tagged.primary_tag_mut().expect("the tag just inserted");
        tag.set_genre("Film Noir".to_owned());
        tag.save_to_path(&path, WriteOptions::default())
            .expect("save the odd genre");

        let tags = Mp4Io.read(&path).expect("read tags");

        assert_eq!(tags.genre, None);
        assert_eq!(tags.unknown_genre.as_deref(), Some("Film Noir"));
        assert_eq!(tags.genre_text(), Some("Film Noir"));
    }

    /// A file muxed with no metadata boxes at all has no tag for `lofty` to
    /// hand back, which is a different path from a tag that is merely empty.
    #[test]
    fn a_file_with_no_tag_atom_reads_as_empty_and_can_still_be_tagged() {
        let scratch = Scratch::new("mp4-bare");
        let path = scratch.copy_in("bare.mp4");

        assert_eq!(Mp4Io.read(&path).expect("read tags"), MediaTags::default());

        Mp4Io.write(&path, &all_fields()).expect("write tags");
        let tags = Mp4Io.read(&path).expect("read tags again");

        assert_eq!(tags.title.as_deref(), Some("Blade Runner"));
        assert_eq!(tags.year, Some(1982));
        assert_eq!(tags.genre, Some(Genre::ScienceFiction));
    }

    #[test]
    fn reading_a_file_that_is_not_there_is_an_io_failure() {
        let scratch = Scratch::new("mp4-missing");
        let path = scratch.path("gone.mp4");

        let error = Mp4Io.read(&path).expect_err("there is no file");

        assert!(matches!(error, MetadataError::Io(_)));
    }

    #[test]
    fn writing_a_file_that_is_not_there_is_an_io_failure() {
        let scratch = Scratch::new("mp4-missing-write");
        let path = scratch.path("gone.mp4");

        let error = Mp4Io
            .write(&path, &all_fields())
            .expect_err("there is no file");

        assert!(matches!(error, MetadataError::Io(_)));
    }

    #[test]
    fn a_file_that_is_not_an_mp4_is_refused_rather_than_mangled() {
        let scratch = Scratch::new("mp4-not-mp4");
        let path = scratch.path("pretend.mp4");
        std::fs::write(&path, b"this is not a container at all").expect("write the decoy");

        let error = Mp4Io.read(&path).expect_err("a text file is not an MP4");

        assert!(
            matches!(error, MetadataError::Io(_) | MetadataError::Refused(_)),
            "unexpected error: {error:?}"
        );
    }

}
