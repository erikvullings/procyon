//! Lossless audio tag editing (task 0538): only the tag containers change, the audio does not.

use std::io::Cursor;

use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::{AudioFile, TaggedFile, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::items::Timestamp;
use lofty::tag::{Accessor, ItemKey, Tag};

/// What to do with one field.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum TagChange<T> {
    /// Leave it alone.
    #[default]
    Keep,
    /// Replace it.
    Set(T),
    /// Remove it.
    Clear,
}

/// The changes to one file's tags.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AudioTagEdit {
    /// Track title.
    pub title: TagChange<String>,
    /// Track artist.
    pub artist: TagChange<String>,
    /// Album artist.
    pub album_artist: TagChange<String>,
    /// Album title.
    pub album: TagChange<String>,
    /// Genre.
    pub genre: TagChange<String>,
    /// Comment.
    pub comment: TagChange<String>,
    /// Composer.
    pub composer: TagChange<String>,
    /// Release year.
    pub year: TagChange<u16>,
    /// Track number.
    pub track: TagChange<u32>,
    /// Tracks on the disc.
    pub track_total: TagChange<u32>,
    /// Disc number.
    pub disc: TagChange<u32>,
    /// Discs in the release.
    pub disc_total: TagChange<u32>,
    /// The front cover, as JPEG or PNG bytes.
    pub cover: TagChange<Vec<u8>>,
}

/// The tags an editor shows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AudioTags {
    /// Track title.
    pub title: Option<String>,
    /// Track artist.
    pub artist: Option<String>,
    /// Album artist.
    pub album_artist: Option<String>,
    /// Album title.
    pub album: Option<String>,
    /// Genre.
    pub genre: Option<String>,
    /// Comment.
    pub comment: Option<String>,
    /// Composer.
    pub composer: Option<String>,
    /// Release year.
    pub year: Option<u16>,
    /// Track number.
    pub track: Option<u32>,
    /// Tracks on the disc.
    pub track_total: Option<u32>,
    /// Disc number.
    pub disc: Option<u32>,
    /// Discs in the release.
    pub disc_total: Option<u32>,
    /// Whether a picture is embedded.
    pub has_cover: bool,
}

/// Why tags could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum AudioEditError {
    /// The content is not recognised audio.
    #[error("not a readable audio file: {0}")]
    Unreadable(String),
    /// The new cover is neither JPEG nor PNG.
    #[error("the cover picture must be a JPEG or PNG image")]
    UnsupportedCover,
    /// The format does not take these tags.
    #[error("the tags could not be written: {0}")]
    Unwritable(String),
}

fn read(bytes: &[u8]) -> Result<TaggedFile, AudioEditError> {
    let unreadable = |error: String| AudioEditError::Unreadable(error);
    Probe::new(Cursor::new(bytes))
        .guess_file_type()
        .map_err(|error| unreadable(error.to_string()))?
        .options(ParseOptions::new().read_properties(false))
        .read()
        .map_err(|error| unreadable(error.to_string()))
}

/// Reads the editable tags from a whole audio file.
///
/// # Errors
/// The bytes are not recognised audio.
pub fn read_audio_tags(bytes: &[u8]) -> Result<AudioTags, AudioEditError> {
    let tagged = read(bytes)?;
    let has_cover = tagged.tags().iter().any(|tag| !tag.pictures().is_empty());
    let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) else {
        return Ok(AudioTags {
            has_cover,
            ..AudioTags::default()
        });
    };
    let text = |key| {
        tag.get_string(key)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    Ok(AudioTags {
        title: text(ItemKey::TrackTitle),
        artist: text(ItemKey::TrackArtist),
        album_artist: text(ItemKey::AlbumArtist),
        album: text(ItemKey::AlbumTitle),
        genre: text(ItemKey::Genre),
        comment: text(ItemKey::Comment),
        composer: text(ItemKey::Composer),
        year: tag.date().map(|date| date.year),
        track: tag.track(),
        track_total: tag.track_total(),
        disc: tag.disk(),
        disc_total: tag.disk_total(),
        has_cover,
    })
}

fn put_text(tag: &mut Tag, key: ItemKey, change: &TagChange<String>) {
    match change {
        TagChange::Keep => {}
        TagChange::Set(value) if !value.trim().is_empty() => {
            tag.insert_text(key, value.trim().to_owned());
        }
        TagChange::Set(_) | TagChange::Clear => tag.remove_key(key),
    }
}

