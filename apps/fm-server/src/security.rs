//! Host allow-list and response security headers (task 0521).

use std::collections::HashSet;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderValue, Request, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::config::ServerConfig;

/// The `Host` names the server answers to; anything else is refused with 421 so a DNS-rebinding
/// page cannot reach a loopback server under an attacker-controlled name.
#[derive(Clone)]
pub(crate) struct AllowedHosts(Arc<HashSet<String>>);

impl AllowedHosts {
    pub(crate) fn new(config: &ServerConfig) -> Self {
        let mut hosts: HashSet<String> = ["localhost", "127.0.0.1", "[::1]"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        hosts.insert(host_name(&config.bind_address.to_string()));
        if config.bind_address.is_ipv6() {
            hosts.insert(format!("[{}]", config.bind_address));
        }
        hosts.extend(config.public_hosts.iter().map(|host| host_name(host)));
        Self(Arc::new(hosts))
    }

    fn allows(&self, host: &str) -> bool {
        self.0.contains(&host_name(host))
    }
}

/// Lower-cases `host` and drops a trailing `:port`.
fn host_name(host: &str) -> String {
    let host = host.trim().to_ascii_lowercase();
    if let Some(rest) = host.strip_prefix('[') {
        // `[::1]:8787` keeps its brackets; the port follows `]`.
        return rest
            .split_once(']')
            .map_or(host.clone(), |(address, _)| format!("[{address}]"));
    }
    match host.rsplit_once(':') {
        Some((name, port)) if port.chars().all(|c| c.is_ascii_digit()) => name.to_owned(),
        _ => host,
    }
}

pub(crate) async fn require_allowed_host(
    State(hosts): State<AllowedHosts>,
    request: Request<Body>,
    next: Next,
) -> Response {
    // The health probe reveals nothing and load balancers often send their own Host.
    if request.uri().path() == "/api/v1/health" {
        return next.run(request).await;
    }
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
        .or_else(|| request.uri().host().map(str::to_owned));
    match host {
        Some(host) if hosts.allows(&host) => next.run(request).await,
        _ => StatusCode::MISDIRECTED_REQUEST.into_response(),
    }
}

/// Adds `X-Content-Type-Options: nosniff` everywhere and `Cache-Control: no-store` to JSON
/// responses that do not set their own caching.
pub(crate) async fn response_headers(request: Request<Body>, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    let is_json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("application/json"));
    if is_json && !headers.contains_key(header::CACHE_CONTROL) {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_names_drop_ports_and_case() {
        assert_eq!(host_name("LocalHost:8787"), "localhost");
        assert_eq!(host_name("[::1]:8787"), "[::1]");
        assert_eq!(host_name("files.example.com"), "files.example.com");
    }

    #[test]
    fn only_loopback_bind_and_public_names_are_allowed() {
        let config = ServerConfig {
            public_hosts: vec!["Files.Example.com".into()],
            ..ServerConfig::default()
        };
        let hosts = AllowedHosts::new(&config);
        assert!(hosts.allows("localhost:1"));
        assert!(hosts.allows("127.0.0.1:8787"));
        assert!(hosts.allows("[::1]:8787"));
        assert!(hosts.allows("files.example.com"));
        assert!(!hosts.allows("evil.example.net"));
        assert!(!hosts.allows("evil.example.net:8787"));
    }
}
