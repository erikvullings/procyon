//! Runtime capability negotiation (spec §21, `GET /api/v1/runtime`).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{SemanticComponentAuthorityDto, SemanticRuntimeExecutableDownloadDto};

/// Which host is serving the application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum RuntimeKindDto {
    /// The Axum host, reached over HTTP from a browser.
    BrowserServer,
    /// The Tauri desktop host.
    Tauri,
    /// An in-memory mock host used for frontend development and tests.
    Mock,
}

/// Where saved credentials (passwords, keys, tokens) are kept by this host (task 0522).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum CredentialStorageDto {
    /// The macOS Keychain.
    Keychain,
    /// The Windows Credential Manager.
    CredentialManager,
    /// A Linux Secret Service (GNOME Keyring, KWallet, KeePassXC).
    SecretService,
    /// An encrypted file in the application data folder.
    EncryptedFile,
    /// Process memory only; saved credentials are gone when the application stops.
    Session,
}

/// The host operating system, when known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PlatformKindDto {
    /// macOS.
    Macos,
    /// Windows.
    Windows,
    /// Linux.
    Linux,
    /// A platform the backend could not identify.
    Unknown,
}

/// Capabilities the current runtime and platform support, so the frontend can
/// respond to capabilities rather than detecting operating systems directly
/// (spec §21).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(example = json!({
    "runtime": "browserServer",
    "platform": "macos",
    "freshInstall": false,
    "nativeMenus": false,
    "platformContextMenu": false,
    "nativeFileIcons": false,
    "nativeThumbnails": false,
    "nativeDragOut": false,
    "systemTrash": false,
    "revealInSystemFileManager": false,
    "openTerminal": false,
    "embeddedTerminal": false,
    "freeLocalSpace": false,
    "clipboard": true,
    "plugins": false,
    "serverAdministration": false,
    "extendedAttributes": false,
    "finderTags": false,
    "finderAliases": false,
    "osFileClipboard": false,
    "credentialStorage": "session",
    "semanticComponentAuthority": "administratorProvisioned",
    "semanticRuntimeExecutableDownload": "administratorProvisioned",
    "heicImages": false
}))]
pub struct RuntimeCapabilitiesDto {
    /// Which host is serving the application.
    pub runtime: RuntimeKindDto,
    /// The host operating system, when known.
    pub platform: PlatformKindDto,
    /// Whether the service started without any previously persisted installation data.
    pub fresh_install: bool,
    /// Whether native OS menus are available.
    pub native_menus: bool,
    /// Whether the desktop host can expose the OS Services/Send To submenu.
    pub platform_context_menu: bool,
    /// Whether native file icons can be fetched.
    pub native_file_icons: bool,
    /// Whether native thumbnails can be fetched.
    pub native_thumbnails: bool,
    /// Whether dragging entries out to the OS is supported.
    pub native_drag_out: bool,
    /// Whether deleting sends to the system trash/recycle bin.
    pub system_trash: bool,
    /// Whether entries can be revealed in the system file manager.
    pub reveal_in_system_file_manager: bool,
    /// Whether opening a terminal at a location is supported.
    pub open_terminal: bool,
    /// Whether a shell can be shown inside the window (task 0515): always in the desktop app,
    /// in the browser only when the server offers its terminal.
    pub embedded_terminal: bool,
    /// Whether the local copy of an iCloud Drive file can be freed, keeping it in the cloud
    /// (task 0164).
    pub free_local_space: bool,
    /// Whether OS clipboard integration is available.
    pub clipboard: bool,
    /// Whether plugins can be loaded.
    pub plugins: bool,
    /// Whether server administration endpoints are available.
    pub server_administration: bool,
    /// Whether generic extended attributes (currently: the Spotlight
    /// "Finder comment") can be read/written (task 0136).
    pub extended_attributes: bool,
    /// Whether Finder tags can be read/written (task 0136).
    pub finder_tags: bool,
    /// Whether macOS Finder alias files can be resolved to their targets.
    pub finder_aliases: bool,
    /// Whether copied local files are shared with the operating system's
    /// clipboard as file references, and file references copied in the system
    /// file manager can be pasted (task 0247). Desktop host only.
    pub os_file_clipboard: bool,
    /// Where saved credentials are kept by this host.
    pub credential_storage: CredentialStorageDto,
    /// Credentials held for this session only although they could be saved now (task 0522).
    #[serde(default)]
    pub savable_credentials: u32,
    /// Principal that owns semantic component lifecycle changes.
    pub semantic_component_authority: SemanticComponentAuthorityDto,
    /// Executable semantic component download policy for this distribution.
    pub semantic_runtime_executable_download: SemanticRuntimeExecutableDownloadDto,
    /// Whether the image batch can read and write HEIC (task 0536): the host has a system
    /// encoder for it.
    #[serde(default)]
    pub heic_images: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> RuntimeCapabilitiesDto {
        RuntimeCapabilitiesDto {
            runtime: RuntimeKindDto::BrowserServer,
            platform: PlatformKindDto::Macos,
            fresh_install: false,
            native_menus: false,
            platform_context_menu: false,
            native_file_icons: false,
            native_thumbnails: false,
            native_drag_out: false,
            system_trash: false,
            reveal_in_system_file_manager: false,
            open_terminal: false,
            embedded_terminal: false,
            free_local_space: false,
            clipboard: true,
            plugins: false,
            server_administration: false,
            extended_attributes: false,
            finder_tags: false,
            finder_aliases: false,
            os_file_clipboard: false,
            credential_storage: CredentialStorageDto::EncryptedFile,
            savable_credentials: 0,
            semantic_component_authority: SemanticComponentAuthorityDto::AdministratorProvisioned,
            semantic_runtime_executable_download:
                SemanticRuntimeExecutableDownloadDto::AdministratorProvisioned,
            heic_images: false,
        }
    }

