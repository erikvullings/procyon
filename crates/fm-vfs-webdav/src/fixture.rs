//! In-process WebDAV server fixture for tests (task 0147).
//!
//! Mirrors `fm_ssh::fixture`/`fm_vfs_ftp::fixture::FtpFixture`: an isolated,
//! real-protocol server bound to an ephemeral loopback port, exercising the
//! actual WebDAV-over-HTTP wire format (`PROPFIND` `multistatus` XML,
//! `MKCOL`/`PUT`/`GET`/`DELETE`/`MOVE`/`COPY`, `Authorization`/
//! `WWW-Authenticate` for both Basic and Digest) rather than a mocked
//! provider. It is a hand-rolled HTTP/1.1 responder over a raw
//! [`tokio::net::TcpStream`], not built on `hyper`/`axum`: this crate is a
//! layer-2 engine crate (`fm-test-support`'s architecture fitness test
//! reserves `hyper`/`axum` for `apps/` host binaries only), and this
//! fixture's `fixture` module is `pub` (not `#[cfg(test)]`) so
//! `fm-application`'s integration tests can reuse it too, exactly like the
//! two fixtures it mirrors.
//!
//! No external Docker/Nextcloud test container is available in this
//! workspace's sandboxed build environment (no `docker` binary, task 0147's
//! Agent Notes record this as a checked, not assumed, fact) — this in-process
//! server, which speaks the real wire protocol end to end (real XML
//! `multistatus` bodies, real Basic/Digest challenge-response, real TLS
//! certificate rejection when misused), is the closest available substitute
//! and is documented as a known gap rather than silently substituted.
//!
//! Each response includes `Connection: close`; the client is expected to
//! open a fresh TCP connection per request (which `reqwest` does
//! automatically), keeping this fixture's per-connection handling simple.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

use base64::Engine;
use md5::{Digest as _, Md5};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::Mutex;

/// Login name every [`WebDavFixture`] accepts.
pub const FIXTURE_USERNAME: &str = "user";
/// Password every [`WebDavFixture`] accepts.
pub const FIXTURE_PASSWORD: &str = "secret";

const DIGEST_REALM: &str = "fm-fixture";
const DIGEST_NONCE: &str = "fm-fixture-nonce-0001";
const DIGEST_OPAQUE: &str = "fm-fixture-opaque";

/// How a [`WebDavFixture`] challenges requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixtureAuth {
    /// HTTP Basic authentication.
    Basic,
    /// HTTP Digest authentication (`MD5`, `qop=auth`).
    Digest,
}

#[derive(Clone)]
enum StoredEntry {
    File(Vec<u8>),
    Directory,
}

/// Where the fixture serves files (and, for a Nextcloud-style server, chunked uploads).
#[derive(Clone)]
struct Layout {
    /// URL prefix of the files collection, e.g. `/dav` or `/remote.php/dav/files/user`.
    files_prefix: String,
    /// URL prefix of the chunked-upload collection, when the server has one.
    uploads_prefix: Option<String>,
}

/// Where chunked uploads are kept inside the entry map.
const UPLOADS_KEY: &str = "/.uploads";

/// Everything one fixture's connections share.
struct State {
    entries: Entries,
    locked: Locked,
    mtimes: Mtimes,
    auth: FixtureAuth,
    layout: Layout,
    /// `METHOD path` of every request, in order.
    log: Mutex<Vec<String>>,
    /// The `OC-Checksum` a chunked upload's final `MOVE` carried, by destination path.
    checksums: Mutex<HashMap<String, String>>,
    /// A chunk name (e.g. `00002`) whose next `PUT` is dropped without an answer.
    drop_chunk_once: Mutex<Option<String>>,
    /// Largest `PUT` body accepted; a bigger one is answered `413`.
    max_put: Mutex<Option<usize>>,
    appear_before_move: Mutex<Option<(String, Vec<u8>)>>,
}

