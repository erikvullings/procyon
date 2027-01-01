//! Writing a website icon set into a `favicon` folder (task 0569). The pictures come from
//! `fm_metadata::favicon_images`; the manifest and the HTML are written here. An existing folder
//! is only written into when the person said so.

use std::sync::{Arc, Mutex};

use fm_domain::{EntryKind, Location};
use fm_metadata::{FaviconError, FaviconFile, favicon_images};
use fm_operations::{ConflictPolicy, ConflictResolution, ExecutionError};
use fm_transport_dto::{
    CreateFaviconRequestDto, CreateFaviconResponseDto, FaviconConflictDto, LocationDto,
};
use fm_vfs::{FileSystemProvider, ProviderRegistry};
use serde::Serialize;
use tokio::io::AsyncReadExt as _;
use tokio_util::sync::CancellationToken;

use crate::ApplicationError;
use crate::media::image_metadata_edit::entry_of;
use crate::media::new_output::NewOutput;
use crate::operations::operation_planner::copy_name;

const FOLDER: &str = "favicon";
/// Largest picture read.
const MAX_SOURCE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Serialize)]
struct ManifestIcon {
    src: &'static str,
    sizes: &'static str,
    #[serde(rename = "type")]
    mime: &'static str,
}

#[derive(Serialize)]
struct Manifest<'a> {
    name: &'a str,
    short_name: &'a str,
    icons: [ManifestIcon; 2],
    theme_color: &'static str,
    background_color: &'static str,
    display: &'static str,
}

fn manifest(name: &str) -> Result<Vec<u8>, ApplicationError> {
    let icon = |src, sizes| ManifestIcon {
        src,
        sizes,
        mime: "image/png",
    };
    serde_json::to_vec(&Manifest {
        name,
        short_name: name,
        icons: [
            icon("/android-chrome-192x192.png", "192x192"),
            icon("/android-chrome-512x512.png", "512x512"),
        ],
        theme_color: "#ffffff",
        background_color: "#ffffff",
        display: "standalone",
    })
    .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))
}

/// What goes into a page's `<head>`, for files served from the site's root.
fn html(has_svg: bool) -> String {
    let svg = if has_svg {
        "<link rel=\"icon\" type=\"image/svg+xml\" href=\"/favicon.svg\">\n"
    } else {
        ""
    };
    format!(
        "<link rel=\"apple-touch-icon\" sizes=\"180x180\" href=\"/apple-touch-icon.png\">\n\
         <link rel=\"icon\" type=\"image/png\" sizes=\"32x32\" href=\"/favicon-32x32.png\">\n\
         <link rel=\"icon\" type=\"image/png\" sizes=\"16x16\" href=\"/favicon-16x16.png\">\n\
         {svg}<link rel=\"manifest\" href=\"/site.webmanifest\">\n"
    )
}

fn execution_error(error: ExecutionError) -> ApplicationError {
    match error {
        ExecutionError::Provider(error) => error.into(),
        other => ApplicationError::InvalidRequest(other.to_string()),
    }
}

fn join(folder: &Location, name: &str) -> Result<Location, ApplicationError> {
    folder
        .join(name)
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))
}

fn too_large() -> ApplicationError {
    ApplicationError::InvalidRequest("the picture is too large".to_owned())
}

