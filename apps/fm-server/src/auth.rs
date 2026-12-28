//! Session-based authentication for secure server mode (tasks 0064 and 0521).
//!
//! Every `/api/v1` route except health and the API documentation needs a valid token.
//!
//! Tokens are `v2.<kind>.<id>.<expires_unix>.<scope_b64>.<mac_b64>` with
//! `mac = HMAC-SHA256(secret, "v2.<kind>.<id>.<expires_unix>.<scope_b64>")`, checked in constant
//! time. Two kinds exist:
//! - **device** tokens (`d`) are the long-lived credential a paired browser holds. They are sent
//!   as `Authorization: Bearer`, can be listed and revoked, and survive restarts.
//! - **media** tokens (`m`) are short-lived and bound to one URL path prefix. They are the only
//!   credential accepted as `?token=` on media URLs, so a leaked URL grants almost nothing.
//!
//! A device token is also accepted as `?token=` on the SSE stream, the one place a browser
//! `EventSource` cannot send a header.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::extract::State;
use axum::http::{Request, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use thiserror::Error;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::config::SessionSecret;

type HmacSha256 = Hmac<Sha256>;

const TOKEN_VERSION: &str = "v2";
const DAY_SECONDS: u64 = 24 * 60 * 60;
/// Default lifetime of a device token, in days.
pub const DEFAULT_DEVICE_TOKEN_DAYS: u64 = 30;
/// Lifetime of a media token, in seconds.
pub const MEDIA_TOKEN_SECONDS: u64 = 10 * 60;
/// A terminal token opens a shell, so it is good for one connection made at once.
pub const TERMINAL_TOKEN_SECONDS: u64 = 30;
/// The path whose media tokens are short-lived and single-use.
const TERMINAL_TOKEN_PATH: &str = "/api/v1/terminal";
const PAIRING_CODE_SECONDS: u64 = 10 * 60;
const PAIRING_MAX_ATTEMPTS: u8 = 5;
const PAIRING_LOCKOUT_SECONDS: u64 = 60;

/// Paths a media token may be bound to; media elements, map tiles and the event stream cannot
/// send headers.
pub const MEDIA_PATH_PREFIXES: &[&str] = &[
    "/api/v1/media",
    "/api/v1/map/tiles",
    "/api/v1/download",
    "/api/v1/events",
    "/api/v1/terminal",
];
/// Media paths that name no file, so their tokens are bound to the path alone.
const PATHS_WITHOUT_RESOURCE: &[&str] =
    &["/api/v1/map/tiles", "/api/v1/events", "/api/v1/terminal"];

/// A session token issued by this server.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct SessionToken(String);

impl SessionToken {
    /// Wraps a token string.
    pub fn from_string(s: String) -> Self {
        Self(s)
    }

    /// Returns the token as a string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Why a token or pairing attempt was refused.
#[derive(Debug, Error, Eq, PartialEq)]
pub enum SessionValidationError {
    /// No token was presented.
    #[error("missing session token")]
    MissingToken,
    /// The token is not a well-formed v2 token (older formats are retired).
    #[error("invalid session token format")]
    InvalidFormat,
    /// The signature does not match.
    #[error("session token verification failed")]
    VerificationFailed,
    /// The token's lifetime is over.
    #[error("session token expired")]
    Expired,
    /// The device the token belongs to was revoked.
    #[error("session token revoked")]
    Revoked,
    /// The token is valid but not for this kind of request or path.
    #[error("session token not valid here")]
    WrongScope,
    /// A single-use token was presented again.
    #[error("token already used")]
    AlreadyUsed,
    /// The pairing code is unknown, used, expired or locked.
    #[error("pairing code rejected")]
    PairingRejected,
}

/// One paired device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeviceRecord {
    /// Stable device identifier, also the token's id.
    pub id: Uuid,
    /// Name the person gave when pairing.
    pub name: String,
    /// When the device was paired, in seconds since the Unix epoch.
    pub issued_unix: u64,
    /// When the device was last seen, in seconds since the Unix epoch.
    pub last_seen_unix: Option<u64>,
    /// Whether the device was revoked.
    pub revoked: bool,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Kind {
    Device,
    Media,
}

impl Kind {
    fn letter(self) -> &'static str {
        match self {
            Self::Device => "d",
            Self::Media => "m",
        }
    }
}

struct Verified {
    kind: Kind,
    id: String,
    scope: String,
}

struct PairingCode {
    code: String,
    expires_unix: u64,
    attempts: u8,
    /// Wrong guesses pause pairing until this time instead of burning the code, so a stranger
    /// who can reach the unauthenticated route cannot lock the operator out for good.
    locked_until_unix: u64,
}

/// Issues and validates tokens, and owns the device list and the pairing code.
pub struct SessionManager {
    secret: SessionSecret,
    /// If true, requests without a valid session token are still allowed.
    /// This relaxation is logged at startup and impossible when binding to
    /// non-loopback addresses (task 0064).
    pub dev_mode_disabled: bool,
    device_token_seconds: u64,
    devices_path: Option<PathBuf>,
    devices: Mutex<Vec<DeviceRecord>>,
    pairing: Mutex<Option<PairingCode>>,
    /// Signatures of the terminal tokens already used, with their expiry.
    used_tokens: Mutex<HashMap<String, u64>>,
}

/// Builds the session manager a server with `config` uses.
pub fn session_manager_for(config: &crate::config::ServerConfig) -> SessionManager {
    let manager = SessionManager::new(config.session_secret.clone(), config.dev_mode_auth_disabled)
        .with_device_token_days(config.device_token_days);
    match &config.device_store_path {
        Some(path) => manager.with_device_store(path.clone()),
        None => manager,
    }
}

/// How long a media token for `path` lives.
pub(crate) fn media_token_seconds(path: &str) -> u64 {
    if within(path, TERMINAL_TOKEN_PATH) {
        TERMINAL_TOKEN_SECONDS
    } else {
        MEDIA_TOKEN_SECONDS
    }
}

/// What a media token is signed for: the path, and for a file URL the exact `location` or
/// `locations` value, so a leaked URL reaches that file only.
fn media_scope(path: &str, resource: Option<&str>) -> String {
    match resource {
        Some(resource) => {
            let digest = URL_SAFE_NO_PAD.encode(Sha256::digest(resource.as_bytes()));
            format!("{path}#{digest}")
        }
        None => path.to_owned(),
    }
}

/// The device a request authenticated as, for tokens issued on its behalf and for streams that
/// must end when it is revoked. Absent in development mode.
#[derive(Debug, Clone, Copy)]
pub struct DeviceId(pub Uuid);

/// Whether `path` is `prefix` or lies below it, on a `/` boundary (`/api/v1/mediaX` is not
/// inside `/api/v1/media`).
fn within(path: &str, prefix: &str) -> bool {
    let prefix = prefix.trim_end_matches('/');
    path == prefix
        || path
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

impl SessionManager {
    /// Creates a manager that keeps its device list in memory only.
    pub fn new(secret: SessionSecret, dev_mode_disabled: bool) -> Self {
        Self {
            secret,
            dev_mode_disabled,
            device_token_seconds: DEFAULT_DEVICE_TOKEN_DAYS * DAY_SECONDS,
            devices_path: None,
            devices: Mutex::new(Vec::new()),
            pairing: Mutex::new(None),
            used_tokens: Mutex::new(HashMap::new()),
        }
    }

    /// Sets how long a newly issued device token stays valid.
    #[must_use]
    pub fn with_device_token_days(mut self, days: u64) -> Self {
        self.device_token_seconds = days.max(1) * DAY_SECONDS;
        self
    }

    /// Keeps the device list in `path` (owner-only permissions) so it survives restarts.
    #[must_use]
    pub fn with_device_store(mut self, path: PathBuf) -> Self {
        match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Vec<DeviceRecord>>(&bytes) {
                Ok(devices) => {
                    *self.devices.get_mut().unwrap_or_else(|e| e.into_inner()) = devices;
                }
                Err(error) => {
                    // Keep the evidence, and start empty: with a persistent store unknown
                    // devices are refused, so a damaged list fails closed.
                    tracing::error!(%error, "the paired-device list is damaged; every device must pair again");
                    let _ = std::fs::rename(&path, path.with_extension("json.corrupt"));
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::error!(%error, "the paired-device list could not be read; every device must pair again");
            }
        }
        self.devices_path = Some(path);
        self
    }

    /// Validates a device token presented as a header. In development mode with auth disabled,
    /// always returns `Ok(())`.
    pub fn validate_token(&self, token: Option<&str>) -> Result<(), SessionValidationError> {
        self.validate_token_at(token, now_unix())
    }

    fn validate_token_at(
        &self,
        token: Option<&str>,
        now: u64,
    ) -> Result<(), SessionValidationError> {
        if self.dev_mode_disabled {
            return Ok(());
        }
        let token = token.ok_or(SessionValidationError::MissingToken)?;
        self.verify_device(token, now)
    }

    /// Decides whether a request may proceed (task 0521): the bearer header must carry a device
    /// token; `?token=` is accepted only for a media token on a path inside its scope and, for a
    /// file URL, with the `resource` it was issued for. Returns the device behind the token.
    pub fn authorize(
        &self,
        header_token: Option<&str>,
        query_token: Option<&str>,
        path: &str,
        resource: Option<&str>,
    ) -> Result<Option<DeviceId>, SessionValidationError> {
        self.authorize_at(header_token, query_token, path, resource, now_unix())
    }

    fn authorize_at(
        &self,
        header_token: Option<&str>,
        query_token: Option<&str>,
        path: &str,
        resource: Option<&str>,
        now: u64,
    ) -> Result<Option<DeviceId>, SessionValidationError> {
        if self.dev_mode_disabled {
            return Ok(None);
        }
        if let Some(token) = header_token {
            let verified = self.verify(token, now)?;
            if verified.kind != Kind::Device {
                return Err(SessionValidationError::WrongScope);
            }
            self.check_device(&verified.id, now)?;
            return Ok(verified.id.parse().ok().map(DeviceId));
        }
        let token = query_token.ok_or(SessionValidationError::MissingToken)?;
        let verified = self.verify(token, now)?;
        if verified.kind != Kind::Media {
            return Err(SessionValidationError::WrongScope);
        }
        let (scope, _) = verified
            .scope
            .split_once('#')
            .unwrap_or((verified.scope.as_str(), ""));
        let resource = resource.filter(|_| {
            !PATHS_WITHOUT_RESOURCE
                .iter()
                .any(|prefix| within(scope, prefix))
        });
        if !MEDIA_PATH_PREFIXES
            .iter()
            .any(|prefix| within(path, prefix))
            || !within(path, scope)
        {
            return Err(SessionValidationError::WrongScope);
        }
        // A terminal token's scope ends in a nonce instead of a resource digest.
        let single_use = within(scope, TERMINAL_TOKEN_PATH);
        if !single_use && media_scope(scope, resource) != verified.scope {
            return Err(SessionValidationError::WrongScope);
        }
        // Revoking a device ends the tokens issued for it.
        self.check_device(&verified.id, now)?;
        if single_use {
            self.use_up(token, now)?;
        }
        Ok(verified.id.parse().ok().map(DeviceId))
    }

    /// Whether `device` has been revoked since it authenticated.
    pub fn is_revoked(&self, device: DeviceId) -> bool {
        self.devices
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|record| record.id == device.0 && record.revoked)
    }

    /// Remembers a single-use token until it expires, refusing it the second time.
    fn use_up(&self, token: &str, now: u64) -> Result<(), SessionValidationError> {
        let mut used = self.used_tokens.lock().unwrap_or_else(|e| e.into_inner());
        used.retain(|_, expires| *expires > now);
        match used.insert(token.to_owned(), now + TERMINAL_TOKEN_SECONDS) {
            None => Ok(()),
            Some(_) => Err(SessionValidationError::AlreadyUsed),
        }
    }

    fn verify_device(&self, token: &str, now: u64) -> Result<(), SessionValidationError> {
        let verified = self.verify(token, now)?;
        if verified.kind != Kind::Device {
            return Err(SessionValidationError::WrongScope);
        }
        self.check_device(&verified.id, now)
    }

    /// A device token is valid while its device is not revoked; unknown ids (tokens minted for
    /// tests or by `issue_token`) have no record to revoke and are accepted.
    fn check_device(&self, id: &str, now: u64) -> Result<(), SessionValidationError> {
        let Ok(id) = id.parse::<Uuid>() else {
            return Err(SessionValidationError::InvalidFormat);
        };
        let mut devices = self.devices.lock().unwrap_or_else(|e| e.into_inner());
        let Some(device) = devices.iter_mut().find(|device| device.id == id) else {
            // With a persistent list every valid token belongs to a listed device, so an
            // unlisted one (list lost or damaged) is refused rather than trusted. Without
            // persistence there is nothing to check against.
            return if self.devices_path.is_some() {
                Err(SessionValidationError::Revoked)
            } else {
                Ok(())
            };
        };
        {
            if device.revoked {
                return Err(SessionValidationError::Revoked);
            }
            // Persisting on every request would be wasteful; a minute of resolution is plenty.
            if device
                .last_seen_unix
                .is_none_or(|seen| now.saturating_sub(seen) >= 60)
            {
                device.last_seen_unix = Some(now);
                // Logged by `persist`; nothing to tell the caller.
                let _ = self.persist(&devices);
            }
        }
        Ok(())
    }

    /// Issues a device token for a new, unnamed device (used by tests and operator tooling).
    pub fn issue_token(&self) -> SessionToken {
        self.register_device("operator".to_owned(), now_unix()).1
    }

    /// Issues a media token bound to `path` (a URL path prefix) and, for a file URL, to the
    /// exact `location`/`locations` value `resource`; valid for [`MEDIA_TOKEN_SECONDS`] and for
    /// as long as `device` is not revoked.
    pub fn issue_media_token(
        &self,
        path: &str,
        resource: Option<&str>,
        device: Option<DeviceId>,
    ) -> Result<SessionToken, SessionValidationError> {
        self.issue_media_token_at(path, resource, device, now_unix())
    }

    fn issue_media_token_at(
        &self,
        path: &str,
        resource: Option<&str>,
        device: Option<DeviceId>,
        now: u64,
    ) -> Result<SessionToken, SessionValidationError> {
        let needs_resource = !PATHS_WITHOUT_RESOURCE
            .iter()
            .any(|prefix| within(path, prefix));
        if !MEDIA_PATH_PREFIXES
            .iter()
            .any(|prefix| within(path, prefix))
            || path.contains('#')
            || needs_resource != resource.is_some()
        {
            return Err(SessionValidationError::WrongScope);
        }
        let id = device.map_or_else(Uuid::new_v4, |device| device.0);
        let scope = if within(path, TERMINAL_TOKEN_PATH) {
            // The nonce keeps two tokens of the same second apart.
            format!("{path}#{}", Uuid::new_v4())
        } else {
            media_scope(path, resource)
        };
        Ok(self.sign(
            Kind::Media,
            &id.to_string(),
            now + media_token_seconds(path),
            &scope,
        ))
    }

    fn register_device(&self, name: String, now: u64) -> (DeviceRecord, SessionToken) {
        let record = DeviceRecord {
            id: Uuid::new_v4(),
            name,
            issued_unix: now,
            last_seen_unix: None,
            revoked: false,
        };
        let token = self.sign(
            Kind::Device,
            &record.id.to_string(),
            now + self.device_token_seconds,
            "",
        );
        let mut devices = self.devices.lock().unwrap_or_else(|e| e.into_inner());
        devices.push(record.clone());
        // Logged by `persist`; nothing to tell the caller.
        let _ = self.persist(&devices);
        (record, token)
    }

    /// Lists every paired device, revoked ones included.
    pub fn devices(&self) -> Vec<DeviceRecord> {
        self.devices
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Revokes a device; its token stops working at once. Returns whether it existed.
    /// `Ok(false)` when there is no such device. An error means the device is refused from now on
    /// but the list could not be saved, so it would be accepted again after a restart.
    pub fn revoke_device(&self, id: Uuid) -> std::io::Result<bool> {
        let mut devices = self.devices.lock().unwrap_or_else(|e| e.into_inner());
        let Some(device) = devices.iter_mut().find(|device| device.id == id) else {
            return Ok(false);
        };
        device.revoked = true;
        self.persist(&devices)?;
        Ok(true)
    }

    /// Starts a pairing window and returns its one-time six-digit code, valid for ten minutes.
    pub fn begin_pairing(&self) -> String {
        self.begin_pairing_at(now_unix())
    }

    fn begin_pairing_at(&self, now: u64) -> String {
        // Rejection sampling keeps the six digits uniform.
        let code = loop {
            let value = u32::from_le_bytes(fm_credentials::random_bytes::<4>());
            if value < 4_294_000_000 {
                break format!("{:06}", value % 1_000_000);
            }
        };
        *self.pairing.lock().unwrap_or_else(|e| e.into_inner()) = Some(PairingCode {
            code: code.clone(),
            expires_unix: now + PAIRING_CODE_SECONDS,
            attempts: 0,
            locked_until_unix: 0,
        });
        code
    }

    /// Exchanges the pairing code, once, for a device token.
    pub fn pair(
        &self,
        code: &str,
        device_name: &str,
    ) -> Result<(DeviceRecord, SessionToken), SessionValidationError> {
        self.pair_at(code, device_name, now_unix())
    }

    fn pair_at(
        &self,
        code: &str,
        device_name: &str,
        now: u64,
    ) -> Result<(DeviceRecord, SessionToken), SessionValidationError> {
        {
            let mut slot = self.pairing.lock().unwrap_or_else(|e| e.into_inner());
            let pairing = slot
                .as_mut()
                .ok_or(SessionValidationError::PairingRejected)?;
            if now >= pairing.expires_unix {
                *slot = None;
                return Err(SessionValidationError::PairingRejected);
            }
            if now < pairing.locked_until_unix {
                return Err(SessionValidationError::PairingRejected);
            }
            if !bool::from(pairing.code.as_bytes().ct_eq(code.trim().as_bytes())) {
                // Six digits are guessable; a few wrong attempts pause pairing for a while.
                pairing.attempts += 1;
                if pairing.attempts >= PAIRING_MAX_ATTEMPTS {
                    pairing.attempts = 0;
                    pairing.locked_until_unix = now + PAIRING_LOCKOUT_SECONDS;
                }
                return Err(SessionValidationError::PairingRejected);
            }
            *slot = None;
        }
        let name = device_name.trim();
        let name = if name.is_empty() { "Browser" } else { name };
        Ok(self.register_device(name.chars().take(80).collect(), now))
    }

    fn sign(&self, kind: Kind, id: &str, expires: u64, scope: &str) -> SessionToken {
        let scope = URL_SAFE_NO_PAD.encode(scope);
        let payload = format!("{TOKEN_VERSION}.{}.{id}.{expires}.{scope}", kind.letter());
        let mac = URL_SAFE_NO_PAD.encode(self.mac(&payload).finalize().into_bytes());
        SessionToken(format!("{payload}.{mac}"))
    }

    fn mac(&self, payload: &str) -> HmacSha256 {
        // HMAC accepts keys of any length, so construction cannot fail.
        let mut mac = <HmacSha256 as KeyInit>::new_from_slice(self.secret.as_bytes())
            .unwrap_or_else(|_| unreachable!("HMAC accepts any key length"));
        mac.update(payload.as_bytes());
        mac
    }

    /// Checks format, signature (constant time) and expiry.
    fn verify(&self, token: &str, now: u64) -> Result<Verified, SessionValidationError> {
        let parts: Vec<&str> = token.split('.').collect();
        let [version, kind, id, expires, scope, mac] = parts[..] else {
            return Err(SessionValidationError::InvalidFormat);
        };
        if version != TOKEN_VERSION {
            return Err(SessionValidationError::InvalidFormat);
        }
        let kind = match kind {
            "d" => Kind::Device,
            "m" => Kind::Media,
            _ => return Err(SessionValidationError::InvalidFormat),
        };
        let expires: u64 = expires
            .parse()
            .map_err(|_| SessionValidationError::InvalidFormat)?;
        let mac = URL_SAFE_NO_PAD
            .decode(mac)
            .map_err(|_| SessionValidationError::InvalidFormat)?;
        let payload = format!("{version}.{}.{id}.{expires}.{scope}", kind.letter());
        // `verify_slice` compares in constant time and rejects a wrong length.
        self.mac(&payload)
            .verify_slice(&mac)
            .map_err(|_| SessionValidationError::VerificationFailed)?;
        if now >= expires {
            return Err(SessionValidationError::Expired);
        }
        let scope = URL_SAFE_NO_PAD
            .decode(scope)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .ok_or(SessionValidationError::InvalidFormat)?;
        Ok(Verified {
            kind,
            id: id.to_owned(),
            scope,
        })
    }

    fn persist(&self, devices: &[DeviceRecord]) -> std::io::Result<()> {
        let Some(path) = &self.devices_path else {
            return Ok(());
        };
        write_private(path, &serde_json::to_vec_pretty(devices)?).inspect_err(
            |error| tracing::warn!(%error, "the paired-device list could not be saved"),
        )
    }
}

/// Writes `bytes` to `path` readable by the owner only, through a fresh sibling file that is
/// renamed into place, so a crash never leaves a half-written file.
pub(crate) fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("tmp");
    // A stale file could carry looser permissions; start from nothing.
    let _ = std::fs::remove_file(&temporary);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temporary, path)
}

