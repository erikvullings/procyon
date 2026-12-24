//! The persisted profiles document (schema migrations), profile CRUD and credential handling.
//! Secrets go to the credential store; the document keeps only references.

use super::*;

/// Durable profile collection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LlmProfilesDocument {
    pub(super) schema_version: u32,
    #[serde(default)]
    pub(super) active_profile_id: Option<Uuid>,
    pub(super) profiles: Vec<LlmProfile>,
    #[serde(default)]
    pub(super) roles: LlmRoles,
    #[serde(default)]
    pub(super) discovery: discovery::DiscoveryState,
}

impl Default for LlmProfilesDocument {
    fn default() -> Self {
        Self {
            schema_version: PROFILE_SCHEMA_VERSION,
            discovery: discovery::DiscoveryState::default(),
            active_profile_id: None,
            profiles: Vec::new(),
            roles: LlmRoles::default(),
        }
    }
}

/// Schema 4 had one active profile; it becomes both the chat and the embeddings role (task
/// 0322, scenario A). Embeddings stay local-only until the person enables the cloud flag.
pub(super) fn legacy_roles(value: &Value) -> Value {
    let Some(active) = value
        .get("activeProfileId")
        .and_then(Value::as_str)
        .map(str::to_owned)
    else {
        return json!({});
    };
    let model = value
        .get("profiles")
        .and_then(Value::as_array)
        .and_then(|profiles| {
            profiles
                .iter()
                .find(|profile| profile.get("id").and_then(Value::as_str) == Some(active.as_str()))
        })
        .and_then(|profile| profile.get("model"))
        .cloned()
        .unwrap_or(Value::Null);
    let assignment = json!({ "profileId": active, "model": model, "allowCloud": false });
    json!({ "chat": assignment.clone(), "embeddings": assignment })
}

impl LlmProfilesDocument {
    /// Drops role bindings whose profile no longer exists, for example after an external edit.
    pub(super) fn prune_dangling_roles(&mut self) {
        let ids: BTreeSet<Uuid> = self.profiles.iter().map(|profile| profile.id).collect();
        for role in [
            &mut self.roles.chat,
            &mut self.roles.embeddings,
            &mut self.roles.image,
            &mut self.roles.vision,
        ] {
            if role
                .as_ref()
                .is_some_and(|binding| !ids.contains(&binding.profile_id))
            {
                *role = None;
            }
        }
    }
}

impl VersionedDocument for LlmProfilesDocument {
    type MigrationError = LlmProfileError;

    const FILE_NAME: &'static str = "llm-profiles.json";
    const CURRENT_SCHEMA_VERSION: u32 = PROFILE_SCHEMA_VERSION;

    fn migrate(mut value: Value, version: u32) -> Result<Value, Self::MigrationError> {
        match version {
            1 => {
                value["activeProfileId"] = Value::Null;
                if let Some(profiles) = value.get_mut("profiles").and_then(Value::as_array_mut) {
                    for profile in profiles {
                        profile["capabilities"] = json!(["chatCompletions", "modelDiscovery"]);
                        profile["redactFilenames"] = Value::Bool(false);
                    }
                }
            }
            2 => {
                value["activeProfileId"] = Value::Null;
            }
            3..=5 => {}
            PROFILE_SCHEMA_VERSION => return Ok(value),
            _ => return Err(LlmProfileError::InvalidConfiguration),
        }
        value["schemaVersion"] = Value::from(PROFILE_SCHEMA_VERSION);
        if let Some(profiles) = value.get_mut("profiles").and_then(Value::as_array_mut) {
            for profile in profiles {
                let consented = profile.get("consentedHost").and_then(Value::as_str);
                let endpoint = profile
                    .get("baseUrl")
                    .and_then(Value::as_str)
                    .map(normalize_endpoint)
                    .transpose()?;
                let exact = endpoint.and_then(|endpoint| {
                    (consented == Some(endpoint.host.as_str())
                        || consented == Some(endpoint.base_url.as_str()))
                    .then_some(endpoint.base_url)
                });
                profile["consentedHost"] = exact.map_or(Value::Null, Value::String);
            }
        }
        if version <= 4 {
            value["roles"] = legacy_roles(&value);
        }
        if version <= 5 {
            // 1024 was the default answer cap, not a choice: it becomes no cap. Any other value
            // was set on purpose and stays.
            if let Some(profiles) = value.get_mut("profiles").and_then(Value::as_array_mut) {
                for profile in profiles {
                    let advanced = &mut profile["advanced"];
                    if advanced.get("maximumAnswerTokens").and_then(Value::as_u64)
                        == Some(LEGACY_DEFAULT_ANSWER_TOKENS)
                    {
                        advanced["maximumAnswerTokens"] = Value::Null;
                    }
                }
            }
        }
        Ok(value)
    }

