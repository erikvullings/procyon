//! The narrow seam through which knowledge capabilities reach a language model.
//!
//! Saved profiles, consent and host policy belong to the application; knowledge code only needs
//! to look up the profile it was asked to answer with and to generate one bounded text reply.

use async_trait::async_trait;
use sendril_llm::{EndpointLocality, LlmChatGeneration, LlmProfileError};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// What knowledge code may learn about the profile it generates with.
#[derive(Debug, Clone, PartialEq)]
pub struct GenerationProfile {
    /// The profile's identifier.
    pub id: Uuid,
    /// Display name shown next to answers.
    pub name: String,
    /// The model the endpoint is asked for.
    pub model: String,
    /// Whether the endpoint is an Ollama server, which needs an explicit context window.
    pub ollama: bool,
    /// The profile's cap on answer tokens, when it sets one.
    pub maximum_answer_tokens: Option<u32>,
    /// The sampling temperature the profile asks for.
    pub temperature: f32,
    /// Whether the endpoint is local or a cloud host.
    pub locality: EndpointLocality,
    /// The endpoint's address, which identifies who receives prompts.
    pub endpoint: String,
    /// Whether file names must be withheld from prompts.
    pub redact_filenames: bool,
}

/// Generation access for knowledge answers, summaries and query planning.
#[async_trait]
pub trait KnowledgeLlm: Send + Sync {
    /// Resolves the profile a request names, before any evidence authorization is spent.
    ///
    /// # Errors
    /// [`LlmProfileError::NotFound`] when no such profile exists, or the endpoint's own failure.
    fn generation_profile(&self, id: Uuid) -> Result<GenerationProfile, LlmProfileError>;

    /// Whether [`Self::generate`] would currently pass policy and consent, without calling out.
    ///
    /// # Errors
    /// The policy or consent failure generation would report.
    fn authorize(&self, _id: Uuid) -> Result<(), LlmProfileError> {
        Ok(())
    }

    /// The context window summaries may fill, and whether the provider confirmed it.
    ///
    /// # Errors
    /// The endpoint's own failure, or [`LlmProfileError::InvalidConfiguration`] when an Ollama
    /// model reports no window.
    async fn summary_context_window(
        &self,
        id: Uuid,
        cancellation: &CancellationToken,
    ) -> Result<(u32, bool), LlmProfileError>;

    /// Whether the profile's model accepts image input; `false` when that cannot be determined.
    async fn supports_vision(&self, id: Uuid, cancellation: &CancellationToken) -> bool;

    /// Generates bounded text through a saved profile after policy and consent checks.
    ///
    /// # Errors
    /// The normalised provider failure, including consent and cancellation.
    async fn generate(
        &self,
        id: Uuid,
        generation: LlmChatGeneration,
        cancellation: &CancellationToken,
    ) -> Result<String, LlmProfileError>;
}

/// The transport DTO for an endpoint locality.
#[must_use]
pub const fn locality_to_dto(value: EndpointLocality) -> fm_transport_dto::LlmEndpointLocalityDto {
    match value {
        EndpointLocality::Loopback => fm_transport_dto::LlmEndpointLocalityDto::Loopback,
        EndpointLocality::Cloud => fm_transport_dto::LlmEndpointLocalityDto::Cloud,
    }
}