type Entries = Arc<Mutex<HashMap<String, StoredEntry>>>;
type Locked = Arc<Mutex<std::collections::HashSet<String>>>;
/// `getlastmodified` text set on a path by `PROPPATCH`.
type Mtimes = Arc<Mutex<HashMap<String, String>>>;

/// A running in-process WebDAV server.
///
/// Dropping the fixture aborts its accept loop and every connection it served.
pub struct WebDavFixture {
    /// Loopback address the fixture is listening on.
    pub addr: SocketAddr,
    /// `http://127.0.0.1:<port>/dav`, ready to use as a connection's
    /// `base_url`.
    pub base_url: String,
    entries: Entries,
    locked: Locked,
    mtimes: Mtimes,
    state: Arc<State>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for WebDavFixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl WebDavFixture {
    /// Starts a plain-HTTP fixture on an ephemeral loopback port with an
    /// empty root, challenging requests with `auth`.
    pub async fn start(auth: FixtureAuth) -> Self {
        Self::start_with(
            auth,
            Layout {
                files_prefix: "/dav".to_owned(),
                uploads_prefix: None,
            },
            None,
        )
        .await
    }

    /// Starts a fixture that looks like a Nextcloud server (task 0508): files live under
    /// `/remote.php/dav/files/user`, chunked uploads under `/remote.php/dav/uploads/user`, and
    /// `/status.php` names the product. Basic authentication.
    pub async fn start_nextcloud() -> Self {
        Self::start_with(
            FixtureAuth::Basic,
            Layout {
                files_prefix: format!("/remote.php/dav/files/{FIXTURE_USERNAME}"),
                uploads_prefix: Some(format!("/remote.php/dav/uploads/{FIXTURE_USERNAME}")),
            },
            None,
        )
        .await
    }

    /// Starts a TLS fixture presenting `certificate_der`/`key_der`, for
    /// exercising real certificate validation. Always uses Basic
    /// authentication (TLS itself is what is under test here).
    pub async fn start_tls(certificate_der: Vec<u8>, key_der: Vec<u8>) -> Self {
        use tokio_rustls::TlsAcceptor;
        use tokio_rustls::rustls::ServerConfig;
        use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};

        let _ = tokio_rustls::rustls::crypto::aws_lc_rs::default_provider().install_default();
        let certificate = CertificateDer::from(certificate_der);
        let key = PrivateKeyDer::try_from(key_der).expect("valid PKCS8 key");
        let config = ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(vec![certificate], key)
            .expect("valid TLS server configuration");
        Self::start_with(
            FixtureAuth::Basic,
            Layout {
                files_prefix: "/dav".to_owned(),
                uploads_prefix: None,
            },
            Some(TlsAcceptor::from(Arc::new(config))),
        )
        .await
    }

