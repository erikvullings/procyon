//! Object versions of a versioned bucket (task 0534): `ListObjectVersions`, reading one version
//! and restoring it by copying it onto the key again.

use std::time::Duration;

use chrono::{DateTime, Utc};
use fm_vfs::{FileVersion, VfsError};
use rusty_s3::actions::GetObject;
use rusty_s3::{Bucket, Credentials, S3Action};
use serde::Deserialize;

/// The id S3 gives an object written while versioning was off.
const UNVERSIONED_ID: &str = "null";

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ListVersionsResult {
    #[serde(default)]
    is_truncated: bool,
    next_key_marker: Option<String>,
    next_version_id_marker: Option<String>,
    #[serde(default, rename = "Version")]
    versions: Vec<ObjectVersion>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ObjectVersion {
    key: String,
    version_id: String,
    is_latest: bool,
    last_modified: Option<DateTime<Utc>>,
    #[serde(default)]
    size: u64,
    owner: Option<Owner>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Owner {
    display_name: Option<String>,
}

/// The versions of exactly `key`, newest first. Empty for a bucket that never had versioning on.
/// Delete markers are not versions of the file and are left out.
pub(crate) async fn list(
    http: &reqwest::Client,
    bucket: &Bucket,
    credentials: &Credentials,
    key: &str,
    ttl: Duration,
) -> Result<Vec<FileVersion>, VfsError> {
    let mut versions = Vec::new();
    let mut markers: Option<(String, String)> = None;
    loop {
        // The bucket itself with `?versions`; `rusty-s3` has no action of its own for it.
        let mut action = GetObject::new(bucket, Some(credentials), "");
        let query = action.query_mut();
        query.insert("versions", "");
        query.insert("prefix", key.to_owned());
        if let Some((key_marker, version_marker)) = &markers {
            query.insert("key-marker", key_marker.clone());
            query.insert("version-id-marker", version_marker.clone());
        }
        let response = http
            .get(action.sign(ttl))
            .send()
            .await
            .map_err(crate::provider::map_reqwest)?;
        let response = crate::provider::ensure_success(response).await?;
        let body = response
            .text()
            .await
            .map_err(crate::provider::map_reqwest)?;
        let page = parse(&body)?;
        // Keys come in order, so a longer key sharing the prefix means `key` is done.
        let past_key = page.versions.iter().any(|version| version.key != key);
        versions.extend(
            page.versions
                .into_iter()
                .filter(|version| version.key == key)
                .map(|version| FileVersion {
                    id: version.version_id,
                    modified: version.last_modified,
                    size: version.size,
                    modified_by: version.owner.and_then(|owner| owner.display_name),
                    current: version.is_latest,
                }),
        );
        markers = match (page.is_truncated, page.next_key_marker) {
            (true, Some(next_key)) if !past_key => {
                Some((next_key, page.next_version_id_marker.unwrap_or_default()))
            }
            _ => break,
        };
    }
    if versions.iter().all(|version| version.id == UNVERSIONED_ID) {
        versions.clear();
    }
    versions.sort_by_key(|version| std::cmp::Reverse((version.current, version.modified)));
    Ok(versions)
}

fn parse(body: &str) -> Result<ListVersionsResult, VfsError> {
    quick_xml::de::from_str(body).map_err(|error| VfsError::Io {
        message: format!("invalid ListObjectVersions response: {error}"),
    })
}
