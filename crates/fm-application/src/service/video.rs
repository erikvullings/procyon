//! Thin delegation to [`crate::media::video::VideoService`] (task 0519).

use fm_domain::Location;
use fm_transport_dto::{
    DescribeVideoRequestDto, ReadVideoSubtitleRequestDto, VideoDescriptionDto,
    VideoSubtitleDocumentDto,
};

use super::FileManagerService;
use crate::error::ApplicationError;
use crate::media::video::VideoSegmentRequest;

impl FileManagerService {
    fn use_system_ffmpeg(&self) -> bool {
        self.settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .use_system_ffmpeg
    }

    /// The tracks, subtitles and fragments of a video.
    pub async fn describe_video(
        &self,
        request: DescribeVideoRequestDto,
    ) -> Result<VideoDescriptionDto, ApplicationError> {
        self.video
            .describe(&self.providers, request, self.use_system_ffmpeg())
            .await
    }

    /// One subtitle of a video as WebVTT.
    pub async fn read_video_subtitle(
        &self,
        request: ReadVideoSubtitleRequestDto,
    ) -> Result<VideoSubtitleDocumentDto, ApplicationError> {
        self.video.subtitle(&self.providers, request).await
    }

    /// One part of a video repackaged as fragmented MP4.
    pub async fn video_segment(
        &self,
        location: Location,
        request: VideoSegmentRequest,
    ) -> Result<Vec<u8>, ApplicationError> {
        self.video
            .segment(&self.providers, location, request, self.use_system_ffmpeg())
            .await
    }
}
