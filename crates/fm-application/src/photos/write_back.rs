//! Opt-in write-back of what the index holds to the person's own files (task 0428).
//!
//! The index is the source of truth; writing back is optional, per selection, and never bulk by
//! default. This module decides *what* would be written *where* (the preview, and the request of
//! the operation); the operation itself ([`super::write_back_executor`]) merges at write time and
//! only ever adds fields the target lacks.
//!
//! What is a candidate:
//! - the caption, when it was generated (an XMP caption is already in a sidecar or the file);
//! - keywords, only when the person asks for generated tags (zero-shot tags can be filtered by
//!   score);
//! - people: only names the person confirmed, that is the names of named face clusters. Face
//!   suggestions and names a model produced are never written;
//! - face regions of those named faces, when the image size is known (MWG regions need it).
//!
//! The target is the XMP sidecar by default. A new sidecar is `photo.jpg.xmp` (digiKam, darktable
//! and ExifTool; unambiguous when `photo.jpg` and `photo.cr2` share a folder); `photo.xmp` (the
//! Lightroom convention) is an option. An existing sidecar is always written in place, whichever
//! name the scan found it under.

use std::sync::Arc;

use fm_domain::{EntryId, EntryKind, Location};
use fm_metadata::{
    MAX_XMP_BYTES, RegionAdditions, RegionKind, XmpAdditions, XmpField, merge_xmp,
    parse_embedded_xmp, upright_image_size,
};
use fm_transport_dto::{
    OperationConflictPolicyDto, OperationKindDto, PhotoGenerationMethodDto, PhotoSidecarNamingDto,
    PhotoWriteBackAdditionsDto, PhotoWriteBackFieldDto, PhotoWriteBackFieldKindDto,
    PhotoWriteBackItemDto, PhotoWriteBackOperationDto, PhotoWriteBackOptionsDto,
    PhotoWriteBackPhotoDto, PhotoWriteBackPreviewDto, PhotoWriteBackRefusalDto,
    PhotoWriteBackRegionDto, PhotoWriteBackRequestDto, PhotoWriteBackStatusDto,
    PhotoWriteBackTargetDto, PhotoWriteBackWarningDto, StartOperationRequestDto,
};
use fm_vfs::{EntryRef, ItemDescriptionSupport, ProviderCapabilities, ProviderRegistry, VfsError};
use tokio_util::sync::CancellationToken;

use crate::error::ApplicationError;
use crate::rejection::{Rejection, reason};

use super::model::{FieldSource, GenerationMethod, PhotoRecord};
use super::stage::{EMBEDDED_XMP_HEADER_BYTES, read_bounded};
use super::store::PhotoAnnotationStore;

/// Most photos of one write-back request.
pub(crate) const MAX_PHOTOS: usize = 5_000;
/// The provider id of the local disk: no quota, no upload.
const LOCAL_PROVIDER: &str = "local";

/// RAW formats: an embedded write is never attempted, the file stays exactly as the camera made it.
const RAW_EXTENSIONS: &[&str] = &[
    "3fr", "arw", "cr2", "cr3", "crw", "dcr", "dng", "erf", "iiq", "kdc", "mrw", "nef", "nrw",
    "orf", "pef", "ptx", "raf", "rw2", "rwl", "sr2", "srf", "srw", "x3f",
];

pub(crate) fn extension_of(name: &str) -> Option<String> {
    let (stem, extension) = name.rsplit_once('.')?;
    (!stem.is_empty()).then(|| extension.to_ascii_lowercase())
}

/// Whether `name` is a RAW file.
pub(crate) fn is_raw_name(name: &str) -> bool {
    extension_of(name).is_some_and(|extension| RAW_EXTENSIONS.contains(&extension.as_str()))
}

/// Whether the embedded writer can rewrite `name` (JPEG only).
pub(crate) fn is_embeddable_name(name: &str) -> bool {
    extension_of(name).is_some_and(|extension| matches!(extension.as_str(), "jpg" | "jpeg"))
}

