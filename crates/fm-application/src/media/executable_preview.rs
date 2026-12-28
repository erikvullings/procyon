//! What an executable, `.app` folder or `.apk` is (task 0520). Nothing is run or verified.

use fm_domain::{EntryId, Location};
use fm_metadata::executable::{self, ExecutableInfo, FactField};
use fm_transport_dto::{
    ExecutableArchitectureDto, ExecutableFactDto, ExecutableFieldDto, ExecutableInfoDto,
    ExecutableKindDto, ExecutableSectionDto, ReadExecutableRequestDto,
};
use fm_vfs::{EntryRef, ProviderRegistry};
use tokio::io::AsyncReadExt as _;
use tokio_util::sync::CancellationToken;

use crate::error::ApplicationError;
use crate::media::thumbnails::read_whole_file_within;

/// Largest binary read.
const MAX_BINARY_BYTES: u64 = 128 * 1024 * 1024;
/// Largest manifest or property list read.
const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
/// The end of a ZIP file, where its directory is announced.
const ZIP_TAIL_BYTES: u64 = 22 + 65_535;
const APK_SIGNING_MAGIC: &[u8] = b"APK Sig Block 42";

pub(crate) async fn read_executable(
    providers: &ProviderRegistry,
    request: ReadExecutableRequestDto,
) -> Result<ExecutableInfoDto, ApplicationError> {
    let location: Location = request.location.into();
    let name = location
        .name()
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?
        .to_ascii_lowercase();
    let info = if name.ends_with(".app") {
        bundle(providers, &location).await?
    } else if name.ends_with(".apk") {
        package(providers, &location).await?
    } else {
        let bytes = read_whole_file_within(providers, &location, MAX_BINARY_BYTES).await?;
        parse(move || executable::read_binary(&bytes)).await?
    };
    Ok(dto(info))
}

/// Runs a parser off the async threads; a panic in it becomes an error.
async fn parse<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, executable::ExecutableError> + Send + 'static,
) -> Result<T, ApplicationError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| ApplicationError::Internal)?
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))
}

/// The file at `parts` inside the folder `bundle`. A link that leads out of a local bundle is
/// treated as absent: the host only checked the bundle against its accessible roots.
fn child(bundle: &Location, parts: &[&str]) -> Option<Location> {
    let child = parts
        .iter()
        .try_fold(bundle.clone(), |parent, part| parent.join(part).ok())?;
    if let Ok(path) = child.to_native_path() {
        let root = std::fs::canonicalize(bundle.to_native_path().ok()?).ok()?;
        if !std::fs::canonicalize(path).ok()?.starts_with(root) {
            return None;
        }
    }
    Some(child)
}

async fn read_child(
    providers: &ProviderRegistry,
    bundle: &Location,
    parts: &[&str],
    maximum: u64,
) -> Option<Vec<u8>> {
    let location = child(bundle, parts)?;
    read_whole_file_within(providers, &location, maximum)
        .await
        .ok()
}

/// A macOS bundle keeps its files under `Contents`, an iOS one at its root.
async fn bundle(
    providers: &ProviderRegistry,
    location: &Location,
) -> Result<ExecutableInfo, ApplicationError> {
    let mac = read_child(
        providers,
        location,
        &["Contents", "Info.plist"],
        MAX_MANIFEST_BYTES,
    )
    .await;
    let (prefix, plist): (&[&str], _) = match mac {
        Some(plist) => (&["Contents"], plist),
        None => (
            &[],
            read_child(providers, location, &["Info.plist"], MAX_MANIFEST_BYTES)
                .await
                .ok_or_else(|| {
                    ApplicationError::InvalidRequest("no Info.plist in this bundle".to_owned())
                })?,
        ),
    };
    let found = parse(move || executable::read_info_plist(&plist)).await?;
    let mut info = found.info;
    let signature = [prefix, &["_CodeSignature", "CodeResources"]].concat();
    info.signed = Some(
        read_child(providers, location, &signature, MAX_MANIFEST_BYTES)
            .await
            .is_some(),
    );
    if let Some(program) = found.executable {
        let mut parts = prefix.to_vec();
        if !prefix.is_empty() {
            parts.push("MacOS");
        }
        parts.push(&program);
        if let Some(bytes) = read_child(providers, location, &parts, MAX_BINARY_BYTES).await
            && let Ok(binary) = parse(move || executable::read_binary(&bytes)).await
        {
            info.architectures = binary.architectures;
        }
    }
    Ok(info)
}

