//! The retries through the real transport, against a server on this machine that answers from a
//! script.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpSocket};

use super::*;
use crate::StreamPiece;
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
    // At least what the server asked for; the upper bound only rules out a backoff of its own on
    // top (the default delays go to tens of seconds), and leaves room for a loaded machine.
    assert!(
        waited >= Duration::from_millis(1900) && waited < Duration::from_secs(20),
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
    // Nothing listens here. The port stays bound meanwhile: a freed one is soon another test's
    // server, which would then answer this.
    let unheard = TcpSocket::new_v4().unwrap();
    unheard.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let url = format!(
        "http://{}/v1/chat/completions",
        unheard.local_addr().unwrap()
    );
    // Cancelled on the first retry notice, not after a time: a system may take longer than any
    // fixed time to report a refused connection (Windows does).
    let cancellation = CancellationToken::new();
    let stop = cancellation.clone();
    let notices = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&notices);
    let observer: RetryObserver = Arc::new(move |notice| {
        seen.lock().unwrap().push(notice);
        stop.cancel();
    });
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

const ANTHROPIC_OK: &str = include_str!("../../tests/fixtures/anthropic/text_and_tool.sse");

fn anthropic_error(kind: &str) -> String {
    response(
        "200 OK",
        "content-type: text/event-stream\r\n",
        &format!("data: {{\"type\":\"error\",\"error\":{{\"type\":\"{kind}\"}}}}\n\n"),
    )
}

async fn ask_anthropic(url: &str) -> Result<ChatOutcome, LlmError> {
    let mut native = request(url);
    native.protocol = crate::WireProtocol::AnthropicMessages;
    let quick = RetryPolicy {
        max_attempts: 3,
        base_delay: Duration::from_millis(10),
        max_delay: Duration::from_millis(50),
        total_budget: Duration::from_secs(5),
    };
    with_retry_policy(
        quick,
        ReqwestLlmProbeTransport::new().generate_chat_streamed(
            &native,
            &generation(),
            &CancellationToken::new(),
            &mut |_: &str| {},
        ),
    )
    .await
}

#[tokio::test]
async fn an_overloaded_error_inside_a_vendor_stream_is_asked_again() {
    let ok = response(
        "200 OK",
        "content-type: text/event-stream\r\n",
        ANTHROPIC_OK,
    );
    let (url, served) = serve(vec![anthropic_error("overloaded_error"), ok]).await;
    let outcome = ask_anthropic(&url).await.unwrap();
    assert_eq!(text_of(outcome), "Let me look.");
    assert_eq!(served.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_refused_request_inside_a_vendor_stream_is_not_asked_again() {
    let ok = response(
        "200 OK",
        "content-type: text/event-stream\r\n",
        ANTHROPIC_OK,
    );
    let (url, served) = serve(vec![anthropic_error("invalid_request_error"), ok]).await;
    assert_eq!(ask_anthropic(&url).await, Err(LlmError::Transport));
    assert_eq!(served.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_tool_call_comes_back_through_the_transport_in_every_vendor_protocol() {
    // What the tool-calling probe relies on: the same generation, asked in each protocol, ends in
    // a native call (task 0466).
    let cases = [
        (crate::WireProtocol::AnthropicMessages, ANTHROPIC_OK),
        (
            crate::WireProtocol::OpenAiResponses,
            include_str!("../../tests/fixtures/responses/reasoning_and_call.sse"),
        ),
        (
            crate::WireProtocol::Gemini,
            include_str!("../../tests/fixtures/gemini/text_and_call.sse"),
        ),
    ];
    for (protocol, stream) in cases {
        let ok = response("200 OK", "content-type: text/event-stream\r\n", stream);
        let (url, _) = serve(vec![ok]).await;
        let mut native = request(&url);
        native.protocol = protocol;
        let outcome = without_retries(ReqwestLlmProbeTransport::new().generate_chat_streamed(
            &native,
            &generation(),
            &CancellationToken::new(),
            &mut |_: &str| {},
        ))
        .await
        .unwrap();
        let ChatOutcome::Generated { calls, .. } = outcome else {
            panic!("{protocol:?}: no reply");
        };
        assert!(!calls.is_empty(), "{protocol:?}: no native call");
    }
}

#[tokio::test]
async fn reasoning_is_reported_apart_from_the_answer_as_it_arrives() {
    let body = concat!(
        "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"Let me \"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"reasoning\":\"think.\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"Hi\"},\"finish_reason\":\"stop\"}]}\n\n",
        "data: [DONE]\n\n"
    );
    let (url, _) = serve(vec![format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )])
    .await;
    let mut pieces = Vec::new();
    ReqwestLlmProbeTransport::new()
        .generate_chat_pieces(
            &request(&url),
            &generation(),
            &CancellationToken::new(),
            &mut |piece: StreamPiece<'_>| {
                pieces.push(match piece {
                    StreamPiece::Text(text) => format!("text {text}"),
                    StreamPiece::Reasoning(text) => format!("thought {text}"),
                    StreamPiece::ToolInput(text) => format!("call {text}"),
                });
            },
        )
        .await
        .expect("a reply");
    assert_eq!(pieces, ["thought Let me ", "thought think.", "text Hi"]);
}
