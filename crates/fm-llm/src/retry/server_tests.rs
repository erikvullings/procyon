//! The retries through the real transport, against a server on this machine that answers from a
//! script.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;
use crate::{
    ChatOutcome, LlmChatGeneration, LlmProbeRequest, LlmProbeTransport, OllamaThink,
    ReasoningSwitch, ReplyFormat, ReqwestLlmProbeTransport, ThinkingRequest,
};

const OK_STREAM: &str = concat!(
    "data: {\"choices\":[{\"delta\":{\"content\":\"All good.\"}}]}\n\n",
    "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
    "data: [DONE]\n\n"
);

/// A complete response with a body.
fn response(status: &str, headers: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\n{headers}content-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn ok() -> String {
    response("200 OK", "content-type: text/event-stream\r\n", OK_STREAM)
}

/// A response that starts a stream, shows one fragment and then drops the connection.
fn broken_stream() -> String {
    let first = "data: {\"choices\":[{\"delta\":{\"content\":\"Half an\"}}]}\n\n";
    format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{first}",
        first.len() + 500
    )
}

/// Serves `script` in order, one response per connection; returns the URL and a request counter.
async fn serve(script: Vec<String>) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/v1/chat/completions",
        listener.local_addr().unwrap()
    );
    let served = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&served);
    tokio::spawn(async move {
        let mut script = script.into_iter();
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut received = Vec::new();
            let mut buffer = [0u8; 4096];
            // Read the request: headers, then as much body as it announces.
            while let Ok(read) = socket.read(&mut buffer).await {
                received.extend_from_slice(&buffer[..read]);
                let text = String::from_utf8_lossy(&received).to_string();
                if let Some(end) = text.find("\r\n\r\n") {
                    let length = text[..end]
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if received.len() >= end + 4 + length || read == 0 {
                        break;
                    }
                } else if read == 0 {
                    break;
                }
            }
            count.fetch_add(1, Ordering::SeqCst);
            if let Some(next) = script.next() {
                let _ = socket.write_all(next.as_bytes()).await;
            }
            let _ = socket.shutdown().await;
        }
    });
    (url, served)
}

fn request(url: &str) -> LlmProbeRequest {
    LlmProbeRequest {
        url: url.to_owned(),
        ollama_generation_url: None,
        model: "m".into(),
        api_key: None,
        api_key_header: "authorization",
        headers: BTreeMap::new(),
        timeout: Duration::from_secs(30),
        reasoning_switch: ReasoningSwitch::Plain,
        reasoning_effort: None,
        ollama_think: OllamaThink::Off,
        template_switch: None,
        protocol: crate::WireProtocol::default(),
    }
}

fn generation() -> LlmChatGeneration {
    LlmChatGeneration {
        followups: Vec::new(),
        tools: Vec::new(),
        system_prompt: "Answer.".into(),
        user_prompt: "Question".into(),
        images: Vec::new(),
        maximum_tokens: Some(16),
        context_window: None,
        temperature: Some(0.0),
        reply: ReplyFormat::Text,
        thinking: ThinkingRequest::Background,
    }
}

async fn ask(url: &str, shown: &mut String) -> Result<ChatOutcome, LlmError> {
    ReqwestLlmProbeTransport::new()
        .generate_chat_streamed(
            &request(url),
            &generation(),
            &CancellationToken::new(),
            &mut |fragment: &str| shown.push_str(fragment),
        )
        .await
}

fn text_of(outcome: ChatOutcome) -> String {
    match outcome {
        ChatOutcome::Generated { text, .. } => text,
        ChatOutcome::Rejected => panic!("rejected"),
    }
}

#[tokio::test]
async fn a_rate_limit_is_waited_out_as_the_server_asks() {
    let limited = response("429 Too Many Requests", "retry-after: 2\r\n", "slow down");
    let (url, served) = serve(vec![limited, ok()]).await;
    let started = Instant::now();
    let mut shown = String::new();
    let outcome = ask(&url, &mut shown).await.unwrap();
    assert_eq!(text_of(outcome), "All good.");
    assert_eq!(served.load(Ordering::SeqCst), 2);
    let waited = started.elapsed();
    assert!(
        waited >= Duration::from_millis(1900) && waited < Duration::from_secs(5),
        "{waited:?}"
    );
}

#[tokio::test]
async fn a_bad_request_is_not_retried() {
    let refused = response("400 Bad Request", "", "no");
    let (url, served) = serve(vec![refused, ok()]).await;
    let mut shown = String::new();
    assert!(ask(&url, &mut shown).await.is_err());
    assert_eq!(served.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_stream_that_breaks_after_text_is_asked_again_once_and_the_text_replaced() {
    let (url, served) = serve(vec![broken_stream(), ok()]).await;
    let notices = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&notices);
    let observer: RetryObserver = Arc::new(move |notice| seen.lock().unwrap().push(notice));
    let mut shown = String::new();
    let outcome = observe_retries(observer, ask(&url, &mut shown))
        .await
        .unwrap();
    assert_eq!(text_of(outcome), "All good.");
    assert_eq!(served.load(Ordering::SeqCst), 2);
    // The first attempt showed text; the notice says to replace it.
    assert_eq!(shown, "Half anAll good.");
    let notices = notices.lock().unwrap();
    assert_eq!(notices.len(), 1);
    assert!(notices[0].restart);
}

#[tokio::test]
async fn the_last_error_surfaces_when_the_attempts_run_out() {
    let busy = || response("503 Service Unavailable", "retry-after: 0\r\n", "busy");
    let (url, served) = serve(vec![busy(), busy(), busy(), busy(), ok()]).await;
    let mut shown = String::new();
    let outcome = ask(&url, &mut shown).await;
    assert_eq!(outcome, Err(LlmError::Transport));
    assert_eq!(served.load(Ordering::SeqCst), 4, "four requests in all");
}

#[tokio::test]
async fn probes_ask_once() {
    let busy = response("503 Service Unavailable", "retry-after: 0\r\n", "busy");
    let (url, served) = serve(vec![busy, ok()]).await;
    let mut shown = String::new();
    assert!(without_retries(ask(&url, &mut shown)).await.is_err());
    assert_eq!(served.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_connection_that_is_refused_is_retried_and_cancellation_stops_it() {
    // Nothing listens here.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/v1/chat/completions",
        listener.local_addr().unwrap()
    );
    drop(listener);
    let cancellation = CancellationToken::new();
    let stop = cancellation.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        stop.cancel();
    });
    let notices = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&notices);
    let observer: RetryObserver = Arc::new(move |notice| seen.lock().unwrap().push(notice));
    let outcome = observe_retries(
        observer,
        ReqwestLlmProbeTransport::new().generate_chat_streamed(
            &request(&url),
            &generation(),
            &cancellation,
            &mut |_: &str| {},
        ),
    )
    .await;
    assert_eq!(outcome, Err(LlmError::Cancelled));
    assert!(!notices.lock().unwrap().is_empty(), "it did retry first");
}
