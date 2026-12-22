//! OneDrive's version history and share links (task 0507): `GET .../versions`, a version's
//! `/content`, `POST .../versions/{id}/restoreVersion` and `POST .../createLink`.

use fm_domain::Location;
use fm_vfs::{
    FileVersion, ProviderReadStream, ShareLinkKind, ShareLinkRequest, ShareLinkScope, VfsError,
};
use reqwest::header::{AUTHORIZATION, LOCATION};
use serde::Deserialize;
use tokio_util::io::StreamReader;
use tokio_util::sync::CancellationToken;

use crate::graph::{
    RetryClass, bearer_header_value, build_url, invalid_location, map_status,
    percent_encode_component, send_with_retry,
};
use crate::provider::OneDriveFileSystemProvider;

#[derive(Deserialize)]
struct VersionList {
    #[serde(default)]
    value: Vec<VersionJson>,
}

#[derive(Deserialize)]
struct VersionJson {
    id: String,
    #[serde(rename = "lastModifiedDateTime", default)]
    last_modified: Option<String>,
    #[serde(default)]
    size: Option<u64>,
    #[serde(rename = "lastModifiedBy", default)]
    last_modified_by: Option<ModifiedBy>,
}

#[derive(Deserialize)]
struct ModifiedBy {
    #[serde(default)]
    user: Option<UserJson>,
}

#[derive(Deserialize)]
struct UserJson {
    #[serde(rename = "displayName", default)]
    display_name: Option<String>,
}

impl OneDriveFileSystemProvider {
    /// The versions of the file at `location`, the current one first.
    pub(crate) async fn versions_of(
        &self,
        location: &Location,
        cancellation: &CancellationToken,
    ) -> Result<Vec<FileVersion>, VfsError> {
        let parsed = self.parse(location).await?;
        if parsed.is_root() {
            return Err(invalid_location(location));
        }
        let url = build_url(
            &self.config,
            &format!("{}/versions", parsed.metadata_relative_path()),
        )?;
        let list: VersionList = self
            .get_json_at(url, &parsed.connection_id, &location.uri, cancellation)
            .await?;
        Ok(list
            .value
            .into_iter()
            .enumerate()
            .map(|(index, version)| FileVersion {
                id: version.id,
                modified: version
                    .last_modified
                    .as_deref()
                    .and_then(|text| chrono::DateTime::parse_from_rfc3339(text).ok())
                    .map(|time| time.with_timezone(&chrono::Utc)),
                size: version.size.unwrap_or(0),
                modified_by: version
                    .last_modified_by
                    .and_then(|by| by.user)
                    .and_then(|user| user.display_name),
                current: index == 0,
            })
            .collect())
    }

    /// Opens one version: Graph answers the `/content` request with a redirect to a
    /// preauthenticated URL, which is fetched without the bearer token.
    pub(crate) async fn open_version_stream(
        &self,
        location: &Location,
        version_id: &str,
        cancellation: &CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        let parsed = self.parse(location).await?;
        let token = self.token_for(&parsed.connection_id).await?;
        let url = build_url(
            &self.config,
            &format!(
                "{}/versions/{}/content",
                parsed.metadata_relative_path(),
                percent_encode_component(version_id)
            ),
        )?;
        let response = send_with_retry(
            || {
                self.http
                    .get(url.clone())
                    .header(AUTHORIZATION, bearer_header_value(&token))
            },
            RetryClass::Idempotent,
            &self.config.retry,
            cancellation,
        )
        .await?;
        let status = response.status();
        let download = if status.is_redirection() {
            response
                .headers()
                .get(LOCATION)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned)
                .ok_or_else(|| VfsError::Io {
                    message: "OneDrive sent no download URL for this version".to_owned(),
                })?
        } else if status.is_success() {
            // Some tenants answer with the content directly.
            use futures::TryStreamExt;
            let stream = response.bytes_stream().map_err(std::io::Error::other);
            return Ok(Box::pin(StreamReader::new(stream)));
        } else {
            return Err(map_status(status, &location.uri));
        };
        let http = self.http.clone();
        let response = send_with_retry(
            move || http.get(&download),
            RetryClass::Idempotent,
            &self.config.retry,
            cancellation,
        )
        .await?;
        let status = response.status();
        if !status.is_success() {
            return Err(map_status(status, &location.uri));
        }
        use futures::TryStreamExt;
        let stream = response.bytes_stream().map_err(std::io::Error::other);
        Ok(Box::pin(StreamReader::new(stream)))
    }

    /// Makes `version_id` the file's content again.
    pub(crate) async fn restore(
        &self,
        location: &Location,
        version_id: &str,
        cancellation: &CancellationToken,
    ) -> Result<(), VfsError> {
        let parsed = self.parse(location).await?;
        let token = self.token_for(&parsed.connection_id).await?;
        let url = build_url(
            &self.config,
            &format!(
                "{}/versions/{}/restoreVersion",
                parsed.metadata_relative_path(),
                percent_encode_component(version_id)
            ),
        )?;
        let response = send_with_retry(
            || {
                self.http
                    .post(url.clone())
                    .header(AUTHORIZATION, bearer_header_value(&token))
            },
            // Restoring the same version twice leaves the same content.
            RetryClass::Idempotent,
            &self.config.retry,
            cancellation,
        )
        .await?;
        let status = response.status();
        if status.is_success() {
            Ok(())
        } else {
            Err(map_status(status, &location.uri))
        }
    }
}

#[derive(Deserialize)]
struct LinkResponse {
    link: LinkJson,
}

#[derive(Deserialize)]
struct LinkJson {
    #[serde(rename = "webUrl")]
    web_url: String,
}

impl OneDriveFileSystemProvider {
    /// `POST .../createLink`: Graph returns the existing link when one with the same type and
    /// scope exists, so asking twice is safe.
    pub(crate) async fn share_link(
        &self,
        location: &Location,
        request: &ShareLinkRequest,
        cancellation: &CancellationToken,
    ) -> Result<String, VfsError> {
        let parsed = self.parse(location).await?;
        if parsed.is_root() {
            return Err(invalid_location(location));
        }
        let token = self.token_for(&parsed.connection_id).await?;
        let url = build_url(
            &self.config,
            &format!("{}/createLink", parsed.metadata_relative_path()),
        )?;
        let mut body = serde_json::json!({
            "type": match request.kind {
                ShareLinkKind::View => "view",
                ShareLinkKind::Edit => "edit",
            },
            "scope": match request.scope {
                ShareLinkScope::Organization => "organization",
                ShareLinkScope::Anonymous => "anonymous",
            },
        });
        if let Some(expires) = request.expires {
            body["expirationDateTime"] = serde_json::json!(expires.to_rfc3339());
        }
        let response = send_with_retry(
            || {
                self.http
                    .post(url.clone())
                    .header(AUTHORIZATION, bearer_header_value(&token))
                    .json(&body)
            },
            RetryClass::Idempotent,
            &self.config.retry,
            cancellation,
        )
        .await?;
        let status = response.status();
        if !status.is_success() {
            return Err(map_status(status, &location.uri));
        }
        let created: LinkResponse = response.json().await.map_err(|_| VfsError::Io {
            message: "OneDrive answered a share link request with an unreadable body".to_owned(),
        })?;
        Ok(created.link.web_url)
    }
}
