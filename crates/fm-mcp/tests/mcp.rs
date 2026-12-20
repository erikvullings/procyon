//! The MCP client against an in-process fake server, a stdio child process and a small HTTP server.

// A failed unwrap fails the test, which is the point.
#![allow(clippy::unwrap_used)]

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use fm_agent::{SourceRegistry, ToolRegistry};
use fm_mcp::{
    ClientOptions, McpClient, McpError, Policy, SourceStatus, Transport, TransportFactory,
    spawn_source,
};
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};

/// A server that lives in this process and answers like an MCP server.
struct Fake {
    tools: Mutex<Vec<Value>>,
    pages: bool,
    version: &'static str,
    alive: AtomicBool,
    calls: Mutex<Vec<(String, Value)>>,
    notify: mpsc::UnboundedSender<String>,
    notifications: Mutex<Option<mpsc::UnboundedReceiver<String>>>,
}

impl Fake {
    fn new(tools: Vec<Value>) -> Arc<Self> {
        let (notify, receiver) = mpsc::unbounded_channel();
        Arc::new(Self {
            tools: Mutex::new(tools),
            pages: false,
            version: fm_mcp::PROTOCOL_VERSION,
            alive: AtomicBool::new(true),
            calls: Mutex::default(),
            notify,
            notifications: Mutex::new(Some(receiver)),
        })
    }

    fn with(tools: Vec<Value>, pages: bool, version: &'static str) -> Arc<Self> {
        let fake = Self::new(tools);
        let (notify, receiver) = mpsc::unbounded_channel();
        Arc::new(Self {
            tools: Mutex::new(fake.tools.lock().unwrap().clone()),
            pages,
            version,
            alive: AtomicBool::new(true),
            calls: Mutex::default(),
            notify,
            notifications: Mutex::new(Some(receiver)),
        })
    }
}

fn tool(name: &str, read_only: bool) -> Value {
    json!({
        "name": name,
        "description": format!("Does {name}."),
        "inputSchema": {"type": "object", "properties": {"q": {"type": "string"}}},
        "annotations": {"readOnlyHint": read_only}
    })
}

/// Lets a test hold on to a fake while the client owns it as a transport.
struct Shared(Arc<Fake>);

#[async_trait]
impl Transport for Shared {
    async fn request(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, McpError> {
        let fake = &self.0;
        if !fake.alive.load(Ordering::SeqCst) {
            return Err(McpError::Closed);
        }
        match method {
            "initialize" => Ok(json!({"protocolVersion": fake.version, "capabilities": {}})),
            "tools/list" => {
                let tools = fake.tools.lock().unwrap().clone();
                if fake.pages {
                    return Ok(if params.get("cursor").is_none() {
                        json!({"tools": tools[..1], "nextCursor": "page2"})
                    } else {
                        json!({"tools": tools[1..]})
                    });
                }
                Ok(json!({"tools": tools}))
            }
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or_default().to_owned();
                fake.calls
                    .lock()
                    .unwrap()
                    .push((name.clone(), params["arguments"].clone()));
                match name.as_str() {
                    "slow" => {
                        tokio::time::sleep(timeout + Duration::from_millis(50)).await;
                        Err(McpError::Timeout)
                    }
                    "fail" => {
                        Ok(json!({"isError": true, "content": [{"type": "text", "text": "boom"}]}))
                    }
                    other => {
                        Ok(json!({"content": [{"type": "text", "text": format!("ran {other}")}]}))
                    }
                }
            }
            other => Err(McpError::Protocol(format!("unexpected {other}"))),
        }
    }

    async fn notify(&self, _method: &str, _params: Value) -> Result<(), McpError> {
        Ok(())
    }

    fn take_notifications(&self) -> Option<mpsc::UnboundedReceiver<String>> {
        self.0.notifications.lock().unwrap().take()
    }

    fn is_alive(&self) -> bool {
        self.0.alive.load(Ordering::SeqCst)
    }

    async fn close(&self) {
        self.0.alive.store(false, Ordering::SeqCst);
    }
}