/// Reads at most [`MAX_SOURCE_BYTES`]. The size a provider reports is not enough: a link has its
/// own, or none.
async fn read_source(
    provider: &Arc<dyn FileSystemProvider>,
    source: &fm_vfs::EntryRef,
) -> Result<Vec<u8>, ApplicationError> {
    let reader = provider.open_read(source, CancellationToken::new()).await?;
    let mut bytes = Vec::new();
    reader
        .take(MAX_SOURCE_BYTES + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
    if bytes.len() as u64 > MAX_SOURCE_BYTES {
        return Err(too_large());
    }
    Ok(bytes)
}

/// Refuses before anything is written when one of the names is taken by something that is not a
/// file, so that a set is not left half replaced.
async fn require_replaceable(
    provider: &Arc<dyn FileSystemProvider>,
    folder: &Location,
    files: &[FaviconFile],
) -> Result<(), ApplicationError> {
    for file in files {
        let existing = provider
            .inspect(
                &entry_of(&join(folder, file.name)?),
                CancellationToken::new(),
            )
            .await;
        if existing.is_ok_and(|entry| entry.kind != EntryKind::File) {
            return Err(ApplicationError::InvalidRequest(format!(
                "`{}` in the favicon folder is not a file",
                file.name
            )));
        }
    }
    Ok(())
}

/// The folder to write into, created when needed.
async fn target_folder(
    provider: &Arc<dyn FileSystemProvider>,
    parent: &Location,
    conflict: Option<FaviconConflictDto>,
) -> Result<Location, ApplicationError> {
    let cancellation = CancellationToken::new();
    let mut name = FOLDER.to_owned();
    for suffix in 1..=999 {
        let location = join(parent, &name)?;
        let existing = provider
            .inspect(&entry_of(&location), cancellation.clone())
            .await;
        match (existing, conflict) {
            (Err(_), _) => {
                provider
                    .create_directory(parent, &name, cancellation)
                    .await?;
                return Ok(location);
            }
            // Not a symlink to a folder either: that would write somewhere else.
            (Ok(entry), Some(FaviconConflictDto::Replace))
                if entry.kind == EntryKind::Directory =>
            {
                return Ok(location);
            }
            (Ok(_), Some(FaviconConflictDto::KeepBoth)) => name = copy_name(FOLDER, suffix),
            (Ok(_), Some(FaviconConflictDto::Replace)) => {
                return Err(ApplicationError::InvalidRequest(
                    "`favicon` is not a folder, so it cannot be replaced".to_owned(),
                ));
            }
            (Ok(_), None) => return Err(ApplicationError::DestinationAlreadyExists),
        }
    }
    Err(ApplicationError::DestinationAlreadyExists)
}

/// Draws the icon set of `request.source` into `favicon/` inside `request.folder`.
pub(crate) async fn create_favicon(
    providers: &ProviderRegistry,
    request: CreateFaviconRequestDto,
) -> Result<CreateFaviconResponseDto, ApplicationError> {
    let source: Location = request.source.into();
    let parent: Location = request.folder.into();
    let cancellation = CancellationToken::new();
    let source_provider = providers.resolve(&source)?;
    let source = entry_of(&source);
    let bytes = read_source(&source_provider, &source).await?;
    let mut files = tokio::task::spawn_blocking(move || favicon_images(&bytes))
        .await
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?
        .map_err(|error: FaviconError| ApplicationError::InvalidRequest(error.to_string()))?;
    let name = request.app_name.unwrap_or_default();
    files.push(FaviconFile {
        name: "site.webmanifest",
        bytes: manifest(name.trim())?,
    });

    let folder_provider = providers.resolve(&parent)?;
    let folder = target_folder(&folder_provider, &parent, request.conflict).await?;
    require_replaceable(&folder_provider, &folder, &files).await?;
    let temporary = Mutex::new(None);
    for file in &files {
        NewOutput {
            source_provider: &source_provider,
            source: &source,
            folder_provider: &folder_provider,
            folder: &folder,
            name: file.name,
            policy: ConflictPolicy::Ask,
            // Only a folder the person chose to replace can already hold these names.
            resolution: Some(ConflictResolution::Overwrite),
            temporary: &temporary,
        }
        .write(&file.bytes, &cancellation)
        .await
        .map_err(execution_error)?;
    }
    Ok(CreateFaviconResponseDto {
        folder: LocationDto::from(folder),
        html: html(files.iter().any(|file| file.name == "favicon.svg")),
        files: files.iter().map(|file| file.name.to_owned()).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAWING: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">
        <rect width="8" height="8" fill="#00ff00"/></svg>"##;

    fn providers() -> ProviderRegistry {
        let mut providers = ProviderRegistry::new();
        providers.register(Arc::new(fm_vfs_local::LocalFileSystemProvider));
        providers
    }

    fn request(
        dir: &std::path::Path,
        conflict: Option<FaviconConflictDto>,
    ) -> CreateFaviconRequestDto {
        let location = |path: &std::path::Path| {
            LocationDto::from(Location::from_native_path(path).expect("location"))
        };
        CreateFaviconRequestDto {
            source: location(&dir.join("logo.svg")),
            folder: location(dir),
            app_name: Some(" Site \"A\" ".to_owned()),
            conflict,
        }
    }

    fn workspace() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(dir.path().join("logo.svg"), DRAWING).expect("write");
        dir
    }

    #[tokio::test]
    async fn writes_the_icons_the_manifest_and_the_html() {
        let dir = workspace();

        let made = create_favicon(&providers(), request(dir.path(), None))
            .await
            .expect("created");

        assert_eq!(made.files.len(), 8);
        let folder = dir.path().join("favicon");
        for name in &made.files {
            assert!(folder.join(name).is_file(), "{name}");
        }
        let manifest: serde_json::Value = serde_json::from_slice(
            &std::fs::read(folder.join("site.webmanifest")).expect("manifest"),
        )
        .expect("json");
        assert_eq!(manifest["name"], "Site \"A\"");
        assert_eq!(manifest["short_name"], "Site \"A\"");
        assert_eq!(manifest["icons"][1]["src"], "/android-chrome-512x512.png");
        assert!(made.html.contains("favicon.svg"));
    }

    #[tokio::test]
    async fn nothing_is_replaced_when_one_name_cannot_be() {
        let dir = workspace();
        let folder = dir.path().join("favicon");
        std::fs::create_dir_all(folder.join("favicon-32x32.png")).expect("folder");
        std::fs::write(folder.join("favicon.ico"), b"old").expect("write");

        let refused = create_favicon(
            &providers(),
            request(dir.path(), Some(FaviconConflictDto::Replace)),
        )
        .await;

        assert!(matches!(refused, Err(ApplicationError::InvalidRequest(_))));
        assert_eq!(std::fs::read(folder.join("favicon.ico")).unwrap(), b"old");
    }

    #[tokio::test]
    async fn an_existing_folder_is_only_written_into_by_choice() {
        let dir = workspace();
        let folder = dir.path().join("favicon");
        std::fs::create_dir(&folder).expect("folder");
        std::fs::write(folder.join("favicon.ico"), b"old").expect("write");
        std::fs::write(folder.join("mine.txt"), b"mine").expect("write");

        let refused = create_favicon(&providers(), request(dir.path(), None)).await;
        assert!(matches!(
            refused,
            Err(ApplicationError::DestinationAlreadyExists)
        ));
        assert_eq!(std::fs::read(folder.join("favicon.ico")).unwrap(), b"old");

        let beside = create_favicon(
            &providers(),
            request(dir.path(), Some(FaviconConflictDto::KeepBoth)),
        )
        .await
        .expect("kept both");
        assert_ne!(
            beside.folder.uri,
            request(dir.path(), None).folder.uri + "/favicon"
        );
        assert_eq!(std::fs::read(folder.join("favicon.ico")).unwrap(), b"old");

        create_favicon(
            &providers(),
            request(dir.path(), Some(FaviconConflictDto::Replace)),
        )
        .await
        .expect("replaced");
        assert_ne!(std::fs::read(folder.join("favicon.ico")).unwrap(), b"old");
        assert_eq!(std::fs::read(folder.join("mine.txt")).unwrap(), b"mine");
    }
}