/// The manifest is read through the `archive://` view of the package, which only a local file has.
async fn package(
    providers: &ProviderRegistry,
    location: &Location,
) -> Result<ExecutableInfo, ApplicationError> {
    let path = location.uri.strip_prefix("file://").ok_or_else(|| {
        ApplicationError::InvalidRequest("only local packages can be read".to_owned())
    })?;
    let root = Location::parse(&format!("archive://{path}!/"))
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
    let manifest = root
        .join("AndroidManifest.xml")
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
    let bytes = read_whole_file_within(providers, &manifest, MAX_MANIFEST_BYTES).await?;
    let mut info = parse(move || executable::read_android_manifest(&bytes)).await?;
    info.signed = signed(providers, location).await;
    Ok(info)
}

/// `Some(true)` when the package carries an APK signing block (scheme v2 or later). Without one
/// it stays unknown: an older JAR-only signature is not looked for.
async fn signed(providers: &ProviderRegistry, location: &Location) -> Option<bool> {
    let provider = providers.resolve(location).ok()?;
    let entry = EntryRef {
        id: EntryId::new(),
        location: location.clone(),
    };
    let size = location.to_native_path().ok()?.metadata().ok()?.len();
    let read = async |offset: u64, length: u64| -> Option<Vec<u8>> {
        let mut bytes = Vec::new();
        provider
            .read_range(&entry, offset, Some(length), CancellationToken::new())
            .await
            .ok()?
            .take(length)
            .read_to_end(&mut bytes)
            .await
            .ok()?;
        Some(bytes)
    };
    let tail = read(
        size.saturating_sub(ZIP_TAIL_BYTES),
        ZIP_TAIL_BYTES.min(size),
    )
    .await?;
    let end = tail
        .windows(4)
        .rposition(|window| window == b"PK\x05\x06")?;
    let directory = u64::from(u32::from_le_bytes(
        tail.get(end + 16..end + 20)?.try_into().ok()?,
    ));
    let magic = read(directory.checked_sub(16)?, 16).await?;
    (magic == APK_SIGNING_MAGIC).then_some(true)
}

fn field(field: FactField) -> ExecutableFieldDto {
    match field {
        FactField::Name => ExecutableFieldDto::Name,
        FactField::Identifier => ExecutableFieldDto::Identifier,
        FactField::Version => ExecutableFieldDto::Version,
        FactField::Build => ExecutableFieldDto::Build,
        FactField::Company => ExecutableFieldDto::Company,
        FactField::Description => ExecutableFieldDto::Description,
        FactField::Copyright => ExecutableFieldDto::Copyright,
        FactField::MinimumSystem => ExecutableFieldDto::MinimumSystem,
        FactField::TargetSystem => ExecutableFieldDto::TargetSystem,
        FactField::Subsystem => ExecutableFieldDto::Subsystem,
    }
}

