//! In-process Dropbox API v2 fixture for tests (task 0509): an ephemeral loopback server speaking
//! enough of `list_folder`, `get_metadata`, `create_folder_v2`, `move_v2`, `copy_v2`,
//! `delete_v2`, `download`, `upload` and upload sessions to run
//! [`crate::DropboxFileSystemProvider`] end to end, with no network and no real credentials.
//! The RPC and content hosts are the same origin. Tokens are not validated beyond being present.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::ContentHasher;

/// A request the fixture saw, for assertions.
#[derive(Debug, Clone)]
pub struct CapturedRequest {
    /// The endpoint, such as `files/list_folder`.
    pub endpoint: String,
    /// Whether an `Authorization: Bearer ...` header came with it.
    pub bearer: bool,
}

struct Item {
    display: String,
    is_folder: bool,
    content: Vec<u8>,
    id: String,
}

struct Session {
    data: Vec<u8>,
}

#[derive(Default)]
struct Store {
    /// Keyed by lower-case path, as Dropbox compares paths.
    items: BTreeMap<String, Item>,
    sessions: HashMap<String, Session>,
    deleted: Vec<String>,
    requests: Vec<CapturedRequest>,
    next: u64,
    page_limit: Option<usize>,
    throttle: VecDeque<u16>,
}

impl Store {
    fn next_id(&mut self) -> String {
        self.next += 1;
        format!("id:{:06}", self.next)
    }

    /// Adds an item and any missing parent folders.
    fn put(&mut self, path: &str, is_folder: bool, content: Vec<u8>) {
        let mut built = String::new();
        let segments: Vec<&str> = path
            .split('/')
            .filter(|segment| !segment.is_empty())
            .collect();
        for (index, segment) in segments.iter().enumerate() {
            built.push('/');
            built.push_str(segment);
            let last = index + 1 == segments.len();
            let key = built.to_lowercase();
            if last {
                let id = match self.items.get(&key) {
                    Some(existing) => existing.id.clone(),
                    None => self.next_id(),
                };
                self.items.insert(
                    key,
                    Item {
                        display: built.clone(),
                        is_folder,
                        content: content.clone(),
                        id,
                    },
                );
            } else if !self.items.contains_key(&key) {
                let id = self.next_id();
                self.items.insert(
                    key,
                    Item {
                        display: built.clone(),
                        is_folder: true,
                        content: Vec::new(),
                        id,
                    },
                );
            }
        }
    }

    fn descendants(&self, key: &str) -> Vec<String> {
        let prefix = format!("{key}/");
        self.items
            .keys()
            .filter(|candidate| candidate.starts_with(&prefix))
            .cloned()
            .collect()
    }
}

/// A running fixture.
pub struct DropboxFixture {
    base: String,
    store: Arc<Mutex<Store>>,
    shutdown: watch::Sender<bool>,
}

impl Drop for DropboxFixture {
    fn drop(&mut self) {
        let _ = self.shutdown.send(true);
    }
}

impl DropboxFixture {
    /// Starts the fixture on an ephemeral loopback port.
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("binding an ephemeral loopback port must succeed");
        let addr = listener
            .local_addr()
            .expect("a bound listener has a local address");
        let store = Arc::new(Mutex::new(Store::default()));
        let (shutdown, mut shutdown_rx) = watch::channel(false);
        let serving = store.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else { continue };
                        let store = serving.clone();
                        tokio::spawn(async move {
                            let _ = serve_one(stream, store).await;
                        });
                    }
                    _ = shutdown_rx.changed() => break,
                }
            }
        });
        Self {
            base: format!("http://{addr}"),
            store,
            shutdown,
        }
    }

    /// `http://127.0.0.1:<port>`, for [`crate::DropboxConfig::for_tests`].
    #[must_use]
    pub fn base_url(&self) -> String {
        self.base.clone()
    }

    fn store(&self) -> std::sync::MutexGuard<'_, Store> {
        self.store
            .lock()
            .expect("fixture store mutex is never poisoned")
    }

    /// Creates a folder (and its parents).
    pub fn create_folder(&self, path: &str) {
        self.store().put(path, true, Vec::new());
    }

    /// Creates a file (and its parents).
    pub fn create_file(&self, path: &str, content: &[u8]) {
        self.store().put(path, false, content.to_vec());
    }

    /// The bytes of a stored file.
    pub fn content_of(&self, path: &str) -> Option<Vec<u8>> {
        self.store()
            .items
            .get(&path.to_lowercase())
            .filter(|item| !item.is_folder)
            .map(|item| item.content.clone())
    }

    /// Whether anything exists at `path`.
    pub fn exists(&self, path: &str) -> bool {
        self.store().items.contains_key(&path.to_lowercase())
    }

    /// Whether `path` was removed with `delete_v2`.
    pub fn was_deleted(&self, path: &str) -> bool {
        let wanted = path.to_lowercase();
        self.store()
            .deleted
            .iter()
            .any(|deleted| deleted.to_lowercase() == wanted)
    }

    /// Lets a listing answer at most `limit` entries per page, to exercise paging.
    pub fn set_page_limit(&self, limit: usize) {
        self.store().page_limit = Some(limit);
    }

    /// Answers the next API request with `status` (429 or 503).
    pub fn queue_throttle(&self, status: u16) {
        self.store().throttle.push_back(status);
    }

    /// Requests seen so far.
    pub fn requests(&self) -> Vec<CapturedRequest> {
        self.store().requests.clone()
    }
}

