//! At most so many model calls at once per machine: two servers on one machine, such as Ollama
//! and oMLX, share its memory. A team's calls all go through [`Limited`].

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use sendril_llm::{
    ChatOutcome, LlmChatGeneration, LlmError, LlmModelCapabilities, LlmModelLimits,
    LlmProbeRequest, LlmProbeResponse, LlmProbeTransport,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_util::sync::CancellationToken;

/// The machine `url` is on: its host, every spelling of this one being `local`.
pub fn machine(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    let host = match host.strip_prefix('[') {
        Some(bracketed) => bracketed.split(']').next().unwrap_or_default(),
        None => host.split(':').next().unwrap_or_default(),
    }
    .to_ascii_lowercase();
    if matches!(host.as_str(), "localhost" | "::1" | "0.0.0.0") || host.starts_with("127.") {
        "local".to_owned()
    } else {
        host
    }
}

/// The calls each machine has room for.
#[derive(Debug)]
pub struct Machines {
    each: usize,
    seats: Mutex<HashMap<String, Arc<Semaphore>>>,
}

impl Machines {
    /// Room for `each` calls at once on every machine.
    pub fn new(each: usize) -> Self {
        Self {
            each: each.max(1),
            seats: Mutex::default(),
        }
    }

    fn of(&self, url: &str) -> Arc<Semaphore> {
        let mut seats = self.seats.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(
            seats
                .entry(machine(url))
                .or_insert_with(|| Arc::new(Semaphore::new(self.each))),
        )
    }

    /// Whether a call of `url` would not wait.
    pub fn is_free(&self, url: &str) -> bool {
        self.of(url).available_permits() > 0
    }

    /// Room for one call of `url`, until the permit is dropped.
    async fn enter(&self, url: &str) -> Option<OwnedSemaphorePermit> {
        // The semaphore is never closed.
        self.of(url).acquire_owned().await.ok()
    }
}

/// A transport whose generation calls wait for room on the machine they go to.
pub struct Limited<T> {
    inner: T,
    machines: Option<Arc<Machines>>,
}

impl<T> Limited<T> {
    /// `inner`, held to `machines` when there are limits.
    pub fn new(inner: T, machines: Option<Arc<Machines>>) -> Self {
        Self { inner, machines }
    }

    /// Waits for room; a cancelled wait is a cancelled call.
    async fn enter(
        &self,
        request: &LlmProbeRequest,
        cancellation: &CancellationToken,
    ) -> Result<Option<OwnedSemaphorePermit>, LlmError> {
        let Some(machines) = &self.machines else {
            return Ok(None);
        };
        tokio::select! {
            permit = machines.enter(&request.url) => Ok(permit),
            () = cancellation.cancelled() => Err(LlmError::Cancelled),
        }
    }
}

#[async_trait]
impl<T: LlmProbeTransport> LlmProbeTransport for Limited<T> {
    async fn chat_template(
        &self,
        request: &LlmProbeRequest,
        cancellation: &CancellationToken,
    ) -> Result<Option<String>, LlmError> {
        self.inner.chat_template(request, cancellation).await
    }

    async fn discover_model_limits(
        &self,
        request: &LlmProbeRequest,
        cancellation: &CancellationToken,
    ) -> Result<LlmModelLimits, LlmError> {
        self.inner
            .discover_model_limits(request, cancellation)
            .await
    }

    async fn probe_local(
        &self,
        url: &str,
        timeout: Duration,
        cancellation: &CancellationToken,
    ) -> Option<Vec<u8>> {
        self.inner.probe_local(url, timeout, cancellation).await
    }

    async fn model_capabilities(
        &self,
        request: &LlmProbeRequest,
        cancellation: &CancellationToken,
    ) -> Result<LlmModelCapabilities, LlmError> {
        self.inner.model_capabilities(request, cancellation).await
    }

    async fn discover_models(
        &self,
        request: &LlmProbeRequest,
        cancellation: &CancellationToken,
    ) -> Result<Option<Vec<String>>, LlmError> {
        self.inner.discover_models(request, cancellation).await
    }

    async fn stream_chat(
        &self,
        request: &LlmProbeRequest,
        cancellation: &CancellationToken,
    ) -> Result<LlmProbeResponse, LlmError> {
        let _room = self.enter(request, cancellation).await?;
        self.inner.stream_chat(request, cancellation).await
    }

    async fn generate_chat(
        &self,
        request: &LlmProbeRequest,
        generation: &LlmChatGeneration,
        cancellation: &CancellationToken,
    ) -> Result<String, LlmError> {
        let _room = self.enter(request, cancellation).await?;
        self.inner
            .generate_chat(request, generation, cancellation)
            .await
    }

    async fn generate_chat_adaptive(
        &self,
        request: &LlmProbeRequest,
        generation: &LlmChatGeneration,
        cancellation: &CancellationToken,
    ) -> Result<ChatOutcome, LlmError> {
        let _room = self.enter(request, cancellation).await?;
        self.inner
            .generate_chat_adaptive(request, generation, cancellation)
            .await
    }

    async fn generate_chat_streamed(
        &self,
        request: &LlmProbeRequest,
        generation: &LlmChatGeneration,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<ChatOutcome, LlmError> {
        let _room = self.enter(request, cancellation).await?;
        self.inner
            .generate_chat_streamed(request, generation, cancellation, on_delta)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_spelling_of_this_machine_is_one() {
        for url in [
            "http://localhost:11434/v1",
            "http://127.0.0.1:8001/v1",
            "http://[::1]:8000/v1",
        ] {
            assert_eq!(machine(url), "local", "{url}");
        }
        assert_eq!(machine("http://me@Spark1:8000/v1"), "spark1");
    }

    #[tokio::test]
    async fn a_second_call_of_a_machine_waits_and_another_machine_does_not() {
        let machines = Machines::new(1);
        let first = machines.enter("http://a:1/v1").await;
        assert!(!machines.is_free("http://a:2/v1"));
        assert!(machines.is_free("http://b:1/v1"));
        let waiting =
            tokio::time::timeout(Duration::from_millis(20), machines.enter("http://a:2/v1"));
        assert!(waiting.await.is_err());
        drop(first);
        assert!(machines.is_free("http://a:1/v1"));
    }
}