/// Routes reachable without a session token: an unauthenticated health probe, the pairing
/// exchange, and the API documentation surfaces, none of which touches the filesystem.
const PUBLIC_PATHS: &[&str] = &["/api/v1/health", "/api/v1/auth/pair"];
// `/api/v1/shared/` holds the pages of shared links: the unguessable address is the permission.
const PUBLIC_PATH_PREFIXES: &[&str] = &[
    "/api/v1/docs",
    "/api/v1/openapi.json",
    crate::shares::PUBLIC_PREFIX,
];

/// Middleware that enforces session authentication on every other `/api/v1` route.
pub async fn require_session(
    State(manager): State<Arc<SessionManager>>,
    request: Request<Body>,
    next: Next,
) -> Result<Response, StatusCode> {
    let mut request = request;
    let path = request.uri().path();
    if PUBLIC_PATHS.contains(&path) || PUBLIC_PATH_PREFIXES.iter().any(|p| path.starts_with(p)) {
        return Ok(next.run(request).await);
    }

    let header_token = request
        .headers()
        .get("authorization")
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "))
        .map(str::to_owned);
    let query_token = query_token(request.uri());

    let resource = query_resource(request.uri());
    let device = manager
        .authorize(
            header_token.as_deref(),
            query_token.as_deref(),
            path,
            resource.as_deref(),
        )
        .map_err(|_| StatusCode::UNAUTHORIZED)?;
    if let Some(device) = device {
        request.extensions_mut().insert(device);
    }

    Ok(next.run(request).await)
}