struct Request {
    endpoint: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Response {
    fn json(value: &serde_json::Value) -> Self {
        Self {
            status: 200,
            headers: vec![("Content-Type".to_owned(), "application/json".to_owned())],
            body: value.to_string().into_bytes(),
        }
    }

    fn api_error(summary: &str) -> Self {
        Self {
            status: 409,
            headers: vec![("Content-Type".to_owned(), "application/json".to_owned())],
            body: serde_json::json!({ "error_summary": summary })
                .to_string()
                .into_bytes(),
        }
    }
}

async fn serve_one(
    mut stream: tokio::net::TcpStream,
    store: Arc<Mutex<Store>>,
) -> std::io::Result<()> {
    let request = read_request(&mut stream).await?;
    let response = {
        let mut store = store.lock().expect("fixture store mutex is never poisoned");
        handle(&request, &mut store)
    };
    write_response(&mut stream, &response).await
}

async fn read_request(stream: &mut tokio::net::TcpStream) -> std::io::Result<Request> {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 16 * 1024];
    let header_end = loop {
        if let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            break position + 4;
        }
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            break buffer.len();
        }
        buffer.extend_from_slice(&chunk[..read]);
    };
    let header_text = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
    let mut lines = header_text.split("\r\n");
    let request_line = lines.next().unwrap_or_default();
    let target = request_line.split(' ').nth(1).unwrap_or_default();
    let endpoint = target
        .split('?')
        .next()
        .unwrap_or_default()
        .trim_start_matches("/2/")
        .to_owned();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    let content_length: usize = headers
        .get("content-length")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let mut body = buffer[header_end.min(buffer.len())..].to_vec();
    while body.len() < content_length {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..read]);
    }
    body.truncate(content_length);
    Ok(Request {
        endpoint,
        headers,
        body,
    })
}

async fn write_response(
    stream: &mut tokio::net::TcpStream,
    response: &Response,
) -> std::io::Result<()> {
    let reason = match response.status {
        200 => "OK",
        206 => "Partial Content",
        409 => "Conflict",
        _ => "Status",
    };
    let mut out = format!(
        "HTTP/1.1 {} {reason}\r\nConnection: close\r\nContent-Length: {}\r\n",
        response.status,
        response.body.len()
    );
    for (name, value) in &response.headers {
        out.push_str(&format!("{name}: {value}\r\n"));
    }
    out.push_str("\r\n");
    stream.write_all(out.as_bytes()).await?;
    stream.write_all(&response.body).await?;
    stream.flush().await
}

fn metadata(item: &Item) -> serde_json::Value {
    let name = item.display.rsplit('/').next().unwrap_or_default();
    if item.is_folder {
        return serde_json::json!({
            ".tag": "folder", "name": name, "path_display": item.display, "id": item.id,
        });
    }
    let mut hasher = ContentHasher::new();
    hasher.update(&item.content);
    serde_json::json!({
        ".tag": "file",
        "name": name,
        "path_display": item.display,
        "id": item.id,
        "size": item.content.len(),
        "client_modified": "2026-01-01T00:00:00Z",
        "server_modified": "2026-01-01T00:00:00Z",
        "content_hash": hasher.finalize(),
    })
}

