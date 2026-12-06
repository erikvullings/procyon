//! Which thinking variant to try first: per-session accepted variants, the learned switch of a
//! profile, and chat templates read from the endpoint and learned per model (task 0362).

use super::*;

/// The ways to ask `profile`'s endpoint for `effort`, in the order they are tried; the last one
/// asks for nothing the endpoint could reject. A model whose family is listed in
/// [`crate::agent::model_thinking`] is asked the way its chat template expects; any other model is asked
/// by trial, from the closest match down to nothing at all, since OpenAI-compatible servers do not
/// disclose which values a model takes.
pub fn thinking_attempts(profile: &LlmProfile, effort: ThinkingEffort) -> Vec<ThinkingAttempt> {
    thinking_attempts_with(
        profile.thinking_endpoint(),
        crate::agent::model_thinking::lookup(&profile.model),
        effort,
    )
}

/// A profile, the model it serves and a thinking effort.
pub(super) type ThinkingKey = (Uuid, String, ThinkingEffort);

impl LlmProfileService {
    /// What is known about how `profile`'s model thinks (task 0362): learned from the template an
    /// oMLX server on this machine uses, else the curated list, else its family. The template is
    /// looked at once per session; an unchanged one reuses what was learned before.
    pub(super) async fn model_thinking(
        &self,
        profile: &LlmProfile,
        endpoint: &NormalizedEndpoint,
        request: &LlmProbeRequest,
        cancellation: &CancellationToken,
    ) -> Option<crate::agent::model_thinking::ModelThinking> {
        if profile.preset == LlmPreset::Omlx && endpoint.loopback {
            let key = (endpoint.base_url.clone(), profile.model.clone());
            let first_look = self
                .templates_checked
                .lock()
                .map(|mut checked| checked.insert(key.clone()))
                .unwrap_or(false);
            if first_look
                && let Ok(Some(template)) =
                    self.transport.chat_template(request, cancellation).await
            {
                self.learn_template(&key.0, &key.1, &template);
            }
            if let Some(entry) = self.learned_thinking.get(&key.0, &key.1) {
                return Some(entry.thinking);
            }
        }
        crate::agent::model_thinking::lookup(&profile.model).cloned()
    }

    /// Analyses `template` unless it is the one already learned for `model` on `endpoint`.
    pub(super) fn learn_template(&self, endpoint: &str, model: &str, template: &str) {
        let hash = crate::agent::model_thinking::learned::template_hash(template);
        if self
            .learned_thinking
            .get(endpoint, model)
            .is_some_and(|entry| entry.template_sha256 == hash)
        {
            return;
        }
        if let Some(thinking) = crate::agent::model_thinking::template::analyse(template) {
            self.learned_thinking
                .put(endpoint, model, template, thinking);
        }
    }

    /// The thinking attempt an endpoint accepted for a model and effort in this session.
    pub(super) fn accepted_thinking(&self, key: &ThinkingKey) -> Option<ThinkingAttempt> {
        self.accepted_thinking
            .lock()
            .ok()
            .and_then(|accepted| accepted.get(key).copied())
    }

    pub(super) fn remember_thinking(&self, key: ThinkingKey, attempt: ThinkingAttempt) {
        if let Ok(mut accepted) = self.accepted_thinking.lock() {
            accepted.insert(key, attempt);
        }
    }

    /// Stores the thinking-off variant a server accepted so the next generation starts with it.
    /// Best effort: a failed save only costs a retry next time.
    pub(super) fn remember_reasoning_switch(&self, id: Uuid, switch: ReasoningSwitch) {
        let Ok(mut document) = self.lock() else {
            return;
        };
        let Some(stored) = document
            .profiles
            .iter_mut()
            .find(|profile| profile.id == id)
        else {
            return;
        };
        if stored.reasoning_switch == Some(switch) {
            return;
        }
        stored.reasoning_switch = Some(switch);
        let _ = self.persist(&document);
    }
}
