//! Photo captions with the vision model (task 0426): stage 3 of the annotation pipeline.
//!
//! * **Gap filling.** The stage is needed only while a photo has no description, from XMP or from
//!   an earlier caption, so a described photo costs no model call. A generated caption never
//!   replaces an `xmp` one (the store enforces it, see `apply_generated`).
//! * **Deferred.** A caption takes seconds, so the job runs it after the walk, favourites first
//!   and then the newest photo ([`AnnotationStage::deferred`]).
//! * **One seam.** [`PhotoCaptionModel`] is what the stage needs; [`LlmCaptionModel`] implements
//!   it over the `KnowledgeLlm` seam of `fm-knowledge`, so profiles, consent and policy stay in the
//!   application's LLM profile service and no provider is called from here.
//! * **No guessing who is who.** The prompt names people only when the index holds names (XMP
//!   `PersonInImage` or labelled face regions) and tells the model to describe everyone else.
//!   Face labels of task 0427 join through [`known_people`].
//! * **Nothing leaves without consent.** The model is resolved first ([`PhotoCaptionModel::ready`]):
//!   a remote endpoint without the person's consent, a missing model or a model without vision
//!   makes the stage unavailable before any photo is read.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use fm_domain::{EntryId, Location};
use fm_knowledge::llm_gateway::KnowledgeLlm;
use fm_vfs::{EntryRef, PhotoFacet, ProviderRegistry};
use sendril_llm::{
    LlmChatGeneration, LlmImageAttachment, LlmProfileError, ReplyFormat, ThinkingRequest,
};
use serde::Deserialize;
use thiserror::Error;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::model::{GeneratedFields, PhotoRecord};
use super::reduced::{ReducedImageError, ReducedImageLimits, read_reduced_image_bounded};
use super::stage::{AnnotationStage, StageContext, StageError, StageOutput, UnavailableReason};

/// Id of the caption stage.
pub const CAPTION_STAGE: &str = "caption";

/// Longest edge of the image the model sees: what vision models resize to anyway.
pub const CAPTION_EDGE: u32 = 1024;

/// Longest caption kept, in characters.
const MAX_DESCRIPTION_CHARS: usize = 800;
/// Most keywords kept per caption.
const MAX_TAGS: usize = 8;
/// Longest keyword kept, in characters.
const MAX_TAG_CHARS: usize = 40;
/// Most names put in a prompt.
const MAX_PEOPLE: usize = 12;
/// Answer tokens a caption may use.
const MAX_ANSWER_TOKENS: u32 = 4096;
/// Time one model call may take before it counts as failed.
const CALL_TIMEOUT: Duration = Duration::from_secs(180);
/// How long "this model reads images" is remembered.
const VISION_CACHE: Duration = Duration::from_secs(60);

const SYSTEM_PROMPT: &str = "You describe photographs for the search index of a personal photo \
library. Reply with one JSON object and nothing else, of the form \
{\"description\": string, \"tags\": [string]}. \
\"description\" is one or two plain, factual sentences about what is visible: the subjects, the \
setting, what happens, notable objects and any legible text. \"tags\" are three to eight short, \
lowercase keywords. \
Never say who a person is. Name a person only when the context lists names, and then only with \
those names; otherwise describe people by what they look like and do, for example \"a woman in a \
red coat\". Do not invent places, dates or events: use only what is visible and what the context \
states. Answer in English.";

/// What the model is asked about one photo.
#[derive(Debug, Clone, PartialEq)]
pub struct CaptionRequest {
    /// Media type of [`Self::image`].
    pub media_type: String,
    /// The reduced, upright image.
    pub image: Vec<u8>,
    /// Date taken, camera and coordinates the provider reported, when it did.
    pub facet: Option<PhotoFacet>,
    /// Names the index holds for people in the photo; the only names the model may use.
    pub people: Vec<String>,
}

/// What the model said about a photo, cleaned up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptionReply {
    /// One or two sentences.
    pub description: String,
    /// Short lowercase keywords.
    pub tags: Vec<String>,
}

