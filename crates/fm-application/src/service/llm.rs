//! The `FileManagerService` capabilities for llm.

use super::*;

impl FileManagerService {
    /// Returns safe defaults for every supported generation provider.
    pub fn list_llm_profile_presets(&self) -> Vec<LlmProfilePresetDto> {
        LlmProfileService::presets()
            .into_iter()
            .map(preset_to_profile_dto)
            .collect()
    }

    /// Reads the installation's first-run AI setup state.
    pub fn llm_discovery_status(
        &self,
    ) -> Result<fm_transport_dto::LlmDiscoveryStatusDto, ApplicationError> {
        Ok(self.llm_profiles.discovery_status()?)
    }

    /// Lists local servers that responded to a predefined model-list request.
    pub async fn detect_local_llm_servers(
        &self,
    ) -> Result<Vec<fm_transport_dto::DetectedLlmServerDto>, ApplicationError> {
        Ok(self.llm_profiles.detect_local_servers().await?)
    }

    /// Saves an explicit first-run AI setup decision.
    pub fn choose_llm_discovery(
        &self,
        choice: fm_transport_dto::LlmDiscoveryChoiceDto,
    ) -> Result<(), ApplicationError> {
        Ok(self.llm_profiles.choose_discovery(choice)?)
    }

    /// Lists saved generation profiles without exposing credential IDs.
    pub fn list_llm_profiles(&self) -> Result<Vec<LlmProfileDto>, ApplicationError> {
        self.llm_profiles
            .list()?
            .into_iter()
            .map(profile_to_dto)
            .collect::<Result<_, _>>()
            .map_err(Into::into)
    }

    /// Creates a named generation profile and stores its optional key in the
    /// protected credential service.
    pub async fn create_llm_profile(
        &self,
        request: SaveLlmProfileRequestDto,
    ) -> Result<LlmProfileDto, ApplicationError> {
        profile_to_dto(self.llm_profiles.create(draft_from_dto(request)).await?).map_err(Into::into)
    }

    /// Updates a generation profile, preserving its credential when no new
    /// write-only key is supplied.
    pub async fn update_llm_profile(
        &self,
        id: Uuid,
        request: SaveLlmProfileRequestDto,
    ) -> Result<LlmProfileDto, ApplicationError> {
        profile_to_dto(
            self.llm_profiles
                .update(id, draft_from_dto(request))
                .await?,
        )
        .map_err(Into::into)
    }

    /// Deletes a profile with an explicit credential-retention choice.
    pub async fn delete_llm_profile(
        &self,
        id: Uuid,
        request: DeleteLlmProfileRequestDto,
    ) -> Result<(), ApplicationError> {
        self.llm_profiles
            .delete(id, disposition_from_dto(request.credential_disposition))
            .await
            .map_err(Into::into)
    }

    /// Persists a credential-free clone of a generation profile.
    pub fn clone_llm_profile(&self, id: Uuid) -> Result<LlmProfileDto, ApplicationError> {
        profile_to_dto(self.llm_profiles.clone_profile(id)?).map_err(Into::into)
    }

    /// Exports only non-secret reusable configuration.
    pub fn export_llm_profile(&self, id: Uuid) -> Result<LlmProfileExportDto, ApplicationError> {
        Ok(profile_to_export_dto(self.llm_profiles.export_profile(id)?))
    }

    /// Classifies an endpoint URL with the rule that governs consent, so the editor never repeats it.
    pub fn classify_llm_endpoint(
        &self,
        base_url: &str,
    ) -> Result<LlmEndpointLocalityDto, ApplicationError> {
        Ok(locality_to_dto(
            crate::agent::llm_profiles::classify_endpoint(base_url)?,
        ))
    }

    /// Lists the role bindings (chat, embeddings).
    pub fn list_llm_roles(&self) -> Result<LlmRolesDto, ApplicationError> {
        Ok(self.llm_profiles.roles_dto()?)
    }

    /// Binds a role to an endpoint and model.
    pub fn set_llm_role(
        &self,
        role: LlmRoleDto,
        request: SaveLlmRoleRequestDto,
    ) -> Result<LlmRolesDto, ApplicationError> {
        self.llm_profiles
            .set_role(role_from_dto(role), Some(role_input_from_dto(request)))?;
        self.list_llm_roles()
    }

    /// Clears a role binding.
    pub fn clear_llm_role(&self, role: LlmRoleDto) -> Result<LlmRolesDto, ApplicationError> {
        self.llm_profiles.set_role(role_from_dto(role), None)?;
        self.list_llm_roles()
    }

    /// Records the person's consent for a profile's cloud host, from the endpoint editor.
    pub fn grant_llm_profile_consent(&self, id: Uuid) -> Result<LlmProfileDto, ApplicationError> {
        profile_to_dto(self.llm_profiles.grant_endpoint_consent(id)?).map_err(Into::into)
    }

    /// Activates a profile, recording explicit consent for its normalized
    /// cloud host when required.
    pub fn activate_llm_profile(
        &self,
        id: Uuid,
        consent: bool,
    ) -> Result<LlmProfileDto, ApplicationError> {
        profile_to_dto(self.llm_profiles.activate(id, consent)?).map_err(Into::into)
    }

    /// Runs the bounded synthetic compatibility probe and returns only
    /// normalized, content-free diagnostics.
    pub async fn test_llm_profile(
        &self,
        id: Uuid,
    ) -> Result<LlmProfileTestResultDto, ApplicationError> {
        let cancellation = tokio_util::sync::CancellationToken::new();
        Ok(test_result_to_dto(
            self.llm_profiles.test(id, &cancellation).await?,
        ))
    }

    /// Discovers bounded provider model identifiers without running generation.
    pub async fn discover_llm_profile_models(
        &self,
        id: Uuid,
    ) -> Result<Vec<String>, ApplicationError> {
        let cancellation = tokio_util::sync::CancellationToken::new();
        Ok(self.llm_profiles.discover_models(id, &cancellation).await?)
    }

    /// Discovers bounded model identifiers for an unsaved provider draft.
    pub async fn discover_llm_profile_draft_models(
        &self,
        request: SaveLlmProfileRequestDto,
    ) -> Result<Vec<String>, ApplicationError> {
        let cancellation = tokio_util::sync::CancellationToken::new();
        Ok(self
            .llm_profiles
            .discover_draft_models(draft_from_dto(request), &cancellation)
            .await?)
    }

    /// Discovers bounded advertised limits for an unsaved draft's selected model.
    pub async fn discover_llm_profile_draft_model_limits(
        &self,
        request: SaveLlmProfileRequestDto,
    ) -> Result<LlmModelLimitsDto, ApplicationError> {
        let cancellation = tokio_util::sync::CancellationToken::new();
        Ok(model_limits_to_dto(
            self.llm_profiles
                .discover_draft_model_limits(draft_from_dto(request), &cancellation)
                .await?,
        ))
    }
}
