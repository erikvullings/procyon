//! Culling: ratings, pick/reject flags and colour labels kept in XMP (task 0518).
//!
//! A value lives in the photo's sidecar and, for JPEG, in the file's own packet. Reading prefers
//! the sidecar (`photo.jpg.xmp`, then `photo.xmp` where that is unambiguous), then the embedded
//! packet. A rejected photo is
//! `xmp:Rating` -1, as Lightroom stores it.

use std::collections::HashMap;

use fm_domain::{EntryKind, Location};
use fm_metadata::{
    CullingEdit, CullingProperty, CullingValues, MAX_XMP_BYTES, read_culling_xmp,
    read_embedded_culling,
};
use fm_transport_dto::{
    PhotoColorLabelDto, PhotoCullingChangeDto, PhotoCullingDto, PhotoFlagDto,
    ReadPhotoCullingRequestDto, ReadPhotoCullingResponseDto,
};
use fm_vfs::{ListOptions, ProviderRegistry};
use tokio_util::sync::CancellationToken;

use super::scan::is_photo_name;
use super::stage::{EMBEDDED_XMP_HEADER_BYTES, read_bounded};
use super::write_back::is_raw_name;
use crate::error::ApplicationError;
use crate::rejection::{Rejection, reason};

/// Most photos of one read.
const MAX_READ: usize = 200;
const LIST_PAGE_SIZE: usize = 1000;

/// The sidecars next to photos, listing each folder once.
pub(super) struct Sidecars<'a> {
    providers: &'a ProviderRegistry,
    /// Folder uri to its files, lower-case name first.
    folders: HashMap<String, HashMap<String, Location>>,
}

impl<'a> Sidecars<'a> {
    pub(super) fn new(providers: &'a ProviderRegistry) -> Self {
        Self {
            providers,
            folders: HashMap::new(),
        }
    }

    async fn folder(
        &mut self,
        folder: &Location,
        cancellation: &CancellationToken,
    ) -> Result<&HashMap<String, Location>, String> {
        if !self.folders.contains_key(&folder.uri) {
            let provider = self
                .providers
                .resolve(folder)
                .map_err(|error| error.to_string())?;
            let mut files = HashMap::new();
            let mut continuation_token = None;
            loop {
                let page = provider
                    .list(
                        folder,
                        ListOptions {
                            page_size: LIST_PAGE_SIZE,
                            continuation_token: continuation_token.take(),
                        },
                        cancellation.clone(),
                    )
                    .await
                    .map_err(|error| error.to_string())?;
                files.extend(
                    page.entries
                        .into_iter()
                        .filter(|entry| entry.kind == EntryKind::File)
                        .map(|entry| (entry.name.to_lowercase(), entry.location)),
                );
                continuation_token = page.continuation_token;
                if continuation_token.is_none() {
                    break;
                }
            }
            self.folders.insert(folder.uri.clone(), files);
        }
        self.folders
            .get(&folder.uri)
            .ok_or_else(|| "the folder listing is missing".to_owned())
    }

    /// The sidecars of `photo`, the one that wins first: `photo.jpg.xmp`, and `photo.xmp` only
    /// when it cannot belong to another file of that name (see [`owns_stem_sidecar`]).
    pub(super) async fn of(
        &mut self,
        photo: &Location,
        cancellation: &CancellationToken,
    ) -> Result<Vec<Location>, String> {
        let name = photo.name().map_err(|error| error.to_string())?;
        let Some(parent) = photo.parent().map_err(|error| error.to_string())? else {
            return Ok(Vec::new());
        };
        let files = self.folder(&parent, cancellation).await?;
        let stem_named = owns_stem_sidecar(&name, files.keys());
        let candidates = [
            Some(format!("{name}.xmp")),
            stem_named.then(|| format!("{}.xmp", stem_of(&name))),
        ];
        Ok(candidates
            .iter()
            .flatten()
            .filter_map(|candidate| files.get(&candidate.to_lowercase()).cloned())
            .collect())
    }

    /// Whether another RAW file shares `photo`'s stem, so a stem-named sidecar would be
    /// ambiguous.
    pub(super) async fn shares_raw_stem(
        &mut self,
        photo: &Location,
        cancellation: &CancellationToken,
    ) -> Result<bool, String> {
        let name = photo.name().map_err(|error| error.to_string())?;
        let Some(parent) = photo.parent().map_err(|error| error.to_string())? else {
            return Ok(false);
        };
        let (own, stem) = (name.to_lowercase(), stem_of(&name).to_lowercase());
        Ok(self
            .folder(&parent, cancellation)
            .await?
            .keys()
            .any(|other| *other != own && stem_of(other) == stem && is_raw_name(other)))
    }