fn dto(info: ExecutableInfo) -> ExecutableInfoDto {
    ExecutableInfoDto {
        format: info.format,
        kind: info.kind.map(|kind| match kind {
            executable::BinaryKind::Executable => ExecutableKindDto::Executable,
            executable::BinaryKind::Library => ExecutableKindDto::Library,
            executable::BinaryKind::Object => ExecutableKindDto::Object,
        }),
        architectures: info
            .architectures
            .into_iter()
            .map(|architecture| ExecutableArchitectureDto {
                name: architecture.name,
                bits: architecture.bits,
                entry: architecture.entry.map(|entry| format!("0x{entry:x}")),
                signed: architecture.signed,
                sections: architecture
                    .sections
                    .into_iter()
                    .map(|section| ExecutableSectionDto {
                        name: section.name,
                        size: section.size,
                    })
                    .collect(),
            })
            .collect(),
        facts: info
            .facts
            .into_iter()
            .map(|(name, value)| ExecutableFactDto {
                field: field(name),
                value,
            })
            .collect(),
        signed: info.signed,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use fm_vfs_local::LocalFileSystemProvider;

    use super::*;

    async fn read(path: &Path) -> Result<ExecutableInfoDto, ApplicationError> {
        let mut providers = ProviderRegistry::new();
        providers.register(Arc::new(LocalFileSystemProvider));
        providers.register(Arc::new(fm_archive::ArchiveFileSystemProvider::new()));
        let location = Location::from_native_path(path).expect("location");
        read_executable(
            &providers,
            ReadExecutableRequestDto {
                location: location.into(),
            },
        )
        .await
    }

    const PLIST: &str = "<plist><dict><key>CFBundleName</key><string>Widget</string>\
        <key>CFBundleExecutable</key><string>widget</string></dict></plist>";

    fn bundle_at(root: &Path) -> std::path::PathBuf {
        let app = root.join("Widget.app");
        std::fs::create_dir_all(app.join("Contents/MacOS")).expect("folders");
        std::fs::write(app.join("Contents/Info.plist"), PLIST).expect("plist");
        app
    }

    #[tokio::test]
    async fn preview_reads_an_app_folder_and_its_program() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = bundle_at(directory.path());
        // A bare 64-bit ELF header is enough to be read.
        let mut program = vec![0_u8; 64];
        program[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        program[16] = 2;
        program[18] = 62;
        program[20] = 1;
        program[52] = 64;
        std::fs::write(app.join("Contents/MacOS/widget"), program).expect("program");
        let info = read(&app).await.expect("bundle");
        assert_eq!(info.facts[0].value, "Widget");
        assert_eq!(info.signed, Some(false));
        assert!(!info.architectures.is_empty());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn preview_does_not_follow_a_link_out_of_the_bundle() {
        let directory = tempfile::tempdir().expect("temp dir");
        let app = bundle_at(directory.path());
        std::fs::rename(
            app.join("Contents/Info.plist"),
            directory.path().join("outside"),
        )
        .expect("move");
        std::os::unix::fs::symlink(
            directory.path().join("outside"),
            app.join("Contents/Info.plist"),
        )
        .expect("link");
        assert!(matches!(
            read(&app).await,
            Err(ApplicationError::InvalidRequest(_))
        ));
    }

    #[tokio::test]
    async fn preview_reports_only_a_signing_block_it_finds() {
        let directory = tempfile::tempdir().expect("temp dir");
        for (name, block, expected) in [
            ("v2.apk", APK_SIGNING_MAGIC, Some(true)),
            ("other.apk", &[0_u8; 16][..], None),
        ] {
            let path = directory.path().join(name);
            let mut bytes = block.to_vec();
            // An empty end-of-directory record pointing just past the block.
            bytes.extend(b"PK\x05\x06");
            bytes.extend([0; 12]);
            bytes.extend(16_u32.to_le_bytes());
            bytes.extend([0; 2]);
            std::fs::write(&path, bytes).expect("write");
            let mut providers = ProviderRegistry::new();
            providers.register(Arc::new(LocalFileSystemProvider));
            let location = Location::from_native_path(&path).expect("location");
            assert_eq!(signed(&providers, &location).await, expected, "{name}");
        }
    }

    #[tokio::test]
    async fn preview_refuses_an_apk_without_a_manifest_and_plain_text() {
        let directory = tempfile::tempdir().expect("temp dir");
        for name in ["empty.apk", "notes.exe"] {
            let path = directory.path().join(name);
            std::fs::write(&path, "not a program").expect("write");
            assert!(read(&path).await.is_err(), "{name}");
        }
    }
}
