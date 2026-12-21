//! The model side of a run: a [`TurnHost`] that holds the conversation and asks one endpoint
//! through `sendril-llm`, reading the reply as the harness wants it.

use std::sync::Arc;

use async_trait::async_trait;
use sendril_agent::{
    FinishReason, Message, ModelReply, Reasoning, ReplySink, RetryNotice, TokenUsage,
    ToolCallRecord, ToolCalling, ToolSpec, TurnHost, render_text,
};
use sendril_llm::{
    ChatOutcome, LlmChatGeneration, LlmError, LlmProbeRequest, LlmProbeTransport, ReplyFormat,
    ThinkingRequest, observe_retries, strip_reasoning,
};
use thiserror::Error;
use tokio_util::sync::CancellationToken;

/// Why a model call failed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ModelError {
    /// The transport failed after its retries.
    #[error("{}", describe(.0))]
    Llm(LlmError),
    /// The server refused the request as built.
    #[error("the server rejected the request")]
    Rejected,
    /// The reply held neither words, calls nor reasoning.
    #[error("the model returned nothing")]
    Empty,
}

/// What an [`LlmError`] means for the person.
fn describe(error: &LlmError) -> String {
    match error {
        LlmError::Authentication => {
            "the endpoint refused the credentials (is --api-key-env set?)".to_owned()
        }
        LlmError::ModelUnavailable => "the endpoint does not serve that model".to_owned(),
        LlmError::Transport => {
            "the endpoint could not be reached (is the server running, and is --base-url right?)"
                .to_owned()
        }
        other => other.to_string(),
    }
}

/// Where a model's retries and answers are reported while a call runs.
pub trait Notices: Send + Sync {
    /// The call failed and is asked again.
    fn retrying(&self, notice: &RetryNotice);
}

/// The model and the conversation of one run.
pub struct EndpointHost<T: LlmProbeTransport> {
    transport: T,
    request: LlmProbeRequest,
    system_prompt: String,
    tools: Vec<ToolSpec>,
    calling: ToolCalling,
    conversation: Vec<Message>,
    cancellation: CancellationToken,
    notices: Arc<dyn Notices>,
    usage: Option<TokenUsage>,
}

impl<T: LlmProbeTransport> EndpointHost<T> {
    /// A host that asks `request`'s endpoint through `transport`, starting from the person's
    /// `task`.
    pub fn new(
        transport: T,
        request: LlmProbeRequest,
        setup: Setup,
        task: &str,
        cancellation: CancellationToken,
        notices: Arc<dyn Notices>,
    ) -> Self {
        Self {
            transport,
            request,
            system_prompt: setup.system_prompt,
            tools: setup.tools,
            calling: setup.calling,
            conversation: vec![Message::User(task.to_owned())],
            cancellation,
            notices,
            usage: None,
        }
    }

    /// The conversation as the endpoint is sent it: native endpoints get structured messages and
    /// the tool specs; for the text protocol the exchange after the task is folded into the task's
    /// text, since a plain chat endpoint knows no tool messages.
    fn generation(&self) -> LlmChatGeneration {
        let native = self.calling == ToolCalling::Native;
        let (first, rest) = match self.conversation.split_first() {
            Some((Message::User(task), rest)) => (task.clone(), rest.to_vec()),
            _ => (String::new(), self.conversation.clone()),
        };
        let (user_prompt, followups) = if native || rest.is_empty() {
            (first, rest)
        } else {
            let separator = if first.is_empty() { "" } else { "\n\n" };
            (
                format!("{first}{separator}{}", render_text(&rest)),
                Vec::new(),
            )
        };
        LlmChatGeneration {
            tools: if native {
                self.tools.clone()
            } else {
                Vec::new()
            },
            system_prompt: self.system_prompt.clone(),
            user_prompt,
            followups,
            images: Vec::new(),
            maximum_tokens: None,
            context_window: None,
            temperature: None,
            reply: ReplyFormat::Text,
            thinking: ThinkingRequest::Background,
        }
    }
}