    /// Records a sidecar this run created.
    pub(super) fn created(&mut self, sidecar: &Location) {
        if let (Ok(name), Ok(Some(parent))) = (sidecar.name(), sidecar.parent())
            && let Some(files) = self.folders.get_mut(&parent.uri)
        {
            files.insert(name.to_lowercase(), sidecar.clone());
        }
    }
}

/// Developed files that pair with a RAW of the same name (as the panes pair them).
const DEVELOPED_EXTENSIONS: [&str; 5] = ["jpg", "jpeg", "heic", "heif", "hif"];
const VIDEO_EXTENSIONS: [&str; 6] = ["avi", "m4v", "mkv", "mov", "mp4", "mts"];

fn has_extension(name: &str, extensions: &[&str]) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, extension)| extensions.contains(&extension.to_ascii_lowercase().as_str()))
}

/// Whether `photo.xmp` is `name`'s: it is a RAW, the developed partner of one, or the only
/// picture or video of that name. `folder` holds the lower-case names next to it.
fn owns_stem_sidecar<'a>(name: &str, folder: impl Iterator<Item = &'a String>) -> bool {
    if is_raw_name(name) {
        return true;
    }
    let (own, stem) = (name.to_lowercase(), stem_of(name).to_lowercase());
    let (mut alone, mut has_raw) = (true, false);
    for other in folder.filter(|other| **other != own && stem_of(other) == stem) {
        has_raw |= is_raw_name(other);
        alone &= !(is_raw_name(other)
            || is_photo_name(other)
            || has_extension(other, &VIDEO_EXTENSIONS));
    }
    alone || (has_raw && has_extension(name, &DEVELOPED_EXTENSIONS))
}

pub(super) fn stem_of(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => name,
    }
}

/// Adds the values of a lower-priority source for the properties not yet known.
pub(super) fn merge_below(values: &mut CullingValues, lower: CullingValues) {
    for (property, value) in lower {
        values.entry(property).or_insert(value);
    }
}

/// What the stored values mean.
pub(super) fn interpret(values: &CullingValues) -> (u8, PhotoFlagDto, PhotoColorLabelDto) {
    let text = |property| values.get(&property).map_or("", String::as_str);
    // Some tools write ratings with a decimal point.
    let rating = text(CullingProperty::Rating)
        .split('.')
        .next()
        .and_then(|value| value.parse::<i8>().ok())
        .unwrap_or(0);
    let flag = if rating < 0 || text(CullingProperty::Pick) == "-1" {
        PhotoFlagDto::Reject
    } else if text(CullingProperty::Pick) == "1"
        || text(CullingProperty::Good).eq_ignore_ascii_case("true")
    {
        PhotoFlagDto::Pick
    } else {
        PhotoFlagDto::None
    };
    let label = [
        PhotoColorLabelDto::Red,
        PhotoColorLabelDto::Yellow,
        PhotoColorLabelDto::Green,
        PhotoColorLabelDto::Blue,
    ]
    .into_iter()
    .find(|label| {
        label_name(*label)
            .is_some_and(|name| name.eq_ignore_ascii_case(text(CullingProperty::Label)))
    })
    .unwrap_or_default();
    (u8::try_from(rating.clamp(0, 5)).unwrap_or(0), flag, label)
}

const fn label_name(label: PhotoColorLabelDto) -> Option<&'static str> {
    match label {
        PhotoColorLabelDto::None => None,
        PhotoColorLabelDto::Red => Some("Red"),
        PhotoColorLabelDto::Yellow => Some("Yellow"),
        PhotoColorLabelDto::Green => Some("Green"),
        PhotoColorLabelDto::Blue => Some("Blue"),
    }
}

