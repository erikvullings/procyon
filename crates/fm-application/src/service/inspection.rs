//! The `FileManagerService` capabilities for inspection.

use super::*;

impl FileManagerService {
    /// Resolves metadata rename tokens (audio tags, EXIF) for files (task 0267).
    pub async fn resolve_metadata_tokens(
        &self,
        request: fm_transport_dto::ResolveMetadataTokensRequestDto,
    ) -> Result<fm_transport_dto::ResolveMetadataTokensResponseDto, ApplicationError> {
        crate::files::metadata_tokens::resolve_metadata_tokens(&self.providers, request).await
    }

    /// Returns one raster basemap tile from the configured provider (task 0275). The web view
    /// asks here instead of contacting the tile host itself.
    pub async fn map_tile(
        &self,
        z: u8,
        x: u32,
        y: u32,
    ) -> Result<crate::media::map_tiles::MapTile, ApplicationError> {
        self.map_tiles.tile(z, x, y).await
    }

    /// Searches places with the configured geocoder (task 0532). Only the typed text leaves the
    /// computer, and only while online map access and a geocoder are enabled.
    pub async fn geocode_places(
        &self,
        request: fm_transport_dto::GeocodeRequestDto,
    ) -> Result<fm_transport_dto::GeocodeResponseDto, ApplicationError> {
        self.geocoder.search(&request.query).await
    }

    /// Reads a GeoJSON, GPX, KML or KMZ file into GeoJSON features (tasks 0277-0280).
    pub async fn read_geo_file(
        &self,
        request: fm_transport_dto::ReadGeoFileRequestDto,
    ) -> Result<fm_transport_dto::GeoDocumentDto, ApplicationError> {
        crate::media::geo_files::read_geo_file(&self.providers, request).await
    }

    /// Reports what converting geographic files to another format would lose (task 0281).
    pub async fn preview_geo_conversion(
        &self,
        request: fm_transport_dto::PreviewGeoConversionRequestDto,
    ) -> Result<fm_transport_dto::PreviewGeoConversionResponseDto, ApplicationError> {
        crate::media::geo_transform::preview_conversion(&self.providers, request).await
    }

    /// Reports sizes and statistics of a minification without writing anything (task 0282).
    pub async fn preview_geo_minify(
        &self,
        request: fm_transport_dto::PreviewGeoMinifyRequestDto,
    ) -> Result<fm_transport_dto::PreviewGeoMinifyResponseDto, ApplicationError> {
        crate::media::geo_transform::preview_minify(&self.providers, request).await
    }

    /// Converts GeoJSON text into another text format, for editor export (task 0281).
    pub async fn convert_geo_text(
        &self,
        request: fm_transport_dto::ConvertGeoTextRequestDto,
    ) -> Result<fm_transport_dto::ConvertGeoTextResponseDto, ApplicationError> {
        crate::media::geo_transform::convert_text(request).await
    }

    /// Parses GeoJSON text for live validation in editors (task 0278).
    pub async fn parse_geo_text(
        &self,
        request: fm_transport_dto::ParseGeoTextRequestDto,
    ) -> Result<fm_transport_dto::GeoDocumentDto, ApplicationError> {
        crate::media::geo_files::parse_geo_text(request).await
    }

    /// Reads the GPS position and capture time of up to 100 images from their leading bytes
    /// (task 0276).
    pub async fn read_image_gps(
        &self,
        request: fm_transport_dto::ReadImageGpsRequestDto,
    ) -> Result<fm_transport_dto::ReadImageGpsResponseDto, ApplicationError> {
        crate::media::image_metadata::read_image_gps(&self.providers, request).await
    }

    /// Reads which permission, ownership and attribute edits a selection supports, plus the
    /// current state of each entry (task 0258).
    pub async fn inspect_attributes(
        &self,
        request: fm_transport_dto::InspectAttributesRequestDto,
    ) -> Result<fm_transport_dto::InspectAttributesResponseDto, ApplicationError> {
        crate::operations::attribute_change::inspect_attributes(&self.providers, request).await
    }

