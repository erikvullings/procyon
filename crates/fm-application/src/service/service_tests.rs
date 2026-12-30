//! Shared fixtures for the `FileManagerService` tests (task 0487).

use super::*;
use std::io::Write;
use std::path::Path;

use fm_platform::PlatformCapabilities;
use fm_transport_dto::{OperationConflictPolicyDto, OperationKindDto, OperationStateDto};

pub(crate) fn service() -> (tempfile::TempDir, FileManagerService) {
    let dir = tempfile::tempdir().expect("must create a temp dir");
    let service = FileManagerService::new(
        RuntimeKindDto::BrowserServer,
        dir.path(),
        dir.path().join("settings"),
    );
    (dir, service)
}

pub(crate) fn server_with_secret(secret: uuid::Uuid) -> fm_transport_dto::McpServerSettingsDto {
    fm_transport_dto::McpServerSettingsDto {
        name: "notes".to_owned(),
        transport: fm_transport_dto::McpTransportSettingsDto::Http {
            url: "https://example.com/mcp".to_owned(),
            headers: vec![fm_transport_dto::McpSecretSettingDto {
                name: "Authorization".to_owned(),
                secret,
            }],
        },
        enabled: false,
        trusted: false,
        call_timeout_seconds: 60,
    }
}

pub(crate) fn write_copy_markdown_plugin(directory: &std::path::Path, clipboard_write: bool) {
    std::fs::create_dir_all(directory).expect("plugin directory");
    std::fs::write(
            directory.join("plugin.toml"),
            format!(
                "id='example.copy-markdown'\nname='Copy Markdown'\nversion='1'\napi_version='1'\ndescription='Copies a markdown link'\nentrypoint='plugin.lua'\n[permissions]\nselected_entry_metadata=true\nclipboard_write={clipboard_write}\n[contributions]\nactions=true"
            ),
        )
        .expect("manifest");
    std::fs::write(
            directory.join("plugin.lua"),
            "return { actions = function() return {{ id = 'example.copy-markdown.copy', title = 'Copy Markdown', description = 'Copies a markdown link', requires_single_selection = true }} end, invoke = function(action_id) local entries = host.selected_entry_metadata() host.clipboard_write('[' .. entries[1].name .. '](' .. entries[1].uri .. ')') end }",
        )
        .expect("script");
}

pub(crate) fn location_dto_for(path: &std::path::Path) -> fm_transport_dto::LocationDto {
    Location::from_native_path(path)
        .expect("path must convert to a location")
        .into()
}

pub(crate) fn write_xlsx_fixture(path: &Path) {
    let file = std::fs::File::create(path).expect("create XLSX fixture");
    let mut archive = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    let entries = [
        (
            "[Content_Types].xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
<Override PartName="/xl/worksheets/sheet2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
</Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#,
        ),
        (
            "xl/workbook.xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<sheets><sheet name="Summary" sheetId="1" r:id="rId1"/><sheet name="Details" sheetId="2" r:id="rId2"/></sheets>
</workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/>
</Relationships>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:F2"/><sheetData>
<row r="1"><c r="A1" t="inlineStr"><is><t>Label</t></is></c><c r="B1"><v>42</v></c><c r="C1" t="b"><v>1</v></c><c r="D1" t="e"><v>#DIV/0!</v></c><c r="E1" t="d"><v>2026-09-01T18:30:00Z</v></c><c r="F1"><f>B1*2</f><v>84</v></c></row>
<row r="2"><c r="A2" t="inlineStr"><is><t>Second</t></is></c></row>
</sheetData></worksheet>"#,
        ),
        (
            "xl/worksheets/sheet2.xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:A3"/><sheetData>
<row r="1"><c r="A1" t="inlineStr"><is><t>Other sheet</t></is></c></row>
<row r="3"><c r="A3" t="inlineStr"><is><t>Sparse row</t></is></c></row>
</sheetData></worksheet>"#,
        ),
    ];
    for (name, data) in entries {
        archive.start_file(name, options).expect("start XLSX entry");
        archive
            .write_all(data.as_bytes())
            .expect("write XLSX entry");
    }
    archive.finish().expect("finish XLSX fixture");
}