    fn validate(&self) -> Result<(), Self::MigrationError> {
        if self.schema_version != PROFILE_SCHEMA_VERSION {
            return Err(LlmProfileError::InvalidConfiguration);
        }
        let mut ids = BTreeSet::new();
        for profile in &self.profiles {
            validate_profile(profile)?;
            if !ids.insert(profile.id) {
                return Err(LlmProfileError::InvalidConfiguration);
            }
        }
        if self
            .active_profile_id
            .is_some_and(|active| !ids.contains(&active))
        {
            return Err(LlmProfileError::InvalidConfiguration);
        }
        for assignment in [
            &self.roles.chat,
            &self.roles.embeddings,
            &self.roles.image,
            &self.roles.vision,
        ]
        .into_iter()
        .flatten()
        {
            // A dangling profile reference is pruned on load; only a blank model is invalid.
            if assignment.model.trim().is_empty() {
                return Err(LlmProfileError::InvalidConfiguration);
            }
        }
        Ok(())
    }
}

pub(super) fn preset_draft(preset: LlmPreset, name: &str, base_url: &str) -> LlmProfileDraft {
    LlmProfileDraft {
        name: name.to_owned(),
        preset,
        base_url: base_url.to_owned(),
        deployment: None,
        api_version: (preset == LlmPreset::AzureOpenAi).then(|| "2024-10-21".to_owned()),
        model: String::new(),
        api_key: None,
        advanced: LlmAdvancedSettings::default(),
        capabilities: BTreeSet::from([
            LlmApiCapability::ChatCompletions,
            LlmApiCapability::ModelDiscovery,
        ]),
        redact_filenames: preset == LlmPreset::AzureOpenAi || preset == LlmPreset::OpenAiCompatible,
        protocol: None,
        tool_dialect: None,
    }
}

pub(super) fn profile_from_draft(
    id: Uuid,
    draft: LlmProfileDraft,
    credential_ref: Option<CredentialRef>,
) -> LlmProfile {
    // The person's choice stands; without one, an address that names its protocol
    // (api.anthropic.com) decides, and OpenAI-compatible chat is the default.
    let protocol = draft
        .protocol
        .or_else(|| sendril_llm::WireProtocol::detect(&draft.base_url))
        .unwrap_or_default();
    LlmProfile {
        id,
        name: draft.name,
        preset: draft.preset,
        base_url: draft.base_url,
        deployment: draft.deployment,
        api_version: draft.api_version,
        model: draft.model,
        credential_ref,
        advanced: draft.advanced,
        capabilities: draft.capabilities,
        consented_host: None,
        redact_filenames: draft.redact_filenames,
        protocol,
        reasoning_switch: None,
        tool_calling: None,
        // Our own names are the absence of a dialect, so they are kept as none.
        tool_dialect: draft
            .tool_dialect
            .filter(|name| name != sendril_agent::Dialect::CANONICAL),
    }
}

pub(super) fn validate_profile(profile: &LlmProfile) -> Result<(), LlmProfileError> {
    if profile.name.trim().is_empty()
        || profile.model.trim().is_empty()
        || profile.advanced.context_window == 0
        || profile
            .advanced
            .maximum_answer_tokens
            .is_some_and(|maximum| maximum == 0 || maximum > profile.advanced.context_window)
        || profile.advanced.context_window > MAX_GENERATION_CONTEXT_WINDOW
        || !profile.advanced.temperature.is_finite()
        || !(0.0..=2.0).contains(&profile.advanced.temperature)
        || profile.advanced.timeout_seconds == 0
        || profile.advanced.timeout_seconds > 600
        || profile.capabilities.is_empty()
        || profile
            .tool_dialect
            .as_deref()
            .is_some_and(|name| sendril_agent::Dialect::named(name).is_none())
        // A profile has to answer something this app asks of it. Chat needs the completions API;
        // an endpoint that only speaks one of the images contracts is a legitimate image endpoint.
        || !(profile
            .capabilities
            .contains(&LlmApiCapability::ChatCompletions)
            || profile
                .capabilities
                .contains(&LlmApiCapability::ImageGenerations)
            || profile
                .capabilities
                .contains(&LlmApiCapability::DashscopeTasks))
    {
        return Err(LlmProfileError::InvalidConfiguration);
    }
    normalize_endpoint(&profile.base_url)?;
    if profile.preset == LlmPreset::AzureOpenAi
        && (profile.deployment.as_deref().is_none_or(str::is_empty)
            || profile.api_version.as_deref().is_none_or(str::is_empty))
    {
        return Err(LlmProfileError::InvalidConfiguration);
    }
    for (name, value) in &profile.advanced.custom_headers {
        if !ALLOWED_CUSTOM_HEADERS.contains(&name.to_ascii_lowercase().as_str())
            || value.contains(['\r', '\n'])
        {
            return Err(LlmProfileError::InvalidConfiguration);
        }
    }
    Ok(())
}

