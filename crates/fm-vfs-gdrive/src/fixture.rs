//! In-process Google Drive API v3 fixture for tests (task 0509): an ephemeral loopback server
//! speaking enough of `files.list/get/create/update/delete`, `drives.list`, `files.export` and
//! resumable uploads to run [`crate::GoogleDriveFileSystemProvider`] end to end, with no network
//! and no real credentials. Tokens are not validated beyond being present.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use md5::{Digest, Md5};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;

const FOLDER: &str = "application/vnd.google-apps.folder";

/// A request the fixture saw, for assertions.
#[derive(Debug, Clone)]
pub struct CapturedRequest {
    /// HTTP method.
    pub method: String,
    /// Decoded path.
    pub path: String,
    /// Whether an `Authorization: Bearer ...` header came with it.
    pub bearer: bool,
}

struct File {
    id: String,
    name: String,
    mime: String,
    parents: Vec<String>,
    content: Vec<u8>,
    created: String,
    trashed: bool,
    drive_id: Option<String>,
    shared_with_me: bool,
}

struct Session {
    /// The file being replaced, when the upload updates one.
    target: Option<String>,
    name: Option<String>,
    parents: Vec<String>,
    data: Vec<u8>,
}

#[derive(Default)]
struct Store {
    files: BTreeMap<String, File>,
    order: Vec<String>,
    drives: Vec<(String, String)>,
    sessions: HashMap<String, Session>,
    requests: Vec<CapturedRequest>,
    next: u64,
    page_limit: Option<usize>,
    throttle: VecDeque<u16>,
}

impl Store {
    fn next_id(&mut self, prefix: &str) -> String {
        self.next += 1;
        format!("{prefix}{:06}", self.next)
    }

    fn timestamp(&self) -> String {
        format!(
            "2026-01-01T{:02}:{:02}:{:02}Z",
            self.next / 3600 % 24,
            self.next / 60 % 60,
            self.next % 60
        )
    }

    fn insert(&mut self, name: &str, mime: &str, parent: &str, content: Vec<u8>) -> String {
        let id = self.next_id("F");
        let created = self.timestamp();
        let drive_id = self
            .files
            .get(parent)
            .and_then(|folder| folder.drive_id.clone())
            .or_else(|| {
                self.drives
                    .iter()
                    .find(|(drive, _)| drive == parent)
                    .map(|(drive, _)| drive.clone())
            });
        self.files.insert(
            id.clone(),
            File {
                id: id.clone(),
                name: name.to_owned(),
                mime: mime.to_owned(),
                parents: vec![parent.to_owned()],
                content,
                created,
                trashed: false,
                drive_id,
                shared_with_me: false,
            },
        );
        self.order.push(id.clone());
        id
    }
}

/// A running fixture.
pub struct DriveFixture {
    base: String,
    store: Arc<Mutex<Store>>,
    shutdown: watch::Sender<bool>,
}

impl Drop for DriveFixture {
    fn drop(&mut self) {
        let _ = self.shutdown.send(true);
    }
}