/// The properties `change` sets on a photo that currently has `current`.
///
/// `locked` holds the values of a packet that cannot be rewritten (RAW, HEIC): where a removal
/// would let one of them show through again, an empty or zero value is stored instead.
pub(super) fn edit_for(
    change: &PhotoCullingChangeDto,
    current: &CullingValues,
    locked: &CullingValues,
) -> CullingEdit {
    let has = |property| current.contains_key(&property);
    let rejected_rating = current
        .get(&CullingProperty::Rating)
        .is_some_and(|value| value.starts_with('-'));
    let mut edit = CullingEdit::new();
    let mut set = |property, value: &str| {
        edit.insert(property, Some(value.to_owned()));
    };
    if let Some(rating) = change.rating
        && (rating > 0 || has(CullingProperty::Rating))
    {
        set(CullingProperty::Rating, &rating.to_string());
    }
    match change.flag {
        Some(PhotoFlagDto::Pick) => {
            set(CullingProperty::Pick, "1");
            set(CullingProperty::Good, "true");
        }
        Some(PhotoFlagDto::Reject) => {
            set(CullingProperty::Rating, "-1");
            set(CullingProperty::Pick, "-1");
            set(CullingProperty::Good, "false");
        }
        Some(PhotoFlagDto::None) | None => {}
    }
    if let Some(label) = change.label.and_then(label_name) {
        set(CullingProperty::Label, label);
    }
    if matches!(change.flag, Some(PhotoFlagDto::None | PhotoFlagDto::Pick))
        && rejected_rating
        && change.rating.is_none()
    {
        set(CullingProperty::Rating, "0");
    }
    let mut removals = Vec::new();
    // Choosing stars takes a rejection back.
    let unreject = change.rating.is_some()
        && change.flag.is_none()
        && current.get(&CullingProperty::Pick).map(String::as_str) == Some("-1");
    if change.flag == Some(PhotoFlagDto::None) || unreject {
        removals.extend([CullingProperty::Pick, CullingProperty::Good]);
    }
    if change.label == Some(PhotoColorLabelDto::None) {
        removals.push(CullingProperty::Label);
    }
    for property in removals {
        let value = locked.contains_key(&property).then(String::new);
        edit.insert(property, value);
    }
    edit
}

/// What `values` become after `edit`.
pub(super) fn apply(values: &CullingValues, edit: &CullingEdit) -> CullingValues {
    let mut after = values.clone();
    for (property, value) in edit {
        match value {
            Some(value) => after.insert(*property, value.clone()),
            None => after.remove(property),
        };
    }
    after
}

async fn read_one(
    providers: &ProviderRegistry,
    sidecars: &mut Sidecars<'_>,
    photo: &Location,
    cancellation: &CancellationToken,
) -> Result<CullingValues, String> {
    let mut values = CullingValues::new();
    for sidecar in sidecars.of(photo, cancellation).await? {
        let bytes = read_bounded(providers, &sidecar, MAX_XMP_BYTES + 1, cancellation)
            .await
            .map_err(|error| format!("{error:?}"))?;
        merge_below(
            &mut values,
            read_culling_xmp(&bytes).map_err(|error| error.to_string())?,
        );
    }
    let header = read_bounded(providers, photo, EMBEDDED_XMP_HEADER_BYTES, cancellation)
        .await
        .map_err(|error| format!("{error:?}"))?;
    // A damaged embedded packet leaves what the sidecars say.
    merge_below(
        &mut values,
        read_embedded_culling(&header).unwrap_or_default(),
    );
    Ok(values)
}

/// The culling values of the requested photos.
pub(crate) async fn read_photo_culling(
    providers: &ProviderRegistry,
    request: ReadPhotoCullingRequestDto,
    cancellation: &CancellationToken,
) -> Result<ReadPhotoCullingResponseDto, ApplicationError> {
    if request.locations.len() > MAX_READ {
        return Err(ApplicationError::from(
            Rejection::new(
                reason::SELECTION_SIZE,
                format!("at most {MAX_READ} photos can be read at once"),
            )
            .with("max", MAX_READ),
        ));
    }
    let mut sidecars = Sidecars::new(providers);
    let mut items = Vec::with_capacity(request.locations.len());
    for dto in request.locations {
        let location: Location = dto.clone().into();
        let values = read_one(providers, &mut sidecars, &location, cancellation).await;
        let unreadable = values.is_err();
        let (rating, flag, label) = interpret(&values.unwrap_or_default());
        items.push(PhotoCullingDto {
            location: dto,
            rating,
            flag,
            label,
            unreadable,
        });
    }
    Ok(ReadPhotoCullingResponseDto { items })
}
