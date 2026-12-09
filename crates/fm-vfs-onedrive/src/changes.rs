//! Item-level change feed over Microsoft Graph `/delta` (task 0425).
//!
//! [`crate::delta`] reduces the feed to one coalesced "something changed" signal for `watch`.
//! The photo annotation job needs the items themselves: which ids changed, were deleted, or
//! moved. [`OneDriveFileSystemProvider::item_changes_since`] follows every page of the feed and
//! returns them in a [`ChangeBatch`]; the caller keeps the opaque token and must not rely on
//! the order of items (pages may deliver a child before its folder).

use fm_domain::Location;
use fm_vfs::{ChangeBatch, ChangedItem, VfsError};
use reqwest::header::AUTHORIZATION;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::graph::{
    self, DeltaPage, Parsed, RetryClass, bearer_header_value, build_url, map_status,
    same_origin_family, send_with_retry,
};
use crate::provider::OneDriveFileSystemProvider;

/// Pages followed in one call; a feed longer than this is reported as an error.
const MAX_PAGES: usize = 10_000;

impl OneDriveFileSystemProvider {
    /// See [`fm_vfs::FileSystemProvider::changes_since`].
    pub(crate) async fn item_changes_since(
        &self,
        location: &Location,
        token: Option<&str>,
        cancellation: &CancellationToken,
    ) -> Result<ChangeBatch, VfsError> {
        let parsed = Parsed::parse(location)?;
        let root_id = self.fetch_item(location, cancellation).await?.id;
        let Some(link) = token else {
            let token = self
                .baseline_token(&parsed, &root_id, location, cancellation)
                .await?;
            return Ok(ChangeBatch {
                root_id,
                items: Vec::new(),
                token,
                reset: false,
            });
        };
        let mut items = Vec::new();
        let mut next = link.to_owned();
        for _ in 0..MAX_PAGES {
            let url = self.checked_link(&next)?;
            let Some(page) = self
                .delta_page(url, &parsed.connection_id, &location.uri, cancellation)
                .await?
            else {
                // 410: the sync state is gone; start over from a fresh baseline.
                let token = self
                    .baseline_token(&parsed, &root_id, location, cancellation)
                    .await?;
                return Ok(ChangeBatch {
                    root_id,
                    items: Vec::new(),
                    token,
                    reset: true,
                });
            };
            for item in page.value {
                items.push(ChangedItem {
                    id: item.id,
                    parent_id: item.parent_reference.and_then(|parent| parent.id),
                    name: item.name,
                    is_folder: item.folder.is_some(),
                    deleted: item.deleted.is_some(),
                });
            }
            if let Some(link) = page.next_link {
                next = link;
                continue;
            }
            let token = page.delta_link.ok_or_else(|| VfsError::Io {
                message: "Microsoft Graph delta response did not include a delta link".to_owned(),
            })?;
            return Ok(ChangeBatch {
                root_id,
                items,
                token,
                reset: false,
            });
        }
        Err(VfsError::Io {
            message: "Microsoft Graph delta feed is longer than the page limit".to_owned(),
        })
    }

    fn checked_link(&self, link: &str) -> Result<Url, VfsError> {
        if !same_origin_family(link, &self.config.base_url) {
            return Err(VfsError::Io {
                message: "Microsoft Graph delta link failed a same-origin safety check".to_owned(),
            });
        }
        Url::parse(link).map_err(|_| VfsError::Io {
            message: "invalid Microsoft Graph delta link".to_owned(),
        })
    }

    /// A delta token for "now": the feed from here on, without the history.
    async fn baseline_token(
        &self,
        parsed: &Parsed,
        root_id: &str,
        location: &Location,
        cancellation: &CancellationToken,
    ) -> Result<String, VfsError> {
        let top = self.config.delta_page_size;
        let relative = if parsed.is_root() {
            format!("me/drive/root/delta?token=latest&$top={top}")
        } else {
            format!(
                "me/drive/items/{}/delta?token=latest&$top={top}",
                graph::percent_encode_component(root_id)
            )
        };
        let url = build_url(&self.config, &relative)?;
        let mut page = self
            .delta_page(url, &parsed.connection_id, &location.uri, cancellation)
            .await?
            .ok_or_else(|| VfsError::Io {
                message: "Microsoft Graph refused a fresh delta baseline".to_owned(),
            })?;
        for _ in 0..MAX_PAGES {
            if let Some(token) = page.delta_link.take() {
                return Ok(token);
            }
            let Some(next) = page.next_link.take() else {
                break;
            };
            let url = self.checked_link(&next)?;
            page = self
                .delta_page(url, &parsed.connection_id, &location.uri, cancellation)
                .await?
                .ok_or_else(|| VfsError::Io {
                    message: "Microsoft Graph refused a fresh delta baseline".to_owned(),
                })?;
        }
        Err(VfsError::Io {
            message: "Microsoft Graph delta baseline had no delta link".to_owned(),
        })
    }

    /// One page of a delta feed; `None` on `410 Gone`.
    async fn delta_page(
        &self,
        url: Url,
        connection_id: &str,
        location_text: &str,
        cancellation: &CancellationToken,
    ) -> Result<Option<DeltaPage>, VfsError> {
        let token = self.token_for(connection_id).await?;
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
        if status == reqwest::StatusCode::GONE {
            return Ok(None);
        }
        if !status.is_success() {
            return Err(map_status(status, location_text));
        }
        response
            .json::<DeltaPage>()
            .await
            .map(Some)
            .map_err(|_| VfsError::Io {
                message: "Microsoft Graph returned a response this provider could not parse"
                    .to_owned(),
            })
    }
}
