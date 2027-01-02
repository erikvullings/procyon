//! The MCP client against an in-process fake server, a stdio child process and a small HTTP server.

// A failed unwrap fails the test, which is the point.
#![allow(clippy::unwrap_used)]

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use sendril_agent::{SourceRegistry, ToolRegistry};
use sendril_mcp::{
    ClientOptions, McpClient, McpError, Policy, ServerNotification, SourceStatus, Transport,
    TransportFactory, spawn_source,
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
    notify: mpsc::UnboundedSender<ServerNotification>,
    notifications: Mutex<Option<mpsc::UnboundedReceiver<ServerNotification>>>,
}

impl Fake {
    fn new(tools: Vec<Value>) -> Arc<Self> {
        let (notify, receiver) = mpsc::unbounded_channel();
        Arc::new(Self {
            tools: Mutex::new(tools),
            pages: false,
            version: "2025-06-18",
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

    fn take_notifications(&self) -> Option<mpsc::UnboundedReceiver<ServerNotification>> {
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
        ..ClientOptions::default()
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
        "2025-06-18",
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
        .send(ServerNotification::new("notifications/tools/list_changed"))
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
    let stdio = sendril_mcp::StdioConfig {
        command: "srv".to_owned(),
        args: vec![],
        env: vec![("API_KEY".to_owned(), "hunter2".to_owned())],
        cwd: None,
    };
    let http = sendril_mcp::HttpConfig {
        url: "https://example.com/mcp".to_owned(),
        headers: vec![("Authorization".to_owned(), "Bearer hunter2".to_owned())],
    };
    let printed = format!("{stdio:?} {http:?}");
    assert!(printed.contains("API_KEY") && printed.contains("Authorization"));
    assert!(!printed.contains("hunter2"), "{printed}");
}

#[cfg(unix)]
mod stdio {
    use sendril_mcp::{StdioConfig, StdioTransport};

    use super::*;

    /// A server written in shell: it answers the handshake, the tool list and one call, then waits.
    const SERVER: &str = r#"
read line; echo '{"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"Method not found"}}'
read line; echo '{"jsonrpc":"2.0","id":2,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"s","version":"1"}}}'
read line
read line; echo '{"jsonrpc":"2.0","id":3,"result":{"tools":[{"name":"echo","description":"d","inputSchema":{"type":"object","properties":{}},"annotations":{"readOnlyHint":true}}]}}'
read line; echo '{"jsonrpc":"2.0","id":4,"result":{"content":[{"type":"text","text":"hi"}]}}'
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

    /// A server whose `echo` call takes 1.8 s, in steps of 0.6 s. With `progress` it says so
    /// after each step; the call is request 3 (initialize, tools/list, tools/call).
    fn slow_server(progress: bool, cancelled: &std::path::Path) -> String {
        let note = if progress {
            r#"echo '{"jsonrpc":"2.0","method":"notifications/progress","params":{"progressToken":4,"progress":1}}'"#
        } else {
            ":"
        };
        format!(
            r#"
read line; echo '{{"jsonrpc":"2.0","id":1,"error":{{"code":-32601,"message":"Method not found"}}}}'
read line; echo '{{"jsonrpc":"2.0","id":2,"result":{{"protocolVersion":"2025-06-18","capabilities":{{"tools":{{}}}}}}}}'
read line
read line; echo '{{"jsonrpc":"2.0","id":3,"result":{{"tools":[{{"name":"echo","inputSchema":{{"type":"object"}}}}]}}}}'
read line
sleep 0.6; {note}
sleep 0.6; {note}
sleep 0.6; echo '{{"jsonrpc":"2.0","id":4,"result":{{"content":[{{"type":"text","text":"done"}}]}}}}'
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
            ..ClientOptions::default()
        }
    }

    #[tokio::test]
    async fn a_call_that_reports_progress_is_not_cut_off_however_long_it_takes() {
        let dir = tempfile::tempdir().unwrap();
        let transport = transport(slow_server(true, &dir.path().join("cancelled")));
        // A loaded machine starts and runs the shell late: the limit leaves each silent stretch
        // 0.9 s to spare.
        let options = ClientOptions {
            call_timeout: Duration::from_millis(1500),
            ..short_calls()
        };
        let client = McpClient::connect(transport as Arc<dyn Transport>, options)
            .await
            .unwrap();
        client.list_tools().await.unwrap();
        // 1.8 s in total against a 1.5 s limit: each silent stretch is only 0.6 s.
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
        // Silent for 1.8 s against a 0.5 s limit.
        assert_eq!(
            client.call_tool("echo", json!({})).await,
            Err(McpError::Timeout)
        );
        // The server read the cancel notification after it finished its steps.
        let mut told = String::new();
        for _ in 0..150 {
            told = std::fs::read_to_string(&cancelled).unwrap_or_default();
            if !told.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        assert!(told.contains("notifications/cancelled"), "{told}");
        assert!(told.contains("\"requestId\":4"), "{told}");
        client.close().await;
    }

    /// A server written in shell that speaks only the stateless revision: no handshake at all.
    const STATELESS_SERVER: &str = r#"
read line; echo '{"jsonrpc":"2.0","id":1,"result":{"resultType":"complete","supportedVersions":["2026-07-28"],"capabilities":{"tools":{}},"ttlMs":60000,"cacheScope":"public"}}'
read line; echo '{"jsonrpc":"2.0","id":2,"result":{"resultType":"complete","ttlMs":60000,"cacheScope":"public","tools":[{"name":"echo","inputSchema":{"type":"object"}}]}}'
read line; echo "$line" | grep -q '"io.modelcontextprotocol/protocolVersion":"2026-07-28"' && echo '{"jsonrpc":"2.0","id":3,"result":{"resultType":"complete","content":[{"type":"text","text":"stateless"}]}}'
exec sleep 60
"#;

    #[tokio::test]
    async fn a_stateless_child_process_server_needs_no_handshake() {
        let client = McpClient::connect(
            transport(STATELESS_SERVER.to_owned()) as Arc<dyn Transport>,
            short_calls(),
        )
        .await
        .unwrap();
        assert!(client.is_stateless());
        assert_eq!(client.list_tools().await.unwrap()[0].name, "echo");
        assert_eq!(
            client.call_tool("echo", json!({})).await.unwrap().text,
            "stateless"
        );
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
    use sendril_mcp::{HttpConfig, HttpTransport};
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
                    ("POST", "server/discover") => {
                        let json = json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "Method not found"}}).to_string();
                        format!("HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}", json.len())
                    }
                    ("POST", "initialize") => {
                        let json = json!({"jsonrpc": "2.0", "id": id, "result": {"protocolVersion": "2025-06-18", "capabilities": {}}}).to_string();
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
            .filter(|(verb, _, method)| {
                verb == "POST" && !method.is_empty() && method != "server/discover"
            })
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
    async fn a_redirect_to_another_server_does_not_take_the_credentials_along() {
        let other = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let elsewhere = format!("http://{}/mcp", other.local_addr().unwrap());
        let seen: Seen = Arc::default();
        tokio::spawn(serve(other, Arc::clone(&seen)));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut buffer = [0u8; 4096];
                let _ = stream.read(&mut buffer).await;
                let answer = format!(
                    "HTTP/1.1 307 Temporary Redirect\r\nlocation: {elsewhere}\r\n\
                     content-length: 0\r\nconnection: close\r\n\r\n"
                );
                let _ = stream.write_all(answer.as_bytes()).await;
                let _ = stream.shutdown().await;
            }
        });
        let transport = Arc::new(HttpTransport::new(HttpConfig {
            url,
            headers: vec![("x-api-key".to_owned(), "secret".to_owned())],
        }));
        let connected = McpClient::connect(transport as Arc<dyn Transport>, quick()).await;
        assert!(connected.is_err());
        assert!(seen.lock().unwrap().is_empty(), "nothing was sent there");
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
            ..ClientOptions::default()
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

/// What a scripted server answers to a method and its parameters.
type Answer = Box<dyn Fn(&str, &Value) -> Result<Value, McpError> + Send + Sync>;

/// A server that answers each request with what a closure says, and remembers the requests.
struct Scripted {
    answer: Answer,
    seen: Mutex<Vec<(String, Value)>>,
    version: Mutex<Option<&'static str>>,
}

impl Scripted {
    fn new(
        answer: impl Fn(&str, &Value) -> Result<Value, McpError> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            answer: Box::new(answer),
            seen: Mutex::default(),
            version: Mutex::default(),
        })
    }

    fn methods(&self) -> Vec<String> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .map(|(m, _)| m.clone())
            .collect()
    }
}