pub(crate) async fn media_bytes(
    service: &FileManagerService,
    path: &std::path::Path,
    range: Option<&str>,
    cap: Option<u64>,
) -> (Option<crate::media::media_stream::ByteSpan>, u64, Vec<u8>) {
    use tokio::io::AsyncReadExt;
    let outcome = service
        .open_media_range(crate::media::media_stream::MediaRangeRequest {
            location: location_dto_for(path).into(),
            range_header: range.map(str::to_owned),
            max_response_bytes: cap,
        })
        .await
        .expect("media request must open");
    let crate::media::media_stream::MediaOutcome::Content(mut content) = outcome else {
        panic!("expected content");
    };
    let mut bytes = Vec::new();
    content
        .reader
        .read_to_end(&mut bytes)
        .await
        .expect("stream must read");
    assert_eq!(bytes.len() as u64, content.content_length);
    (content.span, content.total_size, bytes)
}

/// A platform adapter test double reporting a hand-picked, non-uniform
/// set of capabilities, so `runtime_capabilities` tests can distinguish
/// "derives from the adapter" from "always reports every flag the same
/// way" - a fixture where every flag were true or every flag were false
/// would pass even if the mapping from bit to DTO field were wrong.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StubPlatformAdapter;

impl fm_platform::PlatformAdapter for StubPlatformAdapter {
    fn capabilities(&self) -> PlatformCapabilities {
        PlatformCapabilities::TRASH
            | PlatformCapabilities::OPEN_TERMINAL
            | PlatformCapabilities::NATIVE_DRAG_OUT
    }
}

/// A platform adapter test double reporting a fixed volume capacity
/// (task 0096), so `list_directory` tests can distinguish "the service
/// actually calls into the adapter and forwards its result" from a
/// coincidentally-passing empty default.
#[derive(Debug, Clone, Copy)]
pub(crate) struct VolumeCapacityPlatformAdapter {
    pub(crate) capabilities: PlatformCapabilities,
}

impl fm_platform::PlatformAdapter for VolumeCapacityPlatformAdapter {
    fn capabilities(&self) -> PlatformCapabilities {
        self.capabilities
    }

    fn volume_capacity(
        &self,
        _path: &Path,
    ) -> Result<fm_platform::VolumeCapacity, fm_platform::PlatformError> {
        Ok(fm_platform::VolumeCapacity {
            total_bytes: 1_000_000_000_000,
            available_bytes: 616_040_000_000,
        })
    }
}

pub(crate) fn list_directory_request(location: Location) -> ListDirectoryRequest {
    ListDirectoryRequest {
        workspace_id: fm_domain::WorkspaceId::new().into(),
        pane_id: fm_domain::PaneId::new().into(),
        request_id: Uuid::new_v4(),
        location: location.into(),
        continuation_token: None,
        sort: Vec::new(),
        show_hidden: false,
        folders_first: true,
        show_git_status: false,
    }
}

/// A platform adapter test double reporting a fixed set of mounted
/// volumes (task 0144), so `volumes` tests can distinguish "the service
/// actually calls into the adapter and forwards its result" from a
/// coincidentally-passing empty default.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MountedVolumesPlatformAdapter {
    pub(crate) capabilities: PlatformCapabilities,
}

impl fm_platform::PlatformAdapter for MountedVolumesPlatformAdapter {
    fn capabilities(&self) -> PlatformCapabilities {
        self.capabilities
    }

