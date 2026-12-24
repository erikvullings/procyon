//! Role bindings (chat, embeddings, image, ...): which profile serves a role, with which
//! defaults, and whether a cloud endpoint may serve it (consent and the per-role cloud flags).

use super::*;

/// A feature that needs a model. Only the roles with a consumer today are listed; natural-language
/// search is reserved in the settings model (task 0322).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LlmRole {
    Chat,
    Embeddings,
    /// Text-to-image generation (task 0325). Deliberately separate from `Chat`: a different
    /// endpoint class, a different request shape, and its own cloud permission.
    Image,
    /// Looks at images for a chat model that cannot (task 0472).
    Vision,
}

/// One role's binding: an endpoint profile, the model to use on it, and whether a cloud endpoint
/// may serve the role.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleAssignment {
    pub profile_id: Uuid,
    pub model: String,
    #[serde(default)]
    pub allow_cloud: bool,
    /// The thinking effort of a reply when the conversation chose none (task 0361); used by the
    /// chat role.
    #[serde(default)]
    pub thinking: ThinkingEffort,
}

/// The role bindings that are configured globally.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmRoles {
    #[serde(default)]
    pub chat: Option<RoleAssignment>,
    #[serde(default)]
    pub embeddings: Option<RoleAssignment>,
    /// The text-to-image endpoint (task 0325). Absent until the person assigns one.
    #[serde(default)]
    pub image: Option<RoleAssignment>,
    /// The model that describes images for a chat model without vision (task 0472).
    #[serde(default)]
    pub vision: Option<RoleAssignment>,
}

/// A role binding requested by the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleAssignmentInput {
    pub profile_id: Uuid,
    pub model: String,
    pub allow_cloud: bool,
    /// The default thinking effort; `None` keeps the role's current one.
    pub thinking: Option<ThinkingEffort>,
}

/// A role binding that passed endpoint, consent and cloud-permission checks.
#[derive(Debug, Clone, PartialEq)]
pub struct LlmResolvedRole {
    pub profile: LlmProfile,
    pub model: String,
    /// The role's default thinking effort.
    pub thinking: ThinkingEffort,
}

/// The refusal for a role that may not reach a cloud endpoint without the person's flag.
pub(super) const fn cloud_role_denied(role: LlmRole) -> LlmProfileError {
    match role {
        LlmRole::Embeddings => LlmProfileError::CloudEmbeddingNotAllowed,
        // The image refusal fits both: an image would go to a cloud endpoint.
        LlmRole::Image | LlmRole::Vision => LlmProfileError::CloudImageNotAllowed,
        LlmRole::Chat => LlmProfileError::PolicyDenied,
    }
}

impl LlmProfileService {
    /// The configured role bindings, unchanged by reads.
    pub fn roles(&self) -> Result<LlmRoles, LlmProfileError> {
        Ok(self.lock()?.roles.clone())
    }

    /// The role bindings for the API, the chat role with what its model supports for thinking:
    /// learned from its template on this machine when it was read (task 0362), else listed.
    pub(crate) fn roles_dto(&self) -> Result<LlmRolesDto, LlmProfileError> {
        let (roles, base_urls) = {
            let document = self.lock()?;
            let base_urls: std::collections::HashMap<Uuid, String> = document
                .profiles
                .iter()
                .filter_map(|profile| {
                    normalize_endpoint(&profile.base_url)
                        .ok()
                        .map(|endpoint| (profile.id, endpoint.base_url))
                })
                .collect();
            (document.roles.clone(), base_urls)
        };
        let dto = |assignment: RoleAssignment| {
            let learned = base_urls
                .get(&assignment.profile_id)
                .and_then(|base| self.learned_thinking.get(base, &assignment.model));
            let support = match &learned {
                Some(learned) => Some(thinking_support_dto(&learned.thinking, Some(learned))),
                None => crate::agent::model_thinking::lookup(&assignment.model)
                    .map(|entry| thinking_support_dto(entry, None)),
            };
            assignment_to_dto(assignment, support)
        };
        Ok(LlmRolesDto {
            chat: roles.chat.map(dto),
            embeddings: roles.embeddings.map(dto),
            image: roles.image.map(dto),
            vision: roles.vision.map(dto),
        })
    }