struct ScriptedTransport(Arc<Scripted>);

#[async_trait]
impl Transport for ScriptedTransport {
    async fn request(&self, method: &str, params: Value, _: Duration) -> Result<Value, McpError> {
        self.0
            .seen
            .lock()
            .unwrap()
            .push((method.to_owned(), params.clone()));
        (self.0.answer)(method, &params)
    }
    async fn notify(&self, _: &str, _: Value) -> Result<(), McpError> {
        Ok(())
    }
    fn set_protocol_version(&self, version: &'static str) {
        *self.0.version.lock().unwrap() = Some(version);
    }
    fn take_notifications(&self) -> Option<mpsc::UnboundedReceiver<ServerNotification>> {
        None
    }
    fn is_alive(&self) -> bool {
        true
    }
    async fn close(&self) {}
}

fn discovered(versions: &[&str]) -> Value {
    json!({"resultType": "complete", "supportedVersions": versions, "capabilities": {"tools": {}},
           "ttlMs": 60_000, "cacheScope": "public"})
}

async fn connect_scripted(script: &Arc<Scripted>) -> Result<McpClient, McpError> {
    McpClient::connect(
        Arc::new(ScriptedTransport(Arc::clone(script))),
        ClientOptions::default(),
    )
    .await
}

mod stateless {
    use super::*;

    fn modern_server() -> Arc<Scripted> {
        Scripted::new(|method, params| match method {
            "server/discover" => Ok(discovered(&["2026-07-28", "2025-11-25"])),
            "tools/list" => Ok(
                json!({"resultType": "complete", "ttlMs": 90_000, "cacheScope": "public",
                                      "tools": [tool("peek", true)]}),
            ),
            "tools/call" if params["name"] == "ask" => {
                Ok(json!({"resultType": "input_required", "inputRequests": {}}))
            }
            "tools/call" => Ok(json!({"resultType": "complete",
                                      "content": [{"type": "text", "text": "ran"}]})),
            other => Err(McpError::Protocol(format!("unexpected {other}"))),
        })
    }