    fn mounted_volumes(
        &self,
    ) -> Result<Vec<fm_platform::MountedVolume>, fm_platform::PlatformError> {
        // Platform-native root: `from_native_path` rejects `/` on Windows (no drive letter).
        #[cfg(windows)]
        let mount_point = PathBuf::from(r"C:\");
        #[cfg(not(windows))]
        let mount_point = PathBuf::from("/");

        Ok(vec![fm_platform::MountedVolume {
            ejectable: false,
            name: "Macintosh HD".to_owned(),
            mount_point,
        }])
    }
}

/// A platform adapter test double that records every call it receives
/// (task 0061), so `invoke_action`'s platform dispatch can be asserted
/// end to end: which path was passed (verifying `Location`
/// parsing/round-tripping never mangles spaces, quotes or Unicode
/// instead of shell-interpolating a string), and what terminal command
/// override was forwarded from settings.
pub(crate) struct RecordingPlatformAdapter {
    pub(crate) capabilities: PlatformCapabilities,
    pub(crate) opened: Mutex<Vec<PathBuf>>,
    pub(crate) opened_with_chooser: Mutex<Vec<PathBuf>>,
    pub(crate) quick_looked: Mutex<Vec<PathBuf>>,
    pub(crate) revealed: Mutex<Vec<PathBuf>>,
    pub(crate) terminals: Mutex<Vec<(PathBuf, Option<String>)>>,
    pub(crate) edited: Mutex<Vec<(PathBuf, Option<String>)>>,
    pub(crate) trashed: Mutex<Vec<PathBuf>>,
    pub(crate) open_error: Mutex<Option<fm_platform::PlatformError>>,
    pub(crate) trash_error: Mutex<Option<fm_platform::PlatformError>>,
    pub(crate) installed_menus: Mutex<Vec<fm_domain::NativeMenuSpec>>,
    pub(crate) install_native_menu_error: Mutex<Option<fm_platform::PlatformError>>,
    pub(crate) uninstall_plan:
        Mutex<Option<Result<fm_platform::ApplicationUninstallPlan, fm_platform::PlatformError>>>,
    pub(crate) dock_icon_removal: Mutex<Option<Result<bool, fm_platform::PlatformError>>>,
}

impl RecordingPlatformAdapter {
    pub(crate) fn new(capabilities: PlatformCapabilities) -> Self {
        Self {
            capabilities,
            opened: Mutex::new(Vec::new()),
            opened_with_chooser: Mutex::new(Vec::new()),
            quick_looked: Mutex::new(Vec::new()),
            revealed: Mutex::new(Vec::new()),
            terminals: Mutex::new(Vec::new()),
            edited: Mutex::new(Vec::new()),
            trashed: Mutex::new(Vec::new()),
            open_error: Mutex::new(None),
            trash_error: Mutex::new(None),
            installed_menus: Mutex::new(Vec::new()),
            install_native_menu_error: Mutex::new(None),
            uninstall_plan: Mutex::new(None),
            dock_icon_removal: Mutex::new(None),
        }
    }

    pub(crate) fn set_next_uninstall_plan(
        &self,
        result: Result<fm_platform::ApplicationUninstallPlan, fm_platform::PlatformError>,
    ) {
        *self
            .uninstall_plan
            .lock()
            .expect("lock must not be poisoned") = Some(result);
    }

    pub(crate) fn set_next_dock_icon_removal(
        &self,
        result: Result<bool, fm_platform::PlatformError>,
    ) {
        *self
            .dock_icon_removal
            .lock()
            .expect("lock must not be poisoned") = Some(result);
    }

    pub(crate) fn fail_next_open_with(&self, error: fm_platform::PlatformError) {
        *self.open_error.lock().expect("lock must not be poisoned") = Some(error);
    }

    pub(crate) fn fail_next_trash_with(&self, error: fm_platform::PlatformError) {
        *self.trash_error.lock().expect("lock must not be poisoned") = Some(error);
    }

    pub(crate) fn fail_next_install_native_menu_with(&self, error: fm_platform::PlatformError) {
        *self
            .install_native_menu_error
            .lock()
            .expect("lock must not be poisoned") = Some(error);
    }
}

impl fm_platform::PlatformAdapter for RecordingPlatformAdapter {
    fn capabilities(&self) -> PlatformCapabilities {
        self.capabilities
    }

