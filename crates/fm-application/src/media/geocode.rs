//! Place search through a Photon-compatible geocoder (task 0532).
//!
//! As with tiles, the backend asks the provider, so the web view contacts no third party. Only the
//! typed text and a result limit are sent, under the application's user agent, at most once a
//! second, without following redirects and never while online map access is off.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use fm_settings::Settings;
use fm_transport_dto::{GeocodePlaceDto, GeocodeResponseDto};
use serde_json::Value;
use tokio::sync::Semaphore;
use tokio::time::Instant;
use url::Url;

use crate::error::ApplicationError;

const MIN_INTERVAL: Duration = Duration::from_secs(1);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RESPONSE_BYTES: usize = 512 * 1024;
/// Searches allowed to wait for their turn.
const MAX_WAITING: usize = 3;
const MAX_QUERY_CHARS: usize = 200;
const MAX_PLACES: usize = 8;
const MAX_TEXT_CHARS: usize = 200;

/// Sends typed queries to the configured geocoder.
pub(crate) struct GeocodeService {
    settings: Arc<Mutex<Settings>>,
    client: Option<reqwest::Client>,
    waiting: Semaphore,
    last_request: tokio::sync::Mutex<Option<Instant>>,
}

impl GeocodeService {
    pub(crate) fn new(settings: Arc<Mutex<Settings>>) -> Self {
        let client = reqwest::Client::builder()
            .user_agent(format!(
                "Procyon/{} (file manager; https://github.com/erikvullings/procyon)",
                env!("CARGO_PKG_VERSION")
            ))
            .timeout(REQUEST_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .referer(false)
            .build()
            .ok();
        Self {
            settings,
            client,
            waiting: Semaphore::new(MAX_WAITING),
            last_request: tokio::sync::Mutex::new(None),
        }
    }

    /// The configured endpoint, while searching is allowed.
    fn endpoint(&self) -> Result<Url, ApplicationError> {
        self.settings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .map
            .geocoder_endpoint()
            .ok_or(ApplicationError::PermissionDenied)
    }

    pub(crate) async fn search(&self, query: &str) -> Result<GeocodeResponseDto, ApplicationError> {
        let query = query.trim();
        let length = query.chars().count();
        if !(2..=MAX_QUERY_CHARS).contains(&length) {
            return Err(ApplicationError::InvalidRequest(
                "a place search needs 2 to 200 characters".to_owned(),
            ));
        }
        // Fails before queueing when searching is off.
        self.endpoint()?;
        let _place = self
            .waiting
            .try_acquire()
            .map_err(|_| ApplicationError::ProviderUnavailable)?;
        let mut last = self.last_request.lock().await;
        if let Some(previous) = *last {
            tokio::time::sleep_until(previous + MIN_INTERVAL).await;
        }
        // The settings may have changed while waiting.
        let url = search_url(self.endpoint()?, query);
        let attribution = attribution(&url);
        let client = self.client.as_ref().ok_or(ApplicationError::Internal)?;
        *last = Some(Instant::now());
        let mut response = client
            .get(url)
            .send()
            .await
            .map_err(|_| ApplicationError::ProviderUnavailable)?;
        if response.status() != reqwest::StatusCode::OK {
            return Err(ApplicationError::ProviderUnavailable);
        }
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| ApplicationError::ProviderUnavailable)?
        {
            if body.len() + chunk.len() > MAX_RESPONSE_BYTES {
                return Err(ApplicationError::ProviderUnavailable);
            }
            body.extend_from_slice(&chunk);
        }
        let parsed: Value =
            serde_json::from_slice(&body).map_err(|_| ApplicationError::ProviderUnavailable)?;
        Ok(GeocodeResponseDto {
            places: places(&parsed)?,
            attribution,
        })
    }
}

/// The endpoint with exactly one `q` and one `limit`; other parameters (a key, say) stay.
fn search_url(mut url: Url, query: &str) -> Url {
    let kept: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(name, _)| name != "q" && name != "limit")
        .map(|(name, value)| (name.into_owned(), value.into_owned()))
        .collect();
    url.query_pairs_mut()
        .clear()
        .extend_pairs(kept)
        .append_pair("q", query)
        .append_pair("limit", &MAX_PLACES.to_string());
    url
}

fn attribution(url: &Url) -> String {
    match url.host_str() {
        Some("photon.komoot.io") => {
            "Search by Photon (komoot), data \u{a9} OpenStreetMap contributors".to_owned()
        }
        host => format!(
            "Search by {}, data \u{a9} OpenStreetMap contributors",
            host.unwrap_or_default()
        ),
    }
}

fn places(response: &Value) -> Result<Vec<GeocodePlaceDto>, ApplicationError> {
    let features = response["features"]
        .as_array()
        .ok_or(ApplicationError::ProviderUnavailable)?;
    Ok(features.iter().filter_map(place).take(MAX_PLACES).collect())
}

fn on_earth(longitude: f64, latitude: f64) -> bool {
    (-180.0..=180.0).contains(&longitude) && (-90.0..=90.0).contains(&latitude)
}

fn place(feature: &Value) -> Option<GeocodePlaceDto> {
    let position = &feature["geometry"]["coordinates"];
    let (longitude, latitude) = (position[0].as_f64()?, position[1].as_f64()?);
    if !on_earth(longitude, latitude) {
        return None;
    }
    let properties = &feature["properties"];
    let text = |key: &str| -> Option<String> {
        let value: String = properties[key]
            .as_str()?
            .chars()
            .take(MAX_TEXT_CHARS)
            .collect();
        (!value.is_empty()).then_some(value)
    };
    let street = text("street").map(|street| match text("housenumber") {
        Some(number) => format!("{street} {number}"),
        None => street,
    });
    let name = text("name").or_else(|| street.clone())?;
    let mut detail: Vec<String> = [street, text("city"), text("state"), text("country")]
        .into_iter()
        .flatten()
        .filter(|part| *part != name)
        .collect();
    detail.dedup();
    // Photon gives west, north, east, south.
    let bounds = properties["extent"].as_array().and_then(|extent| {
        let at = |index: usize| extent.get(index).and_then(Value::as_f64);
        let (west, north, east, south) = (at(0)?, at(1)?, at(2)?, at(3)?);
        (on_earth(west, south) && on_earth(east, north) && west <= east && south <= north)
            .then_some([west, south, east, north])
    });
    Some(GeocodePlaceDto {
        name,
        detail: detail.join(", "),
        longitude,
        latitude,
        bounds,
    })
}

#[cfg(test)]
#[path = "geocode_tests.rs"]
mod tests;