const fn kind_of_xmp(field: XmpField) -> PhotoWriteBackFieldKindDto {
    match field {
        XmpField::Description => PhotoWriteBackFieldKindDto::Description,
        XmpField::Tags => PhotoWriteBackFieldKindDto::Tag,
        XmpField::HierarchicalTags => PhotoWriteBackFieldKindDto::HierarchicalTag,
        XmpField::Persons => PhotoWriteBackFieldKindDto::Person,
        XmpField::Regions => PhotoWriteBackFieldKindDto::Face,
    }
}

const fn method_dto(method: GenerationMethod) -> PhotoGenerationMethodDto {
    match method {
        GenerationMethod::Model => PhotoGenerationMethodDto::Model,
        GenerationMethod::ZeroShot => PhotoGenerationMethodDto::ZeroShot,
        GenerationMethod::Reused => PhotoGenerationMethodDto::Reused,
    }
}

/// The target name stored with the index's "written" marks.
pub(crate) const fn target_name(target: PhotoWriteBackTargetDto) -> &'static str {
    match target {
        PhotoWriteBackTargetDto::Sidecar => "sidecar",
        PhotoWriteBackTargetDto::Embedded => "embedded",
        PhotoWriteBackTargetDto::ProviderDescription => "providerDescription",
    }
}

/// Converts the operation's per-photo payload into what the metadata writer takes.
pub(crate) fn xmp_additions(dto: &PhotoWriteBackAdditionsDto) -> XmpAdditions {
    let regions = match (dto.image_width, dto.image_height) {
        (Some(width), Some(height)) if !dto.regions.is_empty() => Some(RegionAdditions {
            applied_to: (width, height),
            regions: dto
                .regions
                .iter()
                .map(|region| fm_metadata::FaceRegion {
                    name: Some(region.name.clone()),
                    kind: RegionKind::Face,
                    area: fm_metadata::NormalizedBox {
                        x: region.x,
                        y: region.y,
                        w: region.w,
                        h: region.h,
                    },
                })
                .collect(),
        }),
        _ => None,
    };
    XmpAdditions {
        description: dto.description.clone(),
        tags: dto.tags.clone(),
        hierarchical_tags: dto.hierarchical_tags.clone(),
        persons: dto.persons.clone(),
        regions,
    }
}

/// What the index would offer for one photo, before the target is looked at.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Candidate {
    pub(crate) additions: PhotoWriteBackAdditionsDto,
    pub(crate) fields: Vec<PhotoWriteBackFieldDto>,
}

/// Picks the values worth writing: generated ones, and only person-confirmed names.
pub(crate) fn candidate(
    record: &PhotoRecord,
    named_faces: &[(super::faces::FaceRecord, String)],
    options: &PhotoWriteBackOptionsDto,
) -> Candidate {
    let mut out = Candidate::default();
    let push = |out: &mut Candidate,
                field: PhotoWriteBackFieldKindDto,
                value: &str,
                method: Option<PhotoGenerationMethodDto>| {
        out.fields.push(PhotoWriteBackFieldDto {
            field,
            value: value.to_owned(),
            method,
        });
    };
    if let Some(description) = record
        .description
        .as_ref()
        .filter(|description| description.source == FieldSource::Generated)
    {
        let method = record
            .description_origin
            .as_ref()
            .map_or(GenerationMethod::Model, |origin| origin.method);
        out.additions.description = Some(description.value.clone());
        push(
            &mut out,
            PhotoWriteBackFieldKindDto::Description,
            &description.value,
            Some(method_dto(method)),
        );
    }
    if options.include_generated_tags {
        for tag in record
            .tags
            .iter()
            .filter(|tag| tag.source == FieldSource::Generated)
        {
            let origin = record
                .tag_origins
                .iter()
                .find(|origin| origin.tag.eq_ignore_ascii_case(&tag.value));
            if let (Some(minimum), Some(origin)) = (options.min_tag_score, origin)
                && origin.method == GenerationMethod::ZeroShot
                && origin.score.is_some_and(|score| score < minimum)
            {
                continue;
            }
            let method = origin.map_or(GenerationMethod::Model, |origin| origin.method);
            out.additions.tags.push(tag.value.clone());
            push(
                &mut out,
                PhotoWriteBackFieldKindDto::Tag,
                &tag.value,
                Some(method_dto(method)),
            );
        }
        for path in record
            .hierarchical_tags
            .iter()
            .filter(|tag| tag.source == FieldSource::Generated)
        {
            out.additions.hierarchical_tags.push(path.value.clone());
            push(
                &mut out,
                PhotoWriteBackFieldKindDto::HierarchicalTag,
                &path.value,
                Some(PhotoGenerationMethodDto::Model),
            );
        }
    }
    for (face, name) in named_faces {
        if !out.additions.persons.contains(name) {
            out.additions.persons.push(name.clone());
            push(&mut out, PhotoWriteBackFieldKindDto::Person, name, None);
        }
        let bounds = face.bounds;
        out.additions.regions.push(PhotoWriteBackRegionDto {
            name: name.clone(),
            x: f64::from(bounds.x + bounds.width / 2.0),
            y: f64::from(bounds.y + bounds.height / 2.0),
            w: f64::from(bounds.width),
            h: f64::from(bounds.height),
        });
        push(&mut out, PhotoWriteBackFieldKindDto::Face, name, None);
    }
    out
}