    /// Records the person's consent for the endpoint's exact host. Local endpoints need none.
    pub fn grant_endpoint_consent(&self, id: Uuid) -> Result<LlmProfile, LlmProfileError> {
        let mut document = self.lock()?;
        let profile = document
            .profiles
            .iter_mut()
            .find(|profile| profile.id == id)
            .ok_or(LlmProfileError::NotFound)?;
        let endpoint = normalize_endpoint(&profile.base_url)?;
        if endpoint.locality == EndpointLocality::Cloud {
            profile.consented_host = Some(endpoint.base_url);
        }
        let saved = profile.clone();
        self.persist(&document)?;
        drop(document);
        self.schedule_tool_probe(saved.id, saved.model.clone());
        Ok(saved)
    }

    /// Binds a role to an endpoint and model, or clears it. A cloud endpoint is refused for the
    /// embeddings and image roles until the person allows cloud use for that role; chat needs only
    /// the endpoint consent recorded in the endpoint editor.
    pub fn set_role(
        &self,
        role: LlmRole,
        assignment: Option<RoleAssignmentInput>,
    ) -> Result<(), LlmProfileError> {
        let mut document = self.lock()?;
        let next = match assignment {
            None => None,
            Some(input) => {
                if input.model.trim().is_empty() {
                    return Err(LlmProfileError::InvalidConfiguration);
                }
                let profile = document
                    .profiles
                    .iter()
                    .find(|profile| profile.id == input.profile_id)
                    .ok_or(LlmProfileError::NotFound)?;
                let endpoint = normalize_endpoint(&profile.base_url)?;
                if role != LlmRole::Chat
                    && endpoint.locality == EndpointLocality::Cloud
                    && !input.allow_cloud
                {
                    return Err(cloud_role_denied(role));
                }
                if role == LlmRole::Chat
                    && !profile
                        .capabilities
                        .contains(&LlmApiCapability::ChatCompletions)
                {
                    // Binding an image-only endpoint to the chat role would only fail later, at the
                    // provider, so it is refused where the person can still act on it.
                    return Err(LlmProfileError::InvalidConfiguration);
                }
                if role == LlmRole::Vision
                    && !profile.capabilities.contains(&LlmApiCapability::Vision)
                {
                    return Err(LlmProfileError::InvalidConfiguration);
                }
                let current = match role {
                    LlmRole::Chat => document.roles.chat.as_ref(),
                    LlmRole::Embeddings => document.roles.embeddings.as_ref(),
                    LlmRole::Image => document.roles.image.as_ref(),
                    LlmRole::Vision => document.roles.vision.as_ref(),
                };
                Some(RoleAssignment {
                    profile_id: input.profile_id,
                    model: input.model,
                    allow_cloud: input.allow_cloud,
                    thinking: input
                        .thinking
                        .or_else(|| current.map(|current| current.thinking))
                        .unwrap_or_default(),
                })
            }
        };
        let previous = document.roles.clone();
        match role {
            LlmRole::Chat => document.roles.chat = next,
            LlmRole::Embeddings => document.roles.embeddings = next,
            LlmRole::Image => document.roles.image = next,
            LlmRole::Vision => document.roles.vision = next,
        }
        if let Err(error) = self.persist(&document) {
            document.roles = previous;
            return Err(error);
        }
        Ok(())
    }