    /// Detects the split set a selection of part files belongs to and whether it can be joined
    /// (task 0257).
    pub async fn inspect_split_set(
        &self,
        request: fm_transport_dto::InspectSplitSetRequestDto,
    ) -> Result<fm_transport_dto::InspectSplitSetResponseDto, ApplicationError> {
        crate::files::split_combine::inspect_split_set(&self.providers, request).await
    }

    /// Counts the entries a `changeAttributes` operation would touch (task 0258).
    pub async fn preview_attribute_change(
        &self,
        request: fm_transport_dto::PreviewAttributeChangeRequestDto,
    ) -> Result<fm_transport_dto::PreviewAttributeChangeResponseDto, ApplicationError> {
        crate::operations::attribute_change::preview_attribute_change(&self.providers, request)
            .await
    }

    /// Reads a short display summary (size, depth, camera, exposure, rating) of up to 64 images
    /// from their leading bytes (task 0347).
    pub async fn read_image_summaries(
        &self,
        request: fm_transport_dto::ReadImageSummariesRequestDto,
    ) -> Result<fm_transport_dto::ReadImageSummariesResponseDto, ApplicationError> {
        crate::agent::image_summary::read_image_summaries(&self.providers, request).await
    }

    /// The rating, pick flag and colour label of up to 200 photos, from their sidecars and
    /// embedded XMP (task 0518).
    ///
    /// # Errors
    /// Too many photos.
    pub async fn read_photo_culling(
        &self,
        request: fm_transport_dto::ReadPhotoCullingRequestDto,
    ) -> Result<fm_transport_dto::ReadPhotoCullingResponseDto, ApplicationError> {
        crate::photos::culling::read_photo_culling(
            &self.providers,
            request,
            &tokio_util::sync::CancellationToken::new(),
        )
        .await
    }

    /// The editable tags of up to 500 audio files (task 0538).
    ///
    /// # Errors
    /// Too many files.
    pub async fn read_audio_tags(
        &self,
        request: fm_transport_dto::ReadAudioTagsRequestDto,
    ) -> Result<Vec<fm_transport_dto::AudioTagsDto>, ApplicationError> {
        crate::media::audio_tags::read_tags(&self.providers, request).await
    }

    /// The names and coverage of a font file (task 0520).
    ///
    /// # Errors
    /// The file is too large, unreadable or not a font.
    pub async fn read_font_info(
        &self,
        request: fm_transport_dto::ReadFontInfoRequestDto,
    ) -> Result<fm_transport_dto::FontInfoDto, ApplicationError> {
        crate::media::font_preview::read_font_info(&self.providers, request).await
    }

    /// The certificates of a PEM, DER or PKCS#12 file, without private keys (task 0520).
    ///
    /// # Errors
    /// The file is too large, unreadable or not a certificate.
    pub async fn read_certificates(
        &self,
        request: fm_transport_dto::ReadCertificatesRequestDto,
    ) -> Result<fm_transport_dto::CertificateFileDto, ApplicationError> {
        crate::media::certificate_preview::read_certificates(&self.providers, request).await
    }

    /// The headers, body and attachment list of an e-mail file (task 0520).
    ///
    /// # Errors
    /// The file is too large, unreadable or not a message.
    pub async fn read_mail(
        &self,
        request: fm_transport_dto::ReadMailRequestDto,
    ) -> Result<fm_transport_dto::MailPreviewDto, ApplicationError> {
        crate::media::mail_preview::read_mail(&self.providers, request).await
    }

    /// What an executable, `.app` folder or `.apk` is (task 0520).
    ///
    /// # Errors
    /// The file is too large, unreadable or none of those.
    pub async fn read_executable(
        &self,
        request: fm_transport_dto::ReadExecutableRequestDto,
    ) -> Result<fm_transport_dto::ExecutableInfoDto, ApplicationError> {
        crate::media::executable_preview::read_executable(&self.providers, request).await
    }