    #[tokio::test]
    async fn a_server_that_answers_discover_is_spoken_to_without_a_handshake() {
        let script = modern_server();
        let client = connect_scripted(&script).await.unwrap();
        assert!(client.is_stateless());
        assert_eq!(*script.version.lock().unwrap(), Some("2026-07-28"));

        assert_eq!(client.list_tools().await.unwrap().len(), 1);
        assert_eq!(
            client
                .call_tool("peek", json!({"q": 1}))
                .await
                .unwrap()
                .text,
            "ran"
        );
        // The list said it stays fresh for 90 s.
        assert_eq!(client.refresh_interval(), Some(Duration::from_secs(90)));

        let methods = script.methods();
        assert_eq!(methods, ["server/discover", "tools/list", "tools/call"]);
        assert!(!methods.iter().any(|m| m == "initialize"));
        // Every request names its version, capabilities and client.
        for (method, params) in script.seen.lock().unwrap().iter() {
            let meta = &params["_meta"];
            assert_eq!(
                meta["io.modelcontextprotocol/protocolVersion"], "2026-07-28",
                "{method}"
            );
            assert_eq!(
                meta["io.modelcontextprotocol/clientCapabilities"],
                json!({"extensions": {"io.modelcontextprotocol/tasks": {}}}),
                "{method}"
            );
            assert_eq!(
                meta["io.modelcontextprotocol/clientInfo"]["name"], "procyon",
                "{method}"
            );
        }
    }

    #[tokio::test]
    async fn a_request_for_input_without_a_handler_is_reported_as_a_tool_error() {
        let script = Scripted::new(|method, _| match method {
            "server/discover" => Ok(discovered(&["2026-07-28"])),
            _ => Ok(json!({"resultType": "input_required", "inputRequests": {
                "who": {"method": "elicitation/create", "params": {"message": "name?"}}}})),
        });
        let client = connect_scripted(&script).await.unwrap();
        let error = client.call_tool("ask", json!({})).await.unwrap_err();
        assert!(
            matches!(&error, McpError::Tool(text) if text.contains("more input") && text.contains("elicitation/create")),
            "{error:?}"
        );
        // No elicitation was declared, so the server was not told the client could.
        let seen = script.seen.lock().unwrap();
        let caps = &seen[1].1["_meta"]["io.modelcontextprotocol/clientCapabilities"];
        assert!(caps.get("elicitation").is_none(), "{caps}");
    }

    #[tokio::test]
    async fn a_server_without_discover_gets_the_handshake() {
        for refusal in [
            McpError::Rpc {
                code: -32601,
                message: "no".into(),
                data: None,
            },
            McpError::Rpc {
                code: -32602,
                message: "not initialized".into(),
                data: None,
            },
            McpError::Protocol("the server answered HTTP 404".into()),
            McpError::Timeout,
        ] {
            let script = Scripted::new(move |method, _| match method {
                "server/discover" => Err(refusal.clone()),
                "initialize" => Ok(json!({"protocolVersion": "2025-11-25", "capabilities": {}})),
                other => Err(McpError::Protocol(format!("unexpected {other}"))),
            });
            let client = connect_scripted(&script).await.unwrap();
            assert!(!client.is_stateless());
            assert_eq!(script.methods(), ["server/discover", "initialize"]);
            assert_eq!(*script.version.lock().unwrap(), Some("2025-11-25"));
            // The handshake's requests carry no per-request metadata.
            assert!(script.seen.lock().unwrap()[1].1.get("_meta").is_none());
        }
    }

    #[tokio::test]
    async fn an_unsupported_version_error_picks_a_version_from_its_list_or_refuses() {
        let unsupported = |supported: Value| {
            Scripted::new(move |method, _| match method {
                "server/discover" => Err(McpError::Rpc {
                    code: -32022,
                    message: "Unsupported protocol version".into(),
                    data: Some(json!({"supported": supported, "requested": "2026-07-28"})),
                }),
                "initialize" => Ok(json!({"protocolVersion": "2025-06-18", "capabilities": {}})),
                other => Err(McpError::Protocol(format!("unexpected {other}"))),
            })
        };
        let script = unsupported(json!(["2025-06-18"]));
        assert!(!connect_scripted(&script).await.unwrap().is_stateless());
        assert_eq!(script.methods(), ["server/discover", "initialize"]);

        let error = connect_scripted(&unsupported(json!(["2030-01-01"])))
            .await
            .err()
            .unwrap();
        assert_eq!(
            error,
            McpError::Version(
                "2030-01-01".into(),
                "2026-07-28, 2025-11-25, 2025-06-18, 2025-03-26, 2024-11-05".into()
            )
        );
    }

    #[tokio::test]
    async fn a_discover_result_without_a_known_version_is_refused() {
        let script = Scripted::new(|_, _| Ok(discovered(&["2031-01-01"])));
        let error = connect_scripted(&script).await.err().unwrap();
        assert!(matches!(error, McpError::Version(..)), "{error:?}");
        assert_eq!(script.methods(), ["server/discover"]);
    }

