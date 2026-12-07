// SPDX-License-Identifier: MPL-2.0

//! Matroska and `WebM` metadata, through [`fastmkv`].
//!
//! `fastmkv` patches the tag elements where they sit instead of remuxing, so
//! editing a film does not rewrite gigabytes of video. It decides every byte
//! before writing anything, which is why a refusal here is safe: the file is
//! exactly as it was.

use std::path::Path;

use fastmkv::{Kind, Padding};

use super::Genre;
use super::edit::EditFields;
use super::metadata::{
    ContainerIo, MediaTags, MetadataError, build_via_temp, parse_year, replace_via_temp,
};

/// The Matroska tag holding the release date.
///
/// One of Matroska's official tag names, so a media server that reads tags at
/// all reads this one.
const TAG_DATE_RELEASED: &str = "DATE_RELEASED";

/// The Matroska tag holding the genre.
const TAG_GENRE: &str = "GENRE";

/// The Matroska and `WebM` backend.
pub struct MkvIo;

impl ContainerIo for MkvIo {
    fn read(&self, path: &Path) -> Result<MediaTags, MetadataError> {
        let metadata = fastmkv::read(path).map_err(convert_error)?;
        let genre_text = metadata.get(TAG_GENRE).map(str::to_owned);
        let genre = genre_text.as_deref().and_then(Genre::from_label);
        Ok(MediaTags {
            // `Info\Title` is where ffmpeg puts a title and what players show,
            // rather than a TITLE tag.
            title: metadata.title.clone(),
            year: metadata.get(TAG_DATE_RELEASED).and_then(parse_year),
            genre,
            unknown_genre: match genre {
                Some(_) => None,
                None => genre_text,
            },
        })
    }

    fn write(&self, path: &Path, fields: &EditFields) -> Result<(), MetadataError> {
        let mut mkv = fastmkv::open(path).map_err(convert_error)?;

        if let Some(title) = fields.title() {
            mkv.set_title(Some(title)).map_err(convert_error)?;
        }
        if let Some(year) = fields.year() {
            mkv.set(TAG_DATE_RELEASED, &year.to_string())
                .map_err(convert_error)?;
        }
        if let Some(genre) = fields.genre {
            mkv.set(TAG_GENRE, genre.label()).map_err(convert_error)?;
        }

        match mkv.plan() {
            Ok(plan) if plan.is_empty() => Ok(()),
            Ok(plan) => replace_via_temp(path, |temp| {
                // The plan was decided from `path`; `temp` holds the same
                // bytes, which is what `apply_to` requires.
                plan.apply_to(temp).map_err(convert_error)
            }),
            Err(error) if error.kind() == Some(Kind::NeedsReseat) => {
                // The tags cannot grow where they are. Reseating rebuilds the
                // file with room at the front, carrying the pending edits, and
                // needs a destination that does not yet exist.
                build_via_temp(path, |temp| {
                    mkv.reseat(temp, Padding::default()).map_err(convert_error)
                })
            }
            Err(error) => Err(convert_error(error)),
        }
    }
}