    async fn start_with(
        auth: FixtureAuth,
        layout: Layout,
        tls: Option<tokio_rustls::TlsAcceptor>,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("the fixture must bind a loopback port");
        let addr = listener
            .local_addr()
            .expect("a bound listener must report its address");
        let state = Arc::new(State {
            entries: Arc::new(Mutex::new(HashMap::new())),
            locked: Arc::new(Mutex::new(std::collections::HashSet::new())),
            mtimes: Arc::new(Mutex::new(HashMap::new())),
            auth,
            layout: layout.clone(),
            log: Mutex::new(Vec::new()),
            checksums: Mutex::new(HashMap::new()),
            drop_chunk_once: Mutex::new(None),
            max_put: Mutex::new(None),
            appear_before_move: Mutex::new(None),
        });
        let served = Arc::clone(&state);
        let scheme = if tls.is_some() { "https" } else { "http" };
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let state = Arc::clone(&served);
                match tls.clone() {
                    Some(acceptor) => {
                        tokio::spawn(async move {
                            if let Ok(tls_stream) = acceptor.accept(stream).await {
                                serve(tls_stream, state).await;
                            }
                        });
                    }
                    None => {
                        tokio::spawn(async move { serve(stream, state).await });
                    }
                }
            }
        });
        Self {
            addr,
            base_url: format!("{scheme}://{addr}{}", layout.files_prefix),
            entries: Arc::clone(&state.entries),
            locked: Arc::clone(&state.locked),
            mtimes: Arc::clone(&state.mtimes),
            state,
            task,
        }
    }

    /// `METHOD path` of every request the server has seen, oldest first.
    pub async fn requests(&self) -> Vec<String> {
        self.state.log.lock().await.clone()
    }

    /// The `OC-Checksum` the chunked upload that produced `path` carried, if any.
    pub async fn checksum_of(&self, path: &str) -> Option<String> {
        self.state.checksums.lock().await.get(path).cloned()
    }

    /// Drops the next `PUT` of the chunk called `name` (e.g. `00002`) without answering, like a
    /// connection that broke mid-upload.
    pub async fn drop_chunk_once(&self, name: &str) {
        *self.state.drop_chunk_once.lock().await = Some(name.to_owned());
    }

    /// Refuses a `PUT` body larger than `bytes` with `413`, like a proxy with a body limit.
    pub async fn limit_put_size(&self, bytes: usize) {
        *self.state.max_put.lock().await = Some(bytes);
    }

    /// Has another client create `path` just as the next `MOVE` arrives, after anything the
    /// caller checked beforehand.
    pub async fn appear_before_move(&self, path: &str, body: &[u8]) {
        *self.state.appear_before_move.lock().await = Some((path.to_owned(), body.to_vec()));
    }

    /// Seeds a file at an absolute remote path, e.g. `/report.txt`.
    pub async fn put(&self, path: &str, body: &[u8]) {
        self.entries
            .lock()
            .await
            .insert(path.to_owned(), StoredEntry::File(body.to_vec()));
    }

    /// Seeds a directory at an absolute remote path, e.g. `/downloads`.
    pub async fn create_directory(&self, path: &str) {
        self.entries
            .lock()
            .await
            .insert(path.to_owned(), StoredEntry::Directory);
    }

    /// Marks a resource as WebDAV-locked; requests targeting it receive
    /// `423 Locked`.
    pub async fn lock(&self, path: &str) {
        self.locked.lock().await.insert(path.to_owned());
    }

    /// Reads a file back, or `None` when it does not exist.
    pub async fn get(&self, path: &str) -> Option<Vec<u8>> {
        match self.entries.lock().await.get(path) {
            Some(StoredEntry::File(body)) => Some(body.clone()),
            _ => None,
        }
    }

    /// The `getlastmodified` text a `PROPPATCH` stored for `path`, if any.
    pub async fn modified_text(&self, path: &str) -> Option<String> {
        self.mtimes.lock().await.get(path).cloned()
    }

    /// Returns every stored file path, sorted, for leftover-temporary
    /// assertions.
    pub async fn paths(&self) -> Vec<String> {
        let mut paths: Vec<_> = self
            .entries
            .lock()
            .await
            .iter()
            .filter(|(_, entry)| matches!(entry, StoredEntry::File(_)))
            .map(|(path, _)| path.clone())
            .collect();
        paths.sort();
        paths
    }
}

struct ParsedRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

async fn read_request<R: AsyncBufReadExt + Unpin>(reader: &mut R) -> Option<ParsedRequest> {
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).await.ok()? == 0 {
        return None;
    }
    let mut parts = request_line.trim_end().splitn(3, ' ');
    let method = parts.next()?.to_owned();
    let path = parts.next()?.to_owned();

    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).await.ok()?;
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    let body = if headers
        .get("transfer-encoding")
        .is_some_and(|value| value.eq_ignore_ascii_case("chunked"))
    {
        read_chunked_body(reader).await?
    } else {
        let content_length: usize = headers
            .get("content-length")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        let mut body = vec![0_u8; content_length];
        if content_length > 0 {
            reader.read_exact(&mut body).await.ok()?;
        }
        body
    };
    Some(ParsedRequest {
        method,
        path,
        headers,
        body,
    })
}