    #[tokio::test]
    async fn a_dead_connection_is_not_retried_with_a_handshake() {
        let script = Scripted::new(|_, _| Err(McpError::Closed));
        assert_eq!(
            connect_scripted(&script).await.err(),
            Some(McpError::Closed)
        );
        assert_eq!(script.methods(), ["server/discover"]);
    }
}

mod stateless_http {
    use sendril_mcp::{HttpConfig, HttpTransport};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    /// The head (lower-cased) and JSON body of every POST the server got.
    type Requests = Arc<Mutex<Vec<(String, Value)>>>;

    async fn serve(listener: TcpListener, requests: Requests) {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let requests = Arc::clone(&requests);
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
                        let length = text[..split]
                            .to_ascii_lowercase()
                            .lines()
                            .find_map(|line| {
                                line.strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                            })
                            .unwrap_or(0);
                        if text[split + 4..].len() >= length {
                            break (
                                text[..split].to_ascii_lowercase(),
                                text[split + 4..].to_owned(),
                            );
                        }
                    }
                };
                let rpc: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                requests.lock().unwrap().push((head, rpc.clone()));
                let id = rpc["id"].clone();
                let (status, result) = match rpc["method"].as_str().unwrap_or_default() {
                    "server/discover" => ("200 OK", Ok(discovered(&["2026-07-28"]))),
                    "tools/list" => (
                        "200 OK",
                        Ok(
                            json!({"resultType": "complete", "ttlMs": 1000, "cacheScope": "private", "tools": [
                            {"name": "sql", "inputSchema": {"type": "object", "properties": {
                                "region": {"type": "string", "x-mcp-header": "Region"},
                                "n": {"type": "integer", "x-mcp-header": "Count"},
                                "query": {"type": "string"}}}},
                            {"name": "broken", "inputSchema": {"type": "object", "properties": {
                                "x": {"type": "number", "x-mcp-header": "X"}}}}]}),
                        ),
                    ),
                    "tools/call" if rpc["params"]["name"] == "old" => (
                        "400 Bad Request",
                        Err(
                            json!({"code": -32022, "message": "Unsupported protocol version",
                                   "data": {"supported": ["2025-06-18"], "requested": "2026-07-28"}}),
                        ),
                    ),
                    _ => (
                        "200 OK",
                        Ok(
                            json!({"resultType": "complete", "content": [{"type": "text", "text": "ok"}]}),
                        ),
                    ),
                };
                let message = match result {
                    Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
                    Err(error) => json!({"jsonrpc": "2.0", "id": id, "error": error}),
                }
                .to_string();
                let response = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{message}",
                    message.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    }

    #[tokio::test]
    async fn every_post_carries_the_headers_of_the_stateless_revision() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let requests: Requests = Arc::default();
        tokio::spawn(serve(listener, Arc::clone(&requests)));

        let transport = Arc::new(HttpTransport::new(HttpConfig {
            url,
            headers: vec![],
        }));
        let client = McpClient::connect(transport as Arc<dyn Transport>, ClientOptions::default())
            .await
            .unwrap();
        assert!(client.is_stateless());
        // `broken` annotates a number, so the whole tool is left out.
        let tools = client.list_tools().await.unwrap();
        assert_eq!(
            tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            ["sql"]
        );
        assert_eq!(client.refresh_interval(), Some(Duration::from_secs(30)));
        client
            .call_tool(
                "sql",
                json!({"region": "us-west1", "n": 42, "query": "select 1"}),
            )
            .await
            .unwrap();
        // A refused version comes back as the error the server sent.
        let error = client.call_tool("old", json!({})).await.unwrap_err();
        assert!(
            matches!(error, McpError::Rpc { code: -32022, .. }),
            "{error:?}"
        );

        let seen = requests.lock().unwrap().clone();
        for (head, body) in &seen {
            assert!(head.contains("mcp-protocol-version: 2026-07-28"), "{head}");
            assert!(!head.contains("mcp-session-id"), "{head}");
            let method = body["method"].as_str().unwrap();
            assert!(head.contains(&format!("mcp-method: {method}")), "{head}");
        }
        let (head, _) = seen
            .iter()
            .find(|(_, body)| body["params"]["name"] == "sql")
            .unwrap();
        assert!(head.contains("mcp-name: sql"), "{head}");
        assert!(head.contains("mcp-param-region: us-west1"), "{head}");
        assert!(head.contains("mcp-param-count: 42"), "{head}");
        assert!(
            !head.contains("query"),
            "only annotated arguments are mirrored: {head}"
        );
    }
}

/// Answers elicitation requests with a fixed name and remembers what it was asked.
struct Elicited {
    asked: Mutex<Vec<(String, Value)>>,
    answer: Option<Value>,
}

#[async_trait]
impl sendril_mcp::InputHandler for Elicited {
    fn capabilities(&self) -> sendril_mcp::InputCapabilities {
        sendril_mcp::InputCapabilities {
            elicitation: true,
            ..sendril_mcp::InputCapabilities::default()
        }
    }
    async fn handle(&self, method: &str, params: &Value) -> Option<Value> {
        self.asked
            .lock()
            .unwrap()
            .push((method.to_owned(), params.clone()));
        self.answer.clone()
    }
}

