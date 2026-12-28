//! Subtitle files next to a video.

use encoding_rs::{UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252};
use fm_domain::{EntryKind, Location};
use fm_metadata::SubtitleFormat;
use fm_transport_dto::{LocationDto, VideoSubtitleDto};
use fm_vfs::{ListOptions, ProviderRegistry};
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

use crate::error::ApplicationError;
use crate::media::thumbnails::sources::refuse_online_only;

/// Largest subtitle file read.
const MAX_SIDECAR_BYTES: u64 = 8 * 1024 * 1024;
const MAX_ENTRIES_SEARCHED: usize = 20_000;
const MAX_SIDECARS: usize = 32;

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

/// The label and language when `candidate` is a subtitle of the video named `video`: the same
/// base name, optionally followed by a suffix such as `.en` or `.nl.forced`.
fn matches(video: &str, candidate: &str) -> Option<(String, Option<String>, SubtitleFormat)> {
    let (rest, extension) = candidate.rsplit_once('.')?;
    let format = SubtitleFormat::from_extension(extension)?;
    let base = stem(video);
    let head = rest.get(..base.len())?;
    if head.to_lowercase() != base.to_lowercase() {
        return None;
    }
    let suffix = match rest[base.len()..].strip_prefix('.') {
        Some(suffix) if !suffix.is_empty() && suffix.len() <= 32 => Some(suffix),
        _ if rest.len() == base.len() => None,
        _ => return None,
    };
    let language = suffix
        .and_then(|suffix| suffix.split(['.', '-', '_']).next())
        .filter(|code| (2..=3).contains(&code.len()))
        .filter(|code| code.chars().all(|c| c.is_ascii_alphabetic()))
        .map(str::to_lowercase);
    let extension = extension.to_ascii_uppercase();
    let label = match suffix {
        Some(suffix) => format!("{suffix} ({extension})"),
        None => extension,
    };
    Some((label, language, format))
}

/// The subtitle files beside `video`, in name order.
pub(super) async fn find(
    providers: &ProviderRegistry,
    video: &Location,
) -> Result<Vec<(VideoSubtitleDto, SubtitleFormat)>, ApplicationError> {
    let (Ok(Some(folder)), Ok(name)) = (video.parent(), video.name()) else {
        return Ok(Vec::new());
    };
    let provider = providers.resolve(&folder).map_err(ApplicationError::from)?;
    let mut found = Vec::new();
    let mut seen = 0;
    let mut continuation_token = None;
    loop {
        let page = provider
            .list(
                &folder,
                ListOptions {
                    page_size: 2000,
                    continuation_token: continuation_token.take(),
                },
                CancellationToken::new(),
            )
            .await
            .map_err(ApplicationError::from)?;
        seen += page.entries.len();
        for entry in page.entries {
            if entry.kind == EntryKind::Directory {
                continue;
            }
            if let Some((label, language, format)) = matches(&name, &entry.name) {
                let dto = VideoSubtitleDto {
                    label,
                    language,
                    track_id: None,
                    sidecar: Some(LocationDto::from(entry.location)),
                };
                found.push((entry.name, dto, format));
            }
        }
        match page.continuation_token {
            Some(token) if page.has_more && seen < MAX_ENTRIES_SEARCHED => {
                continuation_token = Some(token);
            }
            _ => break,
        }
    }
    found.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(found
        .into_iter()
        .take(MAX_SIDECARS)
        .map(|(_, dto, format)| (dto, format))
        .collect())
}

fn decode(bytes: &[u8]) -> String {
    let encoding = match bytes {
        [0xFF, 0xFE, ..] => UTF_16LE,
        [0xFE, 0xFF, ..] => UTF_16BE,
        _ if std::str::from_utf8(bytes).is_ok() => UTF_8,
        // What subtitle files without a mark that are not UTF-8 mostly are.
        _ => WINDOWS_1252,
    };
    encoding.decode(bytes).0.into_owned()
}

/// Reads and converts `sidecar`, which must be one of the subtitle files beside `video`.
pub(super) async fn read(
    providers: &ProviderRegistry,
    video: &Location,
    sidecar: &Location,
) -> Result<String, ApplicationError> {
    let (dto, format) = find(providers, video)
        .await?
        .into_iter()
        .find(|(dto, _)| {
            dto.sidecar
                .as_ref()
                .is_some_and(|found| Location::from(found.clone()) == *sidecar)
        })
        .ok_or(ApplicationError::NotFound)?;
    let location = dto
        .sidecar
        .map(Location::from)
        .ok_or(ApplicationError::NotFound)?;
    refuse_online_only(providers, &location)
        .await
        .map_err(|_| super::cloud_only())?;
    let provider = providers
        .resolve(&location)
        .map_err(ApplicationError::from)?;
    let entry = fm_vfs::EntryRef {
        id: fm_domain::EntryId::new(),
        location,
    };
    let reader = provider
        .open_read(&entry, CancellationToken::new())
        .await
        .map_err(ApplicationError::from)?;
    let mut bytes = Vec::new();
    reader
        .take(MAX_SIDECAR_BYTES + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(crate::files::file_editor::read_stream_error)?;
    if bytes.len() as u64 > MAX_SIDECAR_BYTES {
        return Err(ApplicationError::InvalidRequest(
            "the subtitle file is too large".to_owned(),
        ));
    }
    Ok(fm_metadata::subtitle_to_webvtt(format, &decode(&bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sidecar_shares_the_base_name_with_an_optional_suffix() {
        let found =
            |name| matches("Film.2024.mkv", name).map(|(label, language, _)| (label, language));
        assert_eq!(found("Film.2024.srt"), Some(("SRT".to_owned(), None)));
        assert_eq!(
            found("film.2024.nl.forced.vtt"),
            Some(("nl.forced (VTT)".to_owned(), Some("nl".to_owned())))
        );
        for other in ["Film.srt", "Film.20245.srt", "Film.2024.txt", "Other.ass"] {
            assert_eq!(found(other), None, "{other}");
        }
    }

    #[test]
    fn legacy_and_marked_encodings_are_read() {
        assert_eq!(decode(b"caf\xE9"), "café");
        assert_eq!(decode("café".as_bytes()), "café");
        assert_eq!(decode(b"\xFF\xFEh\0i\0"), "hi");
    }
}
