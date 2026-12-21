//! Retries for model calls (task 0464): a rate limit, a gateway that is down for a moment or a
//! connection that dropped should not end an agent turn that has been running for minutes.
//!
//! The policy is the same request asked again, so consent and host policy are untouched. Every
//! wait gives way to cancellation at once. A host that wants to tell the person (or clear text a
//! broken stream already showed) observes the retries with [`observe_retries`]; probes turn them
//! off with [`without_retries`].

use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::time::Instant;

use reqwest::header::HeaderMap;
use sendril_agent::RetryNotice;
use tokio_util::sync::CancellationToken;

use crate::error::LlmError;

/// How often and how long a failed generation request is asked again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Requests in all, the first included; 1 asks once.
    pub max_attempts: u32,
    /// The wait before the first retry; each next one doubles it.
    pub base_delay: Duration,
    /// The longest single wait. A server that asks for more is not waited for.
    pub max_delay: Duration,
    /// The most time the waits may take together.
    pub total_budget: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 4,
            base_delay: Duration::from_secs(1),
            max_delay: Duration::from_secs(30),
            total_budget: Duration::from_secs(120),
        }
    }
}

impl RetryPolicy {
    /// A policy that never retries.
    pub const fn none() -> Self {
        Self {
            max_attempts: 1,
            base_delay: Duration::ZERO,
            max_delay: Duration::ZERO,
            total_budget: Duration::ZERO,
        }
    }

    /// The wait before retry number `retry` (1 for the first), or `None` when the server asked
    /// for longer than [`max_delay`](Self::max_delay). A server's `retry_after` is followed
    /// exactly; without one the wait is exponential with full jitter.
    pub fn delay_for(&self, retry: u32, retry_after: Option<Duration>) -> Option<Duration> {
        self.delay_with(retry, retry_after, jitter())
    }

    /// [`delay_for`](Self::delay_for) with the jitter (0 to 1) given, for tests.
    pub fn delay_with(
        &self,
        retry: u32,
        retry_after: Option<Duration>,
        jitter: f64,
    ) -> Option<Duration> {
        if let Some(wanted) = retry_after {
            return (wanted <= self.max_delay).then_some(wanted);
        }
        let doubled = self
            .base_delay
            .saturating_mul(2u32.saturating_pow(retry.saturating_sub(1)));
        Some(doubled.min(self.max_delay).mul_f64(jitter.clamp(0.0, 1.0)))
    }
}

/// A fraction between 0 and 1 that differs from call to call; retries need spreading, not
/// cryptographic randomness.
fn jitter() -> f64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.subsec_nanos());
    // A cheap scramble of the clock's last digits.
    let mixed = nanos.wrapping_mul(2_654_435_761);
    f64::from(mixed) / f64::from(u32::MAX)
}

/// Whether a response with this status is worth asking again: the request may be fine and the
/// server busy or briefly broken. Never a refusal of the request itself (400, 401, 403, 404, 422).
pub fn is_retryable_status(status: u16) -> bool {
    matches!(status, 408 | 409 | 429 | 500 | 502 | 503 | 504 | 529)
}

/// How long the server asks to wait: `Retry-After` (seconds or an HTTP date), or the time until
/// the rate limit resets (`x-ratelimit-reset-requests`, `x-ratelimit-reset-tokens`).
pub fn parse_retry_after(headers: &HeaderMap) -> Option<Duration> {
    let text = |name: &str| headers.get(name)?.to_str().ok().map(str::trim);
    if let Some(value) = text("retry-after") {
        if let Ok(seconds) = value.parse::<f64>() {
            return duration_from_seconds(seconds);
        }
        if let Ok(date) = chrono::DateTime::parse_from_rfc2822(value) {
            let wait = date.signed_duration_since(chrono::Utc::now());
            return Some(wait.to_std().unwrap_or(Duration::ZERO));
        }
    }
    ["x-ratelimit-reset-requests", "x-ratelimit-reset-tokens"]
        .into_iter()
        .filter_map(|name| text(name).and_then(parse_reset))
        .max()
}

fn duration_from_seconds(seconds: f64) -> Option<Duration> {
    (seconds.is_finite() && seconds >= 0.0).then(|| Duration::from_secs_f64(seconds))
}

/// A reset time as providers write it: plain seconds (`2`, `0.5`) or units (`250ms`, `1s`,
/// `6m0s`).
fn parse_reset(value: &str) -> Option<Duration> {
    if let Ok(seconds) = value.parse::<f64>() {
        return duration_from_seconds(seconds);
    }
    let mut total = 0.0;
    let mut number = String::new();
    let mut characters = value.chars().peekable();
    while let Some(character) = characters.next() {
        if character.is_ascii_digit() || character == '.' {
            number.push(character);
            continue;
        }
        let amount: f64 = number.parse().ok()?;
        number.clear();
        total += match character {
            'h' => amount * 3600.0,
            'm' if characters.peek() == Some(&'s') => {
                characters.next();
                amount / 1000.0
            }
            'm' => amount * 60.0,
            's' => amount,
            _ => return None,
        };
    }
    if !number.is_empty() {
        return None;
    }
    duration_from_seconds(total)
}

/// How a failed attempt may go on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Failure {
    /// What the caller gets when no retry follows.
    pub(crate) error: LlmError,
    /// Why, for the person.
    pub(crate) reason: String,
    /// What kind of failure it was.
    pub(crate) kind: FailureKind,
}

