//! The pages of one share: a list of the shared items and their downloads.

use std::fmt::Write as _;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, Path, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use tokio::io::{AsyncRead, DuplexStream};
use tokio::net::TcpListener;
use tokio_util::io::ReaderStream;
use tokio_util::sync::CancellationToken;

use super::{Item, archive};

/// Bytes held between a file and the connection sending it.
const BUFFER: usize = 64 * 1024;

struct Page {
    token: String,
    items: Vec<Item>,
    stop: CancellationToken,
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
    });
    let router = Router::new()
        .route("/s/{token}/", get(index))
        .route("/s/{token}/{number}", get(download))
        .with_state(page)
        .layer(middleware::from_fn(guard));
    let service = router.into_make_service_with_connect_info::<SocketAddr>();
    async move {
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
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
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
    // The item may have been replaced since it was shared; a link must not lead elsewhere.
    let Ok(metadata) = tokio::fs::symlink_metadata(&item.path).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let (name, length, body) = if item.folder && metadata.is_dir() {
        let zipped = archive::zip_folder(item.path.clone(), item.name.clone(), BUFFER);
        (
            format!("{}.zip", item.name),
            None,
            stoppable(zipped, page.stop.clone()),
        )
    } else if !item.folder && metadata.is_file() {
        let Ok(file) = tokio::fs::File::open(&item.path).await else {
            return StatusCode::NOT_FOUND.into_response();
        };
        (
            item.name.clone(),
            Some(metadata.len()),
            stoppable(file, page.stop.clone()),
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

/// Passes `source` on until the share is stopped, which cuts the download off.
fn stoppable(
    mut source: impl AsyncRead + Unpin + Send + 'static,
    stop: CancellationToken,
) -> DuplexStream {
    let (mut into, from) = tokio::io::duplex(BUFFER);
    tokio::spawn(async move {
        tokio::select! {
            // A failure here ends the response early: the browser reports a broken download.
            _ = tokio::io::copy(&mut source, &mut into) => {}
            () = stop.cancelled() => {}
        }
    });
    from
}