/// Why a caption was not produced.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CaptionError {
    /// The stage cannot run at all (no vision model, no consent): not a failure of the photo.
    #[error("{0}")]
    Unavailable(UnavailableReason),
    /// This photo failed: a timeout, an endpoint error or a reply that was not a caption.
    #[error("{0}")]
    Failed(String),
    /// The job was cancelled.
    #[error("cancelled")]
    Cancelled,
}

/// The model that captions photos.
#[async_trait]
pub trait PhotoCaptionModel: Send + Sync {
    /// Whether a caption could be made now: a model is assigned, may be reached and reads images.
    /// Reads no photo, so an unavailable model costs nothing.
    ///
    /// # Errors
    ///
    /// [`CaptionError::Unavailable`] with the reason, or [`CaptionError::Cancelled`].
    async fn ready(&self, cancellation: &CancellationToken) -> Result<(), CaptionError>;

    /// Describes one photo.
    ///
    /// # Errors
    ///
    /// [`CaptionError`]; a reply that is not a usable caption is [`CaptionError::Failed`].
    async fn caption(
        &self,
        request: CaptionRequest,
        cancellation: &CancellationToken,
    ) -> Result<CaptionReply, CaptionError>;
}

/// Which saved model profile captions photos.
pub trait VisionProfileSource: Send + Sync {
    /// The profile of the vision model, after the endpoint's consent and policy checks.
    ///
    /// # Errors
    ///
    /// The reason no model can be used.
    fn vision_profile(&self) -> Result<Uuid, UnavailableReason>;
}

/// The caption model over a [`KnowledgeLlm`]: one call at a time, a timeout per call, and a JSON
/// reply parsed defensively.
pub struct LlmCaptionModel {
    llm: Arc<dyn KnowledgeLlm>,
    profiles: Arc<dyn VisionProfileSource>,
    calls: Semaphore,
    timeout: Duration,
    vision: Mutex<Option<(Uuid, Instant, bool)>>,
}

impl LlmCaptionModel {
    /// Captions through `llm` with the profile `profiles` names, `max_concurrent_calls` at a time
    /// (the role's limit; local models take one).
    #[must_use]
    pub fn new(
        llm: Arc<dyn KnowledgeLlm>,
        profiles: Arc<dyn VisionProfileSource>,
        max_concurrent_calls: usize,
    ) -> Self {
        Self {
            llm,
            profiles,
            calls: Semaphore::new(max_concurrent_calls.max(1)),
            timeout: CALL_TIMEOUT,
            vision: Mutex::new(None),
        }
    }

    /// Replaces the time one call may take.
    #[must_use]
    pub const fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    async fn profile(&self, cancellation: &CancellationToken) -> Result<Uuid, CaptionError> {
        let id = self
            .profiles
            .vision_profile()
            .map_err(CaptionError::Unavailable)?;
        let cached = self
            .vision
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .filter(|(cached, at, _)| *cached == id && at.elapsed() < VISION_CACHE)
            .map(|(_, _, vision)| vision);
        let vision = match cached {
            Some(vision) => vision,
            None => {
                let vision = tokio::select! {
                    () = cancellation.cancelled() => return Err(CaptionError::Cancelled),
                    vision = self.llm.supports_vision(id, cancellation) => vision,
                };
                *self.vision.lock().unwrap_or_else(PoisonError::into_inner) =
                    Some((id, Instant::now(), vision));
                vision
            }
        };
        if vision {
            Ok(id)
        } else {
            Err(CaptionError::Unavailable(
                UnavailableReason::NeedsVisionModel,
            ))
        }
    }
}

#[async_trait]
impl PhotoCaptionModel for LlmCaptionModel {
    async fn ready(&self, cancellation: &CancellationToken) -> Result<(), CaptionError> {
        self.profile(cancellation).await.map(|_| ())
    }

