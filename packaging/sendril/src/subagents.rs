//! Sub-agents for `--sub-agents`: the `task` tool's nested turns ask the same endpoint, with a
//! conversation of their own and read-only file tools.

use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use sendril_agent::{
    FilesPack, Message, ModelReply, PackPolicy, Policy, ResultFilter, SubAgents, TokenUsage,
    ToolCalling, ToolPack, ToolRegistry, ToolSpec, TurnOptions, redact_secrets,
};
use sendril_llm::LlmProbeTransport;

use crate::model::{Endpoint, generation, read_reply};
use crate::stop::Stop;

/// What a sub-agent is told, ahead of its tools.
const SYSTEM: &str = "You are a research sub-agent working in a folder. You can only read. Do the \
     job you are given, then reply with what you found, briefly and with the paths that matter. \
     Nobody can answer questions.";

/// The model calls of a run's sub-agents, which the parent turn does not count.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Spent {
    /// Model calls.
    pub calls: u64,
    /// Their tokens.
    pub usage: TokenUsage,
}

/// Nested turns against one endpoint.
pub struct Sidekicks<T: LlmProbeTransport> {
    transport: Arc<T>,
    endpoint: Endpoint,
    calling: ToolCalling,
    stop: Stop,
    spent: Mutex<Spent>,
    policy: Option<Policy>,
}

impl<T: LlmProbeTransport> Sidekicks<T> {
    /// Sub-agents that ask `request`'s endpoint through `transport`.
    pub fn new(transport: Arc<T>, endpoint: Endpoint, calling: ToolCalling, stop: Stop) -> Self {
        Self {
            transport,
            endpoint,
            calling,
            stop,
            spent: Mutex::default(),
            policy: None,
        }
    }

    /// Holds the sub-agents to the run's `deny` rules too.
    #[must_use]
    pub fn with_policy(mut self, policy: Policy) -> Self {
        self.policy = Some(policy);
        self
    }

    /// What the sub-agents have used so far.
    pub fn spent(&self) -> Spent {
        *self.spent.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_trait]
impl<T: LlmProbeTransport> SubAgents for Sidekicks<T> {
    fn calling(&self) -> ToolCalling {
        self.calling
    }

    fn system(&self) -> String {
        SYSTEM.to_owned()
    }

    fn registry(&self) -> ToolRegistry<()> {
        let files = FilesPack::default();
        let packs: [&dyn ToolPack<()>; 1] = [&files];
        let (mut registry, _) = ToolRegistry::from_packs(&packs, &PackPolicy::default());
        registry.set_hidden("summarize_file", true);
        registry
    }

    fn turn_options(&self) -> TurnOptions {
        TurnOptions {
            context_window: Some(self.endpoint.window()),
            filter_result: Some(ResultFilter::new(redact_secrets)),
            policy: self.policy.clone(),
            ..TurnOptions::default()
        }
    }

    fn is_cancelled(&self) -> bool {
        self.stop.is_stopped()
    }

    async fn generate(
        &self,
        system: &str,
        messages: &[Message],
        tools: &[ToolSpec],
    ) -> Result<ModelReply, String> {
        let generation = generation(system, messages.to_vec(), tools, self.calling);
        let outcome = self
            .transport
            .generate_chat_streamed(
                &self.endpoint.request(),
                &generation,
                &self.stop.token(),
                &mut |_| {},
            )
            .await
            .map_err(|error| error.to_string())?;
        let (reply, usage) = read_reply(outcome).map_err(|error| error.to_string())?;
        let mut spent = self.spent.lock().unwrap_or_else(PoisonError::into_inner);
        spent.calls += 1;
        spent.usage = spent.usage.plus(usage.unwrap_or_default());
        drop(spent);
        Ok(reply)
    }
}