fn quick() -> ClientOptions {
    ClientOptions {
        request_timeout: Duration::from_secs(2),
        call_timeout: Duration::from_millis(200),
    }
}

async fn connect(fake: &Arc<Fake>) -> Result<McpClient, McpError> {
    McpClient::connect(Arc::new(Shared(Arc::clone(fake))), quick()).await
}

#[tokio::test]
async fn the_handshake_lists_tools_with_their_read_only_hint() {
    let fake = Fake::new(vec![tool("peek", true), tool("write", false)]);
    let client = connect(&fake).await.unwrap();
    let tools = client.list_tools().await.unwrap();
    assert_eq!(tools.len(), 2);
    assert!(tools[0].read_only && !tools[1].read_only);
    assert_eq!(tools[0].description, "Does peek.");
}

#[tokio::test]
async fn another_protocol_version_is_refused_and_the_connection_closed() {
    let fake = Fake::with(vec![], false, "1999-01-01");
    let error = connect(&fake).await.err().unwrap();
    assert!(
        matches!(error, McpError::Version(ref version, _) if version == "1999-01-01"),
        "{error:?}"
    );
    assert!(!fake.alive.load(Ordering::SeqCst));
}

#[tokio::test]
async fn an_older_supported_version_is_accepted() {
    for version in ["2025-03-26", "2024-11-05"] {
        let fake = Fake::with(vec![tool("peek", true)], false, version);
        let client = connect(&fake).await.unwrap();
        assert_eq!(client.list_tools().await.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn pages_of_the_tool_list_are_followed() {
    let fake = Fake::with(
        vec![tool("a", true), tool("b", true), tool("c", true)],
        true,
        fm_mcp::PROTOCOL_VERSION,
    );
    let tools = connect(&fake).await.unwrap().list_tools().await.unwrap();
    assert_eq!(
        tools
            .iter()
            .map(|tool| tool.name.as_str())
            .collect::<Vec<_>>(),
        ["a", "b", "c"]
    );
}

#[tokio::test]
async fn a_long_description_is_cut_before_it_reaches_the_prompt() {
    let mut long = tool("a", true);
    long["description"] = json!("x".repeat(10_000));
    let fake = Fake::new(vec![long]);
    let tools = connect(&fake).await.unwrap().list_tools().await.unwrap();
    assert_eq!(tools[0].description.len(), 2000);
}

#[tokio::test]
async fn calls_return_text_and_report_failures_and_timeouts() {
    let fake = Fake::new(vec![tool("a", true)]);
    let client = connect(&fake).await.unwrap();
    assert_eq!(
        client.call_tool("a", json!({"q": "x"})).await.unwrap().text,
        "ran a"
    );
    assert_eq!(
        client.call_tool("fail", json!({})).await,
        Err(McpError::Tool("boom".to_owned()))
    );
    assert_eq!(
        client.call_tool("slow", json!({})).await,
        Err(McpError::Timeout)
    );
    assert_eq!(
        fake.calls.lock().unwrap()[0],
        ("a".to_owned(), json!({"q": "x"}))
    );
}

fn factory(fakes: Vec<Option<Arc<Fake>>>, attempts: Arc<AtomicUsize>) -> TransportFactory {
    let queue = Arc::new(Mutex::new(VecDeque::from(fakes)));
    Arc::new(move || {
        attempts.fetch_add(1, Ordering::SeqCst);
        let next = queue.lock().unwrap().pop_front();
        Box::pin(async move {
            match next {
                Some(Some(fake)) => Ok(Arc::new(Shared(fake)) as Arc<dyn Transport>),
                _ => Err(McpError::Connect("refused".to_owned())),
            }
        })
    })
}

fn policy() -> Policy {
    Policy {
        max_reconnects: 2,
        backoff: Duration::from_millis(10),
        client: quick(),
    }
}

async fn wait_for(
    mut status: watch::Receiver<SourceStatus>,
    wanted: impl Fn(&SourceStatus) -> bool,
) {
    tokio::time::timeout(Duration::from_secs(5), async move {
        loop {
            if wanted(&status.borrow_and_update()) {
                return;
            }
            status.changed().await.unwrap();
        }
    })
    .await
    .expect("the source reached the wanted status");
}

fn tool_names(registry: &SourceRegistry) -> Vec<String> {
    let mut tools = ToolRegistry::<()>::new();
    registry.install(&mut tools);
    tools.names().map(str::to_owned).collect()
}

#[tokio::test]
async fn a_source_lists_its_tools_and_refreshes_when_the_server_says_they_changed() {
    let fake = Fake::new(vec![tool("a", true)]);
    let registry = Arc::new(SourceRegistry::new());
    let handle = spawn_source(
        "srv",
        true,
        factory(vec![Some(Arc::clone(&fake))], Arc::default()),
        Arc::clone(&registry),
        policy(),
    );
    wait_for(handle.watch(), |status| {
        matches!(status, SourceStatus::Connected { tools: 1 })
    })
    .await;
    assert_eq!(tool_names(&registry), ["srv__a"]);

    *fake.tools.lock().unwrap() = vec![tool("a", true), tool("b", true)];
    fake.notify
        .send("notifications/tools/list_changed".to_owned())
        .unwrap();
    wait_for(handle.watch(), |status| {
        matches!(status, SourceStatus::Connected { tools: 2 })
    })
    .await;
    assert_eq!(tool_names(&registry), ["srv__a", "srv__b"]);
    handle.shutdown().await;
}

#[tokio::test]
async fn a_dropped_connection_is_replaced_and_the_tools_follow_the_new_one() {
    let first = Fake::new(vec![tool("old", true)]);
    let second = Fake::new(vec![tool("new", true)]);
    let registry = Arc::new(SourceRegistry::new());
    let handle = spawn_source(
        "srv",
        true,
        factory(vec![Some(Arc::clone(&first)), Some(second)], Arc::default()),
        Arc::clone(&registry),
        policy(),
    );
    wait_for(handle.watch(), |status| {
        matches!(status, SourceStatus::Connected { .. })
    })
    .await;
    assert_eq!(tool_names(&registry), ["srv__old"]);

    first.alive.store(false, Ordering::SeqCst);
    wait_for(handle.watch(), |status| {
        matches!(status, SourceStatus::Reconnecting { .. })
    })
    .await;
    wait_for(handle.watch(), |status| {
        matches!(status, SourceStatus::Connected { .. })
    })
    .await;
    assert_eq!(tool_names(&registry), ["srv__new"]);
    handle.shutdown().await;
}

#[tokio::test]
async fn reconnecting_is_bounded_and_the_source_is_then_unavailable() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let registry = Arc::new(SourceRegistry::new());
    let handle = spawn_source(
        "srv",
        true,
        factory(vec![], Arc::clone(&attempts)),
        Arc::clone(&registry),
        policy(),
    );
    wait_for(handle.watch(), |status| {
        matches!(status, SourceStatus::Unavailable { .. })
    })
    .await;
    // One first try and two reconnects, then it stops for good.
    assert_eq!(attempts.load(Ordering::SeqCst), 3);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(attempts.load(Ordering::SeqCst), 3);
    assert!(tool_names(&registry).is_empty());
    handle.shutdown().await;
}

#[tokio::test]
async fn shutting_a_source_down_retires_its_tools_and_closes_the_connection() {
    let fake = Fake::new(vec![tool("a", true)]);
    let registry = Arc::new(SourceRegistry::new());
    let handle = spawn_source(
        "srv",
        true,
        factory(vec![Some(Arc::clone(&fake))], Arc::default()),
        Arc::clone(&registry),
        policy(),
    );
    wait_for(handle.watch(), |status| {
        matches!(status, SourceStatus::Connected { .. })
    })
    .await;
    handle.shutdown().await;
    assert!(tool_names(&registry).is_empty());
    assert!(!fake.alive.load(Ordering::SeqCst));
}

#[test]
fn configs_never_print_their_secret_values() {
    let stdio = fm_mcp::StdioConfig {
        command: "srv".to_owned(),
        args: vec![],
        env: vec![("API_KEY".to_owned(), "hunter2".to_owned())],
        cwd: None,
    };
    let http = fm_mcp::HttpConfig {
        url: "https://example.com/mcp".to_owned(),
        headers: vec![("Authorization".to_owned(), "Bearer hunter2".to_owned())],
    };
    let printed = format!("{stdio:?} {http:?}");
    assert!(printed.contains("API_KEY") && printed.contains("Authorization"));
    assert!(!printed.contains("hunter2"), "{printed}");
}

#[cfg(unix)]
mod stdio {
    use fm_mcp::{StdioConfig, StdioTransport};

    use super::*;

    /// A server written in shell: it answers the handshake, the tool list and one call, then waits.
    const SERVER: &str = r#"
read line; echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"s","version":"1"}}}'
read line
read line; echo '{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"echo","description":"d","inputSchema":{"type":"object","properties":{}},"annotations":{"readOnlyHint":true}}]}}'
read line; echo '{"jsonrpc":"2.0","id":3,"result":{"content":[{"type":"text","text":"hi"}]}}'
exec sleep 60
"#;

    fn running(pid: u32) -> bool {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }

    #[tokio::test]
    async fn a_child_process_server_works_and_is_killed_when_closed() {
        let transport = Arc::new(
            StdioTransport::spawn(&StdioConfig {
                command: "sh".to_owned(),
                args: vec!["-c".to_owned(), SERVER.to_owned()],
                env: vec![],
                cwd: None,
            })
            .unwrap(),
        );
        let pid = transport.process_id().unwrap();
        let client = McpClient::connect(Arc::clone(&transport) as Arc<dyn Transport>, quick())
            .await
            .unwrap();
        let tools = client.list_tools().await.unwrap();
        assert_eq!(tools[0].name, "echo");
        assert_eq!(
            client.call_tool("echo", json!({})).await.unwrap().text,
            "hi"
        );
        assert!(running(pid));

        client.close().await;
        assert!(!client.is_alive());
        let mut gone = false;
        for _ in 0..50 {
            if !running(pid) {
                gone = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        assert!(gone, "the child was not killed");
    }

    /// A server whose `echo` call takes 0.9 s, in steps of 0.3 s. With `progress` it says so
    /// after each step; the call is request 3 (initialize, tools/list, tools/call).
    fn slow_server(progress: bool, cancelled: &std::path::Path) -> String {
        let note = if progress {
            r#"echo '{"jsonrpc":"2.0","method":"notifications/progress","params":{"progressToken":3,"progress":1}}'"#
        } else {
            ":"
        };
        format!(
            r#"
read line; echo '{{"jsonrpc":"2.0","id":1,"result":{{"protocolVersion":"2025-06-18","capabilities":{{"tools":{{}}}}}}}}'
read line
read line; echo '{{"jsonrpc":"2.0","id":2,"result":{{"tools":[{{"name":"echo","inputSchema":{{"type":"object"}}}}]}}}}'
read line
sleep 0.3; {note}
sleep 0.3; {note}
sleep 0.3; echo '{{"jsonrpc":"2.0","id":3,"result":{{"content":[{{"type":"text","text":"done"}}]}}}}'
read line; echo "$line" > '{}'
exec sleep 60
"#,
            cancelled.display()
        )
    }

    fn transport(script: String) -> Arc<StdioTransport> {
        Arc::new(
            StdioTransport::spawn(&StdioConfig {
                command: "sh".to_owned(),
                args: vec!["-c".to_owned(), script],
                env: vec![],
                cwd: None,
            })
            .unwrap(),
        )
    }

    fn short_calls() -> ClientOptions {
        ClientOptions {
            request_timeout: Duration::from_secs(5),
            call_timeout: Duration::from_millis(500),
        }
    }

    #[tokio::test]
    async fn a_call_that_reports_progress_is_not_cut_off_however_long_it_takes() {
        let dir = tempfile::tempdir().unwrap();
        let transport = transport(slow_server(true, &dir.path().join("cancelled")));
        let client = McpClient::connect(transport as Arc<dyn Transport>, short_calls())
            .await
            .unwrap();
        client.list_tools().await.unwrap();
        // 0.9 s in total against a 0.5 s limit: each silent stretch is only 0.3 s.
        let outcome = client.call_tool("echo", json!({})).await.unwrap();
        assert_eq!(outcome.text, "done");
        client.close().await;
    }

    #[tokio::test]
    async fn a_silent_call_times_out_and_the_server_is_told_to_stop() {
        let dir = tempfile::tempdir().unwrap();
        let cancelled = dir.path().join("cancelled");
        let transport = transport(slow_server(false, &cancelled));
        let client = McpClient::connect(transport as Arc<dyn Transport>, short_calls())
            .await
            .unwrap();
        client.list_tools().await.unwrap();
        // Silent for 0.9 s against a 0.5 s limit.
        assert_eq!(
            client.call_tool("echo", json!({})).await,
            Err(McpError::Timeout)
        );
        // The server read the cancel notification after it finished its steps.
        let mut told = String::new();
        for _ in 0..50 {
            told = std::fs::read_to_string(&cancelled).unwrap_or_default();
            if !told.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        assert!(told.contains("notifications/cancelled"), "{told}");
        assert!(told.contains("\"requestId\":3"), "{told}");
        client.close().await;
    }

    #[tokio::test]
    async fn a_server_that_cannot_start_is_a_connect_error() {
        let error = StdioTransport::spawn(&StdioConfig {
            command: "fm-mcp-no-such-program".to_owned(),
            args: vec![],
            env: vec![],
            cwd: None,
        })
        .err()
        .unwrap();
        assert!(matches!(error, McpError::Connect(_)), "{error:?}");
    }
}

mod http {
    use fm_mcp::{HttpConfig, HttpTransport};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    /// What the server saw: method, whether a session id came with it, and the JSON body's method.
    type Seen = Arc<Mutex<Vec<(String, bool, String)>>>;

    async fn serve(listener: TcpListener, seen: Seen) {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let seen = Arc::clone(&seen);
            tokio::spawn(async move {
                let mut data = Vec::new();
                let mut buffer = [0u8; 4096];
                let (head, body) = loop {
                    let Ok(read) = stream.read(&mut buffer).await else {
                        return;
                    };
                    if read == 0 {
                        return;
                    }
                    data.extend_from_slice(&buffer[..read]);
                    let text = String::from_utf8_lossy(&data).into_owned();
                    if let Some(split) = text.find("\r\n\r\n") {
                        let head = text[..split].to_owned();
                        let length = head
                            .lines()
                            .find_map(|line| {
                                line.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                            })
                            .unwrap_or(0);
                        let body = text[split + 4..].to_owned();
                        if body.len() >= length {
                            break (head, body);
                        }
                    }
                };
                let method_line = head.lines().next().unwrap_or_default();
                let verb = method_line.split(' ').next().unwrap_or_default().to_owned();
                let has_session = head.to_ascii_lowercase().contains("mcp-session-id: abc");
                let rpc: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                let rpc_method = rpc["method"].as_str().unwrap_or_default().to_owned();
                seen.lock()
                    .unwrap()
                    .push((verb.clone(), has_session, rpc_method.clone()));
                let id = rpc["id"].clone();
                let response = match (verb.as_str(), rpc_method.as_str()) {
                    ("POST", "initialize") => {
                        let json = json!({"jsonrpc": "2.0", "id": id, "result": {"protocolVersion": fm_mcp::PROTOCOL_VERSION, "capabilities": {}}}).to_string();
                        format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nmcp-session-id: abc\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}", json.len())
                    }
                    ("POST", "tools/list") => {
                        let json = json!({"jsonrpc": "2.0", "id": id, "result": {"tools": [{"name": "echo", "inputSchema": {"type": "object"}}]}}).to_string();
                        let event = format!("event: message\ndata: {json}\n\n");
                        format!("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{event}", event.len())
                    }
                    ("POST", "tools/call") if rpc["params"]["name"] == "slow" => {
                        // An event stream that reports progress every 0.3 s, then answers.
                        let progress = format!(
                            "data: {}\n\n",
                            json!({"jsonrpc": "2.0", "method": "notifications/progress", "params": {"progressToken": id, "progress": 1}})
                        );
                        let answer = format!(
                            "data: {}\n\n",
                            json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": "done"}]}})
                        );
                        let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
                        let _ = stream.write_all(head.as_bytes()).await;
                        for chunk in [&progress, &progress, &answer] {
                            tokio::time::sleep(Duration::from_millis(300)).await;
                            let _ = stream.write_all(chunk.as_bytes()).await;
                            let _ = stream.flush().await;
                        }
                        let _ = stream.shutdown().await;
                        return;
                    }
                    ("POST", "tools/call") if rpc["params"]["name"] == "pings" => {
                        // Keep-alive comments every 0.3 s and nothing else: no sign of work.
                        let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
                        let _ = stream.write_all(head.as_bytes()).await;
                        for _ in 0..4 {
                            tokio::time::sleep(Duration::from_millis(300)).await;
                            let _ = stream.write_all(b": keep-alive\n\n").await;
                            let _ = stream.flush().await;
                        }
                        let _ = stream.shutdown().await;
                        return;
                    }
                    ("POST", "tools/call") if rpc["params"]["name"] == "silent" => {
                        // Says nothing for 0.9 s, then answers.
                        tokio::time::sleep(Duration::from_millis(900)).await;
                        let json = json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": "late"}]}}).to_string();
                        format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}", json.len())
                    }
                    ("POST", "tools/call") => {
                        let json = json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": "pong"}]}}).to_string();
                        format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}", json.len())
                    }
                    ("POST", _) => "HTTP/1.1 202 Accepted\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_owned(),
                    ("GET", _) => "HTTP/1.1 405 Method Not Allowed\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_owned(),
                    _ => "HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_owned(),
                };
                let _ = stream.write_all(response.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    }

    #[tokio::test]
    async fn the_http_transport_reads_json_and_event_stream_answers_and_keeps_the_session() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let seen: Seen = Arc::default();
        tokio::spawn(serve(listener, Arc::clone(&seen)));

        let transport = Arc::new(HttpTransport::new(HttpConfig {
            url,
            headers: vec![("x-key".to_owned(), "k".to_owned())],
        }));
        let client = McpClient::connect(Arc::clone(&transport) as Arc<dyn Transport>, quick())
            .await
            .unwrap();
        let tools = client.list_tools().await.unwrap();
        assert_eq!(tools[0].name, "echo");
        assert_eq!(
            client.call_tool("echo", json!({})).await.unwrap().text,
            "pong"
        );
        client.close().await;

        let seen = seen.lock().unwrap().clone();
        // The first request has no session; every later POST carries the one the server gave.
        let posts: Vec<_> = seen
            .iter()
            .filter(|(verb, _, method)| verb == "POST" && !method.is_empty())
            .collect();
        assert!(!posts[0].1);
        assert!(
            posts[1..].iter().all(|(_, session, _)| *session),
            "{posts:?}"
        );
        assert!(
            seen.iter().any(|(verb, ..)| verb == "DELETE"),
            "the session is ended on close"
        );
    }

    #[tokio::test]
    async fn over_http_progress_keeps_a_slow_call_alive_and_silence_times_out() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        tokio::spawn(serve(listener, Arc::default()));
        let transport = Arc::new(HttpTransport::new(HttpConfig {
            url,
            headers: vec![],
        }));
        let options = ClientOptions {
            request_timeout: Duration::from_secs(5),
            call_timeout: Duration::from_millis(500),
        };
        let client = McpClient::connect(transport as Arc<dyn Transport>, options)
            .await
            .unwrap();
        // 0.9 s of work against a 0.5 s limit, with a sign of life every 0.3 s.
        assert_eq!(
            client.call_tool("slow", json!({})).await.unwrap().text,
            "done"
        );
        // The same time with nothing said in between is too long.
        assert_eq!(
            client.call_tool("silent", json!({})).await,
            Err(McpError::Timeout)
        );
        client.close().await;
    }
}
