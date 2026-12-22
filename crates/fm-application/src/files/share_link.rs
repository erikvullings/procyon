//! Share links for files that live on a storage service (task 0507): a thin mapping from the
//! transport request to the provider's `create_share_link`.

use crate::error::ApplicationError;
use fm_domain::Location;
use fm_transport_dto::{
    CreateShareLinkRequestDto, ShareLinkDto, ShareLinkKindDto, ShareLinkScopeDto,
};
use fm_vfs::{ProviderRegistry, ShareLinkKind, ShareLinkRequest, ShareLinkScope};
use tokio_util::sync::CancellationToken;

/// Asks the provider of `request.location` for a share link.
pub(crate) async fn create_share_link(
    providers: &ProviderRegistry,
    request: CreateShareLinkRequestDto,
) -> Result<ShareLinkDto, ApplicationError> {
    let location: Location = request.location.into();
    let provider = providers.resolve(&location)?;
    let wanted = ShareLinkRequest {
        kind: match request.kind {
            ShareLinkKindDto::View => ShareLinkKind::View,
            ShareLinkKindDto::Edit => ShareLinkKind::Edit,
        },
        scope: match request.scope {
            ShareLinkScopeDto::Organization => ShareLinkScope::Organization,
            ShareLinkScopeDto::Anonymous => ShareLinkScope::Anonymous,
        },
        expires: request.expires_at,
    };
    provider
        .create_share_link(&location, &wanted, CancellationToken::new())
        .await?
        .map(|url| ShareLinkDto { url })
        .ok_or_else(|| {
            ApplicationError::InvalidRequest("this location has no share links".to_owned())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::photos::test_support::{local, onedrive, registry};
    use fm_vfs_onedrive::fixture::GraphFixture;

    fn request(location: Location, scope: ShareLinkScopeDto) -> CreateShareLinkRequestDto {
        CreateShareLinkRequestDto {
            location: location.into(),
            kind: ShareLinkKindDto::View,
            scope,
            expires_at: None,
        }
    }

    #[tokio::test]
    async fn a_onedrive_file_gets_a_link_and_a_local_file_does_not() {
        let fixture = GraphFixture::start().await;
        fixture.create_file("", "report.txt", b"x").await;
        let providers = registry(Some(&fixture));

        let link = create_share_link(
            &providers,
            request(onedrive("report.txt"), ShareLinkScopeDto::Organization),
        )
        .await
        .expect("a link");
        assert!(
            link.url
                .starts_with("https://1drv.fixture.test/organization/view/")
        );

        let directory = tempfile::tempdir().expect("temp dir");
        let local_file = directory.path().join("a.txt");
        std::fs::write(&local_file, "x").expect("file");
        let error = create_share_link(
            &providers,
            request(local(&local_file), ShareLinkScopeDto::Organization),
        )
        .await
        .expect_err("a local file has no share link");
        assert!(
            matches!(error, ApplicationError::InvalidRequest(_)),
            "{error:?}"
        );
    }
}