impl LlmProfileService {
    pub fn list(&self) -> Result<Vec<LlmProfile>, LlmProfileError> {
        let document = self.lock()?;
        let mut profiles = document.profiles.clone();
        if let Some(active) = document.active_profile_id
            && let Some(index) = profiles.iter().position(|profile| profile.id == active)
        {
            profiles.rotate_left(index);
        }
        Ok(profiles)
    }

    pub async fn create(&self, mut draft: LlmProfileDraft) -> Result<LlmProfile, LlmProfileError> {
        let api_key = draft.api_key.take();
        let mut profile = profile_from_draft(Uuid::new_v4(), draft, None);
        validate_profile(&profile)?;
        let credential_ref = self.store_api_key(&profile.name, api_key).await?;
        profile.credential_ref = credential_ref;
        profile.consented_host = None;
        let persist_error = {
            let mut document = self.lock()?;
            let previous_active = document.active_profile_id;
            document.profiles.push(profile.clone());
            if document.active_profile_id.is_none() {
                document.active_profile_id = Some(profile.id);
            }
            match self.persist(&document) {
                Ok(()) => None,
                Err(error) => {
                    document.profiles.pop();
                    document.active_profile_id = previous_active;
                    Some(error)
                }
            }
        };
        if let Some(error) = persist_error {
            if let Some(reference) = credential_ref {
                let _ = self.credentials.delete(&reference).await;
            }
            return Err(error);
        }
        self.schedule_tool_probe(profile.id, profile.model.clone());
        Ok(profile)
    }

    pub async fn update(
        &self,
        id: Uuid,
        mut draft: LlmProfileDraft,
    ) -> Result<LlmProfile, LlmProfileError> {
        let old = self
            .lock()?
            .profiles
            .iter()
            .find(|profile| profile.id == id)
            .cloned()
            .ok_or(LlmProfileError::NotFound)?;
        let api_key = draft.api_key.take();
        let mut profile = profile_from_draft(id, draft, old.credential_ref);
        let old_endpoint = normalize_endpoint(&old.base_url)?.base_url;
        let new_endpoint = normalize_endpoint(&profile.base_url)?.base_url;
        profile.consented_host = (old_endpoint == new_endpoint)
            .then_some(old.consented_host)
            .flatten();
        if old_endpoint == new_endpoint
            && old.preset == profile.preset
            && old.model == profile.model
        {
            profile.reasoning_switch = old.reasoning_switch;
            profile.tool_calling = old.tool_calling.clone();
        }
        validate_profile(&profile)?;
        let replacement_ref = match api_key {
            Some(api_key) => Some(
                self.store_api_key(&profile.name, Some(api_key))
                    .await?
                    .ok_or(LlmProfileError::Credential)?,
            ),
            None => old.credential_ref,
        };
        profile.credential_ref = replacement_ref;
        let persist_error = {
            let mut document = self.lock()?;
            let stored = document
                .profiles
                .iter_mut()
                .find(|candidate| candidate.id == id)
                .ok_or(LlmProfileError::NotFound)?;
            let previous = stored.clone();
            *stored = profile.clone();
            match self.persist(&document) {
                Ok(()) => None,
                Err(error) => {
                    *document
                        .profiles
                        .iter_mut()
                        .find(|candidate| candidate.id == id)
                        .ok_or(LlmProfileError::NotFound)? = previous;
                    Some(error)
                }
            }
        };
        if let Some(error) = persist_error {
            if replacement_ref != old.credential_ref
                && let Some(reference) = replacement_ref
            {
                let _ = self.credentials.delete(&reference).await;
            }
            return Err(error);
        }
        if old.credential_ref != profile.credential_ref
            && let Some(reference) = old.credential_ref
        {
            let _ = self.credentials.delete(&reference).await;
        }
        if profile.tool_calling.is_none() {
            self.schedule_tool_probe(profile.id, profile.model.clone());
        }
        Ok(profile)
    }

    pub async fn delete(
        &self,
        id: Uuid,
        disposition: OrphanCredentialDisposition,
    ) -> Result<(), LlmProfileError> {
        let profile = {
            let mut document = self.lock()?;
            let index = document
                .profiles
                .iter()
                .position(|profile| profile.id == id)
                .ok_or(LlmProfileError::NotFound)?;
            let profile = document.profiles.remove(index);
            let previous_active = document.active_profile_id;
            let previous_roles = document.roles.clone();
            if document.active_profile_id == Some(id) {
                document.active_profile_id = document.profiles.first().map(|profile| profile.id);
            }
            let roles = &mut document.roles;
            for role in [
                &mut roles.chat,
                &mut roles.embeddings,
                &mut roles.image,
                &mut roles.vision,
            ] {
                if role
                    .as_ref()
                    .is_some_and(|binding| binding.profile_id == id)
                {
                    *role = None;
                }
            }
            if let Err(error) = self.persist(&document) {
                document.profiles.insert(index, profile);
                document.active_profile_id = previous_active;
                document.roles = previous_roles;
                return Err(error);
            }
            profile
        };
        if disposition == OrphanCredentialDisposition::Delete
            && let Some(reference) = profile.credential_ref
        {
            match self.credentials.delete(&reference).await {
                Ok(()) | Err(fm_credentials::CredentialError::NotFound { .. }) => {}
                Err(_) => return Err(LlmProfileError::Credential),
            }
        }
        Ok(())
    }