    /// Returns the endpoint and model for a role if policy, consent and cloud permission allow
    /// it. Never prompts; a missing consent is reported so the caller can direct the person to
    /// Settings.
    pub fn resolve_role(&self, role: LlmRole) -> Result<LlmResolvedRole, LlmProfileError> {
        let document = self.lock()?;
        let assignment = match role {
            LlmRole::Chat => document.roles.chat.as_ref(),
            LlmRole::Embeddings => document.roles.embeddings.as_ref(),
            LlmRole::Image => document.roles.image.as_ref(),
            LlmRole::Vision => document.roles.vision.as_ref(),
        }
        .ok_or(LlmProfileError::RoleNotAssigned)?;
        let profile = document
            .profiles
            .iter()
            .find(|profile| profile.id == assignment.profile_id)
            .ok_or(LlmProfileError::NotFound)?;
        if role == LlmRole::Chat
            && !profile
                .capabilities
                .contains(&LlmApiCapability::ChatCompletions)
        {
            // An image-only endpoint bound to the chat role would fail at the provider; say so here.
            return Err(LlmProfileError::InvalidConfiguration);
        }
        let endpoint = normalize_endpoint(&profile.base_url)?;
        self.enforce_policy(&endpoint, profile.advanced.tls_policy)?;
        if endpoint.locality == EndpointLocality::Cloud {
            if role != LlmRole::Chat && !assignment.allow_cloud {
                return Err(cloud_role_denied(role));
            }
            if profile.consented_host.as_deref() != Some(endpoint.base_url.as_str()) {
                return Err(LlmProfileError::ConsentRequired(endpoint.host));
            }
        }
        Ok(LlmResolvedRole {
            profile: profile.clone(),
            model: assignment.model.clone(),
            thinking: assignment.thinking,
        })
    }

    pub(crate) fn filing_chat_role(
        &self,
        allow_cloud: bool,
    ) -> Result<LlmResolvedRole, LlmProfileError> {
        let resolved = self.resolve_role(LlmRole::Chat)?;
        if !allow_cloud
            && normalize_endpoint(&resolved.profile.base_url)?.locality == EndpointLocality::Cloud
        {
            return Err(LlmProfileError::PolicyDenied);
        }
        Ok(resolved)
    }

    pub(crate) async fn chat_for_filing(
        &self,
        resolved: &LlmResolvedRole,
        system_prompt: String,
        user_prompt: String,
        cancellation: &CancellationToken,
    ) -> Result<String, LlmProfileError> {
        let profile = LlmProfile {
            model: resolved.model.clone(),
            ..resolved.profile.clone()
        };
        self.generate_profile_streamed(
            profile,
            LlmChatGeneration {
                tools: Vec::new(),
                system_prompt,
                user_prompt,
                followups: Vec::new(),
                images: Vec::new(),
                maximum_tokens: None,
                context_window: None,
                temperature: Some(0.0),
                reply: ReplyFormat::Json,
                thinking: ThinkingRequest::Background,
            },
            ThinkingEffort::Auto,
            cancellation,
            &mut |_| {},
        )
        .await
    }

    /// Whether the profile assigned to the role has vision enabled in Settings.
    pub(crate) fn role_accepts_images(&self, role: LlmRole) -> Result<bool, LlmProfileError> {
        let resolved = self.resolve_role(role)?;
        Ok(resolved
            .profile
            .capabilities
            .contains(&LlmApiCapability::Vision))
    }

    /// The names the tools are presented in to the role's model (task 0423).
    pub(crate) fn role_tool_dialect(&self, role: LlmRole) -> sendril_agent::Dialect {
        self.resolve_role(role)
            .ok()
            .and_then(|resolved| resolved.profile.tool_dialect)
            .and_then(|name| sendril_agent::Dialect::named(&name))
            .unwrap_or_else(sendril_agent::Dialect::canonical)
    }

    /// The context window, in tokens, of the role's profile.
    pub(crate) fn role_context_window(&self, role: LlmRole) -> Option<u32> {
        self.resolve_role(role)
            .ok()
            .map(|resolved| resolved.profile.advanced.context_window)
    }

    /// Whether chat requests for `role` carry native tools: the probe found the model takes them.
    pub(crate) async fn role_uses_native_tools(&self, role: LlmRole) -> bool {
        let Ok(resolved) = self.resolve_role(role) else {
            return false;
        };
        let profile = LlmProfile {
            model: resolved.model,
            ..resolved.profile
        };
        if !profile.takes_native_tools() {
            // Not probed yet for this model (an older profile, or a role's own model): find out in
            // the background; this request uses the text protocol.
            if profile
                .tool_calling
                .as_ref()
                .is_none_or(|probe| probe.model != profile.model)
            {
                self.schedule_tool_probe(profile.id, profile.model.clone());
            }
            return false;
        }
        true
    }
}
