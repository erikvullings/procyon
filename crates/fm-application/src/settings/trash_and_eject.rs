//! The Trash view and volume eject over the platform adapter (task 0496). A client only ever
//! names something that was listed to it: an item of the trash, a volume marked ejectable.

use std::path::PathBuf;
use std::sync::Arc;

use fm_domain::Location;
use fm_platform::{PlatformAdapter, PlatformCapabilities, TrashedFile};
use fm_transport_dto::{PurgeTrashResultDto, TrashItemDto};

use super::platform_mapping::{native_path_for, platform_failure};
use crate::error::ApplicationError;

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, fm_platform::PlatformError> + Send + 'static,
) -> Result<T, ApplicationError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| ApplicationError::Internal)?
        .map_err(platform_failure)
}

fn dto(file: &TrashedFile) -> Option<TrashItemDto> {
    let id = Location::from_native_path(&file.trashed_path).ok()?.uri;
    let name = file
        .original_path
        .as_deref()
        .unwrap_or(&file.trashed_path)
        .file_name()?
        .to_string_lossy()
        .into_owned();
    Some(TrashItemDto {
        id,
        name,
        original_location: file
            .original_path
            .as_deref()
            .and_then(|path| Location::from_native_path(path).ok())
            .map(Into::into),
        deleted_at: file.deleted_at.clone(),
        is_directory: file.is_directory,
        size: file.size,
    })
}

/// Newest first; an adapter without a browsable trash has nothing to list.
pub(crate) async fn list(
    platform: Arc<dyn PlatformAdapter>,
) -> Result<Vec<TrashItemDto>, ApplicationError> {
    if !platform
        .capabilities()
        .contains(PlatformCapabilities::TRASH_BROWSING)
    {
        return Ok(Vec::new());
    }
    let files = blocking(move || platform.list_trash()).await?;
    let mut items: Vec<_> = files.iter().filter_map(dto).collect();
    items.sort_by(|a, b| {
        b.deleted_at
            .cmp(&a.deleted_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(items)
}

pub(crate) async fn restore(
    platform: Arc<dyn PlatformAdapter>,
    id: &str,
) -> Result<(), ApplicationError> {
    let wanted = native_path_for(id)?;
    blocking(move || {
        let item = platform
            .list_trash()?
            .into_iter()
            .find(|file| file.trashed_path == wanted)
            .ok_or_else(|| fm_platform::PlatformError::NotFound {
                path: wanted.display().to_string(),
            })?;
        let original = item
            .original_path
            .ok_or_else(|| fm_platform::PlatformError::Io {
                message: "the trash does not know where this item came from".into(),
            })?;
        platform.restore_from_trash(&item.trashed_path, &original)
    })
    .await
}

pub(crate) async fn purge(
    platform: Arc<dyn PlatformAdapter>,
    ids: &[String],
) -> Result<PurgeTrashResultDto, ApplicationError> {
    let paths = ids
        .iter()
        .map(|id| native_path_for(id))
        .collect::<Result<Vec<PathBuf>, _>>()?;
    let removed = blocking(move || platform.purge_trash(&paths)).await?;
    Ok(PurgeTrashResultDto {
        removed: removed as u64,
    })
}

pub(crate) async fn eject(
    platform: Arc<dyn PlatformAdapter>,
    uri: &str,
) -> Result<(), ApplicationError> {
    let mount_point = native_path_for(uri)?;
    blocking(move || {
        let listed = platform
            .mounted_volumes()?
            .into_iter()
            .any(|volume| volume.ejectable && volume.mount_point == mount_point);
        if !listed {
            return Err(fm_platform::PlatformError::Io {
                message: "this volume cannot be ejected".into(),
            });
        }
        platform.eject_volume(&mount_point)
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Mutex;

    use fm_platform::{MountedVolume, PlatformError};

    use super::*;

    #[cfg(windows)]
    const ROOT: &str = r"C:\tmp";
    #[cfg(not(windows))]
    const ROOT: &str = "/tmp";

    fn path(name: &str) -> PathBuf {
        Path::new(ROOT).join(name)
    }

    fn uri(name: &str) -> String {
        Location::from_native_path(&path(name))
            .expect("location")
            .uri
    }

    #[derive(Default)]
    struct Fake {
        calls: Mutex<Vec<String>>,
    }

    impl Fake {
        fn record(&self, call: String) {
            self.calls.lock().expect("calls").push(call);
        }
    }

    impl PlatformAdapter for Fake {
        fn capabilities(&self) -> PlatformCapabilities {
            PlatformCapabilities::TRASH_BROWSING
        }

        fn list_trash(&self) -> Result<Vec<TrashedFile>, PlatformError> {
            Ok([
                ("old", Some("docs/a.txt"), "2026-01-01T00:00:00"),
                ("new", None, "2026-02-01T00:00:00"),
            ]
            .map(|(name, original, at)| TrashedFile {
                trashed_path: path(name),
                original_path: original.map(path),
                deleted_at: Some(at.into()),
                is_directory: false,
                size: Some(1),
            })
            .into())
        }

        fn restore_from_trash(&self, trashed: &Path, original: &Path) -> Result<(), PlatformError> {
            assert_eq!((trashed, original), (&*path("old"), &*path("docs/a.txt")));
            self.record("restore".into());
            Ok(())
        }

        fn mounted_volumes(&self) -> Result<Vec<MountedVolume>, PlatformError> {
            Ok([("stick", true), ("home", false)]
                .map(|(name, ejectable)| MountedVolume {
                    name: name.into(),
                    mount_point: path(name),
                    ejectable,
                })
                .into())
        }

        fn eject_volume(&self, mount_point: &Path) -> Result<(), PlatformError> {
            assert_eq!(mount_point, path("stick"));
            self.record("eject".into());
            Ok(())
        }
    }

    #[tokio::test]
    async fn the_trash_lists_newest_first_under_original_names() {
        let items = list(Arc::new(Fake::default())).await.expect("listed");

        let names: Vec<_> = items.iter().map(|item| item.name.as_str()).collect();
        assert_eq!(names, ["new", "a.txt"]);
        assert_eq!(items[1].id, uri("old"));
    }

    #[tokio::test]
    async fn only_a_listed_item_with_a_known_origin_is_restored() {
        let fake = Arc::new(Fake::default());

        restore(fake.clone(), &uri("old")).await.expect("restored");
        for refused in [uri("new"), uri("elsewhere")] {
            assert!(restore(fake.clone(), &refused).await.is_err());
        }

        assert_eq!(*fake.calls.lock().expect("calls"), ["restore"]);
    }

    #[tokio::test]
    async fn only_a_volume_listed_as_ejectable_is_ejected() {
        let fake = Arc::new(Fake::default());

        eject(fake.clone(), &uri("stick")).await.expect("ejected");
        for refused in [uri("home"), uri("stick/inside")] {
            assert!(eject(fake.clone(), &refused).await.is_err());
        }

        assert_eq!(*fake.calls.lock().expect("calls"), ["eject"]);
    }
}