/// Reads an HTTP/1.1 chunked-transfer-encoded body (RFC 9112 §7.1).
/// `reqwest` uses chunked encoding for streaming request bodies of unknown
/// length, which is exactly how this provider's `open_write` uploads.
async fn read_chunked_body<R: AsyncBufReadExt + Unpin>(reader: &mut R) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let mut size_line = String::new();
        reader.read_line(&mut size_line).await.ok()?;
        let size_text = size_line.trim().split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_text, 16).ok()?;
        if size == 0 {
            // A trailing header block may follow the zero-size chunk; read
            // until the blank line that terminates it.
            loop {
                let mut trailer = String::new();
                reader.read_line(&mut trailer).await.ok()?;
                if trailer.trim().is_empty() {
                    break;
                }
            }
            break;
        }
        let mut chunk = vec![0_u8; size];
        reader.read_exact(&mut chunk).await.ok()?;
        body.extend_from_slice(&chunk);
        let mut terminator = String::new();
        reader.read_line(&mut terminator).await.ok()?;
    }
    Some(body)
}

fn hex_md5(input: &str) -> String {
    let digest = Md5::digest(input.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn authorized(request: &ParsedRequest, auth: FixtureAuth) -> bool {
    let Some(header) = request.headers.get("authorization") else {
        return false;
    };
    match auth {
        FixtureAuth::Basic => {
            let Some(encoded) = header.strip_prefix("Basic ") else {
                return false;
            };
            let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(encoded) else {
                return false;
            };
            let Ok(text) = String::from_utf8(decoded) else {
                return false;
            };
            text == format!("{FIXTURE_USERNAME}:{FIXTURE_PASSWORD}")
        }
        FixtureAuth::Digest => {
            let Some(rest) = header.strip_prefix("Digest ") else {
                return false;
            };
            let params = parse_digest_params(rest);
            let (Some(username), Some(uri), Some(response), Some(nc), Some(cnonce)) = (
                params.get("username"),
                params.get("uri"),
                params.get("response"),
                params.get("nc"),
                params.get("cnonce"),
            ) else {
                return false;
            };
            if username != FIXTURE_USERNAME {
                return false;
            }
            let ha1 = hex_md5(&format!(
                "{FIXTURE_USERNAME}:{DIGEST_REALM}:{FIXTURE_PASSWORD}"
            ));
            let ha2 = hex_md5(&format!("{}:{uri}", request.method));
            let expected = hex_md5(&format!("{ha1}:{DIGEST_NONCE}:{nc}:{cnonce}:auth:{ha2}"));
            &expected == response
        }
    }
}

fn parse_digest_params(rest: &str) -> HashMap<String, String> {
    let mut params = HashMap::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut parts = Vec::new();
    for ch in rest.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                current.push(ch);
            }
            ',' if !in_quotes => parts.push(std::mem::take(&mut current)),
            _ => current.push(ch),
        }
    }
    if !current.trim().is_empty() {
        parts.push(current);
    }
    for part in parts {
        if let Some((key, value)) = part.split_once('=') {
            params.insert(
                key.trim().to_ascii_lowercase(),
                value.trim().trim_matches('"').to_owned(),
            );
        }
    }
    params
}

fn challenge_header(auth: FixtureAuth) -> String {
    match auth {
        FixtureAuth::Basic => format!("WWW-Authenticate: Basic realm=\"{DIGEST_REALM}\"\r\n"),
        FixtureAuth::Digest => format!(
            "WWW-Authenticate: Digest realm=\"{DIGEST_REALM}\", nonce=\"{DIGEST_NONCE}\", \
             opaque=\"{DIGEST_OPAQUE}\", qop=\"auth\", algorithm=MD5\r\n"
        ),
    }
}

