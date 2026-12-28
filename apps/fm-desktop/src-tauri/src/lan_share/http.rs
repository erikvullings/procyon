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
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::serve::{IncomingStream, Listener};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use tokio::io::{AsyncRead, AsyncWrite, DuplexStream, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};
use tokio_util::io::ReaderStream;
use tokio_util::sync::CancellationToken;

use super::{Item, archive};

/// Bytes held between a file and the connection sending it.
const BUFFER: usize = 64 * 1024;
/// Downloads of one share at a time; a ZIP keeps a worker thread for as long as it runs.
const MAX_DOWNLOADS: usize = 8;
/// Connections of one share, and of one device, at a time.
const MAX_CONNECTIONS: usize = 64;
const MAX_CONNECTIONS_PER_DEVICE: usize = 16;

struct Page {
    token: String,
    items: Vec<Item>,
    stop: CancellationToken,
    downloads: Arc<Semaphore>,
}

/// Answers requests until the listener fails; the caller drops this to stop listening.
pub(super) fn serve(
    listener: TcpListener,
    token: String,
    items: Vec<Item>,
    stop: CancellationToken,
) -> impl Future<Output = ()> {
    let page = Arc::new(Page {
        token,
        items,
        stop: stop.clone(),
        downloads: Arc::new(Semaphore::new(MAX_DOWNLOADS)),
    });
    let router = Router::new()
        .route("/s/{token}/", get(index))
        .route("/s/{token}/{number}", get(download))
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
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; style-src 'unsafe-inline'",
        ),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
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

/// Takes one place among the connections of `device`, if there is one.
fn claim(open: &Open, device: IpAddr) -> Option<Place> {
    let mut held = open.lock().unwrap_or_else(PoisonError::into_inner);
    let total: usize = held.values().sum();
    let own = held.get(&device).copied().unwrap_or(0);
    if total >= MAX_CONNECTIONS || own >= MAX_CONNECTIONS_PER_DEVICE {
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
                    if let Some(place) = claim(&self.open, address.ip()) {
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
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], html).into_response()
}

async fn download(
    State(page): State<Arc<Page>>,
    Path((token, number)): Path<(String, usize)>,
) -> Response {
    if !page.admits(&token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(item) = page.items.get(number) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(slot) = Arc::clone(&page.downloads).try_acquire_owned() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "Too many downloads at once. Try again shortly.",
        )
            .into_response();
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
    slot: OwnedSemaphorePermit,
) -> Checked {
    let (mut into, from) = tokio::io::duplex(BUFFER);
    let (verdict, checked) = oneshot::channel();
    tokio::spawn(async move {
        let whole = tokio::select! {
            copied = tokio::io::copy(&mut source, &mut into) => copied.is_ok() && complete.await,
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

    #[test]
    fn one_device_cannot_take_every_connection() {
        let open = Open::default();
        let first = IpAddr::from([192, 168, 1, 2]);
        let held: Vec<_> = (0..MAX_CONNECTIONS_PER_DEVICE)
            .map(|_| claim(&open, first).expect("a place"))
            .collect();
        assert!(claim(&open, first).is_none());
        assert!(claim(&open, IpAddr::from([192, 168, 1, 3])).is_some());
        drop(held);
        assert!(claim(&open, first).is_some());
    }
}