/// The sidecar to create for a photo, by the chosen convention.
pub(crate) fn new_sidecar_location(
    photo: &Location,
    naming: PhotoSidecarNamingDto,
) -> Result<Location, ApplicationError> {
    let name = photo.name().map_err(|_| ApplicationError::Internal)?;
    let sidecar_name = match naming {
        PhotoSidecarNamingDto::PhotoNameXmp => format!("{name}.xmp"),
        PhotoSidecarNamingDto::StemXmp => {
            let stem = name
                .rsplit_once('.')
                .map_or(name.as_str(), |(stem, _)| stem);
            format!("{stem}.xmp")
        }
    };
    photo
        .parent()
        .ok()
        .flatten()
        .and_then(|folder| folder.join(&sidecar_name).ok())
        .ok_or(ApplicationError::Internal)
}

/// One photo's preview, and the operation item when there is something to write.
pub(crate) struct Planned {
    pub(crate) photo: PhotoWriteBackPhotoDto,
    pub(crate) item: Option<PhotoWriteBackItemDto>,
}

/// Plans write-backs against the index and the real targets.
pub(crate) struct WriteBackPlanner {
    pub(crate) providers: Arc<ProviderRegistry>,
    pub(crate) store: Arc<PhotoAnnotationStore>,
}

fn internal(error: impl std::fmt::Display) -> ApplicationError {
    tracing::warn!(%error, "photo write-back planning failed");
    ApplicationError::Internal
}

fn entry(location: &Location) -> EntryRef {
    EntryRef {
        id: EntryId::new(),
        location: location.clone(),
    }
}

impl WriteBackPlanner {
    /// What would be written for each requested photo.
    pub(crate) async fn preview(
        &self,
        request: PhotoWriteBackRequestDto,
        cancellation: &CancellationToken,
    ) -> Result<Vec<Planned>, ApplicationError> {
        if request.photos.is_empty() || request.photos.len() > MAX_PHOTOS {
            return Err(ApplicationError::from(
                Rejection::new(
                    reason::SELECTION_SIZE,
                    format!("write-back needs between 1 and {MAX_PHOTOS} photos"),
                )
                .with("max", MAX_PHOTOS),
            ));
        }
        let mut planned = Vec::with_capacity(request.photos.len());
        for photo in request.photos {
            let photo: Location = photo.into();
            planned.push(self.plan_one(photo, &request.options, cancellation).await?);
        }
        Ok(planned)
    }