fn destination_path(request: &ParsedRequest, layout: &Layout) -> Option<String> {
    let raw = request.headers.get("destination")?;
    let (_, rest) = raw.split_once(layout.files_prefix.as_str())?;
    Some(rest.to_owned())
}

/// The key a request path is stored under: files keep their path below the files prefix, and
/// chunked uploads live below [`UPLOADS_KEY`].
fn to_key(layout: &Layout, raw: &str) -> String {
    if let Some(rest) = layout
        .uploads_prefix
        .as_deref()
        .and_then(|prefix| raw.strip_prefix(prefix))
    {
        return format!("{UPLOADS_KEY}{rest}");
    }
    raw.strip_prefix(layout.files_prefix.as_str())
        .unwrap_or(raw)
        .to_owned()
}

/// The URL path a stored key is served at (the inverse of [`to_key`]).
fn href_for(layout: &Layout, key: &str) -> String {
    match (
        key.strip_prefix(UPLOADS_KEY),
        layout.uploads_prefix.as_deref(),
    ) {
        (Some(rest), Some(prefix)) => format!("{prefix}{rest}"),
        _ => format!("{}{key}", layout.files_prefix),
    }
}

/// The `getetag` a file is listed with: it changes exactly when the content does.
fn etag_of(bytes: &[u8]) -> String {
    let digest: String = Md5::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("\"{digest}\"")
}

fn propfind_response(
    entries: &HashMap<String, StoredEntry>,
    mtimes: &HashMap<String, String>,
    layout: &Layout,
    request_path: &str,
) -> String {
    let modified = |path: &str| {
        mtimes
            .get(path)
            .map(|text| format!("<D:getlastmodified>{text}</D:getlastmodified>"))
            .unwrap_or_default()
    };
    let base = href_for(layout, request_path);
    let mut body =
        String::from(r#"<?xml version="1.0" encoding="utf-8"?><D:multistatus xmlns:D="DAV:">"#);
    let is_self_dir = matches!(entries.get(request_path), Some(StoredEntry::Directory))
        || request_path.is_empty()
        || request_path == "/";
    if is_self_dir {
        body.push_str(&format!(
            "<D:response><D:href>{base}/</D:href><D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>"
        ));
    } else if let Some(StoredEntry::File(bytes)) = entries.get(request_path) {
        body.push_str(&format!(
            "<D:response><D:href>{base}</D:href><D:propstat><D:prop><D:resourcetype/><D:getcontentlength>{}</D:getcontentlength><D:getetag>{}</D:getetag>{}</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>",
            bytes.len(),
            etag_of(bytes),
            modified(request_path)
        ));
    }
    let prefix = if request_path.is_empty() {
        "/".to_owned()
    } else {
        format!("{request_path}/")
    };
    for (path, entry) in entries {
        let Some(rest) = path.strip_prefix(&prefix) else {
            continue;
        };
        if rest.is_empty() || rest.contains('/') {
            continue;
        }
        let child_base = href_for(layout, path);
        match entry {
            StoredEntry::Directory => body.push_str(&format!(
                "<D:response><D:href>{child_base}/</D:href><D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>"
            )),
            StoredEntry::File(bytes) => body.push_str(&format!(
                "<D:response><D:href>{child_base}</D:href><D:propstat><D:prop><D:resourcetype/><D:getcontentlength>{}</D:getcontentlength><D:getetag>{}</D:getetag>{}</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>",
                bytes.len(),
                etag_of(bytes),
                modified(path)
            )),
        }
    }
    body.push_str("</D:multistatus>");
    body
}

async fn write_response<W: AsyncWriteExt + Unpin>(
    write: &mut W,
    status: &str,
    extra_headers: &str,
    body: &[u8],
) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n{extra_headers}\r\n",
        body.len()
    );
    let _ = write.write_all(head.as_bytes()).await;
    let _ = write.write_all(body).await;
    let _ = write.shutdown().await;
}