async fn connect_with_input(
    script: &Arc<Scripted>,
    handler: &Arc<Elicited>,
) -> Result<McpClient, McpError> {
    McpClient::connect_with(
        Arc::new(ScriptedTransport(Arc::clone(script))),
        ClientOptions::default(),
        sendril_mcp::Setup {
            input: Some(Arc::clone(handler) as Arc<dyn sendril_mcp::InputHandler>),
            ..sendril_mcp::Setup::default()
        },
    )
    .await
}

mod multi_round_trip {
    use super::*;

    fn handler(answer: Option<Value>) -> Arc<Elicited> {
        Arc::new(Elicited {
            asked: Mutex::default(),
            answer,
        })
    }

    #[tokio::test]
    async fn the_call_is_repeated_with_the_answers_and_the_state_the_server_handed_back() {
        let script = Scripted::new(|method, params| match method {
            "server/discover" => Ok(discovered(&["2026-07-28"])),
            "tools/call" if params.get("inputResponses").is_none() => Ok(json!({
                "resultType": "input_required",
                "requestState": "opaque-1",
                "inputRequests": {"who": {"method": "elicitation/create",
                                          "params": {"message": "GitHub login?"}}}})),
            "tools/call" => Ok(
                json!({"resultType": "complete", "content": [{"type": "text",
                "text": format!("hello {}", params["inputResponses"]["who"]["content"]["name"])}]}),
            ),
            other => Err(McpError::Protocol(format!("unexpected {other}"))),
        });
        let who = handler(Some(
            json!({"action": "accept", "content": {"name": "octocat"}}),
        ));
        let client = connect_with_input(&script, &who).await.unwrap();
        let outcome = client.call_tool("greet", json!({"a": 1})).await.unwrap();
        assert_eq!(outcome.text, "hello \"octocat\"");

        assert_eq!(who.asked.lock().unwrap()[0].0, "elicitation/create");
        let seen = script.seen.lock().unwrap();
        let calls: Vec<&Value> = seen
            .iter()
            .filter(|(m, _)| m == "tools/call")
            .map(|(_, p)| p)
            .collect();
        assert_eq!(calls.len(), 2);
        // The retry repeats the call, echoes the state untouched and adds the answers.
        assert_eq!(calls[1]["name"], "greet");
        assert_eq!(calls[1]["arguments"], json!({"a": 1}));
        assert_eq!(calls[1]["requestState"], "opaque-1");
        assert!(calls[0].get("requestState").is_none() && calls[0].get("inputResponses").is_none());
        // The elicitation capability was declared to the server.
        assert!(
            calls[0]["_meta"]["io.modelcontextprotocol/clientCapabilities"]["elicitation"]
                .is_object()
        );
    }

    #[tokio::test]
    async fn a_state_only_result_is_retried_without_answers_and_a_declining_host_ends_the_call() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&calls);
        let script = Scripted::new(move |method, params| match method {
            "server/discover" => Ok(discovered(&["2026-07-28"])),
            _ if counted.fetch_add(1, Ordering::SeqCst) == 0 => {
                Ok(json!({"resultType": "input_required", "requestState": "shed"}))
            }
            _ => {
                assert!(params.get("inputResponses").is_none(), "{params}");
                assert_eq!(params["requestState"], "shed");
                Ok(json!({"resultType": "complete", "content": [{"type": "text", "text": "ok"}]}))
            }
        });
        let client = connect_scripted(&script).await.unwrap();
        assert_eq!(client.call_tool("t", json!({})).await.unwrap().text, "ok");

        let asking = Scripted::new(|method, _| match method {
            "server/discover" => Ok(discovered(&["2026-07-28"])),
            _ => Ok(json!({"resultType": "input_required", "inputRequests": {
                "k": {"method": "elicitation/create", "params": {}}}})),
        });
        let declining = handler(None);
        let client = connect_with_input(&asking, &declining).await.unwrap();
        let error = client.call_tool("t", json!({})).await.unwrap_err();
        assert!(matches!(error, McpError::Tool(_)), "{error:?}");
        // Asked once, then given up: no endless retrying.
        assert_eq!(
            asking
                .methods()
                .iter()
                .filter(|m| *m == "tools/call")
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn a_server_that_never_stops_asking_is_cut_off() {
        let script = Scripted::new(|method, _| match method {
            "server/discover" => Ok(discovered(&["2026-07-28"])),
            _ => Ok(json!({"resultType": "input_required", "requestState": "again"})),
        });
        let client = connect_scripted(&script).await.unwrap();
        let error = client.call_tool("t", json!({})).await.unwrap_err();
        assert!(
            matches!(&error, McpError::Tool(text) if text.contains("kept asking")),
            "{error:?}"
        );
        assert_eq!(
            script
                .methods()
                .iter()
                .filter(|m| *m == "tools/call")
                .count(),
            8
        );
    }
}

mod tasks {
    use super::*;

