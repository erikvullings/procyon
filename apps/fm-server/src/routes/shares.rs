//! Making, listing and revoking shared links, and the pages behind them (task 0539).

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::body::Body;
use axum::extract::{Extension, Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use fm_application::ApplicationError;
use fm_domain::Location;
use fm_transport_dto::{ApplicationErrorDto, LocationDto};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::sync::{OwnedSemaphorePermit, mpsc, oneshot};
use tower_http::request_id::RequestId;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::audit::{AuditEvent, AuditOperation, SessionIdHeader};
use crate::auth::DeviceId;
use crate::error::{ApiError, extract_request_id, require_within_roots};
use crate::shares::{Link, ShareError, SharedItem};
use crate::state::AppState;

/// A download nobody reads for this long is given up.
const IDLE: Duration = Duration::from_secs(60);

/// What to share, and for how long.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CreateShareRequest {
    /// Files and folders of the server.
    locations: Vec<LocationDto>,
    /// How long the link works, at most 30 days.
    expires_in_seconds: u64,
}

/// A link that is open.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SharedLinkDto {
    id: Uuid,
    /// The page's path on this server; the client puts the server's address in front.
    path: String,
    names: Vec<String>,
    expires_at: DateTime<Utc>,
}

/// The links that are open.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SharedLinksDto {
    links: Vec<SharedLinkDto>,
}

fn dto(link: &Link) -> SharedLinkDto {
    SharedLinkDto {
        id: link.id,
        path: link.path(),
        names: link.items.iter().map(|item| item.name.clone()).collect(),
        expires_at: link.expires_at,
    }
}

/// Makes a read-only link to files and folders.
#[utoipa::path(
    post,
    path = "/api/v1/shares",
    operation_id = "createSharedLink",
    request_body = CreateShareRequest,
    responses(
        (status = 201, description = "The link", body = SharedLinkDto),
        (status = 400, description = "Nothing to share, or too long a lifetime", body = ApplicationErrorDto),
        (status = 403, description = "Outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn create_share(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    session_id: SessionIdHeader,
    device: Option<Extension<DeviceId>>,
    Json(request): Json<CreateShareRequest>,
) -> Result<(StatusCode, Json<SharedLinkDto>), ApiError> {
    let request_id = extract_request_id(&request_id);
    let invalid =
        |message: String| ApiError::new(ApplicationError::InvalidRequest(message), request_id);
    let mut items = Vec::new();
    for location in request.locations {
        if location.provider_id != "local" {
            return Err(invalid("only files of the server can be shared".into()));
        }
        require_within_roots(&location, &state.accessible_roots, request_id)?;
        let location = Location::from(location);
        items.push(item(location).await.map_err(invalid)?);
    }
    let link = state
        .shares
        .create(
            items,
            Duration::from_secs(request.expires_in_seconds),
            device.map(|Extension(device)| device),
        )
        .map_err(|error: ShareError| invalid(error.to_string()))?;
    AuditEvent::new(
        AuditOperation::Download,
        format!("shared link to {} item(s)", link.items.len()),
        session_id.0,
    )
    .log();
    Ok((StatusCode::CREATED, Json(dto(&link))))
}

async fn item(location: Location) -> Result<SharedItem, String> {
    let path = location
        .to_native_path()
        .map_err(|error| error.to_string())?;
    let kind = tokio::fs::symlink_metadata(&path)
        .await
        .map_err(|_| "a chosen file is no longer there".to_owned())?
        .file_type();
    if !(kind.is_file() || kind.is_dir()) {
        return Err("only files and folders can be shared".to_owned());
    }
    Ok(SharedItem {
        name: location.name().map_err(|error| error.to_string())?,
        folder: kind.is_dir(),
        location,
    })
}

/// Lists the links that are open.
#[utoipa::path(
    get,
    path = "/api/v1/shares",
    operation_id = "listSharedLinks",
    responses((status = 200, body = SharedLinksDto))
)]
pub(crate) async fn list_shares(State(state): State<AppState>) -> Json<SharedLinksDto> {
    Json(SharedLinksDto {
        links: state
            .shares
            .list()
            .iter()
            .filter(|link| standing(&state, link))
            .map(|link| dto(link))
            .collect(),
    })
}