/// Files whose name starts with this are always served whole, as a server that ignores `Range`
/// would (task 0316).
pub const IGNORES_RANGES_PREFIX: &str = "no-range-";

/// Keeps the time an upload carried in `X-OC-Mtime`, as Nextcloud and ownCloud do.
async fn take_oc_mtime(mtimes: &Mtimes, request: &ParsedRequest, path: &str) {
    let time = request
        .headers
        .get("x-oc-mtime")
        .and_then(|value| value.parse().ok())
        .and_then(|seconds| chrono::DateTime::from_timestamp(seconds, 0));
    if let Some(time) = time {
        mtimes.lock().await.insert(
            path.to_owned(),
            time.format("%a, %d %b %Y %H:%M:%S GMT").to_string(),
        );
    }
}

/// Answers a single `bytes=start-[end]` range with `206`, or `416` when it starts past the end.
async fn serve_range<W: AsyncWriteExt + Unpin>(write: &mut W, bytes: &[u8], range: &str) {
    let parsed = range.strip_prefix("bytes=").and_then(|spec| {
        let (start, end) = spec.split_once('-')?;
        let start: usize = start.parse().ok()?;
        let end = if end.is_empty() {
            bytes.len().checked_sub(1)?
        } else {
            end.parse::<usize>()
                .ok()?
                .min(bytes.len().saturating_sub(1))
        };
        Some((start, end))
    });
    match parsed {
        Some((start, end)) if start < bytes.len() && start <= end => {
            let headers = format!(
                "Content-Range: bytes {start}-{end}/{}\r\nAccept-Ranges: bytes\r\n",
                bytes.len()
            );
            write_response(write, "206 Partial Content", &headers, &bytes[start..=end]).await;
        }
        _ => {
            let headers = format!("Content-Range: bytes */{}\r\n", bytes.len());
            write_response(write, "416 Range Not Satisfiable", &headers, b"").await;
        }
    }
}

