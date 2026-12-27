//! Turns [`LaunchArgs`] into locations and opens them as tabs (task 0540). The workspace commands
//! publish the usual events, so the window showing the workspace updates by itself.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use fm_application::FileManagerService;
use fm_domain::Location;
use fm_transport_dto::{
    ApplicationErrorDto, ConnectionDto, ConnectionKindDto, WorkspaceCommandDto, WorkspaceDto,
    WorkspaceLayoutDto,
};
use percent_encoding::percent_decode_str;
use serde::Serialize;
use uuid::Uuid;

use crate::cli_args::LaunchArgs;

/// Which pane a launched folder opens in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PaneSide {
    Active,
    Left,
    Right,
}

/// A saved connection a launch may name.
#[derive(Debug, Clone)]
pub(crate) struct NamedConnection {
    pub(crate) id: Uuid,
    pub(crate) name: String,
    pub(crate) scheme: &'static str,
}

impl From<&ConnectionDto> for NamedConnection {
    fn from(connection: &ConnectionDto) -> Self {
        let scheme = match connection.kind {
            ConnectionKindDto::Ssh => "sftp",
            ConnectionKindDto::Ftp => "ftp",
            ConnectionKindDto::Ftps => "ftps",
            ConnectionKindDto::OneDrive => "onedrive",
            ConnectionKindDto::WebDav => "webdav",
            ConnectionKindDto::S3 => "s3",
            ConnectionKindDto::Smb => "smb",
        };
        Self {
            id: connection.id,
            name: connection.name.clone(),
            scheme,
        }
    }
}

/// One tab to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LaunchTarget {
    pub(crate) side: PaneSide,
    pub(crate) folder: Location,
    /// The entry to put the cursor on once the folder is listed.
    pub(crate) reveal: Option<String>,
    /// Opening it talks to another machine.
    pub(crate) remote: bool,
}

/// The tabs to open, and what could not be understood.
#[derive(Debug, Default)]
pub(crate) struct Resolution {
    pub(crate) targets: Vec<LaunchTarget>,
    pub(crate) problems: Vec<String>,
}

/// Resolves every path of `args`; relative paths are relative to `cwd`.
pub(crate) fn resolve(
    args: &LaunchArgs,
    cwd: &Path,
    connections: &[NamedConnection],
) -> Resolution {
    let requests = [
        (PaneSide::Left, &args.left, false),
        (PaneSide::Right, &args.right, false),
        (PaneSide::Active, &args.paths, false),
        (PaneSide::Active, &args.select, true),
    ];
    let mut resolution = Resolution::default();
    for (side, texts, select) in requests {
        for text in texts {
            match resolve_one(text, select, args.untrusted, cwd, connections) {
                Some((folder, reveal, remote)) => resolution.targets.push(LaunchTarget {
                    side,
                    folder,
                    reveal,
                    remote,
                }),
                None => resolution.problems.push(format!("cannot open {text}")),
            }
        }
    }
    resolution
}

/// `(folder, entry to reveal, remote)`.
type Resolved = (Location, Option<String>, bool);

fn resolve_one(
    text: &str,
    select: bool,
    untrusted: bool,
    cwd: &Path,
    connections: &[NamedConnection],
) -> Option<Resolved> {
    if let Some((scheme, rest)) = text.split_once("://") {
        if scheme.eq_ignore_ascii_case("file") {
            let path = Location::parse(text).ok()?.to_native_path().ok()?;
            return resolve_path(&path, select, untrusted, cwd);
        }
        return resolve_url(scheme, rest, select, connections);
    }
    resolve_path(Path::new(text), select, untrusted, cwd).or_else(|| {
        let connection = find_connection(connections, None, text)?;
        Some((connection_root(connection)?, None, true))
    })
}

fn resolve_path(path: &Path, select: bool, untrusted: bool, cwd: &Path) -> Option<Resolved> {
    let path: PathBuf = cwd.join(path);
    // Even looking at a UNC path authenticates to the server it names, so a link from another
    // application must not get that far without consent.
    let network = is_unc(&path);
    if network && untrusted {
        let location = Location::from_native_path(&path).ok()?;
        return Some((location, None, true));
    }
    let metadata = std::fs::metadata(&path).ok()?;
    if metadata.is_dir() && !select {
        return Some((Location::from_native_path(&path).ok()?, None, network));
    }
    let parent = Location::from_native_path(path.parent()?).ok()?;
    let name = path.file_name()?.to_str()?.to_owned();
    Some((parent, Some(name), network))
}