/// Extracts the `token` query parameter, if present.
fn query_token(uri: &axum::http::Uri) -> Option<String> {
    let query = uri.query()?;
    query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key == "token").then(|| percent_decode(value))
    })
}

/// The file a media URL names: its single `location` or `locations` value, decoded as the
/// route's query extractor decodes it. `None` when there is none or more than one.
fn query_resource(uri: &axum::http::Uri) -> Option<String> {
    let mut values = uri.query()?.split('&').filter_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        matches!(percent_decode(key).as_str(), "location" | "locations")
            .then(|| percent_decode(&value.replace('+', " ")))
    });
    let value = values.next()?;
    values.next().is_none().then_some(value)
}

/// The request URI with every `token` query value replaced, safe to write to logs (task 0521).
pub fn redact_uri(uri: &axum::http::Uri) -> String {
    // The address of a shared link is what grants access to it.
    let path = match uri.path().strip_prefix(crate::shares::PUBLIC_PREFIX) {
        Some(rest) => {
            let after = rest.find('/').map_or("", |slash| &rest[slash..]);
            format!("{}REDACTED{after}", crate::shares::PUBLIC_PREFIX)
        }
        None => uri.path().to_owned(),
    };
    let Some(query) = uri.query() else {
        return path;
    };
    let query = query
        .split('&')
        .map(|pair| match pair.split_once('=') {
            Some(("token", _)) => "token=REDACTED".to_owned(),
            _ => pair.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("&");
    format!("{path}?{query}")
}

fn percent_decode(value: &str) -> String {
    percent_encoding::percent_decode_str(value)
        .decode_utf8_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manager() -> SessionManager {
        SessionManager::new(SessionSecret::random(), false)
    }

    #[test]
    fn dev_mode_disables_auth() {
        let manager = SessionManager::new(SessionSecret::random(), true);
        assert!(manager.validate_token(None).is_ok());
        assert!(manager.validate_token(Some("invalid")).is_ok());
    }

    #[test]
    fn missing_token_is_rejected() {
        assert_eq!(
            manager().validate_token(None),
            Err(SessionValidationError::MissingToken)
        );
    }

    #[test]
    fn issued_token_can_be_verified_and_is_not_static() {
        let manager = manager();
        let (one, two) = (manager.issue_token(), manager.issue_token());
        assert_ne!(one, two);
        assert!(manager.validate_token(Some(one.as_str())).is_ok());
        assert!(manager.validate_token(Some(two.as_str())).is_ok());
    }

    #[test]
    fn forged_truncated_and_foreign_tokens_are_rejected() {
        let manager = manager();
        let token = manager.issue_token();
        let text = token.as_str();
        let mut forged = text.to_owned();
        forged.pop();
        forged.push(if text.ends_with('A') { 'B' } else { 'A' });
        for bad in [
            "invalid-token",
            "",
            &forged,
            &text[..text.len() - 6],
            "v2.d..0..",
        ] {
            assert!(manager.validate_token(Some(bad)).is_err(), "{bad}");
        }
        let other = SessionManager::new(SessionSecret::random(), false);
        assert!(other.validate_token(Some(text)).is_err());
    }

    #[test]
    fn a_retired_v1_token_is_rejected() {
        let v1 = format!("{}-{}", "a".repeat(64), Uuid::new_v4());
        assert_eq!(
            manager().validate_token(Some(&v1)),
            Err(SessionValidationError::InvalidFormat)
        );
    }

    #[test]
    fn an_expired_token_is_rejected() {
        let manager = manager();
        let token = manager.issue_token();
        let later = now_unix() + DEFAULT_DEVICE_TOKEN_DAYS * DAY_SECONDS + 1;
        assert_eq!(
            manager.validate_token_at(Some(token.as_str()), later),
            Err(SessionValidationError::Expired)
        );
    }

    #[test]
    fn a_revoked_device_token_is_rejected() {
        let manager = manager();
        let (record, token) = manager.register_device("laptop".into(), now_unix());
        assert!(manager.validate_token(Some(token.as_str())).is_ok());
        assert!(manager.revoke_device(record.id).unwrap());
        assert_eq!(
            manager.validate_token(Some(token.as_str())),
            Err(SessionValidationError::Revoked)
        );
    }

    #[test]
    fn query_tokens_are_scoped() {
        let manager = manager();
        let device = manager.issue_token();
        let media = manager
            .issue_media_token("/api/v1/media", Some("a.mp4"), None)
            .unwrap();
        let events = manager
            .issue_media_token("/api/v1/events", None, None)
            .unwrap();
        let now = now_unix();
        let query = |token: &SessionToken, path: &str| {
            manager
                .authorize_at(None, Some(token.as_str()), path, Some("a.mp4"), now)
                .map(|_| ())
        };
        // A device token never travels in a URL.
        assert_eq!(
            query(&device, "/api/v1/events"),
            Err(SessionValidationError::WrongScope)
        );
        assert!(query(&events, "/api/v1/events").is_ok());
        // A file URL's token reaches that file only.
        assert_eq!(
            manager
                .authorize_at(
                    None,
                    Some(media.as_str()),
                    "/api/v1/media",
                    Some("secret.key"),
                    now
                )
                .map(|_| ()),
            Err(SessionValidationError::WrongScope)
        );
        assert_eq!(
            query(&device, "/api/v1/settings"),
            Err(SessionValidationError::WrongScope)
        );
        assert_eq!(
            query(&device, "/api/v1/media"),
            Err(SessionValidationError::WrongScope)
        );
        // A media token works inside its scope only, and never as a header.
        assert!(query(&media, "/api/v1/media").is_ok());
        assert_eq!(
            query(&media, "/api/v1/map/tiles/1/2/3"),
            Err(SessionValidationError::WrongScope)
        );
        assert_eq!(
            query(&media, "/api/v1/settings"),
            Err(SessionValidationError::WrongScope)
        );
        assert_eq!(
            manager
                .authorize_at(Some(media.as_str()), None, "/api/v1/media", None, now)
                .map(|_| ()),
            Err(SessionValidationError::WrongScope)
        );
    }

    #[test]
    fn media_tokens_expire_after_ten_minutes_and_refuse_other_paths() {
        let manager = manager();
        let media = manager
            .issue_media_token("/api/v1/media", Some("a"), None)
            .unwrap();
        let after = now_unix() + MEDIA_TOKEN_SECONDS + 1;
        assert_eq!(
            manager
                .authorize_at(
                    None,
                    Some(media.as_str()),
                    "/api/v1/media",
                    Some("a"),
                    after
                )
                .map(|_| ()),
            Err(SessionValidationError::Expired)
        );
        assert!(
            manager
                .issue_media_token("/api/v1/settings", Some("a"), None)
                .is_err()
        );
        assert!(
            manager
                .issue_media_token("/api/v1/media", None, None)
                .is_err()
        );
    }

    #[test]
    fn a_pairing_code_works_once() {
        let manager = manager();
        let code = manager.begin_pairing();
        let (record, token) = manager.pair(&code, "Erik's laptop").unwrap();
        assert_eq!(record.name, "Erik's laptop");
        assert!(manager.validate_token(Some(token.as_str())).is_ok());
        assert_eq!(
            manager.pair(&code, "again").map(|_| ()),
            Err(SessionValidationError::PairingRejected)
        );
        assert_eq!(manager.devices().len(), 1);
    }

    #[test]
    fn a_pairing_code_expires_and_locks_after_wrong_guesses() {
        let manager = manager();
        let now = now_unix();
        let code = manager.begin_pairing_at(now);
        assert!(
            manager
                .pair_at(&code, "late", now + PAIRING_CODE_SECONDS)
                .is_err()
        );
        let code = manager.begin_pairing_at(now);
        let wrong = if code == "000000" { "000001" } else { "000000" };
        for _ in 0..PAIRING_MAX_ATTEMPTS {
            assert!(manager.pair_at(wrong, "guess", now).is_err());
        }
        assert!(manager.pair_at(&code, "right but locked", now).is_err());
        // The pause ends; the code was not burned.
        assert!(
            manager
                .pair_at(
                    &code,
                    "right after the pause",
                    now + PAIRING_LOCKOUT_SECONDS
                )
                .is_ok()
        );
    }

    #[test]
    fn devices_survive_a_restart_in_an_owner_only_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("devices.json");
        let secret = SessionSecret::random();
        let first = SessionManager::new(secret.clone(), false).with_device_store(path.clone());
        let (record, token) = first.register_device("phone".into(), now_unix());
        first.revoke_device(record.id).unwrap();
        let second = SessionManager::new(secret, false).with_device_store(path.clone());
        assert_eq!(second.devices(), first.devices());
        assert_eq!(
            second.validate_token(Some(token.as_str())),
            Err(SessionValidationError::Revoked)
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "mode {mode:o}");
        }
    }

    #[test]
    fn a_shared_link_address_is_not_logged() {
        let uri = "/api/v1/shared/0123abcd/2".parse().expect("uri");
        assert_eq!(redact_uri(&uri), "/api/v1/shared/REDACTED/2");
    }

    #[test]
    fn redaction_replaces_only_the_token() {
        let uri: axum::http::Uri = "/api/v1/media?location=%7B%7D&token=v2.m.x&a=b"
            .parse()
            .unwrap();
        let redacted = redact_uri(&uri);
        assert_eq!(redacted, "/api/v1/media?location=%7B%7D&token=REDACTED&a=b");
        assert!(!redacted.contains("v2.m.x"));
    }

    #[test]
    fn a_persistent_store_refuses_a_token_for_an_unlisted_device() {
        let directory = tempfile::tempdir().unwrap();
        let secret = SessionSecret::random();
        let first = SessionManager::new(secret.clone(), false)
            .with_device_store(directory.path().join("devices.json"));
        let token = first.issue_token();
        // The list is lost (or damaged): the token is validly signed but nobody lists it.
        let second = SessionManager::new(secret, false)
            .with_device_store(directory.path().join("other.json"));
        assert_eq!(
            second.validate_token(Some(token.as_str())),
            Err(SessionValidationError::Revoked)
        );
    }

    #[test]
    fn media_scope_matches_on_a_path_boundary() {
        assert!(within("/api/v1/media", "/api/v1/media"));
        assert!(within("/api/v1/map/tiles/1/2/3", "/api/v1/map/tiles"));
        assert!(!within("/api/v1/mediaX", "/api/v1/media"));
        let manager = manager();
        assert!(
            manager
                .issue_media_token("/api/v1/mediaX", Some("a"), None)
                .is_err()
        );
    }
}