    /// Saves an audio file's embedded cover as a new file beside it (task 0538).
    ///
    /// # Errors
    /// The file has no picture or its folder cannot be written.
    pub async fn extract_audio_cover(
        &self,
        location: fm_transport_dto::LocationDto,
    ) -> Result<fm_transport_dto::LocationDto, ApplicationError> {
        crate::media::audio_tags::extract_cover(&self.providers, location).await
    }

    /// Reads every EXIF/GPS/IPTC/XMP/ICC tag of an image from its leading bytes (task 0273).
    pub async fn read_image_metadata(
        &self,
        request: fm_transport_dto::ReadImageMetadataRequestDto,
    ) -> Result<fm_transport_dto::ImageMetadataDto, ApplicationError> {
        crate::media::image_metadata::read_image_metadata(&self.providers, request).await
    }

    /// Starts a cancellable duplicate and near-duplicate music scan (task 0265).
    pub fn start_music_duplicate_scan(
        &self,
        request: fm_transport_dto::StartMusicDuplicateScanRequestDto,
    ) -> Result<fm_transport_dto::StartMusicDuplicateScanResponseDto, ApplicationError> {
        self.music_duplicates.start(self.providers.clone(), request)
    }

    /// Cancels a running music duplicate scan.
    pub fn cancel_music_duplicate_scan(&self, scan_id: Uuid) -> Result<(), ApplicationError> {
        self.music_duplicates.cancel(scan_id)
    }

    /// Returns a bounded page of a music duplicate scan's groups with its progress.
    pub fn get_music_duplicate_page(
        &self,
        scan_id: Uuid,
        offset: u64,
        limit: u16,
    ) -> Result<fm_transport_dto::MusicDuplicatePageDto, ApplicationError> {
        self.music_duplicates.page(scan_id, offset, limit)
    }

    /// Starts a cancellable snapshot create or compare job (task 0268).
    pub fn start_snapshot_job(
        &self,
        request: fm_transport_dto::StartSnapshotJobRequestDto,
    ) -> fm_transport_dto::StartSnapshotJobResponseDto {
        self.snapshots.start(self.providers.clone(), request)
    }

    /// Cancels a running snapshot job.
    pub fn cancel_snapshot_job(&self, job_id: Uuid) -> Result<(), ApplicationError> {
        self.snapshots.cancel(job_id)
    }

    /// Returns a bounded page of a snapshot job's differences with its progress.
    pub fn get_snapshot_job_page(
        &self,
        job_id: Uuid,
        offset: u64,
        limit: u16,
    ) -> Result<fm_transport_dto::SnapshotJobPageDto, ApplicationError> {
        self.snapshots.page(job_id, offset, limit)
    }

    /// Starts a cancellable broken-link scan (task 0266).
    pub fn start_link_doctor_scan(
        &self,
        request: fm_transport_dto::StartLinkDoctorScanRequestDto,
    ) -> Result<fm_transport_dto::StartLinkDoctorScanResponseDto, ApplicationError> {
        self.link_doctor.start(self.providers.clone(), request)
    }

    /// Cancels a running broken-link scan.
    pub fn cancel_link_doctor_scan(&self, scan_id: Uuid) -> Result<(), ApplicationError> {
        self.link_doctor.cancel(scan_id)
    }

    /// Returns a bounded page of a broken-link scan's problems with its progress.
    pub fn get_link_doctor_page(
        &self,
        scan_id: Uuid,
        offset: u64,
        limit: u16,
    ) -> Result<fm_transport_dto::LinkDoctorPageDto, ApplicationError> {
        self.link_doctor.page(scan_id, offset, limit)
    }

    /// Searches for files that could replace a missing link target.
    pub async fn find_link_replacements(
        &self,
        request: fm_transport_dto::FindLinkReplacementsRequestDto,
    ) -> Result<fm_transport_dto::FindLinkReplacementsResponseDto, ApplicationError> {
        crate::files::link_doctor::find_replacements(&self.providers, request).await
    }
}
