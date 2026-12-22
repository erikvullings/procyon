//! The drives an account can root a OneDrive connection at (task 0507): its own drive, the
//! folders shared with it, and the document libraries of the SharePoint sites it follows.

use fm_transport_dto::{
    OneDriveDriveOptionDto, OneDriveDriveOptionKindDto, OneDriveDriveOptionsDto,
    OneDriveDriveSelectionDto,
};
use serde::Deserialize;
use url::Url;

use super::graph::{GraphVerifyError, get_json};

/// Most followed sites asked for their libraries, so one account cannot cost an unbounded number
/// of Graph calls.
const MAX_SITES: usize = 50;

#[derive(Deserialize, Default)]
struct Page<T> {
    #[serde(default = "Vec::new")]
    value: Vec<T>,
}

#[derive(Deserialize, Default)]
struct SharedItem {
    name: Option<String>,
    #[serde(rename = "remoteItem")]
    remote_item: Option<RemoteItem>,
}

#[derive(Deserialize, Default)]
struct RemoteItem {
    id: Option<String>,
    folder: Option<serde_json::Value>,
    #[serde(rename = "parentReference")]
    parent_reference: Option<ParentReference>,
}

#[derive(Deserialize, Default)]
struct ParentReference {
    #[serde(rename = "driveId")]
    drive_id: Option<String>,
}

#[derive(Deserialize, Default)]
struct Site {
    id: Option<String>,
    #[serde(rename = "displayName")]
    display_name: Option<String>,
}

#[derive(Deserialize, Default)]
struct Library {
    id: Option<String>,
    name: Option<String>,
}

fn selection(drive_id: String, item_id: Option<String>, label: &str) -> OneDriveDriveSelectionDto {
    OneDriveDriveSelectionDto {
        drive_id,
        item_id,
        label: label.to_owned(),
    }
}

/// Asks Graph for every drive the token's account can use. The account's own drive always comes
/// first; a listing that Graph refuses (a tenant may hide shared items or sites) is left out
/// rather than failing the whole picker.
pub(crate) async fn list_drive_options(
    http: &reqwest::Client,
    graph_base_url: &Url,
    access_token: &str,
) -> Result<OneDriveDriveOptionsDto, GraphVerifyError> {
    let mut options = vec![OneDriveDriveOptionDto {
        label: "My files".to_owned(),
        kind: OneDriveDriveOptionKindDto::MyFiles,
        selection: None,
    }];

    let shared: Result<Page<SharedItem>, _> =
        get_json(http, graph_base_url, "me/drive/sharedWithMe", access_token).await;
    for item in unwrap_listing(shared)?.value {
        let (Some(name), Some(remote)) = (item.name, item.remote_item) else {
            continue;
        };
        // Only folders can act as a root; a single shared file has no tree to browse.
        if remote.folder.is_none() {
            continue;
        }
        let (Some(item_id), Some(drive_id)) = (
            remote.id,
            remote.parent_reference.and_then(|parent| parent.drive_id),
        ) else {
            continue;
        };
        options.push(OneDriveDriveOptionDto {
            kind: OneDriveDriveOptionKindDto::SharedWithMe,
            selection: Some(selection(drive_id, Some(item_id), &name)),
            label: name,
        });
    }

    let sites: Result<Page<Site>, _> =
        get_json(http, graph_base_url, "me/followedSites", access_token).await;
    for site in unwrap_listing(sites)?.value.into_iter().take(MAX_SITES) {
        let (Some(site_id), site_name) = (site.id, site.display_name) else {
            continue;
        };
        let libraries: Result<Page<Library>, _> = get_json(
            http,
            graph_base_url,
            &format!("sites/{site_id}/drives"),
            access_token,
        )
        .await;
        for library in unwrap_listing(libraries)?.value {
            let (Some(drive_id), Some(name)) = (library.id, library.name) else {
                continue;
            };
            let label = match &site_name {
                Some(site) => format!("{site} / {name}"),
                None => name,
            };
            options.push(OneDriveDriveOptionDto {
                kind: OneDriveDriveOptionKindDto::SiteLibrary,
                selection: Some(selection(drive_id, None, &label)),
                label,
            });
        }
    }
    Ok(OneDriveDriveOptionsDto { options })
}

/// A listing Graph refuses with 403 or cannot parse counts as empty; sign-in and network
/// problems still fail the call.
fn unwrap_listing<T: Default>(result: Result<T, GraphVerifyError>) -> Result<T, GraphVerifyError> {
    match result {
        Ok(page) => Ok(page),
        Err(GraphVerifyError::Forbidden | GraphVerifyError::Malformed(_)) => Ok(T::default()),
        Err(other) => Err(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_vfs_onedrive::fixture::GraphFixture;

    async fn options(fixture: &GraphFixture) -> Vec<OneDriveDriveOptionDto> {
        let base = Url::parse(&fixture.graph_base_url()).expect("fixture url");
        list_drive_options(&reqwest::Client::new(), &base, "token")
            .await
            .expect("options")
            .options
    }

    #[tokio::test]
    async fn the_own_drive_comes_first_then_shared_folders_and_site_libraries() {
        let fixture = GraphFixture::start().await;
        fixture
            .share_with_me("Budget", "drive-9", "item-1", true)
            .await;
        fixture
            .share_with_me("notes.txt", "drive-9", "item-2", false)
            .await;
        fixture
            .follow_site(
                "site-1",
                "Team",
                &[("lib-1", "Documents"), ("lib-2", "Archive")],
            )
            .await;

        let options = options(&fixture).await;
        let described: Vec<_> = options
            .iter()
            .map(|option| {
                (
                    option.kind,
                    option.label.clone(),
                    option
                        .selection
                        .as_ref()
                        .map(|s| (s.drive_id.clone(), s.item_id.clone())),
                )
            })
            .collect();
        assert_eq!(
            described,
            vec![
                (
                    OneDriveDriveOptionKindDto::MyFiles,
                    "My files".to_owned(),
                    None
                ),
                (
                    OneDriveDriveOptionKindDto::SharedWithMe,
                    "Budget".to_owned(),
                    Some(("drive-9".to_owned(), Some("item-1".to_owned())))
                ),
                (
                    OneDriveDriveOptionKindDto::SiteLibrary,
                    "Team / Documents".to_owned(),
                    Some(("lib-1".to_owned(), None))
                ),
                (
                    OneDriveDriveOptionKindDto::SiteLibrary,
                    "Team / Archive".to_owned(),
                    Some(("lib-2".to_owned(), None))
                ),
            ],
            "a shared file has no tree, so only the folder is offered"
        );
    }

    #[tokio::test]
    async fn an_account_with_nothing_shared_offers_only_its_own_drive() {
        let fixture = GraphFixture::start().await;
        let options = options(&fixture).await;
        assert_eq!(options.len(), 1);
        assert_eq!(options[0].kind, OneDriveDriveOptionKindDto::MyFiles);
    }
}
