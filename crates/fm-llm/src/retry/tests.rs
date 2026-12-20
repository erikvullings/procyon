use reqwest::header::{HeaderMap, HeaderValue};

use super::*;

fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (name, value) in pairs {
        map.insert(*name, HeaderValue::from_str(value).unwrap());
    }
    map
}

#[test]
fn only_busy_or_broken_servers_are_retried() {
    for status in [408, 409, 429, 500, 502, 503, 504, 529] {
        assert!(is_retryable_status(status), "{status}");
    }
    for status in [200, 400, 401, 403, 404, 422, 501] {
        assert!(!is_retryable_status(status), "{status}");
    }
}

#[test]
fn retry_after_is_seconds_or_an_http_date() {
    assert_eq!(
        parse_retry_after(&headers(&[("retry-after", "2")])),
        Some(Duration::from_secs(2))
    );
    // A date in the past means: now.
    assert_eq!(
        parse_retry_after(&headers(&[(
            "retry-after",
            "Wed, 21 Oct 2015 07:28:00 GMT"
        )])),
        Some(Duration::ZERO)
    );
    let future = (chrono::Utc::now() + chrono::Duration::seconds(10)).to_rfc2822();
    let wait = parse_retry_after(&headers(&[("retry-after", &future)])).unwrap();
    assert!(wait > Duration::from_secs(7) && wait <= Duration::from_secs(10));
    assert_eq!(
        parse_retry_after(&headers(&[("retry-after", "soon")])),
        None
    );
    assert_eq!(parse_retry_after(&HeaderMap::new()), None);
}

#[test]
fn rate_limit_resets_take_seconds_or_units() {
    let reset = |value| parse_retry_after(&headers(&[("x-ratelimit-reset-requests", value)]));
    assert_eq!(reset("1.5"), Some(Duration::from_millis(1500)));
    assert_eq!(reset("250ms"), Some(Duration::from_millis(250)));
    assert_eq!(reset("6m0s"), Some(Duration::from_secs(360)));
    assert_eq!(reset("1h2m3s"), Some(Duration::from_secs(3723)));
    assert_eq!(reset("later"), None);
    // The later of the two limits decides.
    let both = headers(&[
        ("x-ratelimit-reset-requests", "1s"),
        ("x-ratelimit-reset-tokens", "4s"),
    ]);
    assert_eq!(parse_retry_after(&both), Some(Duration::from_secs(4)));
}

#[test]
fn waits_grow_with_full_jitter_and_stop_at_the_cap() {
    let policy = RetryPolicy::default();
    // No jitter: none of the wait; full jitter: all of it.
    assert_eq!(policy.delay_with(1, None, 0.0), Some(Duration::ZERO));
    assert_eq!(
        policy.delay_with(1, None, 1.0),
        Some(Duration::from_secs(1))
    );
    assert_eq!(
        policy.delay_with(3, None, 1.0),
        Some(Duration::from_secs(4))
    );
    assert_eq!(
        policy.delay_with(10, None, 1.0),
        Some(Duration::from_secs(30))
    );
    let random = policy.delay_for(2, None).unwrap();
    assert!(random <= Duration::from_secs(2));
}

#[test]
fn a_server_that_names_a_wait_is_followed_exactly_within_the_cap() {
    let policy = RetryPolicy::default();
    assert_eq!(
        policy.delay_with(1, Some(Duration::from_secs(2)), 0.0),
        Some(Duration::from_secs(2))
    );
    // Asked for more than the cap: not worth waiting for.
    assert_eq!(
        policy.delay_with(1, Some(Duration::from_secs(90)), 0.0),
        None
    );
}

#[tokio::test]
async fn a_cancelled_wait_ends_at_once() {
    let cancellation = CancellationToken::new();
    let failure = Failure {
        error: LlmError::Transport,
        reason: "busy".into(),
        kind: FailureKind::Server(Some(Duration::from_secs(20))),
    };
    let mut retries = Retries::new();
    let stop = cancellation.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        stop.cancel();
    });
    let started = Instant::now();
    let outcome = retries.after(failure, false, &cancellation).await;
    assert_eq!(outcome, Err(LlmError::Cancelled));
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test(start_paused = true)]
async fn attempts_and_the_budget_end_the_retries_with_the_last_error() {
    let cancellation = CancellationToken::new();
    let server = || Failure {
        error: LlmError::Transport,
        reason: "busy".into(),
        kind: FailureKind::Server(Some(Duration::from_secs(1))),
    };
    let mut retries = Retries::new();
    for _ in 0..3 {
        assert_eq!(retries.after(server(), false, &cancellation).await, Ok(()));
    }
    // The fourth request was the last.
    assert_eq!(
        retries.after(server(), false, &cancellation).await,
        Err(LlmError::Transport)
    );

    let tight = RetryPolicy {
        total_budget: Duration::from_secs(2),
        ..RetryPolicy::default()
    };
    with_retry_policy(tight, async {
        let mut retries = Retries::new();
        assert_eq!(retries.after(server(), false, &cancellation).await, Ok(()));
        assert_eq!(retries.after(server(), false, &cancellation).await, Ok(()));
        assert_eq!(
            retries.after(server(), false, &cancellation).await,
            Err(LlmError::Transport),
            "a third wait would pass the budget"
        );
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_refusal_is_not_retried_and_a_stream_is_restarted_once() {
    let cancellation = CancellationToken::new();
    let mut retries = Retries::new();
    let refused = Failure::status(LlmError::Transport, 422, &HeaderMap::new());
    assert_eq!(
        retries.after(refused, false, &cancellation).await,
        Err(LlmError::Transport)
    );

    let notices = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = Arc::clone(&notices);
    let observer: RetryObserver = Arc::new(move |notice| seen.lock().unwrap().push(notice));
    observe_retries(observer, async {
        let mut retries = Retries::new();
        let broken = || Failure::stream(LlmError::Transport);
        assert_eq!(retries.after(broken(), true, &cancellation).await, Ok(()));
        assert_eq!(
            retries.after(broken(), true, &cancellation).await,
            Err(LlmError::Transport),
            "the second break after text is final"
        );
    })
    .await;
    let notices = notices.lock().unwrap();
    assert_eq!(notices.len(), 1);
    assert!(notices[0].restart, "the shown text is to be replaced");
    assert_eq!(notices[0].attempt, 2);
}

#[tokio::test]
async fn probes_ask_once() {
    let cancellation = CancellationToken::new();
    without_retries(async {
        let mut retries = Retries::new();
        let busy = Failure::status(LlmError::Transport, 429, &HeaderMap::new());
        assert_eq!(
            retries.after(busy, false, &cancellation).await,
            Err(LlmError::Transport)
        );
    })
    .await;
}
