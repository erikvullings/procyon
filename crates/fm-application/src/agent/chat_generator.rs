//! The model-call seam of the agent area: what the chat, the terminal assistant, the agent
//! session, sub-agents and the note drafters need from a role's model. [`LlmProfileService`]
//! implements it; tests supply a fake.

use async_trait::async_trait;
use sendril_agent::ModelReply;
use sendril_llm::LlmChatGeneration;
use tokio_util::sync::CancellationToken;

use crate::agent::llm_profiles::{LlmProfileError, LlmProfileService, LlmRole};

/// The generation capability the agents need from a role's model.
#[async_trait]
pub(crate) trait ChatGenerator: Send + Sync {
    /// Whether the role's model accepts images.
    async fn accepts_images(&self, role: LlmRole) -> Result<bool, LlmProfileError>;

    /// Whether the role's endpoint calls tools natively (task 0339); otherwise tools use the text
    /// protocol.
    async fn native_tool_calling(&self, _role: LlmRole) -> bool {
        false
    }

    /// Why this generator failed in a way the caller cannot see in an error: a replay that was
    /// sent a request nothing was recorded for. `None` for every real model.
    fn failure_detail(&self) -> Option<String> {
        None
    }

    /// The role's model context window in tokens, when known: how much conversation may be sent.
    async fn context_window(&self, _role: LlmRole) -> Option<u32> {
        None
    }

    /// The names the tools are presented in to this role's model (task 0423).
    async fn tool_dialect(&self, _role: LlmRole) -> sendril_agent::Dialect {
        sendril_agent::Dialect::canonical()
    }

    /// The name of the role's model, which tool statistics are kept by (task 0408); `None` when
    /// the host does not know it.
    async fn model_label(&self, _role: LlmRole) -> Option<String> {
        None
    }

    async fn generate_for_role(
        &self,
        role: LlmRole,
        generation: LlmChatGeneration,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<String, LlmProfileError>;

    /// Like [`generate_for_role`](Self::generate_for_role), with the token counts the endpoint
    /// reported for the call (task 0398). The default reports none.
    async fn generate_for_role_counted(
        &self,
        role: LlmRole,
        generation: LlmChatGeneration,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<(String, Option<sendril_agent::TokenUsage>), LlmProfileError> {
        self.generate_for_role(role, generation, cancellation, on_delta)
            .await
            .map(|text| (text, None))
    }

    /// Like [`generate_for_role_counted`](Self::generate_for_role_counted), with the reply as the
    /// model gave it: words, the calls of a native endpoint, reasoning and why it stopped (task
    /// 0463). The default is the shim for generators that only produce text, such as test
    /// fakes: when the request offered native tools, the `TOOL` lines of the text are its calls.
    async fn generate_reply_for_role(
        &self,
        role: LlmRole,
        generation: LlmChatGeneration,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<(ModelReply, Option<sendril_agent::TokenUsage>), LlmProfileError> {
        let native = !generation.tools.is_empty();
        let (text, usage) = self
            .generate_for_role_counted(role, generation, cancellation, on_delta)
            .await?;
        let reply = if native {
            let (text, calls) = sendril_agent::protocol::split_native_text(&text);
            ModelReply {
                text,
                calls,
                ..ModelReply::default()
            }
        } else {
            ModelReply::text_only(text)
        };
        Ok((reply, usage))
    }
}

#[async_trait]
impl ChatGenerator for LlmProfileService {
    async fn accepts_images(&self, role: LlmRole) -> Result<bool, LlmProfileError> {
        self.role_accepts_images(role)
    }

    async fn native_tool_calling(&self, role: LlmRole) -> bool {
        self.role_uses_native_tools(role).await
    }

    async fn context_window(&self, role: LlmRole) -> Option<u32> {
        self.role_context_window(role)
    }

    async fn tool_dialect(&self, role: LlmRole) -> sendril_agent::Dialect {
        self.role_tool_dialect(role)
    }

    async fn model_label(&self, role: LlmRole) -> Option<String> {
        self.resolve_role(role).ok().map(|resolved| resolved.model)
    }

    async fn generate_for_role(
        &self,
        role: LlmRole,
        generation: LlmChatGeneration,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<String, LlmProfileError> {
        self.generate_role_streamed(role, generation, cancellation, on_delta)
            .await
    }

    async fn generate_for_role_counted(
        &self,
        role: LlmRole,
        generation: LlmChatGeneration,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<(String, Option<sendril_agent::TokenUsage>), LlmProfileError> {
        self.generate_role_counted(role, generation, cancellation, on_delta)
            .await
    }

    async fn generate_reply_for_role(
        &self,
        role: LlmRole,
        generation: LlmChatGeneration,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<(ModelReply, Option<sendril_agent::TokenUsage>), LlmProfileError> {
        self.generate_role_reply(role, generation, cancellation, on_delta)
            .await
    }
}