fn is_unc(path: &Path) -> bool {
    let text = path.to_string_lossy();
    text.starts_with(r"\\") && !text.starts_with(r"\\?\") || text.starts_with("//")
}

/// `scheme://<connection id or name>/path` of a saved connection.
fn resolve_url(
    scheme: &str,
    rest: &str,
    select: bool,
    connections: &[NamedConnection],
) -> Option<Resolved> {
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let authority = percent_decode_str(authority).decode_utf8().ok()?;
    let connection = find_connection(connections, Some(scheme), &authority)?;
    let mut location = connection_root(connection)?;
    let mut segments = Vec::new();
    for segment in path.split('/').filter(|segment| !segment.is_empty()) {
        segments.push(percent_decode_str(segment).decode_utf8().ok()?);
    }
    let reveal = if select { segments.pop() } else { None };
    for segment in segments {
        location = location.join(&segment).ok()?;
    }
    Some((location, reveal.map(Into::into), true))
}

fn find_connection<'a>(
    connections: &'a [NamedConnection],
    scheme: Option<&str>,
    id_or_name: &str,
) -> Option<&'a NamedConnection> {
    connections
        .iter()
        .filter(|connection| {
            scheme.is_none_or(|scheme| connection.scheme.eq_ignore_ascii_case(scheme))
        })
        .find(|connection| {
            connection.id.to_string() == id_or_name
                || connection.name.eq_ignore_ascii_case(id_or_name)
        })
}

fn connection_root(connection: &NamedConnection) -> Option<Location> {
    Location::parse(&format!("{}://{}/", connection.scheme, connection.id)).ok()
}

/// An entry the frontend should put the cursor on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LaunchReveal {
    pub(crate) pane_id: Uuid,
    pub(crate) tab_id: Uuid,
    pub(crate) name: String,
}

/// Reveals waiting for their window to ask for them: an event sent to a window that is still
/// loading would be lost.
#[derive(Debug, Default)]
pub(crate) struct PendingReveals(Mutex<HashMap<Uuid, Vec<LaunchReveal>>>);

impl PendingReveals {
    pub(crate) fn add(&self, workspace_id: Uuid, reveals: Vec<LaunchReveal>) {
        if reveals.is_empty() {
            return;
        }
        self.lock().entry(workspace_id).or_default().extend(reveals);
    }