    fn open_with_default_application(&self, path: &Path) -> Result<(), fm_platform::PlatformError> {
        if let Some(error) = self
            .open_error
            .lock()
            .expect("lock must not be poisoned")
            .take()
        {
            return Err(error);
        }
        self.opened
            .lock()
            .expect("lock must not be poisoned")
            .push(path.to_path_buf());
        Ok(())
    }

    fn reveal_in_file_manager(&self, path: &Path) -> Result<(), fm_platform::PlatformError> {
        self.revealed
            .lock()
            .expect("lock must not be poisoned")
            .push(path.to_path_buf());
        Ok(())
    }

    fn trash(&self, path: &Path) -> Result<(), fm_platform::PlatformError> {
        if let Some(error) = self
            .trash_error
            .lock()
            .expect("lock must not be poisoned")
            .take()
        {
            return Err(error);
        }
        self.trashed
            .lock()
            .expect("lock must not be poisoned")
            .push(path.to_path_buf());
        Ok(())
    }

    fn open_terminal(
        &self,
        path: &Path,
        command_override: Option<&str>,
    ) -> Result<(), fm_platform::PlatformError> {
        self.terminals
            .lock()
            .expect("lock must not be poisoned")
            .push((path.to_path_buf(), command_override.map(str::to_owned)));
        Ok(())
    }

    fn open_in_text_editor(
        &self,
        path: &Path,
        command_override: Option<&str>,
    ) -> Result<(), fm_platform::PlatformError> {
        self.edited
            .lock()
            .expect("lock must not be poisoned")
            .push((path.to_path_buf(), command_override.map(str::to_owned)));
        Ok(())
    }

    fn open_with_chooser(&self, path: &Path) -> Result<(), fm_platform::PlatformError> {
        self.opened_with_chooser
            .lock()
            .expect("lock must not be poisoned")
            .push(path.to_path_buf());
        Ok(())
    }

    fn quick_look(&self, path: &Path) -> Result<(), fm_platform::PlatformError> {
        self.quick_looked
            .lock()
            .expect("lock must not be poisoned")
            .push(path.to_path_buf());
        Ok(())
    }

    fn install_native_menu(
        &self,
        spec: &fm_domain::NativeMenuSpec,
        on_action: Arc<dyn Fn(String) + Send + Sync>,
    ) -> Result<(), fm_platform::PlatformError> {
        if let Some(error) = self
            .install_native_menu_error
            .lock()
            .expect("lock must not be poisoned")
            .take()
        {
            return Err(error);
        }
        self.installed_menus
            .lock()
            .expect("lock must not be poisoned")
            .push(spec.clone());
        // Exercises the wiring end to end: a real caller's `on_action`
        // would forward this to the frontend over a Tauri `Channel`.
        on_action("recorded-action-id".to_owned());
        Ok(())
    }

