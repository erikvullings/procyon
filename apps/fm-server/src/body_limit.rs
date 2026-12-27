//! The request-body ceiling: the configured one everywhere, except for saving an edited file,
//! whose body is the whole document (task 0512).

use std::convert::Infallible;

use axum::body::Body;
use axum::extract::State;
use axum::http::Request;
use axum::middleware::Next;
use axum::response::Response;
use tower::{Layer, ServiceExt};
use tower_http::limit::RequestBodyLimitLayer;

use crate::config::ServerConfig;

const EDITOR_SAVE_PATH: &str = "/api/v1/files/editable/save";

/// The largest save: the largest editable file, tripled for a re-encoding to UTF-8 and JSON
/// escaping.
pub(crate) const EDITOR_SAVE_BODY_BYTES: usize =
    fm_settings::EDITOR_MAX_FILE_MB_RANGE.1 as usize * 3 * 1024 * 1024;

#[derive(Debug, Clone, Copy)]
pub(crate) struct BodyLimits {
    general: usize,
    editor_save: usize,
}

impl BodyLimits {
    /// A ceiling an operator lowered below the default applies to saving too.
    pub(crate) fn new(config: &ServerConfig) -> Self {
        let general = config.max_body_bytes;
        let editor_save = if general < ServerConfig::default().max_body_bytes {
            general
        } else {
            general.max(EDITOR_SAVE_BODY_BYTES)
        };
        Self {
            general,
            editor_save,
        }
    }
}

pub(crate) async fn limit_request_body(
    State(limits): State<BodyLimits>,
    request: Request<Body>,
    next: Next,
) -> Response {
    let limit = if request.uri().path() == EDITOR_SAVE_PATH {
        limits.editor_save
    } else {
        limits.general
    };
    let service =
        RequestBodyLimitLayer::new(limit).layer(tower::service_fn(move |request: Request<_>| {
            let next = next.clone();
            async move { Ok::<_, Infallible>(next.run(request.map(Body::new)).await) }
        }));
    match service.oneshot(request).await {
        Ok(response) => response.map(Body::new),
        Err(never) => match never {},
    }
}