    pub fn clone_profile(&self, id: Uuid) -> Result<LlmProfile, LlmProfileError> {
        let mut profile = self.profile(id)?;
        profile.id = Uuid::new_v4();
        profile.name = format!("{} copy", profile.name);
        profile.credential_ref = None;
        profile.consented_host = None;
        let mut document = self.lock()?;
        document.profiles.push(profile.clone());
        if let Err(error) = self.persist(&document) {
            document.profiles.pop();
            return Err(error);
        }
        Ok(profile)
    }

    pub fn export_profile(&self, id: Uuid) -> Result<LlmProfile, LlmProfileError> {
        let mut profile = self.profile(id)?;
        profile.credential_ref = None;
        profile.consented_host = None;
        Ok(profile)
    }

    pub fn activate(&self, id: Uuid, consent: bool) -> Result<LlmProfile, LlmProfileError> {
        let mut document = self.lock()?;
        let profile = {
            let profile = document
                .profiles
                .iter_mut()
                .find(|profile| profile.id == id)
                .ok_or(LlmProfileError::NotFound)?;
            let endpoint = normalize_endpoint(&profile.base_url)?;
            self.enforce_policy(&endpoint, profile.advanced.tls_policy)?;
            if endpoint.locality == EndpointLocality::Cloud
                && profile.consented_host.as_deref() != Some(endpoint.base_url.as_str())
            {
                if !consent {
                    return Err(LlmProfileError::ConsentRequired(endpoint.host));
                }
                profile.consented_host = Some(endpoint.base_url);
            }
            profile.clone()
        };
        document.active_profile_id = Some(id);
        self.persist(&document)?;
        drop(document);
        self.schedule_tool_probe(profile.id, profile.model.clone());
        Ok(profile)
    }

    pub(super) fn profile(&self, id: Uuid) -> Result<LlmProfile, LlmProfileError> {
        self.lock()?
            .profiles
            .iter()
            .find(|profile| profile.id == id)
            .cloned()
            .ok_or(LlmProfileError::NotFound)
    }

    pub(crate) fn generation_profile(&self, id: Uuid) -> Result<LlmProfile, LlmProfileError> {
        let mut profile = self.profile(id)?;
        profile.advanced.context_window = profile
            .advanced
            .context_window
            .min(MAX_GENERATION_CONTEXT_WINDOW);
        Ok(profile)
    }

    pub(super) async fn store_api_key(
        &self,
        name: &str,
        api_key: Option<String>,
    ) -> Result<Option<CredentialRef>, LlmProfileError> {
        match api_key {
            None => Ok(None),
            Some(key) if key.trim().is_empty() => Err(LlmProfileError::InvalidConfiguration),
            Some(key) => self
                .credentials
                .store(StoreCredentialRequest::new(
                    format!("LLM profile: {name}"),
                    SecretMaterial::password(key),
                ))
                .await
                .map(Some)
                .map_err(|_| LlmProfileError::Credential),
        }
    }

    /// Resolves the profile's stored key in the shape its provider wants. Secrets stay inside this
    /// capability: callers get a value for one bounded request, never a stored reference.
    pub(super) async fn api_key_for(
        &self,
        profile: &LlmProfile,
    ) -> Result<Option<String>, LlmProfileError> {
        let reference = match &profile.credential_ref {
            None => return Ok(None),
            Some(reference) => reference,
        };
        let resolved = self
            .credentials
            .resolve(reference)
            .await
            .map_err(|_| LlmProfileError::Credential)?;
        match resolved.secret {
            SecretMaterial::Password { password } => {
                let key = password.to_string();
                Ok(Some(api_key_value(profile, key)))
            }
            _ => Err(LlmProfileError::Credential),
        }
    }

    pub(super) fn lock(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, LlmProfilesDocument>, LlmProfileError> {
        self.profiles
            .lock()
            .map_err(|_| LlmProfileError::Persistence)
    }

    pub(super) fn persist(&self, document: &LlmProfilesDocument) -> Result<(), LlmProfileError> {
        self.settings
            .save_document(document)
            .map_err(|_| LlmProfileError::Persistence)
    }
}