    /// A server that turns `tools/call` into a task finishing after `polls` polls.
    fn task_server(polls: usize, end: &'static str) -> Arc<Scripted> {
        let seen_polls = Arc::new(AtomicUsize::new(0));
        Scripted::new(move |method, params| match method {
            "server/discover" => Ok(discovered(&["2026-07-28"])),
            "tools/call" => Ok(
                json!({"resultType": "task", "taskId": "t-1", "status": "working",
                                      "pollIntervalMs": 100, "ttlMs": null,
                                      "createdAt": "x", "lastUpdatedAt": "x"}),
            ),
            "tasks/get" => {
                assert_eq!(params["taskId"], "t-1");
                if seen_polls.fetch_add(1, Ordering::SeqCst) + 1 < polls {
                    return Ok(
                        json!({"resultType": "complete", "taskId": "t-1", "status": "working",
                                     "pollIntervalMs": 100}),
                    );
                }
                Ok(match end {
                    "completed" => {
                        json!({"resultType": "complete", "status": "completed", "taskId": "t-1",
                        "result": {"content": [{"type": "text", "text": "built"}]}})
                    }
                    "failed" => {
                        json!({"resultType": "complete", "status": "failed", "taskId": "t-1",
                        "error": {"code": -32000, "message": "build broke"}})
                    }
                    _ => json!({"resultType": "complete", "status": "cancelled", "taskId": "t-1",
                        "statusMessage": "stopped by the server"}),
                })
            }
            other => Err(McpError::Protocol(format!("unexpected {other}"))),
        })
    }

    #[tokio::test]
    async fn a_task_is_polled_until_it_completes_and_its_result_is_the_calls_result() {
        let script = task_server(3, "completed");
        let client = connect_scripted(&script).await.unwrap();
        assert_eq!(
            client.call_tool("build", json!({})).await.unwrap().text,
            "built"
        );
        assert_eq!(
            script
                .methods()
                .iter()
                .filter(|m| *m == "tasks/get")
                .count(),
            3
        );
        assert!(!script.methods().iter().any(|m| m == "tasks/cancel"));
    }

