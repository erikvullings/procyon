//! The `FileManagerService` capabilities for images.

use super::*;

impl FileManagerService {
    /// Generates one bounded batch through the image role (task 0325). Nothing is written to disk:
    /// the bytes are held in the short-lived store until the person saves or discards them.
    ///
    /// # Errors
    ///
    /// [`ApplicationError`] for a request outside the bounds, an unassigned or unconsented image
    /// role, or a provider that produced nothing usable.
    pub async fn generate_images(
        &self,
        request: fm_transport_dto::GenerateImagesRequestDto,
    ) -> Result<fm_transport_dto::ImageBatchDto, ApplicationError> {
        let endpoint = self
            .llm_profiles
            .image_request(crate::agent::llm_profiles::LlmRole::Image)
            .await?;
        let provider =
            crate::agent::image_generation_transport::ImageEndpointTransport::new(endpoint);
        Ok(self
            .image_generation
            .generate(&provider, &self.model_files, request)
            .await?)
    }

    /// Lists the remembered image prompts, most recently used first.
    ///
    /// # Errors
    ///
    /// [`ApplicationError`] when the history could not be read.
    pub fn list_image_prompts(
        &self,
    ) -> Result<Vec<fm_transport_dto::ImagePromptDto>, ApplicationError> {
        Ok(self
            .image_prompts
            .list()?
            .into_iter()
            .map(crate::agent::image_prompts::to_dto)
            .collect())
    }

    /// Remembers a prompt with its settings, deriving a title when it has none.
    ///
    /// # Errors
    ///
    /// [`ApplicationError`] for a prompt outside the bounds or a history that cannot be written.
    pub fn save_image_prompt(
        &self,
        prompt: fm_transport_dto::ImagePromptDto,
    ) -> Result<fm_transport_dto::ImagePromptDto, ApplicationError> {
        Ok(crate::agent::image_prompts::to_dto(
            self.image_prompts
                .save(crate::agent::image_prompts::from_dto(prompt))?,
        ))
    }

    /// Forgets one remembered image prompt.
    ///
    /// # Errors
    ///
    /// [`ApplicationError::NotFound`] when no such prompt is stored.
    pub fn delete_image_prompt(&self, id: Uuid) -> Result<(), ApplicationError> {
        Ok(self.image_prompts.delete(id)?)
    }

    /// Stops one running generation. Returns whether it was still running.
    pub fn cancel_image_generation(
        &self,
        request: fm_transport_dto::CancelImageGenerationRequestDto,
    ) -> bool {
        self.image_generation.cancel(request)
    }

    /// The stored bytes of one generated image: the preview downscale, or the original for a save.
    ///
    /// # Errors
    ///
    /// [`ApplicationError::NotFound`] when the batch has been discarded or has expired.
    pub fn generated_image_bytes(
        &self,
        generation_id: Uuid,
        image_id: Uuid,
        original: bool,
    ) -> Result<crate::agent::image_generation::ImageBytes, ApplicationError> {
        self.image_generation
            .bytes(generation_id, image_id, original)
            .ok_or(ApplicationError::NotFound)
    }

    /// How far one running generation has got, as its endpoint reported it. `None` means the
    /// endpoint has said nothing about its work, which is how most of them answer.
    #[must_use]
    pub fn image_generation_progress(
        &self,
        request_id: Uuid,
    ) -> Option<fm_transport_dto::ImageGenerationProgressDto> {
        self.image_generation
            .progress_of(request_id)
            .map(|progress| fm_transport_dto::ImageGenerationProgressDto {
                stage: progress.stage,
                step: progress.step,
                total: progress.total,
            })
    }

    /// Drops a batch the person discarded. Returns whether it was still held.
    pub fn discard_image_batch(&self, generation_id: Uuid) -> bool {
        self.image_generation.discard(generation_id)
    }

    /// Writes one stored image to the chosen location through its provider (task 0325). This is the
    /// only disk write the feature performs, and an existing file is refused unless the person asked
    /// for `overwrite`.
    ///
    /// # Errors
    ///
    /// [`ApplicationError::DestinationAlreadyExists`] when the file exists and `overwrite` was not
    /// asked for, [`ApplicationError::NotFound`] when the batch is gone, and
    /// [`ApplicationError::InvalidRequest`] for a rejected file name or a read-only provider.
    pub async fn save_generated_image(
        &self,
        request: fm_transport_dto::SaveGeneratedImageRequestDto,
    ) -> Result<fm_transport_dto::SaveGeneratedImageResponseDto, ApplicationError> {
        self.image_generation.save(request, &self.providers).await
    }
}