    /// The operation request for the photos that are ready; `None` when none is.
    pub(crate) fn operation_request(
        planned: &[Planned],
        options: &PhotoWriteBackOptionsDto,
    ) -> Option<StartOperationRequestDto> {
        let items: Vec<PhotoWriteBackItemDto> = planned
            .iter()
            .filter_map(|planned| planned.item.clone())
            .collect();
        if items.is_empty() {
            return None;
        }
        let target = options.target;
        let keep_backup = options
            .keep_backup
            .unwrap_or(target == PhotoWriteBackTargetDto::Sidecar);
        Some(StartOperationRequestDto {
            operation_type: OperationKindDto::WriteBackPhotoAnnotations,
            sources: items.iter().map(|item| item.photo.clone()).collect(),
            destination: None,
            destinations: Vec::new(),
            conflict_policy: OperationConflictPolicyDto::Ask,
            name: None,
            archive_format: None,
            archive_compression_level: None,
            archive_options: None,
            create_intermediate_directories: false,
            initial_content: None,
            source_url: None,
            skip_space_check: false,
            image_metadata_edit: None,
            photo_write_back: Some(PhotoWriteBackOperationDto {
                target,
                keep_backup,
                items,
            }),
            photo_culling: None,
            attribute_change: None,
            split_file: None,
            geo_transform: None,
            image_transform: None,
            pdf_edit: None,
            audio_tag_edit: None,
            comic_compression: None,
            git_commit: None,
            symlink_policy: Default::default(),
            permanent_delete_confirmed: false,
            override_read_only: false,
            link: None,
            verify_transfer: false,
            keep_modified_times: None,
            keep_windows_metadata: None,
            allow_partial: false,
        })
    }

