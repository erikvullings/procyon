//! The pages of one share: a list of the shared items and their downloads.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, ready};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::connect_info::{ConnectInfo, Connected};
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use axum::serve::{IncomingStream, Listener};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio_util::io::ReaderStream;
use tokio_util::sync::CancellationToken;

use super::receive::{self, Receiver};
use super::{Item, archive};

const POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'";

/// Bytes held between a file and the connection sending it.
const BUFFER: usize = 64 * 1024;
/// Files moving either way at one time, and for one device; a ZIP keeps a worker thread for as
/// long as it runs.
const MAX_TRANSFERS: usize = 8;
const MAX_TRANSFERS_PER_DEVICE: usize = 4;
/// A download nobody reads for this long is given up.
const IDLE: Duration = Duration::from_secs(60);
/// Connections of one share, and of one device, at a time.
const MAX_CONNECTIONS: usize = 64;
const MAX_CONNECTIONS_PER_DEVICE: usize = 16;

struct Page {
    token: String,
    receive: Option<Receiver>,
    items: Vec<Item>,
    stop: CancellationToken,
    transfers: Open,
}

/// Answers requests until the listener fails; the caller drops this to stop listening.
pub(super) fn serve(
    listener: TcpListener,
    token: String,
    items: Vec<Item>,
    receive: Option<Receiver>,
    stop: CancellationToken,
) -> impl Future<Output = ()> {
    let page = Arc::new(Page {
        token,
        receive,
        items,
        stop: stop.clone(),
        transfers: Open::default(),
    });
    let router = Router::new()
        .route("/s/{token}/", get(index))
        .route("/s/{token}/{number}", get(download))
        .route("/s/{token}/upload/{name}", put(upload))
        .with_state(page)
        .layer(middleware::from_fn(guard));
    let service = router.into_make_service_with_connect_info::<Device>();
    async move {
        let listener = Limited {
            listener,
            open: Arc::default(),
        };
        let server = axum::serve(listener, service).with_graceful_shutdown(stop.cancelled_owned());
        if let Err(error) = server.await {
            tracing::warn!(%error, "a local network share stopped listening");
        }
    }
}

fn on_local_network(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local() || v4.is_loopback(),
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unicast_link_local() || v6.is_unique_local(),
    }
}

async fn guard(
    ConnectInfo(Device(peer)): ConnectInfo<Device>,
    request: Request,
    next: Next,
) -> Response {
    if !on_local_network(peer.ip()) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    for (name, value) in [
        (header::CACHE_CONTROL, "no-store"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    // The page that takes files sets its own, to allow its one script.
    headers
        .entry(header::CONTENT_SECURITY_POLICY)
        .or_insert(HeaderValue::from_static(POLICY));
    response
}

/// The address a request came from.
#[derive(Debug, Clone, Copy)]
struct Device(SocketAddr);

impl Connected<IncomingStream<'_, Limited>> for Device {
    fn connect_info(stream: IncomingStream<'_, Limited>) -> Self {
        Self(*stream.remote_addr())
    }
}

/// How many connections each device has open.
type Open = Arc<Mutex<HashMap<IpAddr, usize>>>;

/// A listener that drops connections beyond the limits, so one device on the network cannot use
/// up the files and sockets of the whole application.
struct Limited {
    listener: TcpListener,
    open: Open,
}

/// Takes one of `total` places for `device`, which may hold `each` of them.
fn claim(open: &Open, device: IpAddr, total: usize, each: usize) -> Option<Place> {
    let mut held = open.lock().unwrap_or_else(PoisonError::into_inner);
    let taken: usize = held.values().sum();
    let own = held.get(&device).copied().unwrap_or(0);
    if taken >= total || own >= each {
        return None;
    }
    held.insert(device, own + 1);
    Some(Place {
        open: Arc::clone(open),
        device,
    })
}

struct Place {
    open: Open,
    device: IpAddr,
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut held = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(count) = held.get_mut(&self.device) {
            *count -= 1;
            if *count == 0 {
                held.remove(&self.device);
            }
        }
    }
}