    fn plan_application_uninstall(
        &self,
        bundle_path: &Path,
    ) -> Result<fm_platform::ApplicationUninstallPlan, fm_platform::PlatformError> {
        self.uninstall_plan
            .lock()
            .expect("lock must not be poisoned")
            .take()
            .unwrap_or_else(|| {
                Ok(fm_platform::ApplicationUninstallPlan {
                    bundle_identifier: None,
                    product_name: bundle_path
                        .file_stem()
                        .map(|stem| stem.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    related_files: Vec::new(),
                })
            })
    }

    fn remove_application_dock_icon(
        &self,
        _bundle_path: &Path,
    ) -> Result<bool, fm_platform::PlatformError> {
        self.dock_icon_removal
            .lock()
            .expect("lock must not be poisoned")
            .take()
            .unwrap_or(Ok(false))
    }
}

/// Builds a service backed by a [`RecordingPlatformAdapter`] reporting
/// every platform capability task 0061/0043 cares about, and returns the
/// adapter (still owned via a second `Arc`) so tests can inspect what it
/// recorded.
pub(crate) fn service_with_recording_adapter() -> (
    tempfile::TempDir,
    FileManagerService,
    Arc<RecordingPlatformAdapter>,
) {
    let dir = tempfile::tempdir().expect("must create a temp dir");
    let adapter = Arc::new(RecordingPlatformAdapter::new(
        PlatformCapabilities::OPEN_WITH_DEFAULT_APPLICATION
            | PlatformCapabilities::REVEAL_IN_FILE_MANAGER
            | PlatformCapabilities::OPEN_TERMINAL
            | PlatformCapabilities::TRASH
            | PlatformCapabilities::QUICK_LOOK,
    ));
    let service = FileManagerService::from_config(
        ServiceConfig::new(
            RuntimeKindDto::Tauri,
            dir.path(),
            dir.path().join("settings"),
        )
        .events(EventBus::default())
        .platform(adapter.clone()),
    );
    (dir, service, adapter)
}

pub(crate) fn single_selection_context() -> fm_transport_dto::ActionInvocationContextDto {
    fm_transport_dto::ActionInvocationContextDto {
        selected_entry_ids: vec![uuid::Uuid::new_v4()],
        ..Default::default()
    }
}

/// Builds a `Trash` request targeting the given native paths.
pub(crate) fn trash_request(paths: &[&std::path::Path]) -> StartOperationRequestDto {
    StartOperationRequestDto {
        operation_type: OperationKindDto::Trash,
        sources: paths
            .iter()
            .map(|path| {
                Location::from_native_path(path)
                    .expect("path must convert to a location")
                    .into()
            })
            .collect(),
        destination: None,
        destinations: vec![],
        conflict_policy: OperationConflictPolicyDto::Ask,
        name: None,
        archive_format: None,
        archive_compression_level: None,
        archive_options: None,
        create_intermediate_directories: false,
        initial_content: None,
        source_url: None,
        skip_space_check: false,
        image_metadata_edit: None,
        photo_write_back: None,
        photo_culling: None,
        attribute_change: None,
        split_file: None,
        geo_transform: None,
        image_transform: None,
        pdf_edit: None,
        audio_tag_edit: None,
        comic_compression: None,
        git_commit: None,
        symlink_policy: Default::default(),
        permanent_delete_confirmed: false,
        override_read_only: false,
        link: None,
        verify_transfer: false,
        keep_modified_times: None,
        keep_windows_metadata: None,
        allow_partial: false,
    }
}

pub(crate) struct RestorableTrashAdapter {
    pub(crate) directory: PathBuf,
}

impl fm_platform::PlatformAdapter for RestorableTrashAdapter {
    fn capabilities(&self) -> PlatformCapabilities {
        PlatformCapabilities::TRASH
    }

    fn trash_with_restore_location(
        &self,
        path: &Path,
    ) -> Result<Option<PathBuf>, fm_platform::PlatformError> {
        std::fs::create_dir_all(&self.directory).map_err(|_| fm_platform::PlatformError::Io {
            message: "could not create test trash directory".into(),
        })?;
        let destination = self.directory.join(path.file_name().ok_or_else(|| {
            fm_platform::PlatformError::Io {
                message: "trash path has no file name".into(),
            }
        })?);
        std::fs::rename(path, &destination).map_err(|_| fm_platform::PlatformError::Io {
            message: "could not move test item to trash".into(),
        })?;
        Ok(Some(destination))
    }
}

pub(crate) async fn wait_for_terminal_operation(
    service: &FileManagerService,
    id: fm_domain::OperationId,
) -> OperationDto {
    loop {
        let operation = service.get_operation(id).expect("operation must exist");
        if matches!(
            operation.state,
            OperationStateDto::Completed
                | OperationStateDto::CompletedWithWarnings
                | OperationStateDto::Failed
                | OperationStateDto::Cancelled
        ) {
            return operation;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}