/// The argument of a content call: the `Dropbox-API-Arg` header for downloads and uploads.
fn header_arg(request: &Request) -> serde_json::Value {
    request
        .headers
        .get("dropbox-api-arg")
        .and_then(|value| serde_json::from_str(value).ok())
        .unwrap_or_default()
}

fn body_json(request: &Request) -> serde_json::Value {
    serde_json::from_slice(&request.body).unwrap_or_default()
}

fn key_of(path: &str) -> String {
    path.trim_end_matches('/').to_lowercase()
}

fn handle(request: &Request, store: &mut Store) -> Response {
    store.requests.push(CapturedRequest {
        endpoint: request.endpoint.clone(),
        bearer: request
            .headers
            .get("authorization")
            .is_some_and(|value| value.starts_with("Bearer ")),
    });
    if !request.headers.contains_key("authorization") {
        return Response {
            status: 401,
            headers: Vec::new(),
            body: Vec::new(),
        };
    }
    if let Some(status) = store.throttle.pop_front() {
        return Response {
            status,
            headers: vec![("Retry-After".to_owned(), "0".to_owned())],
            body: Vec::new(),
        };
    }
    match request.endpoint.as_str() {
        "files/list_folder" => list_folder(request, store),
        "files/list_folder/continue" => list_continue(request, store),
        "files/get_metadata" => {
            let path = body_json(request)["path"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            store.items.get(&key_of(&path)).map_or_else(
                || Response::api_error("path/not_found/.."),
                |item| Response::json(&metadata(item)),
            )
        }
        "files/create_folder_v2" => {
            let path = body_json(request)["path"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            if store.items.contains_key(&key_of(&path)) {
                return Response::api_error("path/conflict/folder/..");
            }
            store.put(&path, true, Vec::new());
            Response::json(
                &serde_json::json!({ "metadata": metadata(&store.items[&key_of(&path)]) }),
            )
        }
        "files/move_v2" => relocate(request, store, true),
        "files/copy_v2" => relocate(request, store, false),
        "files/delete_v2" => {
            let path = body_json(request)["path"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            let key = key_of(&path);
            let Some(item) = store.items.remove(&key) else {
                return Response::api_error("path_lookup/not_found/..");
            };
            for descendant in store.descendants(&key) {
                store.items.remove(&descendant);
            }
            store.deleted.push(item.display.clone());
            Response::json(&serde_json::json!({ "metadata": metadata(&item) }))
        }
        "files/download" => download(request, store),
        "files/upload" => upload(request, store),
        "files/upload_session/start" => {
            let id = format!("session-{}", store.next_id());
            store.sessions.insert(
                id.clone(),
                Session {
                    data: request.body.clone(),
                },
            );
            Response::json(&serde_json::json!({ "session_id": id }))
        }
        "files/upload_session/append_v2" => {
            let arg = header_arg(request);
            let id = arg["cursor"]["session_id"].as_str().unwrap_or_default();
            let offset = arg["cursor"]["offset"].as_u64().unwrap_or(u64::MAX);
            let Some(session) = store.sessions.get_mut(id) else {
                return Response::api_error("lookup_failed/not_found/..");
            };
            if offset != session.data.len() as u64 {
                return Response::api_error("lookup_failed/incorrect_offset/..");
            }
            session.data.extend_from_slice(&request.body);
            Response::json(&serde_json::json!({}))
        }
        "files/upload_session/finish" => {
            let arg = header_arg(request);
            let id = arg["cursor"]["session_id"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            let offset = arg["cursor"]["offset"].as_u64().unwrap_or(u64::MAX);
            let Some(mut session) = store.sessions.remove(&id) else {
                return Response::api_error("lookup_failed/not_found/..");
            };
            if offset != session.data.len() as u64 {
                return Response::api_error("lookup_failed/incorrect_offset/..");
            }
            session.data.extend_from_slice(&request.body);
            commit(store, &arg["commit"], session.data)
        }
        _ => Response {
            status: 404,
            headers: Vec::new(),
            body: Vec::new(),
        },
    }
}

fn list_folder(request: &Request, store: &Store) -> Response {
    let body = body_json(request);
    let path = body["path"].as_str().unwrap_or_default();
    let key = key_of(path);
    if !key.is_empty() {
        match store.items.get(&key) {
            None => return Response::api_error("path/not_found/.."),
            Some(item) if !item.is_folder => return Response::api_error("path/not_folder/.."),
            Some(_) => {}
        }
    }
    let limit = body["limit"].as_u64().map_or(2000, |limit| limit as usize);
    page_of(store, &key, 0, limit)
}

fn list_continue(request: &Request, store: &Store) -> Response {
    let cursor = body_json(request)["cursor"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let Some((key, offset)) = cursor.split_once('\u{1}') else {
        return Response::api_error("reset/..");
    };
    page_of(store, key, offset.parse().unwrap_or(0), 2000)
}

fn page_of(store: &Store, key: &str, offset: usize, requested: usize) -> Response {
    let children: Vec<&Item> = store
        .items
        .iter()
        .filter(|(candidate, _)| {
            let parent = candidate.rsplit_once('/').map_or("", |(parent, _)| parent);
            parent == key
        })
        .map(|(_, item)| item)
        .collect();
    let limit = store.page_limit.map_or(requested, |cap| cap.min(requested));
    let end = (offset + limit).min(children.len());
    let entries: Vec<_> = children[offset.min(end)..end]
        .iter()
        .map(|item| metadata(item))
        .collect();
    let has_more = end < children.len();
    Response::json(&serde_json::json!({
        "entries": entries,
        "cursor": format!("{key}\u{1}{end}"),
        "has_more": has_more,
    }))
}

fn relocate(request: &Request, store: &mut Store, remove_source: bool) -> Response {
    let body = body_json(request);
    let from = key_of(body["from_path"].as_str().unwrap_or_default());
    let to_path = body["to_path"].as_str().unwrap_or_default().to_owned();
    let to = key_of(&to_path);
    if !store.items.contains_key(&from) {
        return Response::api_error("from_lookup/not_found/..");
    }
    if store.items.contains_key(&to) {
        return Response::api_error("to/conflict/file/..");
    }
    let mut moving = vec![from.clone()];
    moving.extend(store.descendants(&from));
    for old_key in moving {
        let Some(item) = store.items.get(&old_key) else {
            continue;
        };
        let suffix = &old_key[from.len()..];
        let new_path = format!("{to_path}{suffix}");
        let (is_folder, content) = (item.is_folder, item.content.clone());
        if remove_source {
            store.items.remove(&old_key);
        }
        store.put(&new_path, is_folder, content);
    }
    Response::json(&serde_json::json!({ "metadata": metadata(&store.items[&to]) }))
}

fn download(request: &Request, store: &Store) -> Response {
    let path = header_arg(request)["path"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let Some(item) = store.items.get(&key_of(&path)) else {
        return Response::api_error("path/not_found/..");
    };
    if item.is_folder {
        return Response::api_error("path/not_file/..");
    }
    let content = &item.content;
    let Some(range) = request
        .headers
        .get("range")
        .and_then(|value| value.strip_prefix("bytes="))
    else {
        return Response {
            status: 200,
            headers: Vec::new(),
            body: content.clone(),
        };
    };
    let (start, end) = range.split_once('-').unwrap_or((range, ""));
    let start: usize = start.parse().unwrap_or(0);
    if start >= content.len() {
        return Response {
            status: 416,
            headers: Vec::new(),
            body: Vec::new(),
        };
    }
    let end = end
        .parse::<usize>()
        .map_or(content.len() - 1, |end| end.min(content.len() - 1));
    Response {
        status: 206,
        headers: Vec::new(),
        body: content[start..=end].to_vec(),
    }
}

fn upload(request: &Request, store: &mut Store) -> Response {
    let arg = header_arg(request);
    commit(store, &arg, request.body.clone())
}

fn commit(store: &mut Store, arg: &serde_json::Value, data: Vec<u8>) -> Response {
    let path = arg["path"].as_str().unwrap_or_default().to_owned();
    let key = key_of(&path);
    let overwrite = arg["mode"].as_str() == Some("overwrite")
        || arg["mode"][".tag"].as_str() == Some("overwrite");
    if let Some(existing) = store.items.get(&key) {
        if existing.is_folder {
            return Response::api_error("path/conflict/folder/..");
        }
        if !overwrite {
            return Response::api_error("path/conflict/file/..");
        }
    }
    store.put(&path, false, data);
    Response::json(&metadata(&store.items[&key]))
}