/// A connection that gives its place back when it closes.
struct Held {
    stream: TcpStream,
    _place: Place,
}

impl AsyncRead for Held {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(context, buffer)
    }
}

impl AsyncWrite for Held {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(context, data)
    }

    fn poll_flush(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
}

impl Listener for Limited {
    type Io = Held;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Held, SocketAddr) {
        loop {
            match self.listener.accept().await {
                Ok((stream, address)) => {
                    if let Some(place) = claim(
                        &self.open,
                        address.ip(),
                        MAX_CONNECTIONS,
                        MAX_CONNECTIONS_PER_DEVICE,
                    ) {
                        return (
                            Held {
                                stream,
                                _place: place,
                            },
                            address,
                        );
                    }
                }
                // Such as running out of files: wait rather than spin.
                Err(error) => {
                    tracing::debug!(%error, "a shared page could not take a connection");
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            }
        }
    }

    fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.listener.local_addr()
    }
}

/// Compares without telling by its duration how much of a guess was right.
fn same(left: &str, right: &str) -> bool {
    left.len() == right.len()
        && left
            .bytes()
            .zip(right.bytes())
            .fold(0, |difference, (a, b)| difference | (a ^ b))
            == 0
}

impl Page {
    fn admits(&self, token: &str) -> bool {
        !self.stop.is_cancelled() && same(token, &self.token)
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

async fn index(State(page): State<Arc<Page>>, Path(token): Path<String>) -> Response {
    if !page.admits(&token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let mut list = String::new();
    for (number, item) in page.items.iter().enumerate() {
        let suffix = if item.folder { ".zip" } else { "" };
        // Writing to a string cannot fail.
        let _ = write!(
            list,
            "<li><a href=\"{number}\">{}{suffix}</a></li>",
            escape(&item.name)
        );
    }
    let html = format!(
        "<!doctype html><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>Procyon</title>\
         <style>body{{font:18px system-ui;margin:24px}}li{{margin:16px 0;word-break:break-all}}</style>\
         <h1>Procyon</h1><ul>{list}</ul>"
    );
    let html_type = (header::CONTENT_TYPE, "text/html; charset=utf-8".to_owned());
    if page.receive.is_none() {
        return ([html_type], html).into_response();
    }
    let nonce = receive::secret();
    let form = receive::form(&nonce);
    let policy = format!("{POLICY}; script-src 'nonce-{nonce}'; connect-src 'self'");
    (
        [html_type, (header::CONTENT_SECURITY_POLICY, policy)],
        html + &form,
    )
        .into_response()
}

/// One file sent back through the page.
async fn upload(
    State(page): State<Arc<Page>>,
    ConnectInfo(Device(peer)): ConnectInfo<Device>,
    Path((token, name)): Path<(String, String)>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    if !page.admits(&token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(receiver) = &page.receive else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(_place) = claim(
        &page.transfers,
        peer.ip(),
        MAX_TRANSFERS,
        MAX_TRANSFERS_PER_DEVICE,
    ) else {
        return busy();
    };
    let announced = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    tokio::select! {
        received = receiver.receive(&name, announced, body) => match received {
            Ok(()) => StatusCode::CREATED.into_response(),
            Err(error) => {
                tracing::debug!(%error, "a file sent to a share was refused");
                (error.status(), error.to_string()).into_response()
            }
        },
        () = page.stop.cancelled() => StatusCode::GONE.into_response(),
    }
}

fn busy() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Too many files at once. Try again shortly.",
    )
        .into_response()
}

async fn download(
    State(page): State<Arc<Page>>,
    ConnectInfo(Device(peer)): ConnectInfo<Device>,
    Path((token, number)): Path<(String, usize)>,
) -> Response {
    if !page.admits(&token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(item) = page.items.get(number) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(slot) = claim(
        &page.transfers,
        peer.ip(),
        MAX_TRANSFERS,
        MAX_TRANSFERS_PER_DEVICE,
    ) else {
        return busy();
    };
    // The item may have been replaced since it was shared; a link must not lead elsewhere.
    let Ok(metadata) = tokio::fs::symlink_metadata(&item.path).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let (name, length, body) = if item.folder && metadata.is_dir() {
        let (zipped, complete) = archive::zip_folder(item.path.clone(), item.name.clone(), BUFFER);
        (
            format!("{}.zip", item.name),
            None,
            stoppable(zipped, complete, page.stop.clone(), slot),
        )
    } else if !item.folder && metadata.is_file() {
        let Ok(file) = tokio::fs::File::open(&item.path).await else {
            return StatusCode::NOT_FOUND.into_response();
        };
        (
            item.name.clone(),
            Some(metadata.len()),
            stoppable(file, std::future::ready(true), page.stop.clone(), slot),
        )
    } else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let disposition = format!(
        "attachment; filename*=UTF-8''{}",
        utf8_percent_encode(&name, NON_ALPHANUMERIC)
    );
    let mut response = (
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_owned()),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        Body::from_stream(ReaderStream::new(body)),
    )
        .into_response();
    if let Some(length) = length {
        response
            .headers_mut()
            .insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    }
    response
}

/// Passes `source` on until the share is stopped. A download that was cut off, or whose source
/// reports it is not `complete`, ends in an error so that the browser does not keep it as whole.
fn stoppable(
    mut source: impl AsyncRead + Unpin + Send + 'static,
    complete: impl Future<Output = bool> + Send + 'static,
    stop: CancellationToken,
    slot: Place,
) -> Checked {
    let (mut into, from) = tokio::io::duplex(BUFFER);
    let (verdict, checked) = oneshot::channel();
    tokio::spawn(async move {
        let whole = tokio::select! {
            copied = copy(&mut source, &mut into) => copied.is_ok() && complete.await,
            () = stop.cancelled() => false,
        };
        drop(slot);
        // Nobody listens when the browser went away.
        let _ = verdict.send(whole);
    });
    Checked {
        from,
        verdict: checked,
    }
}

/// Copies `source`, giving up on a reader that takes nothing for [`IDLE`].
async fn copy(
    source: &mut (impl AsyncRead + Unpin),
    into: &mut DuplexStream,
) -> std::io::Result<()> {
    let mut buffer = vec![0; BUFFER];
    loop {
        let read = source.read(&mut buffer).await?;
        if read == 0 {
            return Ok(());
        }
        tokio::time::timeout(IDLE, into.write_all(&buffer[..read])).await??;
    }
}

/// A download whose end counts only once its producer says it was whole.
struct Checked {
    from: DuplexStream,
    verdict: oneshot::Receiver<bool>,
}

impl AsyncRead for Checked {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = buffer.filled().len();
        ready!(Pin::new(&mut self.from).poll_read(context, buffer))?;
        if buffer.filled().len() > before || buffer.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        match ready!(Pin::new(&mut self.verdict).poll(context)) {
            Ok(true) => Poll::Ready(Ok(())),
            _ => Poll::Ready(Err(std::io::Error::other("the download was cut off"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take(open: &Open, device: IpAddr) -> Option<Place> {
        claim(open, device, MAX_CONNECTIONS, MAX_CONNECTIONS_PER_DEVICE)
    }

    #[test]
    fn one_device_cannot_take_every_connection() {
        let open = Open::default();
        let first = IpAddr::from([192, 168, 1, 2]);
        let held: Vec<_> = (0..MAX_CONNECTIONS_PER_DEVICE)
            .map(|_| take(&open, first).expect("a place"))
            .collect();
        assert!(take(&open, first).is_none());
        assert!(take(&open, IpAddr::from([192, 168, 1, 3])).is_some());
        drop(held);
        assert!(take(&open, first).is_some());
    }
}