/// The failures worth asking again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FailureKind {
    /// Not worth it: the request itself was refused, or the reply is final.
    Final,
    /// A busy or broken server; it may say how long to wait.
    Server(Option<Duration>),
    /// Nothing connected before the first byte.
    Connect,
    /// The stream broke after it started.
    Stream,
}

impl From<LlmError> for Failure {
    fn from(error: LlmError) -> Self {
        Self::fatal(error)
    }
}

impl Failure {
    /// A failure that ends the call.
    pub(crate) fn fatal(error: LlmError) -> Self {
        Self {
            error,
            reason: error.to_string(),
            kind: FailureKind::Final,
        }
    }

    /// A response whose status was not a success.
    pub(crate) fn status(error: LlmError, status: u16, headers: &HeaderMap) -> Self {
        let kind = if is_retryable_status(status) {
            FailureKind::Server(parse_retry_after(headers))
        } else {
            FailureKind::Final
        };
        Self {
            error,
            reason: format!("the endpoint answered {status}"),
            kind,
        }
    }

    /// A busy or briefly broken server that said so inside a stream that started with status 200.
    pub(crate) fn server(error: LlmError, reason: &str) -> Self {
        Self {
            error,
            reason: reason.to_owned(),
            kind: FailureKind::Server(None),
        }
    }

    /// A request that did not connect.
    pub(crate) fn connect(error: LlmError) -> Self {
        Self {
            error,
            reason: "the connection failed".to_owned(),
            kind: FailureKind::Connect,
        }
    }

    /// A stream that broke or stalled after it began.
    pub(crate) fn stream(error: LlmError) -> Self {
        Self {
            error,
            reason: "the reply stream broke".to_owned(),
            kind: FailureKind::Stream,
        }
    }
}

/// What a host does when a call is asked again.
pub type RetryObserver = Arc<dyn Fn(RetryNotice) + Send + Sync>;

/// The policy and observer a call runs under.
#[derive(Clone)]
struct RetryContext {
    policy: RetryPolicy,
    observer: Option<RetryObserver>,
}

tokio::task_local! {
    static CONTEXT: RetryContext;
}

fn context() -> RetryContext {
    CONTEXT.try_with(Clone::clone).unwrap_or(RetryContext {
        policy: RetryPolicy::default(),
        observer: None,
    })
}

/// Runs `call` with its retries reported to `observer`.
pub async fn observe_retries<T>(observer: RetryObserver, call: impl Future<Output = T>) -> T {
    let policy = context().policy;
    CONTEXT
        .scope(
            RetryContext {
                policy,
                observer: Some(observer),
            },
            call,
        )
        .await
}

/// Tells the observer of the running call (if any) that it is asked again. The transport does this
/// itself; a generator that retries in its own way, or a test, can too.
pub fn notify_retry(notice: RetryNotice) {
    if let Some(observer) = context().observer {
        observer(notice);
    }
}

/// Runs `call` under `policy`, whatever observer it has.
pub async fn with_retry_policy<T>(policy: RetryPolicy, call: impl Future<Output = T>) -> T {
    let observer = context().observer;
    CONTEXT.scope(RetryContext { policy, observer }, call).await
}

/// Runs `call` asking once: for probes, which report a failure rather than wait it out.
pub async fn without_retries<T>(call: impl Future<Output = T>) -> T {
    with_retry_policy(RetryPolicy::none(), call).await
}

/// The retries of one call: decides after each failure whether to ask again, and waits.
pub(crate) struct Retries {
    context: RetryContext,
    attempt: u32,
    started: Instant,
    stream_restarts: u32,
}

impl Retries {
    pub(crate) fn new() -> Self {
        Self {
            context: context(),
            attempt: 1,
            started: Instant::now(),
            stream_restarts: 0,
        }
    }

    /// After a failed attempt: `Ok` once the wait is over and the call should be asked again, or
    /// the error to give up with. `shown` says the failed attempt had already shown text.
    pub(crate) async fn after(
        &mut self,
        failure: Failure,
        shown: bool,
        cancellation: &CancellationToken,
    ) -> Result<(), LlmError> {
        let policy = self.context.policy;
        if cancellation.is_cancelled() {
            return Err(LlmError::Cancelled);
        }
        let retry_after = match failure.kind {
            FailureKind::Final => return Err(failure.error),
            FailureKind::Server(retry_after) => retry_after,
            FailureKind::Connect => None,
            // A stream that broke after text was shown is asked again once; one that broke before
            // any text is an ordinary failure.
            FailureKind::Stream if shown && self.stream_restarts >= 1 => return Err(failure.error),
            FailureKind::Stream => None,
        };
        if self.attempt >= policy.max_attempts {
            return Err(failure.error);
        }
        let Some(wait) = policy.delay_for(self.attempt, retry_after) else {
            return Err(failure.error);
        };
        if self.started.elapsed() + wait > policy.total_budget {
            return Err(failure.error);
        }
        if failure.kind == FailureKind::Stream {
            self.stream_restarts += 1;
        }
        self.attempt += 1;
        if let Some(observer) = &self.context.observer {
            observer(RetryNotice {
                attempt: self.attempt,
                reason: failure.reason,
                wait,
                restart: shown,
            });
        }
        tokio::select! {
            () = cancellation.cancelled() => Err(LlmError::Cancelled),
            () = tokio::time::sleep(wait) => Ok(()),
        }
    }
}

#[cfg(test)]
mod server_tests;
#[cfg(test)]
mod tests;