impl DriveFixture {
    /// Starts the fixture on an ephemeral loopback port.
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("binding an ephemeral loopback port must succeed");
        let addr = listener
            .local_addr()
            .expect("a bound listener has a local address");
        let base = format!("http://{addr}");
        let store = Arc::new(Mutex::new(Store::default()));
        let (shutdown, mut shutdown_rx) = watch::channel(false);
        let serving = store.clone();
        let origin = base.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else { continue };
                        let store = serving.clone();
                        let origin = origin.clone();
                        tokio::spawn(async move {
                            let _ = serve_one(stream, store, origin).await;
                        });
                    }
                    _ = shutdown_rx.changed() => break,
                }
            }
        });
        Self {
            base,
            store,
            shutdown,
        }
    }

    /// `http://127.0.0.1:<port>`, for [`crate::DriveConfig::for_tests`].
    #[must_use]
    pub fn base_url(&self) -> String {
        self.base.clone()
    }

    fn store(&self) -> std::sync::MutexGuard<'_, Store> {
        self.store
            .lock()
            .expect("fixture store mutex is never poisoned")
    }

    /// Creates a folder below `parent` (`root` for My Drive, or an id) and returns its id.
    pub fn create_folder(&self, parent: &str, name: &str) -> String {
        self.store().insert(name, FOLDER, parent, Vec::new())
    }

    /// Creates a file below `parent` and returns its id.
    pub fn create_file(&self, parent: &str, name: &str, content: &[u8]) -> String {
        self.store()
            .insert(name, "application/octet-stream", parent, content.to_vec())
    }

    /// Creates a Google-native document (`application/vnd.google-apps.document`, ...).
    pub fn create_native(&self, parent: &str, name: &str, mime: &str) -> String {
        self.store().insert(name, mime, parent, Vec::new())
    }

    /// Creates a shared drive and returns its id (also the id of its root folder).
    pub fn create_shared_drive(&self, name: &str) -> String {
        let mut store = self.store();
        let id = store.next_id("D");
        store.drives.push((id.clone(), name.to_owned()));
        id
    }

    /// Creates a file other people shared with the account.
    pub fn share_with_me(&self, name: &str, content: &[u8]) -> String {
        let mut store = self.store();
        let id = store.insert(
            name,
            "application/octet-stream",
            "elsewhere",
            content.to_vec(),
        );
        if let Some(file) = store.files.get_mut(&id) {
            file.shared_with_me = true;
        }
        id
    }

    /// The bytes of a stored file.
    pub fn content_of(&self, id: &str) -> Option<Vec<u8>> {
        self.store().files.get(id).map(|file| file.content.clone())
    }

    /// Whether the file is in the trash.
    pub fn is_trashed(&self, id: &str) -> bool {
        self.store().files.get(id).is_some_and(|file| file.trashed)
    }

    /// Whether the file exists at all (not permanently deleted).
    pub fn exists(&self, id: &str) -> bool {
        self.store().files.contains_key(id)
    }

    /// The stored name of a file.
    pub fn name_of(&self, id: &str) -> Option<String> {
        self.store().files.get(id).map(|file| file.name.clone())
    }

    /// The parents of a file.
    pub fn parents_of(&self, id: &str) -> Vec<String> {
        self.store()
            .files
            .get(id)
            .map(|file| file.parents.clone())
            .unwrap_or_default()
    }

    /// The id of the live (not trashed) child of `parent` with a stored name.
    pub fn child_id(&self, parent: &str, name: &str) -> Option<String> {
        let store = self.store();
        store.order.iter().find_map(|id| {
            let file = store.files.get(id)?;
            (!file.trashed && file.name == name && file.parents.iter().any(|p| p == parent))
                .then(|| id.clone())
        })
    }

    /// Lets a `files.list` answer at most `limit` files per page, to exercise paging.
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

    /// Forgets the requests seen so far.
    pub fn clear_requests(&self) {
        self.store().requests.clear();
    }
}

struct Request {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Response {
    fn json(status: u16, value: &serde_json::Value) -> Self {
        Self {
            status,
            headers: vec![("Content-Type".to_owned(), "application/json".to_owned())],
            body: value.to_string().into_bytes(),
        }
    }