    async fn plan_one(
        &self,
        photo: Location,
        options: &PhotoWriteBackOptionsDto,
        cancellation: &CancellationToken,
    ) -> Result<Planned, ApplicationError> {
        let mut dto = PhotoWriteBackPhotoDto {
            photo: photo.clone().into(),
            target_location: None,
            target_exists: false,
            status: PhotoWriteBackStatusDto::Refused,
            refusal: None,
            fields: Vec::new(),
            kept_fields: Vec::new(),
            already_written: Vec::new(),
            warnings: Vec::new(),
        };
        let refuse = |mut dto: PhotoWriteBackPhotoDto, why: PhotoWriteBackRefusalDto| {
            dto.status = PhotoWriteBackStatusDto::Refused;
            dto.refusal = Some(why);
            Planned {
                photo: dto,
                item: None,
            }
        };
        let Some(record) = self.store.record(&photo).map_err(internal)? else {
            return Ok(refuse(dto, PhotoWriteBackRefusalDto::NotIndexed));
        };
        let provider = match self.providers.resolve(&photo) {
            Ok(provider) => provider,
            Err(_) => return Ok(refuse(dto, PhotoWriteBackRefusalDto::NotWritable)),
        };
        let writable = provider
            .capabilities_for(&photo)
            .is_ok_and(|capabilities| capabilities.contains(ProviderCapabilities::WRITE));
        if !writable {
            return Ok(refuse(dto, PhotoWriteBackRefusalDto::NotWritable));
        }
        let name = photo.name().unwrap_or_default();
        let named_faces = self.store.named_faces_of(&photo).map_err(internal)?;
        let mut candidate = candidate(&record, &named_faces, options);
        let written = self.store.written_fields(&photo).map_err(internal)?;
        dto.already_written = written
            .iter()
            .filter(|(_, target)| target == target_name(options.target))
            .filter_map(|(kind, _)| written_kind(kind))
            .collect();

        let mut warnings = Vec::new();
        let target_location: Location;
        let mut sidecar: Option<Location> = None;
        let present: Vec<XmpField>;
        match options.target {
            PhotoWriteBackTargetDto::ProviderDescription => {
                match provider
                    .item_description_support(&photo, cancellation.clone())
                    .await
                {
                    Ok(ItemDescriptionSupport::Supported) => {}
                    Ok(ItemDescriptionSupport::NotSupported)
                    | Err(VfsError::UnsupportedCapability { .. }) => {
                        return Ok(refuse(
                            dto,
                            PhotoWriteBackRefusalDto::DescriptionUnsupported,
                        ));
                    }
                    Ok(ItemDescriptionSupport::NotForThisAccount) => {
                        return Ok(refuse(
                            dto,
                            PhotoWriteBackRefusalDto::DescriptionNotForThisAccount,
                        ));
                    }
                    Err(error) => return Err(internal(error)),
                }
                // Only the caption has a place in the provider's own property.
                candidate
                    .fields
                    .retain(|field| field.field == PhotoWriteBackFieldKindDto::Description);
                candidate.additions = PhotoWriteBackAdditionsDto {
                    description: candidate.additions.description.clone(),
                    ..PhotoWriteBackAdditionsDto::default()
                };
                target_location = photo.clone();
                present = Vec::new();
            }
            PhotoWriteBackTargetDto::Embedded => {
                if is_raw_name(&name) {
                    return Ok(refuse(dto, PhotoWriteBackRefusalDto::RawNotEmbeddable));
                }
                if !is_embeddable_name(&name) {
                    return Ok(refuse(dto, PhotoWriteBackRefusalDto::FormatUnsupported));
                }
                let cloud = photo.provider_id.as_str() != LOCAL_PROVIDER;
                if cloud {
                    warnings.push(PhotoWriteBackWarningDto::CloudReupload);
                    if !options.accept_embedded_warning {
                        dto.warnings = warnings;
                        return Ok(refuse(
                            dto,
                            PhotoWriteBackRefusalDto::EmbeddedWarningNotAccepted,
                        ));
                    }
                }
                let header = read_bounded(
                    &self.providers,
                    &photo,
                    EMBEDDED_XMP_HEADER_BYTES,
                    cancellation,
                )
                .await
                .map_err(internal)?;
                present = match parse_embedded_xmp(&header) {
                    Ok(Some(found)) => present_fields(&found),
                    Ok(None) => Vec::new(),
                    Err(_) => return Ok(refuse(dto, PhotoWriteBackRefusalDto::SidecarUnusable)),
                };
                self.attach_image_size(&mut candidate, &header, &mut warnings);
                target_location = photo.clone();
            }
            PhotoWriteBackTargetDto::Sidecar => {
                let existing =
                    record_sidecar(&self.store, &photo, &*provider, cancellation).await?;
                let location = match existing {
                    Some(location) => {
                        dto.target_exists = true;
                        location
                    }
                    None => new_sidecar_location(&photo, options.sidecar_naming)?,
                };
                let mut bytes = None;
                if dto.target_exists {
                    let read =
                        read_bounded(&self.providers, &location, MAX_XMP_BYTES + 1, cancellation)
                            .await
                            .map_err(internal)?;
                    if read.len() > MAX_XMP_BYTES {
                        return Ok(refuse(dto, PhotoWriteBackRefusalDto::SidecarUnusable));
                    }
                    bytes = Some(read);
                    if sidecar_changed_since_read(
                        &record.change_key.sidecar,
                        &*provider,
                        &location,
                        cancellation,
                    )
                    .await
                    {
                        warnings.push(PhotoWriteBackWarningDto::SidecarChangedSinceRead);
                    }
                }
                let header = read_bounded(
                    &self.providers,
                    &photo,
                    EMBEDDED_XMP_HEADER_BYTES,
                    cancellation,
                )
                .await
                .unwrap_or_default();
                self.attach_image_size(&mut candidate, &header, &mut warnings);
                let dry = merge_xmp(bytes.as_deref(), &xmp_additions(&candidate.additions));
                present = match dry {
                    Ok(merge) => merge.skipped,
                    Err(_) => return Ok(refuse(dto, PhotoWriteBackRefusalDto::SidecarUnusable)),
                };
                sidecar = Some(location.clone());
                target_location = location;
            }
        }

        dto.target_location = Some(target_location.into());
        dto.warnings = warnings;
        let kept: Vec<PhotoWriteBackFieldKindDto> =
            present.iter().map(|f| kind_of_xmp(*f)).collect();
        candidate
            .fields
            .retain(|field| !kept.contains(&field.field));
        dto.kept_fields = kept;
        dto.fields = candidate.fields;
        let nothing = dto.fields.is_empty();
        dto.status = if nothing {
            PhotoWriteBackStatusDto::NothingToWrite
        } else {
            PhotoWriteBackStatusDto::Ready
        };
        let item = (!nothing).then(|| PhotoWriteBackItemDto {
            photo: photo.into(),
            sidecar: sidecar.map(Into::into),
            additions: candidate.additions,
        });
        Ok(Planned { photo: dto, item })
    }

    /// Face regions need the size of the upright image; without it they are dropped.
    fn attach_image_size(
        &self,
        candidate: &mut Candidate,
        header: &[u8],
        warnings: &mut Vec<PhotoWriteBackWarningDto>,
    ) {
        if candidate.additions.regions.is_empty() {
            return;
        }
        match upright_image_size(header) {
            Some((width, height)) => {
                candidate.additions.image_width = Some(width);
                candidate.additions.image_height = Some(height);
            }
            None => {
                candidate.additions.regions.clear();
                candidate
                    .fields
                    .retain(|field| field.field != PhotoWriteBackFieldKindDto::Face);
                warnings.push(PhotoWriteBackWarningDto::FacesSkippedNoImageSize);
            }
        }
    }
}