    async fn caption(
        &self,
        request: CaptionRequest,
        cancellation: &CancellationToken,
    ) -> Result<CaptionReply, CaptionError> {
        let id = self.profile(cancellation).await?;
        let _permit = tokio::select! {
            () = cancellation.cancelled() => return Err(CaptionError::Cancelled),
            permit = self.calls.acquire() => permit.map_err(|_| CaptionError::Cancelled)?,
        };
        let generation = LlmChatGeneration {
            tools: Vec::new(),
            system_prompt: SYSTEM_PROMPT.to_owned(),
            user_prompt: user_prompt(&request),
            followups: Vec::new(),
            images: vec![LlmImageAttachment {
                media_type: request.media_type,
                data: request.image,
            }],
            maximum_tokens: Some(MAX_ANSWER_TOKENS),
            context_window: None,
            temperature: Some(0.2),
            reply: ReplyFormat::Json,
            thinking: ThinkingRequest::Background,
        };
        let reply = tokio::select! {
            () = cancellation.cancelled() => return Err(CaptionError::Cancelled),
            reply = tokio::time::timeout(self.timeout, self.llm.generate(id, generation, cancellation)) => reply,
        };
        match reply {
            Err(_) => Err(CaptionError::Failed("the model took too long".to_owned())),
            Ok(Err(LlmProfileError::Cancelled)) => Err(CaptionError::Cancelled),
            Ok(Err(LlmProfileError::ConsentRequired(_))) => Err(CaptionError::Unavailable(
                UnavailableReason::RemoteModelNeedsConsent,
            )),
            Ok(Err(error)) => Err(CaptionError::Failed(error.to_string())),
            Ok(Ok(text)) => parse_reply(&text),
        }
    }
}

/// The user message: what is known besides the image, and nothing else (no file name, no path).
fn user_prompt(request: &CaptionRequest) -> String {
    let mut lines = vec!["Describe this photo.".to_owned(), "Context:".to_owned()];
    let mut known = false;
    if let Some(facet) = &request.facet {
        if let Some(taken) = &facet.taken_at {
            lines.push(format!("- Taken: {taken}"));
            known = true;
        }
        if let (Some(latitude), Some(longitude)) = (facet.latitude, facet.longitude) {
            lines.push(format!("- GPS position: {latitude:.4}, {longitude:.4}"));
            known = true;
        }
        if let Some(camera) = &facet.camera {
            lines.push(format!("- Camera: {camera}"));
            known = true;
        }
    }
    if !request.people.is_empty() {
        lines.push(format!(
            "- People the owner named in this photo: {}. These are the only names you may use.",
            request.people.join(", ")
        ));
        known = true;
    }
    if !known {
        lines.push("- nothing is known beyond the image".to_owned());
    }
    lines.join("\n")
}

#[derive(Deserialize)]
struct RawCaption {
    description: String,
    #[serde(default)]
    tags: Vec<String>,
}

/// Reads a reply as a caption: a JSON object, bare or in a code fence.
fn parse_reply(text: &str) -> Result<CaptionReply, CaptionError> {
    let unreadable = || CaptionError::Failed("the model's reply was not a caption".to_owned());
    let value = sendril_agent::output::extract_json_object(text).ok_or_else(unreadable)?;
    let raw: RawCaption = serde_json::from_value(value).map_err(|_| unreadable())?;
    let description: String = raw
        .description
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_DESCRIPTION_CHARS)
        .collect();
    if description.is_empty() {
        return Err(CaptionError::Failed(
            "the model returned an empty description".to_owned(),
        ));
    }
    let mut tags: Vec<String> = Vec::new();
    for tag in raw.tags {
        let tag: String = tag
            .trim()
            .trim_start_matches('#')
            .to_lowercase()
            .chars()
            .take(MAX_TAG_CHARS)
            .collect();
        if !tag.is_empty() && !tags.contains(&tag) && tags.len() < MAX_TAGS {
            tags.push(tag);
        }
    }
    Ok(CaptionReply { description, tags })
}