    fn empty(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    fn not_found() -> Self {
        Self::json(404, &serde_json::json!({ "error": { "code": 404 } }))
    }
}

async fn serve_one(
    mut stream: tokio::net::TcpStream,
    store: Arc<Mutex<Store>>,
    origin: String,
) -> std::io::Result<()> {
    let request = read_request(&mut stream).await?;
    let response = {
        let mut store = store.lock().expect("fixture store mutex is never poisoned");
        handle(&request, &mut store, &origin)
    };
    write_response(&mut stream, &response).await
}

async fn read_request(stream: &mut tokio::net::TcpStream) -> std::io::Result<Request> {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 16 * 1024];
    let header_end = loop {
        if let Some(position) = find_subslice(&buffer, b"\r\n\r\n") {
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
    let mut parts = request_line.split(' ');
    let method = parts.next().unwrap_or_default().to_owned();
    let target = parts.next().unwrap_or_default().to_owned();
    let (path, query) = parse_target(&target);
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
        method,
        path,
        query,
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
        308 => "Resume Incomplete",
        404 => "Not Found",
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

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn parse_target(target: &str) -> (String, HashMap<String, String>) {
    let (path, query_string) = target.split_once('?').unwrap_or((target, ""));
    let mut query = HashMap::new();
    for pair in query_string.split('&').filter(|pair| !pair.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        query.insert(decode(key), decode(value));
    }
    (decode(path), query)
}

fn decode(text: &str) -> String {
    let text = text.replace('+', " ");
    percent_encoding::percent_decode_str(&text)
        .decode_utf8_lossy()
        .into_owned()
}

fn file_json(file: &File) -> serde_json::Value {
    let native = file.mime.starts_with("application/vnd.google-apps.");
    let mut value = serde_json::json!({
        "id": file.id,
        "name": file.name,
        "mimeType": file.mime,
        "createdTime": file.created,
        "modifiedTime": file.created,
        "parents": file.parents,
    });
    if !native {
        value["size"] = serde_json::json!(file.content.len().to_string());
        value["md5Checksum"] = serde_json::json!(md5_hex(&file.content));
    }
    if let Some(drive) = &file.drive_id {
        value["driveId"] = serde_json::json!(drive);
    }
    value
}

fn md5_hex(bytes: &[u8]) -> String {
    Md5::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn handle(request: &Request, store: &mut Store, origin: &str) -> Response {
    store.requests.push(CapturedRequest {
        method: request.method.clone(),
        path: request.path.clone(),
        bearer: request
            .headers
            .get("authorization")
            .is_some_and(|value| value.starts_with("Bearer ")),
    });
    let is_session = request.path.starts_with("/upload/session/");
    if !is_session {
        if !request.headers.contains_key("authorization") {
            return Response::json(401, &serde_json::json!({ "error": { "code": 401 } }));
        }
        if let Some(status) = store.throttle.pop_front() {
            return Response {
                status,
                headers: vec![("Retry-After".to_owned(), "0".to_owned())],
                body: Vec::new(),
            };
        }
    }
    let path = request.path.as_str();
    if let Some(id) = path.strip_prefix("/upload/session/") {
        return session_put(request, store, id);
    }
    if let Some(rest) = path.strip_prefix("/upload/drive/v3/files") {
        return start_session(request, store, rest.trim_start_matches('/'), origin);
    }
    if path == "/drive/v3/drives" {
        let drives: Vec<_> = store
            .drives
            .iter()
            .map(|(id, name)| serde_json::json!({ "id": id, "name": name }))
            .collect();
        return Response::json(200, &serde_json::json!({ "drives": drives }));
    }
    let Some(rest) = path.strip_prefix("/drive/v3/files") else {
        return Response::not_found();
    };
    let rest = rest.trim_start_matches('/');
    match (request.method.as_str(), rest) {
        ("GET", "") => list_files(request, store),
        ("POST", "") => create_file(request, store),
        (method, rest) => {
            let (id, action) = rest.split_once('/').unwrap_or((rest, ""));
            match (method, action) {
                ("GET", "export") => export(request, store, id),
                ("GET", "") if request.query.get("alt").is_some_and(|alt| alt == "media") => {
                    download(request, store, id)
                }
                ("GET", "") => store
                    .files
                    .get(id)
                    .map_or_else(Response::not_found, |file| {
                        Response::json(200, &file_json(file))
                    }),
                ("PATCH", "") => update_file(request, store, id),
                ("DELETE", "") => {
                    if store.files.remove(id).is_some() {
                        store.order.retain(|known| known != id);
                        Response::empty(204)
                    } else {
                        Response::not_found()
                    }
                }
                _ => Response::not_found(),
            }
        }
    }
}

fn list_files(request: &Request, store: &Store) -> Response {
    let query = request.query.get("q").map_or("", String::as_str);
    let mut matching: Vec<&File> = store
        .order
        .iter()
        .filter_map(|id| store.files.get(id))
        .filter(|file| !file.trashed)
        .filter(|file| {
            if query.contains("sharedWithMe = true") {
                file.shared_with_me
            } else if let Some(parent) = query
                .strip_prefix('\'')
                .and_then(|rest| rest.split_once('\''))
                .map(|(parent, _)| parent)
            {
                !file.shared_with_me && file.parents.iter().any(|candidate| candidate == parent)
            } else {
                false
            }
        })
        .collect();
    matching.sort_by(|left, right| left.id.cmp(&right.id));
    let start: usize = request
        .query
        .get("pageToken")
        .and_then(|token| token.parse().ok())
        .unwrap_or(0);
    let requested: usize = request
        .query
        .get("pageSize")
        .and_then(|size| size.parse().ok())
        .unwrap_or(100);
    let limit = store.page_limit.map_or(requested, |cap| cap.min(requested));
    let end = (start + limit).min(matching.len());
    let files: Vec<_> = matching[start.min(end)..end]
        .iter()
        .map(|file| file_json(file))
        .collect();
    let mut body = serde_json::json!({ "files": files });
    if end < matching.len() {
        body["nextPageToken"] = serde_json::json!(end.to_string());
    }
    Response::json(200, &body)
}

fn create_file(request: &Request, store: &mut Store) -> Response {
    let Ok(body) = serde_json::from_slice::<serde_json::Value>(&request.body) else {
        return Response::empty(400);
    };
    let name = body["name"].as_str().unwrap_or("untitled");
    let mime = body["mimeType"]
        .as_str()
        .unwrap_or("application/octet-stream");
    let parent = body["parents"][0].as_str().unwrap_or("root").to_owned();
    let id = store.insert(name, mime, &parent, Vec::new());
    let json = file_json(&store.files[&id]);
    Response::json(200, &json)
}

fn update_file(request: &Request, store: &mut Store, id: &str) -> Response {
    let Ok(body) = serde_json::from_slice::<serde_json::Value>(&request.body) else {
        return Response::empty(400);
    };
    let Some(file) = store.files.get_mut(id) else {
        return Response::not_found();
    };
    if let Some(name) = body["name"].as_str() {
        file.name = name.to_owned();
    }
    if let Some(trashed) = body["trashed"].as_bool() {
        file.trashed = trashed;
    }
    if let Some(remove) = request.query.get("removeParents") {
        file.parents.retain(|parent| parent != remove);
    }
    if let Some(add) = request.query.get("addParents") {
        file.parents.push(add.clone());
    }
    Response::json(200, &file_json(file))
}

fn download(request: &Request, store: &Store, id: &str) -> Response {
    let Some(file) = store.files.get(id) else {
        return Response::not_found();
    };
    let content = &file.content;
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
        return Response::empty(416);
    }
    let end = end
        .parse::<usize>()
        .map_or(content.len() - 1, |end| end.min(content.len() - 1));
    Response {
        status: 206,
        headers: vec![(
            "Content-Range".to_owned(),
            format!("bytes {start}-{end}/{}", content.len()),
        )],
        body: content[start..=end].to_vec(),
    }
}

fn export(request: &Request, store: &Store, id: &str) -> Response {
    let Some(file) = store.files.get(id) else {
        return Response::not_found();
    };
    let mime = request.query.get("mimeType").map_or("", String::as_str);
    Response {
        status: 200,
        headers: Vec::new(),
        body: format!("EXPORT[{mime}]:{}", file.name).into_bytes(),
    }
}

fn start_session(request: &Request, store: &mut Store, rest: &str, origin: &str) -> Response {
    if request.query.get("uploadType").map(String::as_str) != Some("resumable") {
        return Response::empty(400);
    }
    let body = serde_json::from_slice::<serde_json::Value>(&request.body).unwrap_or_default();
    let target = (!rest.is_empty()).then(|| rest.to_owned());
    if let Some(id) = &target
        && !store.files.contains_key(id)
    {
        return Response::not_found();
    }
    let id = store.next_id("S");
    store.sessions.insert(
        id.clone(),
        Session {
            target,
            name: body["name"].as_str().map(str::to_owned),
            parents: body["parents"]
                .as_array()
                .map(|parents| {
                    parents
                        .iter()
                        .filter_map(|parent| parent.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            data: Vec::new(),
        },
    );
    Response {
        status: 200,
        headers: vec![(
            "Location".to_owned(),
            format!("{origin}/upload/session/{id}"),
        )],
        body: Vec::new(),
    }
}

fn session_put(request: &Request, store: &mut Store, id: &str) -> Response {
    let Some(session) = store.sessions.get_mut(id) else {
        return Response::not_found();
    };
    let range = request
        .headers
        .get("content-range")
        .and_then(|value| value.strip_prefix("bytes "))
        .unwrap_or_default();
    let (span, total) = range.split_once('/').unwrap_or((range, "*"));
    if span != "*" {
        let start: usize = span
            .split_once('-')
            .and_then(|(start, _)| start.parse().ok())
            .unwrap_or(usize::MAX);
        if start != session.data.len() {
            return Response::empty(400);
        }
        session.data.extend_from_slice(&request.body);
    }
    let complete = total
        .parse::<usize>()
        .is_ok_and(|total| total == session.data.len());
    if !complete {
        let received = session.data.len();
        return Response {
            status: 308,
            headers: if received == 0 {
                Vec::new()
            } else {
                vec![("Range".to_owned(), format!("bytes=0-{}", received - 1))]
            },
            body: Vec::new(),
        };
    }
    let session = store
        .sessions
        .remove(id)
        .expect("the session was just looked up");
    let file_id = match session.target {
        Some(target) => {
            if let Some(file) = store.files.get_mut(&target) {
                file.content = session.data;
            }
            target
        }
        None => {
            let parent = session
                .parents
                .first()
                .cloned()
                .unwrap_or_else(|| "root".to_owned());
            store.insert(
                session.name.as_deref().unwrap_or("untitled"),
                "application/octet-stream",
                &parent,
                session.data,
            )
        }
    };
    Response::json(200, &file_json(&store.files[&file_id]))
}