async fn serve<S>(stream: S, state: Arc<State>)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let entries = &state.entries;
    let locked = &state.locked;
    let mtimes = &state.mtimes;
    let auth = state.auth;
    let (read_half, mut write_half) = tokio::io::split(stream);
    let mut reader = BufReader::new(read_half);
    let Some(request) = read_request(&mut reader).await else {
        return;
    };

    state
        .log
        .lock()
        .await
        .push(format!("{} {}", request.method, request.path));

    if request.method == "GET" && request.path == "/status.php" {
        let product = if state.layout.uploads_prefix.is_some() {
            r#"{"installed":true,"maintenance":false,"version":"30.0.0.0","productname":"Nextcloud"}"#
        } else {
            return write_response(&mut write_half, "404 Not Found", "", b"").await;
        };
        return write_response(
            &mut write_half,
            "200 OK",
            "Content-Type: application/json\r\n",
            product.as_bytes(),
        )
        .await;
    }

    if !authorized(&request, auth) {
        write_response(
            &mut write_half,
            "401 Unauthorized",
            &challenge_header(auth),
            b"",
        )
        .await;
        return;
    }

    let path = to_key(&state.layout, &request.path);
    if locked.lock().await.contains(&path) && request.method != "PROPFIND" {
        write_response(&mut write_half, "423 Locked", "", b"").await;
        return;
    }

    match request.method.as_str() {
        "HEAD" => {
            write_response(&mut write_half, "200 OK", "Accept-Ranges: bytes\r\n", b"").await;
        }
        "OPTIONS" => {
            write_response(&mut write_half, "200 OK", "DAV: 1\r\n", b"").await;
        }
        "PROPPATCH" => {
            let text = String::from_utf8_lossy(&request.body).into_owned();
            let property = |name: &str| {
                text.split_once(&format!("<D:{name}>"))
                    .and_then(|(_, rest)| rest.split_once('<'))
                    .map(|(value, _)| value.to_owned())
            };
            // As Nextcloud: `lastmodified` in Unix seconds, `getlastmodified` refused.
            let value = if state.layout.uploads_prefix.is_some() {
                property("lastmodified")
                    .and_then(|seconds| seconds.parse().ok())
                    .and_then(|seconds| chrono::DateTime::from_timestamp(seconds, 0))
                    .map(|time| time.format("%a, %d %b %Y %H:%M:%S GMT").to_string())
            } else {
                property("getlastmodified")
            };
            let exists = entries.lock().await.contains_key(&path);
            match (exists, value) {
                (true, Some(value)) => {
                    mtimes.lock().await.insert(path, value);
                    let body = r#"<?xml version="1.0" encoding="utf-8"?><D:multistatus xmlns:D="DAV:"><D:response><D:propstat><D:prop><D:getlastmodified/></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response></D:multistatus>"#;
                    write_response(
                        &mut write_half,
                        "207 Multi-Status",
                        "Content-Type: application/xml; charset=utf-8\r\n",
                        body.as_bytes(),
                    )
                    .await;
                }
                (true, None) => write_response(&mut write_half, "400 Bad Request", "", b"").await,
                (false, _) => write_response(&mut write_half, "404 Not Found", "", b"").await,
            }
        }
        "PROPFIND" => {
            let entries_guard = entries.lock().await;
            let exists = path.is_empty()
                || path == "/"
                || entries_guard.contains_key(&path)
                || entries_guard
                    .keys()
                    .any(|candidate| candidate.starts_with(&format!("{path}/")));
            if !exists {
                drop(entries_guard);
                write_response(&mut write_half, "404 Not Found", "", b"").await;
                return;
            }
            let body =
                propfind_response(&entries_guard, &*mtimes.lock().await, &state.layout, &path);
            drop(entries_guard);
            write_response(
                &mut write_half,
                "207 Multi-Status",
                "Content-Type: application/xml; charset=utf-8\r\n",
                body.as_bytes(),
            )
            .await;
        }
        "GET" => {
            let body = entries
                .lock()
                .await
                .get(&path)
                .and_then(|entry| match entry {
                    StoredEntry::File(bytes) => Some(bytes.clone()),
                    StoredEntry::Directory => None,
                });
            let ignores_ranges = path
                .rsplit('/')
                .next()
                .is_some_and(|name| name.starts_with(IGNORES_RANGES_PREFIX));
            match (body, request.headers.get("range")) {
                (Some(bytes), Some(range)) if !ignores_ranges => {
                    serve_range(&mut write_half, &bytes, range).await;
                }
                (Some(bytes), _) => write_response(&mut write_half, "200 OK", "", &bytes).await,
                (None, _) => write_response(&mut write_half, "404 Not Found", "", b"").await,
            }
        }
        "PUT" => {
            let chunk_name = path.rsplit('/').next().unwrap_or_default().to_owned();
            if path.starts_with(UPLOADS_KEY) {
                let mut dropped = state.drop_chunk_once.lock().await;
                if dropped.as_deref() == Some(chunk_name.as_str()) {
                    *dropped = None;
                    // No answer at all: the connection just ends.
                    return;
                }
            }
            if state
                .max_put
                .lock()
                .await
                .is_some_and(|limit| request.body.len() > limit)
            {
                return write_response(&mut write_half, "413 Payload Too Large", "", b"").await;
            }
            take_oc_mtime(mtimes, &request, &path).await;
            entries
                .lock()
                .await
                .insert(path, StoredEntry::File(request.body));
            write_response(&mut write_half, "201 Created", "", b"").await;
        }
        "DELETE" => {
            // A folder goes with everything below it (a chunked upload's folder, say).
            let below = format!("{path}/");
            let mut entries_guard = entries.lock().await;
            entries_guard.retain(|key, _| !key.starts_with(&below));
            let removed = entries_guard.remove(&path).is_some();
            drop(entries_guard);
            if removed {
                write_response(&mut write_half, "204 No Content", "", b"").await;
            } else {
                write_response(&mut write_half, "404 Not Found", "", b"").await;
            }
        }
        "MKCOL" => {
            entries.lock().await.insert(path, StoredEntry::Directory);
            write_response(&mut write_half, "201 Created", "", b"").await;
        }
        "MOVE" if path.starts_with(UPLOADS_KEY) && path.ends_with("/.file") => {
            // Joins the chunks of an upload folder, in name order, into the destination.
            let Some(destination) = destination_path(&request, &state.layout) else {
                return write_response(&mut write_half, "400 Bad Request", "", b"").await;
            };
            let folder = path.trim_end_matches("/.file").to_owned();
            let prefix = format!("{folder}/");
            let mut entries_guard = entries.lock().await;
            let mut chunks: Vec<(String, Vec<u8>)> = entries_guard
                .iter()
                .filter_map(|(key, entry)| match (key.strip_prefix(&prefix), entry) {
                    (Some(name), StoredEntry::File(bytes)) if !name.starts_with('.') => {
                        Some((name.to_owned(), bytes.clone()))
                    }
                    _ => None,
                })
                .collect();
            chunks.sort();
            let joined: Vec<u8> = chunks.into_iter().flat_map(|(_, bytes)| bytes).collect();
            let declared: Option<usize> = request
                .headers
                .get("oc-total-length")
                .and_then(|value| value.parse().ok());
            if declared.is_some_and(|total| total != joined.len()) {
                drop(entries_guard);
                return write_response(&mut write_half, "409 Conflict", "", b"").await;
            }
            entries_guard.retain(|key, _| !key.starts_with(&prefix) && key != &folder);
            entries_guard.insert(destination.clone(), StoredEntry::File(joined));
            drop(entries_guard);
            take_oc_mtime(mtimes, &request, &destination).await;
            if let Some(checksum) = request.headers.get("oc-checksum") {
                state
                    .checksums
                    .lock()
                    .await
                    .insert(destination, checksum.clone());
            }
            write_response(&mut write_half, "201 Created", "", b"").await;
        }
        "MOVE" => {
            let Some(destination) = destination_path(&request, &state.layout) else {
                write_response(&mut write_half, "400 Bad Request", "", b"").await;
                return;
            };
            let mut entries_guard = entries.lock().await;
            if let Some((other, body)) = state.appear_before_move.lock().await.take() {
                entries_guard.insert(other, StoredEntry::File(body));
            }
            if request
                .headers
                .get("overwrite")
                .is_some_and(|value| value == "F")
                && entries_guard.contains_key(&destination)
            {
                drop(entries_guard);
                write_response(&mut write_half, "412 Precondition Failed", "", b"").await;
                return;
            }
            match entries_guard.remove(&path) {
                Some(value) => {
                    entries_guard.insert(destination.clone(), value);
                    drop(entries_guard);
                    // A moved file keeps its time.
                    let mut times = mtimes.lock().await;
                    if let Some(time) = times.remove(&path) {
                        times.insert(destination, time);
                    }
                    drop(times);
                    write_response(&mut write_half, "201 Created", "", b"").await;
                }
                None => {
                    drop(entries_guard);
                    write_response(&mut write_half, "404 Not Found", "", b"").await;
                }
            }
        }
        "COPY" => {
            let Some(destination) = destination_path(&request, &state.layout) else {
                write_response(&mut write_half, "400 Bad Request", "", b"").await;
                return;
            };
            let mut entries_guard = entries.lock().await;
            match entries_guard.get(&path).cloned() {
                Some(value) => {
                    entries_guard.insert(destination, value);
                    drop(entries_guard);
                    write_response(&mut write_half, "201 Created", "", b"").await;
                }
                None => {
                    drop(entries_guard);
                    write_response(&mut write_half, "404 Not Found", "", b"").await;
                }
            }
        }
        _ => {
            write_response(&mut write_half, "501 Not Implemented", "", b"").await;
        }
    }
}
