//! The model and tools of the sub-agents (task 0395): the chat role's model with a conversation of
//! its own, and a read-only registry (files, skills, `web_fetch` when allowed). Stopped together
//! with the turn that started them.

use std::sync::Arc;

use async_trait::async_trait;
use sendril_agent::{
    FilesPack, Message, ModelProfile, ModelReply, PackPolicy, SkillsPack, SubAgents, ToolCalling,
    ToolPack, ToolRegistry, ToolSpec, TurnOptions, WebPack, redact_secrets,
};
use sendril_llm::{LlmChatGeneration, ReplyFormat, ThinkingRequest};
use tokio_util::sync::CancellationToken;

use super::{READ_FILE_DESCRIPTION, generation_parts};
use crate::agent::chat_generator::ChatGenerator;
use crate::agent::llm_profiles::LlmRole;

const SYSTEM: &str = "You are a sub-agent. You were given one self-contained job by another \
     assistant that cannot see your work: do it with your tools, then reply with only the \
     result, complete and to the point, naming the files it comes from. You can only read.";

pub(crate) struct SessionSubAgents<'a, G> {
    pub(crate) generator: &'a G,
    pub(crate) calling: ToolCalling,
    pub(crate) profile: ModelProfile,
    pub(crate) allow_web: bool,
    /// The names the session presents its tools in (task 0423).
    pub(crate) dialect: sendril_agent::Dialect,
    pub(crate) cancellation: CancellationToken,
    pub(crate) stopped: Option<Arc<dyn Fn() -> bool + Send + Sync + 'a>>,
}

#[async_trait]
impl<G: ChatGenerator> SubAgents for SessionSubAgents<'_, G> {
    fn calling(&self) -> ToolCalling {
        self.calling
    }

    fn system(&self) -> String {
        SYSTEM.to_owned()
    }

    fn registry(&self) -> ToolRegistry<()> {
        let files = FilesPack::default().describing_read_file(READ_FILE_DESCRIPTION);
        let packs: [&dyn ToolPack<()>; 3] = [&files, &SkillsPack, &WebPack];
        let policy = PackPolicy {
            web: self.allow_web,
            ..PackPolicy::default()
        };
        let mut registry = ToolRegistry::from_packs(&packs, &policy).0;
        registry.set_dialect(self.dialect.clone());
        registry
    }

    fn turn_options(&self) -> TurnOptions {
        TurnOptions {
            profile: self.profile,
            filter_result: Some(sendril_agent::ResultFilter::new(redact_secrets)),
            ..TurnOptions::default()
        }
    }

    fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled() || self.stopped.as_ref().is_some_and(|stopped| stopped())
    }

    async fn generate(
        &self,
        system: &str,
        messages: &[Message],
        tools: &[ToolSpec],
    ) -> Result<ModelReply, String> {
        let (user_prompt, followups) = generation_parts(messages.to_vec(), self.calling);
        self.generator
            .generate_reply_for_role(
                LlmRole::Chat,
                LlmChatGeneration {
                    followups,
                    tools: tools.to_vec(),
                    system_prompt: system.to_owned(),
                    user_prompt,
                    images: Vec::new(),
                    maximum_tokens: None,
                    context_window: None,
                    temperature: None,
                    reply: ReplyFormat::Text,
                    thinking: ThinkingRequest::Background,
                },
                &self.cancellation,
                &mut |_| {},
            )
            .await
            .map(|(reply, _)| reply)
            .map_err(|error| {
                tracing::warn!(error = %error, "a sub-agent's model call failed");
                error.to_string()
            })
    }
}