/// The names the index holds for the people in a photo: listed persons and labelled faces, from
/// XMP or (task 0427) from named face clusters. Never invented, never guessed.
#[must_use]
pub fn known_people(record: &PhotoRecord) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let faces = record
        .faces
        .iter()
        .filter_map(|face| face.value.name.as_deref());
    let persons = record.persons.iter().map(|person| person.value.as_str());
    for name in persons.chain(faces) {
        let name = name.trim();
        if !name.is_empty() && !names.iter().any(|known| known == name) {
            names.push(name.to_owned());
        }
    }
    names.truncate(MAX_PEOPLE);
    names
}

/// Stage 3: caption a photo that has no description.
pub struct CaptionStage {
    model: Arc<dyn PhotoCaptionModel>,
    limits: ReducedImageLimits,
}

impl CaptionStage {
    /// Captions through `model`.
    #[must_use]
    pub fn new(model: Arc<dyn PhotoCaptionModel>) -> Self {
        Self {
            model,
            limits: ReducedImageLimits::default(),
        }
    }
}

fn stage_error(error: CaptionError) -> StageError {
    match error {
        CaptionError::Unavailable(reason) => StageError::Unavailable(reason),
        CaptionError::Failed(message) => StageError::Failed(message),
        CaptionError::Cancelled => StageError::Cancelled,
    }
}

/// What the provider reports about a photo without reading it; a failure only costs the context.
async fn read_facet(
    providers: &ProviderRegistry,
    photo: &Location,
    cancellation: &CancellationToken,
) -> Option<PhotoFacet> {
    let provider = providers.resolve(photo).ok()?;
    let entry = EntryRef {
        id: EntryId::new(),
        location: photo.clone(),
    };
    provider
        .photo_facet(&entry, cancellation.clone())
        .await
        .ok()
        .flatten()
}

#[async_trait]
impl AnnotationStage for CaptionStage {
    fn id(&self) -> &'static str {
        CAPTION_STAGE
    }

    fn is_needed(&self, record: &PhotoRecord) -> bool {
        record.description.is_none()
    }

    fn deferred(&self) -> bool {
        true
    }

    async fn run(&self, context: &StageContext<'_>) -> Result<StageOutput, StageError> {
        // Ask first: with no usable model no photo is read, decoded or downloaded.
        self.model
            .ready(context.cancellation)
            .await
            .map_err(stage_error)?;
        let photo = &context.photo.location;
        let image = read_reduced_image_bounded(
            context.providers,
            photo,
            CAPTION_EDGE,
            self.limits,
            context.temp_dir,
            context.cancellation,
        )
        .await
        .map_err(|error| match error {
            ReducedImageError::Cancelled => StageError::Cancelled,
            other => StageError::Failed(other.to_string()),
        })?;
        let facet = read_facet(context.providers, photo, context.cancellation).await;
        let reply = self
            .model
            .caption(
                CaptionRequest {
                    media_type: image.content_type,
                    image: image.bytes,
                    facet,
                    people: known_people(context.record),
                },
                context.cancellation,
            )
            .await
            .map_err(stage_error)?;
        Ok(StageOutput::Generated(GeneratedFields {
            description: Some(reply.description),
            tags: reply.tags,
            ..GeneratedFields::default()
        }))
    }
}

impl VisionProfileSource for crate::agent::llm_profiles::LlmProfileService {
    /// The chat role's profile: the role resolves only when the endpoint passes policy and, for a
    /// remote one, has the person's consent.
    fn vision_profile(&self) -> Result<Uuid, UnavailableReason> {
        use crate::agent::llm_profiles::LlmRole;
        match self.resolve_role(LlmRole::Chat) {
            Ok(resolved) => Ok(resolved.profile.id),
            Err(
                LlmProfileError::RoleNotAssigned
                | LlmProfileError::NotFound
                | LlmProfileError::InvalidConfiguration,
            ) => Err(UnavailableReason::NeedsVisionModel),
            Err(LlmProfileError::ConsentRequired(_)) => {
                Err(UnavailableReason::RemoteModelNeedsConsent)
            }
            Err(error) => Err(UnavailableReason::Other(error.to_string())),
        }
    }
}