/// What the host is told once, before the run.
pub struct Setup {
    /// The system prompt, tools and skills included.
    pub system_prompt: String,
    /// The tool specs a native endpoint is sent.
    pub tools: Vec<ToolSpec>,
    /// How the endpoint calls tools.
    pub calling: ToolCalling,
}

/// A reply as the loop should read it: a model that cannot stop reasoning (oMLX Muse-Glimmer
/// writes everything into `reasoning_content`) has its reasoning read as the reply, so the text
/// protocol still finds its calls. Returns `None` when there is nothing at all.
fn reading(
    text: &str,
    calls: &[sendril_agent::NativeCall],
    reasoning: Option<&Reasoning>,
) -> Option<String> {
    let answer = strip_reasoning(text);
    if !answer.is_empty() || !calls.is_empty() {
        return Some(answer);
    }
    reasoning
        .map(|reasoning| reasoning.text.trim())
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

#[async_trait]
impl<T: LlmProbeTransport> TurnHost for EndpointHost<T> {
    type Error = ModelError;

    fn calling(&self) -> ToolCalling {
        self.calling
    }

    async fn generate(&mut self, sink: &mut dyn ReplySink) -> Result<ModelReply, ModelError> {
        let generation = self.generation();
        let notices = Arc::clone(&self.notices);
        let observer: sendril_llm::RetryObserver =
            Arc::new(move |notice: RetryNotice| notices.retrying(&notice));
        let mut on_delta = |fragment: &str| sink.delta(fragment);
        let outcome = observe_retries(
            observer,
            self.transport.generate_chat_streamed(
                &self.request,
                &generation,
                &self.cancellation,
                &mut on_delta,
            ),
        )
        .await
        .map_err(ModelError::Llm)?;
        let ChatOutcome::Generated {
            text,
            calls,
            reasoning,
            finish,
            usage,
            ..
        } = outcome
        else {
            return Err(ModelError::Rejected);
        };
        self.usage = usage;
        let answer = reading(&text, &calls, reasoning.as_ref()).ok_or(ModelError::Empty)?;
        if answer.is_empty() && calls.is_empty() && finish == FinishReason::Length {
            return Err(ModelError::Llm(LlmError::ReplyCutOff));
        }
        // What was only reasoning was not streamed: report it as the words it now is.
        if text.trim().is_empty() && calls.is_empty() {
            sink.delta(&answer);
        }
        Ok(ModelReply {
            text: answer,
            calls,
            reasoning,
            finish,
        })
    }

    fn push_assistant(
        &mut self,
        text: &str,
        calls: &[ToolCallRecord],
        reasoning: Option<Reasoning>,
    ) {
        self.conversation.push(Message::Assistant {
            text: text.to_owned(),
            calls: calls.to_vec(),
            reasoning,
        });
    }

    fn push_result(&mut self, call: &ToolCallRecord, text: &str) {
        self.conversation.push(Message::result(call, text));
    }

    fn push_note(&mut self, text: &str) {
        self.conversation.push(Message::Note(text.to_owned()));
    }

    fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }

    fn take_usage(&mut self) -> Option<TokenUsage> {
        self.usage.take()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use sendril_agent::NativeCall;

    use super::*;
    use crate::testing::{Asked, Collect, Playback, Quiet, generated};

    fn host(
        calling: ToolCalling,
        outcomes: Vec<Result<ChatOutcome, LlmError>>,
    ) -> (EndpointHost<Playback>, Asked) {
        let asked: Asked = Arc::new(Mutex::new(Vec::new()));
        let request = crate::endpoint::request(
            &crate::config::Settings {
                base_url: "http://127.0.0.1:1".into(),
                model: "m".into(),
                api_key_env: None,
                native_tools: false,
                timeout: None,
            },
            None,
        )
        .expect("request");
        let host = EndpointHost::new(
            Playback::new(outcomes, Arc::clone(&asked)),
            request,
            Setup {
                system_prompt: "system".into(),
                tools: Vec::new(),
                calling,
            },
            "the task",
            CancellationToken::new(),
            Arc::new(Quiet),
        );
        (host, asked)
    }

    #[tokio::test]
    async fn a_reply_that_is_only_reasoning_is_read_as_the_reply() {
        let (mut host, _) = host(
            ToolCalling::Text,
            vec![Ok(generated(
                "",
                Vec::new(),
                Some("TOOL {\"name\":\"list_dir\"}"),
            ))],
        );
        let mut sink = Collect::default();
        let reply = host.generate(&mut sink).await.expect("reply");
        assert_eq!(reply.text, "TOOL {\"name\":\"list_dir\"}");
        assert_eq!(sink.0, reply.text, "it is shown as the words it is");
    }

    #[tokio::test]
    async fn native_calls_without_words_are_a_reply() {
        let call = NativeCall {
            id: "1".into(),
            name: "list_dir".into(),
            arguments: "{}".into(),
        };
        let (mut host, _) = host(
            ToolCalling::Native,
            vec![Ok(generated("", vec![call], Some("thinking")))],
        );
        let reply = host.generate(&mut Collect::default()).await.expect("reply");
        assert_eq!(reply.text, "");
        assert_eq!(reply.calls.len(), 1);
    }

    #[tokio::test]
    async fn nothing_at_all_is_an_error() {
        let (mut host, _) = host(ToolCalling::Text, vec![Ok(generated("", Vec::new(), None))]);
        assert_eq!(
            host.generate(&mut Collect::default()).await,
            Err(ModelError::Empty)
        );
    }

    #[tokio::test]
    async fn a_rejection_and_a_transport_failure_are_reported() {
        let (mut host, _) = host(
            ToolCalling::Text,
            vec![Ok(ChatOutcome::Rejected), Err(LlmError::Transport)],
        );
        assert_eq!(
            host.generate(&mut Collect::default()).await,
            Err(ModelError::Rejected)
        );
        let error = host.generate(&mut Collect::default()).await.unwrap_err();
        assert!(
            error.to_string().contains("could not be reached"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn the_text_protocol_folds_the_exchange_into_the_task_and_native_keeps_messages() {
        let call = ToolCallRecord {
            id: "c1".into(),
            name: "list_dir".into(),
            arguments: serde_json::json!({"path": "."}),
        };
        for (calling, folded) in [(ToolCalling::Text, true), (ToolCalling::Native, false)] {
            let (mut host, asked) = host(
                calling,
                vec![
                    Ok(generated("a", Vec::new(), None)),
                    Ok(generated("b", Vec::new(), None)),
                ],
            );
            host.generate(&mut Collect::default()).await.expect("first");
            host.push_assistant("looking", std::slice::from_ref(&call), None);
            host.push_result(&call, "a.txt");
            host.generate(&mut Collect::default())
                .await
                .expect("second");
            let asked = asked.lock().expect("asked");
            let second = &asked[1];
            assert_eq!(second.followups.is_empty(), folded, "{calling:?}");
            assert!(second.user_prompt.starts_with("the task"));
            assert_eq!(second.user_prompt.contains("a.txt"), folded);
        }
    }

    #[tokio::test]
    async fn the_token_counts_of_a_call_are_handed_over_once() {
        let outcome = ChatOutcome::Generated {
            text: "hi".into(),
            calls: Vec::new(),
            reasoning: None,
            finish: FinishReason::Stop,
            reasoning_seen: false,
            usage: Some(TokenUsage {
                input: 10,
                output: 2,
                cached: 0,
            }),
        };
        let (mut host, _) = host(ToolCalling::Text, vec![Ok(outcome)]);
        host.generate(&mut Collect::default()).await.expect("reply");
        assert_eq!(host.take_usage().map(|usage| usage.input), Some(10));
        assert!(host.take_usage().is_none());
    }
}