    #[test]
    fn runtime_capabilities_dto_round_trips_through_serde_json() {
        let dto = sample();
        let json = serde_json::to_string(&dto).expect("serialization must succeed");
        let parsed: RuntimeCapabilitiesDto =
            serde_json::from_str(&json).expect("deserialization must succeed");
        assert_eq!(dto, parsed);
    }

    #[test]
    fn runtime_capabilities_dto_uses_camel_case_field_names() {
        let json = serde_json::to_string(&sample()).expect("serialization must succeed");
        for field in [
            "\"nativeMenus\"",
            "\"platformContextMenu\"",
            "\"nativeFileIcons\"",
            "\"nativeThumbnails\"",
            "\"nativeDragOut\"",
            "\"systemTrash\"",
            "\"revealInSystemFileManager\"",
            "\"openTerminal\"",
            "\"freeLocalSpace\"",
            "\"serverAdministration\"",
            "\"extendedAttributes\"",
            "\"finderTags\"",
            "\"finderAliases\"",
            "\"credentialStorage\"",
            "\"semanticComponentAuthority\"",
            "\"semanticRuntimeExecutableDownload\"",
        ] {
            assert!(json.contains(field), "expected {json} to contain {field}");
        }
    }

    #[test]
    fn runtime_kind_dto_matches_the_frontend_discriminators() {
        assert_eq!(
            serde_json::to_string(&RuntimeKindDto::BrowserServer).unwrap(),
            "\"browserServer\""
        );
        assert_eq!(
            serde_json::to_string(&RuntimeKindDto::Tauri).unwrap(),
            "\"tauri\""
        );
        assert_eq!(
            serde_json::to_string(&RuntimeKindDto::Mock).unwrap(),
            "\"mock\""
        );
    }

    #[test]
    fn runtime_capabilities_report_semantic_authority_and_download_policy() {
        let capabilities = sample();

        assert_eq!(
            capabilities.semantic_component_authority,
            crate::SemanticComponentAuthorityDto::AdministratorProvisioned
        );
        assert_eq!(
            capabilities.semantic_runtime_executable_download,
            crate::SemanticRuntimeExecutableDownloadDto::AdministratorProvisioned
        );
    }

    #[test]
    fn platform_kind_dto_matches_the_frontend_discriminators() {
        assert_eq!(
            serde_json::to_string(&PlatformKindDto::Macos).unwrap(),
            "\"macos\""
        );
        assert_eq!(
            serde_json::to_string(&PlatformKindDto::Windows).unwrap(),
            "\"windows\""
        );
        assert_eq!(
            serde_json::to_string(&PlatformKindDto::Linux).unwrap(),
            "\"linux\""
        );
        assert_eq!(
            serde_json::to_string(&PlatformKindDto::Unknown).unwrap(),
            "\"unknown\""
        );
    }
}