fn put_cover(tag: &mut Tag, change: &TagChange<Vec<u8>>) -> Result<(), AudioEditError> {
    let data = match change {
        TagChange::Keep => return Ok(()),
        TagChange::Set(data) => Some(data),
        TagChange::Clear => None,
    };
    while !tag.pictures().is_empty() {
        tag.remove_picture(0);
    }
    if let Some(data) = data {
        let mime = if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
            MimeType::Jpeg
        } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            MimeType::Png
        } else {
            return Err(AudioEditError::UnsupportedCover);
        };
        tag.push_picture(
            Picture::unchecked(data.clone())
                .pic_type(PictureType::CoverFront)
                .mime_type(mime)
                .build(),
        );
    }
    Ok(())
}

/// Returns the file with `edit` applied to its tags.
///
/// # Errors
/// The file cannot be read, the cover is not an image, or the format refuses the tags.
pub fn apply_audio_edit(bytes: &[u8], edit: &AudioTagEdit) -> Result<Vec<u8>, AudioEditError> {
    if *edit == AudioTagEdit::default() {
        return Ok(bytes.to_vec());
    }
    let mut tagged = read(bytes)?;
    let kind = tagged.primary_tag_type();
    if tagged.tag(kind).is_none() {
        // Start from the tags the file does have, so nothing is lost to the new block.
        let mut tag = tagged
            .first_tag()
            .cloned()
            .unwrap_or_else(|| Tag::new(kind));
        tag.re_map(kind);
        tagged.insert_tag(tag);
    }
    let Some(tag) = tagged.tag_mut(kind) else {
        return Err(AudioEditError::Unwritable(
            "the format takes no tags".into(),
        ));
    };
    put_text(tag, ItemKey::TrackTitle, &edit.title);
    put_text(tag, ItemKey::TrackArtist, &edit.artist);
    put_text(tag, ItemKey::AlbumArtist, &edit.album_artist);
    put_text(tag, ItemKey::AlbumTitle, &edit.album);
    put_text(tag, ItemKey::Genre, &edit.genre);
    put_text(tag, ItemKey::Comment, &edit.comment);
    put_text(tag, ItemKey::Composer, &edit.composer);
    match edit.year {
        TagChange::Keep => {}
        TagChange::Set(year) => tag.set_date(Timestamp {
            year,
            ..Timestamp::default()
        }),
        TagChange::Clear => tag.remove_date(),
    }
    match edit.track {
        TagChange::Keep => {}
        TagChange::Set(value) => tag.set_track(value),
        TagChange::Clear => tag.remove_track(),
    }
    match edit.track_total {
        TagChange::Keep => {}
        TagChange::Set(value) => tag.set_track_total(value),
        TagChange::Clear => tag.remove_track_total(),
    }
    match edit.disc {
        TagChange::Keep => {}
        TagChange::Set(value) => tag.set_disk(value),
        TagChange::Clear => tag.remove_disk(),
    }
    match edit.disc_total {
        TagChange::Keep => {}
        TagChange::Set(value) => tag.set_disk_total(value),
        TagChange::Clear => tag.remove_disk_total(),
    }
    put_cover(tag, &edit.cover)?;

    let mut output = Cursor::new(bytes.to_vec());
    tagged
        .save_to(&mut output, WriteOptions::default())
        .map_err(|error| AudioEditError::Unwritable(error.to_string()))?;
    Ok(output.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One second of 8 kHz mono silence as PCM WAV.
    fn wav() -> Vec<u8> {
        let samples = 8000_u32;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + samples).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        for part in [16_u32.to_le_bytes(), [1, 0, 1, 0]] {
            bytes.extend_from_slice(&part);
        }
        bytes.extend_from_slice(&8000_u32.to_le_bytes());
        bytes.extend_from_slice(&8000_u32.to_le_bytes());
        bytes.extend_from_slice(&[1, 0, 8, 0]);
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&samples.to_le_bytes());
        bytes.extend(std::iter::repeat_n(128_u8, samples as usize));
        bytes
    }

    /// The smallest FLAC: the marker and a STREAMINFO block, then stand-in frame bytes.
    fn flac() -> Vec<u8> {
        let mut bytes = b"fLaC".to_vec();
        bytes.extend_from_slice(&[0x80, 0, 0, 34]);
        bytes.extend_from_slice(&4096_u16.to_be_bytes());
        bytes.extend_from_slice(&4096_u16.to_be_bytes());
        bytes.extend_from_slice(&[0; 6]);
        // 44.1 kHz, mono, 16 bits, 0 samples.
        bytes.extend_from_slice(&[0x0A, 0xC4, 0x40, 0xF0, 0, 0, 0, 0]);
        bytes.extend_from_slice(&[0; 16]);
        bytes.extend_from_slice(&[0xFF, 0xF8, 1, 2, 3, 4]);
        bytes
    }

    /// Two silent MPEG-1 layer III frames at 128 kbit/s, 44.1 kHz.
    fn mp3() -> Vec<u8> {
        let mut frame = vec![0xFF, 0xFB, 0x90, 0x00];
        frame.resize(417, 0);
        [frame.clone(), frame].concat()
    }

    fn full_edit() -> AudioTagEdit {
        let set = |value: &str| TagChange::Set(value.to_owned());
        AudioTagEdit {
            title: set("Engine"),
            artist: set("Ada"),
            album_artist: set("The Analysts"),
            album: set("Notes"),
            genre: set("Ambient"),
            comment: set("first"),
            composer: set("Byron"),
            year: TagChange::Set(1843),
            track: TagChange::Set(3),
            track_total: TagChange::Set(9),
            disc: TagChange::Set(1),
            disc_total: TagChange::Set(2),
            cover: TagChange::Set(vec![0xFF, 0xD8, 0xFF, 0xD9]),
        }
    }

    #[test]
    fn writes_every_field_and_reads_it_back() {
        // Made with `ffmpeg -f lavfi -i anullsrc -t 0.1` (AAC in MP4, Opus in OGG).
        let m4a = include_bytes!("fixtures/silence.m4a").to_vec();
        let ogg = include_bytes!("fixtures/silence.ogg").to_vec();
        for (name, audio) in [
            ("wav", wav()),
            ("flac", flac()),
            ("mp3", mp3()),
            ("m4a", m4a),
            ("ogg", ogg),
        ] {
            let edited = apply_audio_edit(&audio, &full_edit()).expect(name);
            let tags = read_audio_tags(&edited).expect(name);

            assert_eq!(tags.title.as_deref(), Some("Engine"), "{name}");
            assert_eq!(tags.album_artist.as_deref(), Some("The Analysts"), "{name}");
            assert_eq!(tags.composer.as_deref(), Some("Byron"), "{name}");
            assert_eq!(tags.year, Some(1843), "{name}");
            assert_eq!(
                (tags.track, tags.track_total, tags.disc, tags.disc_total),
                (Some(3), Some(9), Some(1), Some(2)),
                "{name}"
            );
            assert!(tags.has_cover, "{name}");
        }
    }

    #[test]
    fn keeps_what_is_not_edited_and_leaves_the_audio_alone() {
        let tagged = apply_audio_edit(&flac(), &full_edit()).expect("tagged");
        let edit = AudioTagEdit {
            artist: TagChange::Set("Grace".into()),
            comment: TagChange::Clear,
            cover: TagChange::Clear,
            ..AudioTagEdit::default()
        };

        let edited = apply_audio_edit(&tagged, &edit).expect("edited");

        let tags = read_audio_tags(&edited).expect("read");
        assert_eq!(tags.artist.as_deref(), Some("Grace"));
        assert_eq!(tags.title.as_deref(), Some("Engine"));
        assert_eq!(tags.comment, None);
        assert!(!tags.has_cover);
        assert!(
            edited.ends_with(&[0xFF, 0xF8, 1, 2, 3, 4]),
            "frames as they were"
        );
    }

    #[test]
    fn refuses_what_is_not_audio_or_not_a_picture() {
        assert!(read_audio_tags(b"text").is_err());
        let edit = AudioTagEdit {
            cover: TagChange::Set(b"not a picture".to_vec()),
            ..AudioTagEdit::default()
        };
        assert!(matches!(
            apply_audio_edit(&wav(), &edit),
            Err(AudioEditError::UnsupportedCover)
        ));
    }
}