    pub(crate) fn take(&self, workspace_id: Uuid) -> Vec<LaunchReveal> {
        self.lock().remove(&workspace_id).unwrap_or_default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, Vec<LaunchReveal>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Opens `targets` as new tabs of `workspace_id` and activates the pane of the last one.
pub(crate) async fn open_targets(
    service: &FileManagerService,
    workspace_id: Uuid,
    targets: &[LaunchTarget],
) -> Result<Vec<LaunchReveal>, ApplicationErrorDto> {
    let into_dto = |error: fm_application::ApplicationError| error.into_dto(Uuid::new_v4());
    let mut workspace = service
        .get_workspace(workspace_id)
        .await
        .map_err(into_dto)?;
    let mut reveals = Vec::new();
    let mut last_pane = None;
    for target in targets {
        let Some(pane_id) = pane_for(&workspace, target.side) else {
            continue;
        };
        let add = |expected_revision| WorkspaceCommandDto::AddTab {
            workspace_id,
            pane_id,
            location: target.folder.clone().into(),
            expected_revision,
        };
        workspace = match service
            .apply_workspace_command(add(workspace.revision))
            .await
        {
            Ok(updated) => updated,
            // The window changed the workspace in the meantime: try once on its new state.
            Err(_) => {
                let fresh = service
                    .get_workspace(workspace_id)
                    .await
                    .map_err(into_dto)?;
                service
                    .apply_workspace_command(add(fresh.revision))
                    .await
                    .map_err(into_dto)?
            }
        };
        last_pane = Some(pane_id);
        if let Some(name) = &target.reveal
            && let Some(pane) = workspace.panes.iter().find(|pane| pane.id == pane_id)
        {
            reveals.push(LaunchReveal {
                pane_id,
                tab_id: pane.active_tab_id,
                name: name.clone(),
            });
        }
    }
    if let Some(pane_id) = last_pane
        && workspace.active_pane_id != pane_id
    {
        service
            .apply_workspace_command(WorkspaceCommandDto::SetActivePane {
                workspace_id,
                pane_id,
                expected_revision: workspace.revision,
            })
            .await
            .map_err(into_dto)?;
    }
    Ok(reveals)
}

fn pane_for(workspace: &WorkspaceDto, side: PaneSide) -> Option<Uuid> {
    let mut ordered = Vec::new();
    collect_panes(&workspace.layout, &mut ordered);
    match side {
        PaneSide::Active => Some(workspace.active_pane_id),
        PaneSide::Left => ordered.first().copied(),
        PaneSide::Right => ordered.get(1).or_else(|| ordered.first()).copied(),
    }
}

/// Pane ids in reading order: left or top first.
fn collect_panes(layout: &WorkspaceLayoutDto, panes: &mut Vec<Uuid>) {
    match layout {
        WorkspaceLayoutDto::Pane { pane_id } => panes.push(*pane_id),
        WorkspaceLayoutDto::Split { first, second, .. } => {
            collect_panes(first, panes);
            collect_panes(second, panes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn location(path: &Path) -> Location {
        Location::from_native_path(path).expect("location")
    }

    fn args(paths: &[&str]) -> LaunchArgs {
        LaunchArgs {
            paths: paths.iter().map(|path| (*path).to_owned()).collect(),
            ..LaunchArgs::default()
        }
    }

    fn nas() -> NamedConnection {
        NamedConnection {
            id: Uuid::from_u128(7),
            name: "Home NAS".to_owned(),
            scheme: "sftp",
        }
    }

    #[test]
    fn a_relative_folder_resolves_against_the_working_directory() {
        let root = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir(root.path().join("src")).expect("dir");

        let resolution = resolve(&args(&["src"]), root.path(), &[]);

        assert_eq!(
            resolution.targets,
            vec![LaunchTarget {
                side: PaneSide::Active,
                folder: location(&root.path().join("src")),
                reveal: None,
                remote: false,
            }]
        );
        assert!(resolution.problems.is_empty());
    }

    #[test]
    fn a_file_opens_its_folder_with_the_cursor_on_it() {
        let root = tempfile::tempdir().expect("temp dir");
        let file = root.path().join("notes.txt");
        std::fs::write(&file, "x").expect("file");

        for text in [file.to_string_lossy().into_owned(), location(&file).uri] {
            let resolution = resolve(&args(&[&text]), root.path(), &[]);
            let target = resolution.targets.first().expect("target");
            assert_eq!(target.folder, location(root.path()));
            assert_eq!(target.reveal.as_deref(), Some("notes.txt"));
        }
    }

    #[test]
    fn saved_connections_open_by_name_or_url() {
        let root = tempfile::tempdir().expect("temp dir");

        let resolution = resolve(
            &args(&["home nas", "sftp://Home%20NAS/srv/my%20files"]),
            root.path(),
            &[nas()],
        );

        let folders: Vec<_> = resolution
            .targets
            .iter()
            .map(|target| (target.folder.uri.clone(), target.remote))
            .collect();
        let id = Uuid::from_u128(7);
        assert_eq!(
            folders,
            vec![
                (format!("sftp://{id}/"), true),
                (format!("sftp://{id}/srv/my%20files"), true),
            ]
        );
    }

    #[test]
    fn unknown_paths_and_connections_are_reported() {
        let root = tempfile::tempdir().expect("temp dir");

        let resolution = resolve(
            &args(&["missing", "ftp://Home NAS/x"]),
            root.path(),
            &[nas()],
        );

        assert!(resolution.targets.is_empty());
        assert_eq!(resolution.problems.len(), 2);
    }

    #[test]
    fn a_network_share_named_by_a_link_is_remote_before_it_is_touched() {
        let link = LaunchArgs {
            untrusted: true,
            ..args(&["//server.invalid/share"])
        };

        let resolution = resolve(&link, Path::new("/"), &[]);

        assert!(resolution.targets.iter().all(|target| target.remote));
    }

    #[tokio::test]
    async fn targets_open_as_tabs_in_the_pane_they_ask_for() {
        let root = tempfile::tempdir().expect("temp dir");
        std::fs::write(root.path().join("a.txt"), "x").expect("file");
        let service = FileManagerService::new(
            fm_transport_dto::RuntimeKindDto::Tauri,
            root.path().join("workspaces"),
            root.path().join("settings"),
        );
        let workspace = service.start_workspace(None).await.expect("workspace");
        let mut panes = Vec::new();
        collect_panes(&workspace.layout, &mut panes);
        let launch = LaunchArgs {
            right: vec![root.path().to_string_lossy().into_owned()],
            select: vec!["a.txt".to_owned()],
            ..LaunchArgs::default()
        };

        let targets = resolve(&launch, root.path(), &[]).targets;
        let reveals = open_targets(&service, workspace.id, &targets)
            .await
            .expect("opened");

        let updated = service.get_workspace(workspace.id).await.expect("reload");
        let right = updated
            .panes
            .iter()
            .find(|pane| pane.id == panes[1])
            .expect("right pane");
        assert_eq!(right.tabs.len(), 2);
        let reveal = reveals.first().expect("reveal");
        assert_eq!(reveal.name, "a.txt");
        assert_eq!(updated.active_pane_id, reveal.pane_id);
    }
}
