//! At most so many model calls at once per machine: two servers on one machine, such as Ollama
//! and oMLX, share its memory. A team's calls all go through [`Limited`].

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use sendril_llm::{
    ChatOutcome, LlmChatGeneration, LlmError, LlmModelCapabilities, LlmModelLimits,
    LlmProbeRequest, LlmProbeResponse, LlmProbeTransport, StreamPiece,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_util::sync::CancellationToken;

use crate::steer::{Busy, Live};

/// The host and port of `url`, in lower case, with every spelling of this computer as `local`.
fn server(url: &str) -> (String, String) {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let port = authority
        .rsplit_once(':')
        .filter(|(_, port)| !port.ends_with(']'))
        .map_or("", |(_, port)| port)
        .to_owned();
    (machine(url), port)
}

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

/// What an `[[endpoints]]` entry says about its machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    /// Its base URL.
    pub url: String,
    /// The machine it is on, when the address does not say.
    pub machine: Option<String>,
    /// The calls that machine has room for.
    pub calls: Option<usize>,
}

/// The calls each machine has room for.
#[derive(Debug)]
pub struct Machines {
    each: usize,
    /// Servers whose machine the config names, as host and port: tunnels to several machines
    /// all look like this computer.
    named: HashMap<(String, String), String>,
    /// Machines with a number of their own, in place of `each`.
    rooms: HashMap<String, usize>,
    seats: Mutex<HashMap<String, Arc<Semaphore>>>,
}

impl Machines {
    /// Room for `each` calls at once on every machine.
    pub fn new(each: usize) -> Self {
        Self {
            each: each.max(1),
            named: HashMap::new(),
            rooms: HashMap::new(),
            seats: Mutex::default(),
        }
    }

    /// Takes what the config says of single servers: the machine one is on, and the calls that
    /// machine has room for. Where two servers of a machine differ, the smaller number holds.
    #[must_use]
    pub fn with(mut self, servers: &[Server]) -> Self {
        for listed in servers {
            if let Some(name) = &listed.machine {
                self.named
                    .insert(server(&listed.url), name.to_ascii_lowercase());
            }
        }
        for listed in servers {
            if let Some(calls) = listed.calls {
                let room = self.rooms.entry(self.on(&listed.url)).or_insert(calls);
                *room = (*room).min(calls).max(1);
            }
        }
        self
    }

    /// The machine `url` counts on: the one named for its server, else the one of its host.
    pub fn on(&self, url: &str) -> String {
        self.named
            .get(&server(url))
            .cloned()
            .unwrap_or_else(|| machine(url))
    }

    fn of(&self, url: &str) -> Arc<Semaphore> {
        let mut seats = self.seats.lock().unwrap_or_else(PoisonError::into_inner);
        let machine = self.on(url);
        let room = self.rooms.get(&machine).copied().unwrap_or(self.each);
        Arc::clone(
            seats
                .entry(machine)
                .or_insert_with(|| Arc::new(Semaphore::new(room))),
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
    live: Option<Arc<Live>>,
}

/// What one call holds while it runs.
struct Held {
    _permit: Option<OwnedSemaphorePermit>,
    _busy: Option<Busy>,
}

impl Held {
    /// Counts what has arrived of this call's reply.
    fn count(&self, piece: StreamPiece<'_>) {
        let (StreamPiece::Text(fragment)
        | StreamPiece::Reasoning(fragment)
        | StreamPiece::ToolInput(fragment)) = piece;
        if let Some(busy) = &self._busy {
            busy.arrived(fragment.chars().count());
        }
    }
}

impl Held {
    /// Notes the tokens of a finished call.
    fn spent(&self, outcome: &Result<ChatOutcome, LlmError>) {
        if let Some(busy) = &self._busy
            && let Ok(ChatOutcome::Generated {
                usage: Some(usage), ..
            }) = outcome
        {
            busy.used(usage.input, usage.cached, usage.output);
        }
    }
}

impl<T> Limited<T> {
    /// `inner`, held to `machines` when there are limits.
    pub fn new(inner: T, machines: Option<Arc<Machines>>) -> Self {
        Self {
            inner,
            machines,
            live: None,
        }
    }

    /// The same, reporting its open calls to `live`.
    #[must_use]
    pub fn watched(mut self, live: Arc<Live>) -> Self {
        self.live = Some(live);
        self
    }

    /// Waits for room; a cancelled wait is a cancelled call.
    async fn enter(
        &self,
        request: &LlmProbeRequest,
        cancellation: &CancellationToken,
    ) -> Result<Held, LlmError> {
        let busy = self.live.as_ref().map(|live| live.calls(&request.model));
        let held = |permit, busy: Option<Busy>| {
            if let Some(busy) = &busy {
                busy.sent();
            }
            Held {
                _permit: permit,
                _busy: busy,
            }
        };
        let Some(machines) = &self.machines else {
            return Ok(held(None, busy));
        };
        tokio::select! {
            permit = machines.enter(&request.url) => Ok(held(permit, busy)),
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
        let room = self.enter(request, cancellation).await?;
        let outcome = self
            .inner
            .generate_chat_adaptive(request, generation, cancellation)
            .await;
        room.spent(&outcome);
        outcome
    }

    async fn generate_chat_streamed(
        &self,
        request: &LlmProbeRequest,
        generation: &LlmChatGeneration,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<ChatOutcome, LlmError> {
        let room = self.enter(request, cancellation).await?;
        let mut on_piece = |piece: StreamPiece<'_>| {
            room.count(piece);
            if let StreamPiece::Text(text) = piece {
                on_delta(text);
            }
        };
        let outcome = self
            .inner
            .generate_chat_pieces(request, generation, cancellation, &mut on_piece)
            .await;
        room.spent(&outcome);
        outcome
    }

    async fn generate_chat_pieces(
        &self,
        request: &LlmProbeRequest,
        generation: &LlmChatGeneration,
        cancellation: &CancellationToken,
        on_piece: &mut (dyn for<'a> FnMut(StreamPiece<'a>) + Send),
    ) -> Result<ChatOutcome, LlmError> {
        let room = self.enter(request, cancellation).await?;
        let mut counted = |piece: StreamPiece<'_>| {
            room.count(piece);
            on_piece(piece);
        };
        let outcome = self
            .inner
            .generate_chat_pieces(request, generation, cancellation, &mut counted)
            .await;
        room.spent(&outcome);
        outcome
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

    #[tokio::test]
    async fn servers_of_named_machines_wait_only_for_their_own() {
        let listed = |url: &str, machine: &str, calls| Server {
            url: url.to_owned(),
            machine: Some(machine.to_owned()),
            calls,
        };
        let machines = Machines::new(1).with(&[
            listed("http://localhost:30001/v1", "spark-0", None),
            listed("http://localhost:30002", "spark-1", Some(2)),
        ]);
        let second = machines.enter("http://localhost:30002/v1").await;
        assert!(
            machines.is_free("http://localhost:30002/v1"),
            "room for two"
        );
        drop(second);
        let first = machines
            .enter("http://127.0.0.1:30001/v1/chat/completions")
            .await;
        assert!(!machines.is_free("http://localhost:30001/v1"));
        assert!(machines.is_free("http://localhost:30002/v1/chat/completions"));
        assert!(machines.is_free("http://localhost:11434/api/chat"));
        assert_eq!(machines.on("http://localhost:11434/api/chat"), "local");
        drop(first);
    }
}