    #[tokio::test]
    async fn a_failed_or_cancelled_task_is_an_error() {
        let failed = connect_scripted(&task_server(1, "failed")).await.unwrap();
        let error = failed.call_tool("build", json!({})).await.unwrap_err();
        assert_eq!(
            error,
            McpError::Rpc {
                code: -32000,
                message: "build broke".into(),
                data: None
            }
        );
        let cancelled = connect_scripted(&task_server(1, "cancelled"))
            .await
            .unwrap();
        let error = cancelled.call_tool("build", json!({})).await.unwrap_err();
        assert!(
            matches!(&error, McpError::Tool(t) if t.contains("stopped by the server")),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn a_task_that_needs_input_gets_it_through_tasks_update() {
        let polls = Arc::new(AtomicUsize::new(0));
        let script = Scripted::new(move |method, params| match method {
            "server/discover" => Ok(discovered(&["2026-07-28"])),
            "tools/call" => Ok(
                json!({"resultType": "task", "taskId": "t-2", "status": "working", "pollIntervalMs": 100}),
            ),
            "tasks/get" if polls.fetch_add(1, Ordering::SeqCst) == 0 => Ok(json!({
                "resultType": "complete", "status": "input_required", "taskId": "t-2",
                "inputRequests": {"ok": {"method": "elicitation/create", "params": {"message": "deploy?"}}}})),
            "tasks/get" => Ok(
                json!({"resultType": "complete", "status": "completed", "taskId": "t-2",
                "result": {"content": [{"type": "text", "text": "deployed"}]}}),
            ),
            "tasks/update" => {
                assert_eq!(params["taskId"], "t-2");
                assert_eq!(params["inputResponses"]["ok"]["action"], "accept");
                Ok(json!({"resultType": "complete"}))
            }
            other => Err(McpError::Protocol(format!("unexpected {other}"))),
        });
        let yes = Arc::new(Elicited {
            asked: Mutex::default(),
            answer: Some(json!({"action": "accept"})),
        });
        let client = connect_with_input(&script, &yes).await.unwrap();
        assert_eq!(
            client.call_tool("deploy", json!({})).await.unwrap().text,
            "deployed"
        );
        assert!(script.methods().iter().any(|m| m == "tasks/update"));
    }

    #[tokio::test]
    async fn a_caller_that_stops_waiting_cancels_the_task() {
        // The task never ends.
        let script = Scripted::new(|method, _| match method {
            "server/discover" => Ok(discovered(&["2026-07-28"])),
            "tools/call" => Ok(
                json!({"resultType": "task", "taskId": "t-3", "status": "working", "pollIntervalMs": 100}),
            ),
            "tasks/get" => {
                Ok(json!({"resultType": "complete", "status": "working", "taskId": "t-3"}))
            }
            "tasks/cancel" => Ok(json!({"resultType": "complete"})),
            other => Err(McpError::Protocol(format!("unexpected {other}"))),
        });
        let client = connect_scripted(&script).await.unwrap();
        let stopped = tokio::time::timeout(
            Duration::from_millis(350),
            client.call_tool("long", json!({})),
        )
        .await;
        assert!(stopped.is_err(), "the call should still be waiting");
        for _ in 0..50 {
            if script.methods().iter().any(|m| m == "tasks/cancel") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let seen = script.seen.lock().unwrap();
        let cancel = seen
            .iter()
            .find(|(m, _)| m == "tasks/cancel")
            .expect("the task was cancelled");
        assert_eq!(cancel.1["taskId"], "t-3");
    }

    #[tokio::test]
    async fn a_task_that_outlives_the_limit_times_out_and_is_cancelled() {
        let script = Scripted::new(|method, _| match method {
            "server/discover" => Ok(discovered(&["2026-07-28"])),
            "tools/call" => {
                Ok(json!({"resultType": "task", "taskId": "t-4", "pollIntervalMs": 100}))
            }
            "tasks/get" => {
                Ok(json!({"resultType": "complete", "status": "working", "taskId": "t-4"}))
            }
            _ => Ok(json!({"resultType": "complete"})),
        });
        let client = McpClient::connect(
            Arc::new(ScriptedTransport(Arc::clone(&script))),
            ClientOptions {
                task_timeout: Duration::from_millis(250),
                ..ClientOptions::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(
            client.call_tool("long", json!({})).await,
            Err(McpError::Timeout)
        );
        for _ in 0..50 {
            if script.methods().iter().any(|m| m == "tasks/cancel") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(script.methods().iter().any(|m| m == "tasks/cancel"));
    }
}

mod era_and_subscription {
    use super::*;
    use sendril_mcp::{Era, Setup};

    #[tokio::test]
    async fn a_remembered_era_skips_the_probe() {
        let handshake = Scripted::new(|method, _| match method {
            "initialize" => Ok(json!({"protocolVersion": "2025-11-25", "capabilities": {}})),
            other => Err(McpError::Protocol(format!("unexpected {other}"))),
        });
        let client = McpClient::connect_with(
            Arc::new(ScriptedTransport(Arc::clone(&handshake))),
            ClientOptions::default(),
            Setup {
                era: Some(Era::Handshake),
                ..Setup::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(client.era(), Era::Handshake);
        assert_eq!(handshake.methods(), ["initialize"]);

        let stateless = Scripted::new(|method, _| match method {
            "tools/list" => Ok(json!({"resultType": "complete", "tools": []})),
            other => Err(McpError::Protocol(format!("unexpected {other}"))),
        });
        let client = McpClient::connect_with(
            Arc::new(ScriptedTransport(Arc::clone(&stateless))),
            ClientOptions::default(),
            Setup {
                era: Some(Era::Stateless),
                ..Setup::default()
            },
        )
        .await
        .unwrap();
        assert!(client.is_stateless());
        client.list_tools().await.unwrap();
        assert_eq!(stateless.methods(), ["tools/list"]);
        assert_eq!(*stateless.version.lock().unwrap(), Some("2026-07-28"));
    }

    #[tokio::test]
    async fn a_reconnect_does_not_probe_again() {
        // Every connection gets its own script; a script can be cut off from outside.
        type Made = Mutex<Vec<(Arc<Scripted>, Arc<AtomicBool>)>>;
        let scripts: Arc<Made> = Arc::default();
        let made = Arc::clone(&scripts);
        let factory: TransportFactory = Arc::new(move || {
            let alive = Arc::new(AtomicBool::new(true));
            let script = Scripted::new(|method, _| match method {
                "initialize" => Ok(json!({"protocolVersion": "2025-06-18", "capabilities": {}})),
                "tools/list" => Ok(json!({"tools": [tool("a", true)]})),
                // A server with a handshake that has never heard of discovery.
                other => Err(McpError::Protocol(format!("unexpected {other}"))),
            });
            made.lock()
                .unwrap()
                .push((Arc::clone(&script), Arc::clone(&alive)));
            let transport: Arc<dyn Transport> =
                Arc::new(Switchable::new(ScriptedTransport(script), alive));
            Box::pin(async move { Ok(transport) })
        });
        let registry = Arc::new(SourceRegistry::new());
        let handle = spawn_source(
            "srv",
            true,
            factory,
            Arc::clone(&registry),
            Policy {
                backoff: Duration::from_millis(10),
                ..Policy::default()
            },
        );
        wait_for(handle.watch(), |status| {
            matches!(status, SourceStatus::Connected { .. })
        })
        .await;
        let (first, first_alive) = scripts.lock().unwrap()[0].clone();
        assert_eq!(
            first.methods()[0],
            "server/discover",
            "the first connection probes"
        );

        first_alive.store(false, Ordering::SeqCst);
        for _ in 0..100 {
            if scripts.lock().unwrap().len() >= 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let second = Arc::clone(&scripts.lock().unwrap()[1].0);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(second.methods()[0], "initialize", "{:?}", second.methods());
        assert!(!second.methods().iter().any(|m| m == "server/discover"));
        handle.shutdown().await;
    }

    /// A transport that can be switched off from outside, to make a connection drop.
    struct Switchable {
        inner: ScriptedTransport,
        alive: Arc<AtomicBool>,
        /// Kept so the notification channel stays open while the connection lives.
        quiet: (
            mpsc::UnboundedSender<ServerNotification>,
            Mutex<Option<mpsc::UnboundedReceiver<ServerNotification>>>,
        ),
    }

    impl Switchable {
        fn new(inner: ScriptedTransport, alive: Arc<AtomicBool>) -> Self {
            let (sender, receiver) = mpsc::unbounded_channel();
            Self {
                inner,
                alive,
                quiet: (sender, Mutex::new(Some(receiver))),
            }
        }
    }

    #[async_trait]
    impl Transport for Switchable {
        async fn request(
            &self,
            method: &str,
            params: Value,
            timeout: Duration,
        ) -> Result<Value, McpError> {
            self.inner.request(method, params, timeout).await
        }
        async fn notify(&self, method: &str, params: Value) -> Result<(), McpError> {
            self.inner.notify(method, params).await
        }
        fn take_notifications(&self) -> Option<mpsc::UnboundedReceiver<ServerNotification>> {
            self.quiet.1.lock().unwrap().take()
        }
        fn is_alive(&self) -> bool {
            self.alive.load(Ordering::SeqCst)
        }
        async fn close(&self) {
            self.alive.store(false, Ordering::SeqCst);
        }
    }

    #[tokio::test]
    async fn a_stateless_connection_opens_a_subscription_and_trusts_an_acknowledgement() {
        let script = Scripted::new(|method, _| match method {
            "server/discover" => Ok(discovered(&["2026-07-28"])),
            "subscriptions/listen" => Ok(json!({"resultType": "complete"})),
            other => Err(McpError::Protocol(format!("unexpected {other}"))),
        });
        let client = McpClient::connect_with(
            Arc::new(ScriptedTransport(Arc::clone(&script))),
            ClientOptions::default(),
            Setup {
                listen: true,
                ..Setup::default()
            },
        )
        .await
        .unwrap();
        for _ in 0..50 {
            if script.methods().iter().any(|m| m == "subscriptions/listen") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        {
            let seen = script.seen.lock().unwrap();
            let (_, params) = seen
                .iter()
                .find(|(m, _)| m == "subscriptions/listen")
                .expect("listening");
            assert_eq!(params["notifications"], json!({"toolsListChanged": true}));
            assert_eq!(
                params["_meta"]["io.modelcontextprotocol/protocolVersion"],
                "2026-07-28"
            );
        }
        // Until the server agrees, the list is checked when it goes stale (at least every 30 s)…
        assert_eq!(client.refresh_interval(), Some(Duration::from_secs(60)));
        client.observe(&ServerNotification {
            method: "notifications/subscriptions/acknowledged".into(),
            params: json!({"notifications": {"promptsListChanged": true}}),
        });
        assert_eq!(
            client.refresh_interval(),
            Some(Duration::from_secs(60)),
            "no tool list changes agreed"
        );
        // …and once it agrees to push them, only now and then.
        client.observe(&ServerNotification {
            method: "notifications/subscriptions/acknowledged".into(),
            params: json!({"notifications": {"toolsListChanged": true}}),
        });
        assert_eq!(client.refresh_interval(), Some(Duration::from_secs(300)));
        client.close().await;
    }
}

mod pushed_list_changes {
    use sendril_mcp::{StdioConfig, StdioTransport};

    use super::*;

    /// A stateless server in shell. It answers by method, so the order of the client's requests does
    /// not matter; one second after it is asked to listen it adds a tool and says so.
    fn server(flag: &std::path::Path) -> String {
        format!(
            r#"
FLAG='{flag}'
while read line; do
  id=$(echo "$line" | sed 's/.*"id":\([0-9]*\).*/\1/')
  case "$line" in
    *server/discover*)
      echo '{{"jsonrpc":"2.0","id":'$id',"result":{{"resultType":"complete","supportedVersions":["2026-07-28"],"capabilities":{{}},"ttlMs":3600000,"cacheScope":"public"}}}}' ;;
    *tools/list*)
      if [ -f "$FLAG" ]; then tools='{{"name":"a","inputSchema":{{"type":"object"}}}},{{"name":"b","inputSchema":{{"type":"object"}}}}'; else tools='{{"name":"a","inputSchema":{{"type":"object"}}}}'; fi
      echo '{{"jsonrpc":"2.0","id":'$id',"result":{{"resultType":"complete","ttlMs":3600000,"cacheScope":"public","tools":['"$tools"']}}}}' ;;
    *subscriptions/listen*)
      echo '{{"jsonrpc":"2.0","method":"notifications/subscriptions/acknowledged","params":{{"_meta":{{"io.modelcontextprotocol/subscriptionId":'$id'}},"notifications":{{"toolsListChanged":true}}}}}}'
      ( sleep 1; touch "$FLAG"; echo '{{"jsonrpc":"2.0","method":"notifications/tools/list_changed","params":{{"_meta":{{"io.modelcontextprotocol/subscriptionId":'$id'}}}}}}' ) & ;;
  esac
done
"#,
            flag = flag.display()
        )
    }

    #[tokio::test]
    async fn the_server_pushes_a_list_change_over_the_subscription_and_the_tools_are_refreshed() {
        let dir = tempfile::tempdir().unwrap();
        let script = server(&dir.path().join("changed"));
        let factory: TransportFactory = Arc::new(move || {
            let script = script.clone();
            Box::pin(async move {
                let transport: Arc<dyn Transport> =
                    Arc::new(StdioTransport::spawn(&StdioConfig {
                        command: "sh".to_owned(),
                        args: vec!["-c".to_owned(), script],
                        env: vec![],
                        cwd: None,
                    })?);
                Ok(transport)
            })
        });
        let registry = Arc::new(SourceRegistry::new());
        let handle = spawn_source(
            "srv",
            true,
            factory,
            Arc::clone(&registry),
            Policy::default(),
        );
        wait_for(handle.watch(), |status| {
            matches!(status, SourceStatus::Connected { tools: 1 })
        })
        .await;
        // The list stays fresh for an hour, so only the push can explain the second tool.
        wait_for(handle.watch(), |status| {
            matches!(status, SourceStatus::Connected { tools: 2 })
        })
        .await;
        handle.shutdown().await;
    }
}