/// Ends a link, cutting off downloads through it.
#[utoipa::path(
    delete,
    path = "/api/v1/shares/{id}",
    operation_id = "revokeSharedLink",
    params(("id" = Uuid, Path)),
    responses((status = 204), (status = 404, description = "No such link"))
)]
pub(crate) async fn revoke_share(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> StatusCode {
    if state.shares.revoke(id) {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::NOT_FOUND
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Whether the device that made the link still has its access.
fn standing(state: &AppState, link: &Link) -> bool {
    link.device
        .is_none_or(|device| !state.session_manager.is_revoked(device))
}

/// Headers of everything served to the holder of a link.
fn guarded(mut response: Response) -> Response {
    let headers = response.headers_mut();
    for (name, value) in [
        (header::CACHE_CONTROL, "no-store"),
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

/// The list of what a link shares.
pub(crate) async fn shared_page(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> Response {
    let Some(link) = state
        .shares
        .find(&token)
        .filter(|link| standing(&state, link))
    else {
        return guarded(StatusCode::NOT_FOUND.into_response());
    };
    let mut list = String::new();
    for (number, item) in link.items.iter().enumerate() {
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
    guarded(([(header::CONTENT_TYPE, "text/html; charset=utf-8")], html).into_response())
}

/// One shared file, or one shared folder as a ZIP.
pub(crate) async fn shared_download(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path((token, number)): Path<(String, usize)>,
    headers: HeaderMap,
) -> Response {
    let request_id = extract_request_id(&request_id);
    let Some(link) = state
        .shares
        .find(&token)
        .filter(|link| standing(&state, link))
    else {
        return guarded(StatusCode::NOT_FOUND.into_response());
    };
    let Some(item) = link.items.get(number) else {
        return guarded(StatusCode::NOT_FOUND.into_response());
    };
    let Ok(slot) = Arc::clone(&state.shares.downloads).try_acquire_owned() else {
        return guarded(
            (
                StatusCode::SERVICE_UNAVAILABLE,
                "Too many downloads at once. Try again shortly.",
            )
                .into_response(),
        );
    };
    match download(&state, request_id, item, &headers).await {
        Ok(response) => {
            let link = Arc::clone(&link);
            guarded(response.map(|body| while_open(body, link, slot)))
        }
        // A holder of a link learns nothing about why.
        Err(error) => {
            tracing::debug!(%error, "a shared item could not be served");
            guarded(StatusCode::NOT_FOUND.into_response())
        }
    }
}

async fn download(
    state: &AppState,
    request_id: Uuid,
    shared: &SharedItem,
    headers: &HeaderMap,
) -> Result<Response, String> {
    // Looked at again: the item may have been replaced since, and a link must not lead elsewhere.
    let now = item(shared.location.clone()).await?;
    if now.folder != shared.folder {
        return Err("the item changed".to_owned());
    }
    let location = LocationDto::from(shared.location.clone());
    require_within_roots(&location, &state.accessible_roots, request_id)
        .map_err(|_| "outside the accessible roots".to_owned())?;
    if shared.folder {
        let (_, body) =
            super::download_zip::zip_body(state, std::slice::from_ref(&shared.location))
                .await
                .map_err(|error| error.to_string())?;
        super::download_zip::attachment(body, &format!("{}.zip", shared.name))
            .map_err(|error| error.to_string())
    } else {
        super::media::serve(state, request_id, location, headers, true)
            .await
            .map_err(|_| "the file cannot be read".to_owned())
    }
}

/// `body` until the link is revoked or expires; cut off in an error, never as if it were whole.
///
/// A task of its own moves the bytes, so that the download's slot is given back even when the
/// reader stops reading and nothing polls the body any more.
fn while_open(body: Body, link: Arc<Link>, slot: OwnedSemaphorePermit) -> Body {
    let (into, from) = mpsc::channel(1);
    let (whole, ended) = oneshot::channel();
    tokio::spawn(async move {
        let mut chunks = body.into_data_stream();
        let pump = async {
            while let Some(chunk) = chunks.next().await {
                let failed = chunk.is_err();
                match tokio::time::timeout(IDLE, into.send(chunk)).await {
                    Ok(Ok(())) if !failed => {}
                    _ => return false,
                }
            }
            true
        };
        let complete = tokio::select! {
            biased;
            () = link.revoked.cancelled() => false,
            () = tokio::time::sleep_until(link.expires) => false,
            complete = pump => complete,
        };
        drop(slot);
        // Nobody listens when the reader went away.
        let _ = whole.send(complete);
    });
    let state = Some((from, ended));
    Body::from_stream(futures::stream::unfold(state, |state| async move {
        let (mut from, ended) = state?;
        match from.recv().await {
            Some(chunk) => Some((chunk, Some((from, ended)))),
            None if ended.await.unwrap_or(false) => None,
            None => Some((Err(axum::Error::new("the download was cut off")), None)),
        }
    }))
}

#[cfg(test)]
mod tests {
    use tokio::sync::Semaphore;

    use super::*;
    use crate::shares::Shares;

    #[tokio::test]
    async fn revoking_frees_the_slot_of_a_download_nobody_reads() {
        let shares = Shares::default();
        let item = SharedItem {
            name: "a".into(),
            location: Location::from_native_path(&std::env::temp_dir()).expect("location"),
            folder: true,
        };
        let link = shares
            .create(vec![item], Duration::from_secs(60), None)
            .expect("link");
        let slots = Arc::new(Semaphore::new(1));
        let slot = Arc::clone(&slots).try_acquire_owned().expect("slot");
        let endless = Body::from_stream(futures::stream::repeat_with(|| {
            Ok::<_, std::io::Error>(vec![0_u8; 8])
        }));
        let body = while_open(endless, Arc::clone(&link), slot);

        assert!(shares.revoke(link.id));

        let freed = tokio::time::timeout(Duration::from_secs(5), slots.acquire()).await;
        assert!(freed.is_ok());
        let mut rest = body.into_data_stream();
        let mut cut_off = false;
        while let Some(chunk) = rest.next().await {
            cut_off = chunk.is_err();
        }
        assert!(cut_off);
    }
}
