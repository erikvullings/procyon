//! The `FileManagerService` capability for headless agent runs (task 0413).

use std::sync::Arc;

use super::*;
use crate::agent::headless::{
    HeadlessError, HeadlessModel, HeadlessReport, HeadlessRequest, api_key_of, run_with,
    unknown_profile,
};

impl FileManagerService {
    /// Runs one agent turn without a person, as the request says (task 0413). The shared agent
    /// session does the work; this only chooses the model and keeps the run out of the settings.
    pub async fn run_headless_agent(
        &self,
        request: HeadlessRequest,
        on_step: &mut (dyn FnMut(&str) + Send),
    ) -> Result<HeadlessReport, HeadlessError> {
        match &request.model {
            HeadlessModel::ChatRole => {
                run_with(
                    &self.model_files,
                    &self.llm_profiles,
                    &request,
                    "chat role",
                    on_step,
                )
                .await
            }
            HeadlessModel::Endpoint(settings) => {
                let key = api_key_of(settings)?;
                let generator = crate::agent::llm_profiles::EndpointGenerator::new(
                    Arc::new(sendril_llm::ReqwestLlmProbeTransport::new()),
                    settings,
                    key.as_deref(),
                )
                .map_err(HeadlessError::Endpoint)?;
                run_with(
                    &self.model_files,
                    &generator,
                    &request,
                    &settings.model,
                    on_step,
                )
                .await
            }
            HeadlessModel::Replay(path) => {
                let cassette = sendril_agent::cassette::Cassette::read(path)
                    .map_err(HeadlessError::Cassette)?;
                let generator = crate::agent::model_cassette::ReplayGenerator::new(cassette);
                run_with(&self.model_files, &generator, &request, "replay", on_step).await
            }
            HeadlessModel::SavedProfile(wanted) => {
                let profiles = &self.llm_profiles;
                let generator = profiles
                    .profile_generator(wanted)
                    .map_err(|error| unknown_profile(wanted, error, profiles.profile_names()))?;
                run_with(&self.model_files, &generator, &request, wanted, on_step).await
            }
        }
    }
}