/// Translate a `fastmkv` failure into this application's error type.
///
/// The distinction `fastmkv` draws is worth keeping: a `Refused` happened
/// before any byte was written, so the file is untouched, while a
/// `WriteFailed` left a file part-written — which, because every write here is
/// staged in a temporary copy, is never the user's original.
fn convert_error(error: fastmkv::Error) -> MetadataError {
    match error {
        fastmkv::Error::Io(inner) => MetadataError::Io(inner.to_string()),
        fastmkv::Error::WriteFailed(inner) => {
            MetadataError::Io(format!("write failed part-way: {inner}"))
        }
        fastmkv::Error::Refused(refusal) => MetadataError::Refused(refusal.detail),
    }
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
    fn a_freshly_muxed_file_reports_no_metadata_this_application_edits() {
        let scratch = Scratch::new("mkv-empty");
        let path = scratch.copy_in("sample.mkv");

        let tags = MkvIo.read(&path).expect("read tags");

        assert_eq!(tags.title, None);
        assert_eq!(tags.year, None);
        assert_eq!(tags.genre, None);
    }

    #[test]
    fn every_field_survives_a_write_and_a_read() {
        let scratch = Scratch::new("mkv-round-trip");
        let path = scratch.copy_in("sample.mkv");

        MkvIo.write(&path, &all_fields()).expect("write tags");
        let tags = MkvIo.read(&path).expect("read tags");

        assert_eq!(tags.title.as_deref(), Some("Blade Runner"));
        assert_eq!(tags.year, Some(1982));
        assert_eq!(tags.genre, Some(Genre::ScienceFiction));
        assert_eq!(tags.unknown_genre, None);
    }

    #[test]
    fn a_write_leaves_no_temporary_file_beside_the_original() {
        let scratch = Scratch::new("mkv-tidy");
        let path = scratch.copy_in("sample.mkv");

        MkvIo.write(&path, &all_fields()).expect("write tags");

        assert_eq!(scratch.entry_count(), 1, "staging should have been cleaned");
    }

    #[test]
    fn the_video_payload_is_not_rewritten_by_a_tag_edit() {
        let scratch = Scratch::new("mkv-payload");
        let path = scratch.copy_in("sample.mkv");
        let before = std::fs::read(&path).expect("read the fixture");

        MkvIo.write(&path, &all_fields()).expect("write tags");
        let after = std::fs::read(&path).expect("read it back");

        // The point of this backend: tags change, the media does not get
        // remuxed. The frame data is the tail of the file, so if the edit had
        // rebuilt the container this would not still be present verbatim.
        let frames = &before[before.len() / 2..];
        assert!(
            after.windows(frames.len()).any(|window| window == frames),
            "the media payload should have been left where it was"
        );
    }

    #[test]
    fn a_blank_field_leaves_what_the_file_already_holds() {
        let scratch = Scratch::new("mkv-partial");
        let path = scratch.copy_in("sample.mkv");
        MkvIo.write(&path, &all_fields()).expect("write everything");

        let mut genre_only = EditFields::default();
        genre_only.set_genre_index(Genre::Thriller.index());
        MkvIo.write(&path, &genre_only).expect("write the genre");

        let tags = MkvIo.read(&path).expect("read tags");

        assert_eq!(tags.genre, Some(Genre::Thriller), "the genre changed");
        assert_eq!(
            tags.title.as_deref(),
            Some("Blade Runner"),
            "the title was not supplied, so it should be untouched"
        );
        assert_eq!(tags.year, Some(1982), "the year should be untouched");
    }

    #[test]
    fn writing_no_fields_at_all_is_a_no_op_that_still_succeeds() {
        let scratch = Scratch::new("mkv-noop");
        let path = scratch.copy_in("sample.mkv");
        let before = std::fs::read(&path).expect("read the fixture");

        MkvIo
            .write(&path, &EditFields::default())
            .expect("write nothing");

        assert_eq!(
            std::fs::read(&path).expect("read it back"),
            before,
            "an empty edit should not touch a byte"
        );
        assert_eq!(scratch.entry_count(), 1);
    }

    #[test]
    fn a_genre_this_application_does_not_know_is_reported_as_unknown() {
        let scratch = Scratch::new("mkv-odd-genre");
        let path = scratch.copy_in("sample.mkv");

        // Written through `fastmkv` directly: the editor's dropdown cannot
        // produce a genre outside `Genre`, but a file tagged elsewhere can.
        let mut mkv = fastmkv::open(&path).expect("open for tagging");
        mkv.set(TAG_GENRE, "Film Noir").expect("set an odd genre");
        mkv.plan()
            .expect("plan the edit")
            .apply()
            .expect("apply the edit");

        let tags = MkvIo.read(&path).expect("read tags");

        assert_eq!(tags.genre, None);
        assert_eq!(tags.unknown_genre.as_deref(), Some("Film Noir"));
        assert_eq!(tags.genre_text(), Some("Film Noir"));
    }

    #[test]
    fn a_date_that_is_not_a_year_is_reported_as_no_year() {
        let scratch = Scratch::new("mkv-odd-date");
        let path = scratch.copy_in("sample.mkv");

        let mut mkv = fastmkv::open(&path).expect("open for tagging");
        mkv.set(TAG_DATE_RELEASED, "sometime in the eighties")
            .expect("set an odd date");
        mkv.plan()
            .expect("plan the edit")
            .apply()
            .expect("apply the edit");

        assert_eq!(MkvIo.read(&path).expect("read tags").year, None);
    }

    /// The reseat path: when the edited metadata will not fit in the padding
    /// at the front of the file, `fastmkv` refuses to patch it and the file
    /// has to be rebuilt with room made. That rebuild replaces the user's
    /// file, so it is worth a test of its own.
    #[test]
    fn metadata_too_large_for_the_padding_is_written_by_rebuilding_the_file() {
        let scratch = Scratch::new("mkv-reseat");
        let path = scratch.copy_in("sample.mkv");
        let long_title = "A Very Long Title ".repeat(40);

        let mut fields = EditFields::default();
        fields.set_title(long_title.clone());
        fields.set_year("1982");
        fields.set_genre_index(Genre::Western.index());

        MkvIo.write(&path, &fields).expect("write by reseating");
        let tags = MkvIo.read(&path).expect("read tags");

        assert_eq!(tags.title.as_deref(), Some(long_title.trim_end()));
        assert_eq!(tags.year, Some(1982));
        assert_eq!(tags.genre, Some(Genre::Western));
        assert_eq!(scratch.entry_count(), 1, "staging should have been cleaned");
    }

    #[test]
    fn a_rebuilt_file_is_still_a_readable_container() {
        let scratch = Scratch::new("mkv-reseat-valid");
        let path = scratch.copy_in("sample.mkv");

        let mut fields = EditFields::default();
        fields.set_title("Z".repeat(500));
        MkvIo.write(&path, &fields).expect("write by reseating");

        // A second edit proves the rebuilt file still passes the preflight,
        // which a truncated or mis-indexed container would not.
        let mut second = EditFields::default();
        second.set_genre_index(Genre::Comedy.index());
        MkvIo.write(&path, &second).expect("edit the rebuilt file");

        let tags = MkvIo.read(&path).expect("read tags");
        assert_eq!(tags.genre, Some(Genre::Comedy));
        assert_eq!(tags.title.as_deref(), Some("Z".repeat(500).as_str()));
    }

    #[test]
    fn reading_a_file_that_is_not_there_is_an_io_failure() {
        let scratch = Scratch::new("mkv-missing");
        let path = scratch.path("gone.mkv");

        let error = MkvIo.read(&path).expect_err("there is no file");

        assert!(matches!(error, MetadataError::Io(_)));
    }

    #[test]
    fn writing_a_file_that_is_not_there_is_an_io_failure() {
        let scratch = Scratch::new("mkv-missing-write");
        let path = scratch.path("gone.mkv");

        let error = MkvIo
            .write(&path, &all_fields())
            .expect_err("there is no file");

        assert!(matches!(error, MetadataError::Io(_)));
    }

    #[test]
    fn a_file_that_is_not_matroska_is_refused_before_anything_is_written() {
        let scratch = Scratch::new("mkv-not-mkv");
        let path = scratch.path("pretend.mkv");
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("fixtures")
                .join("sample.mp4"),
            &path,
        )
        .expect("plant an MP4 under an MKV name");
        let before = std::fs::read(&path).expect("read the decoy");

        let error = MkvIo
            .write(&path, &all_fields())
            .expect_err("an MP4 is not Matroska");

        assert!(
            matches!(error, MetadataError::Refused(_)),
            "unexpected error: {error:?}"
        );
        assert_eq!(
            std::fs::read(&path).expect("read it back"),
            before,
            "a refusal must leave the file exactly as it was"
        );
        assert_eq!(scratch.entry_count(), 1);
    }

    #[test]
    fn each_backend_failure_keeps_its_own_meaning() {
        let io = convert_error(fastmkv::Error::Io(std::io::Error::other("disk gone")));
        let partial = convert_error(fastmkv::Error::WriteFailed(std::io::Error::other("cut")));
        let refused = convert_error(fastmkv::Error::Refused(fastmkv::Refusal {
            kind: Kind::NotMatroska,
            detail: "not matroska".to_owned(),
        }));

        assert_eq!(io, MetadataError::Io("disk gone".to_owned()));
        assert!(matches!(partial, MetadataError::Io(_)));
        assert!(
            partial.detail().contains("part-way"),
            "a partial write should say so: {partial:?}"
        );
        assert_eq!(refused, MetadataError::Refused("not matroska".to_owned()));
    }
}