fn written_kind(kind: &str) -> Option<PhotoWriteBackFieldKindDto> {
    match kind {
        "description" => Some(PhotoWriteBackFieldKindDto::Description),
        "tag" => Some(PhotoWriteBackFieldKindDto::Tag),
        "hierarchical_tag" => Some(PhotoWriteBackFieldKindDto::HierarchicalTag),
        "person" => Some(PhotoWriteBackFieldKindDto::Person),
        "face" => Some(PhotoWriteBackFieldKindDto::Face),
        _ => None,
    }
}

fn present_fields(found: &fm_metadata::PhotoAnnotations) -> Vec<XmpField> {
    let mut present = Vec::new();
    if found.description.is_some() {
        present.push(XmpField::Description);
    }
    if !found.tags.is_empty() {
        present.push(XmpField::Tags);
    }
    if !found.hierarchical_tags.is_empty() {
        present.push(XmpField::HierarchicalTags);
    }
    if !found.persons.is_empty() {
        present.push(XmpField::Persons);
    }
    if !found.face_regions.is_empty() {
        present.push(XmpField::Regions);
    }
    present
}

/// The sidecar that exists next to a photo: the one the index saw, if it is still there.
async fn record_sidecar(
    store: &PhotoAnnotationStore,
    photo: &Location,
    provider: &dyn fm_vfs::FileSystemProvider,
    cancellation: &CancellationToken,
) -> Result<Option<Location>, ApplicationError> {
    let Some(known) = store.sidecar_location(photo).map_err(internal)? else {
        // A sidecar created since the last scan is found by name.
        for naming in [
            PhotoSidecarNamingDto::PhotoNameXmp,
            PhotoSidecarNamingDto::StemXmp,
        ] {
            let candidate = new_sidecar_location(photo, naming)?;
            if exists(provider, &candidate, cancellation).await? {
                return Ok(Some(candidate));
            }
        }
        return Ok(None);
    };
    if exists(provider, &known, cancellation).await? {
        Ok(Some(known))
    } else {
        Ok(None)
    }
}

async fn exists(
    provider: &dyn fm_vfs::FileSystemProvider,
    location: &Location,
    cancellation: &CancellationToken,
) -> Result<bool, ApplicationError> {
    match provider
        .inspect(&entry(location), cancellation.clone())
        .await
    {
        Ok(summary) => Ok(summary.kind == EntryKind::File),
        Err(VfsError::NotFound { .. }) => Ok(false),
        Err(error) => Err(internal(error)),
    }
}

/// Compares the stat-based key the index stored with the file as it is now. Provider revisions
/// cannot be compared without a listing, so those never warn.
async fn sidecar_changed_since_read(
    stored: &Option<String>,
    provider: &dyn fm_vfs::FileSystemProvider,
    location: &Location,
    cancellation: &CancellationToken,
) -> bool {
    let Some(stored) = stored.as_deref().filter(|key| key.starts_with("stat:")) else {
        return false;
    };
    let Ok(summary) = provider
        .inspect(&entry(location), cancellation.clone())
        .await
    else {
        return false;
    };
    stat_key(&summary) != stored
}

/// The size-and-mtime change key of an entry (as the scan builds it without a revision).
pub(crate) fn stat_key(entry: &fm_domain::EntrySummary) -> String {
    format!(
        "stat:{}:{}",
        entry
            .size
            .map_or_else(|| "?".to_owned(), |size| size.to_string()),
        entry.modified_at.map_or_else(
            || "?".to_owned(),
            |time| time.timestamp_millis().to_string()
        )
    )
}

/// The preview of a request: one entry per photo.
pub(crate) fn preview_dto(planned: Vec<Planned>) -> PhotoWriteBackPreviewDto {
    PhotoWriteBackPreviewDto {
        photos: planned.into_iter().map(|planned| planned.photo).collect(),
    }
}
