//! Watches the folders a directory tree shows open (task 0517). They share the panes' watch hub,
//! and report only changes to a folder's subfolders, which is all the tree shows.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use fm_domain::{EntryId, Location, WorkspaceId};
use fm_events::{BackendEventPayload, EventAudience};
use tokio::sync::{Mutex, broadcast};
use tokio_util::sync::CancellationToken;

use super::DirectoryService;

/// Most folders watched for one workspace's tree; the rest stay as last listed.
const MAX_TREE_WATCHES: usize = 128;
/// Changes arriving this close together are reported once.
const SETTLE: Duration = Duration::from_millis(200);

/// The running tree watches, per workspace.
#[derive(Default)]
pub(super) struct TreeWatches {
    by_workspace: Mutex<HashMap<WorkspaceId, HashMap<Location, CancellationToken>>>,
}

impl DirectoryService {
    /// Replaces the folders watched for `workspace_id`'s tree; an empty list stops watching.
    pub async fn set_tree_watches(&self, workspace_id: WorkspaceId, locations: Vec<Location>) {
        let wanted: HashSet<Location> = locations.into_iter().take(MAX_TREE_WATCHES).collect();
        let mut by_workspace = self.tree_watches.by_workspace.lock().await;
        let watches = by_workspace.entry(workspace_id).or_default();
        watches.retain(|location, cancellation| {
            let keep = wanted.contains(location);
            if !keep {
                cancellation.cancel();
            }
            keep
        });
        for location in wanted {
            if watches.contains_key(&location) {
                continue;
            }
            let cancellation = CancellationToken::new();
            watches.insert(location.clone(), cancellation.clone());
            let service = self.clone();
            tokio::spawn(async move {
                service
                    .run_tree_watch(workspace_id, location, cancellation)
                    .await;
            });
        }
        if watches.is_empty() {
            by_workspace.remove(&workspace_id);
        }
    }

    /// Stops every workspace's tree watches.
    pub async fn clear_tree_watches(&self) {
        for (_, watches) in self.tree_watches.by_workspace.lock().await.drain() {
            for cancellation in watches.into_values() {
                cancellation.cancel();
            }
        }
    }

    #[cfg(test)]
    pub(crate) async fn tree_watch_count(&self) -> usize {
        let by_workspace = self.tree_watches.by_workspace.lock().await;
        by_workspace.values().map(HashMap::len).sum()
    }

    async fn run_tree_watch(
        &self,
        workspace_id: WorkspaceId,
        location: Location,
        cancellation: CancellationToken,
    ) {
        let Ok(provider) = self.providers.resolve(&location) else {
            return;
        };
        // A provider without change tracking is simply not watched.
        let Ok(mut changes) = self.watches.acquire(provider, location.clone()).await else {
            return;
        };
        let mut known = self.subfolders(&location).await;
        // The tree may have listed the folder before this watch started, so it lists it once more.
        if !cancellation.is_cancelled() {
            self.announce(workspace_id, &location);
        }
        loop {
            let closed = tokio::select! {
                () = cancellation.cancelled() => break,
                received = changes.recv() => {
                    matches!(received, Err(broadcast::error::RecvError::Closed))
                }
            };
            if closed {
                break;
            }
            tokio::select! {
                () = cancellation.cancelled() => break,
                () = tokio::time::sleep(SETTLE) => {}
            }
            while !matches!(
                changes.try_recv(),
                Err(broadcast::error::TryRecvError::Empty | broadcast::error::TryRecvError::Closed)
            ) {}
            // `None` is a folder that cannot be listed any more, which the tree must hear of too.
            let current = self.subfolders(&location).await;
            if current != known {
                known = current;
                self.announce(workspace_id, &location);
            }
        }
        self.watches.release(&location).await;
    }

    fn announce(&self, workspace_id: WorkspaceId, location: &Location) {
        self.events.publish(
            EventAudience::Workspace(workspace_id),
            BackendEventPayload::DirectoryChanged {
                location: location.clone().into(),
            },
        );
    }

    async fn subfolders(&self, location: &Location) -> Option<HashSet<(EntryId, String)>> {
        let entries = self.list_children(location, true).await.ok()?;
        Some(
            entries
                .into_iter()
                .map(|entry| (entry.id, entry.name))
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use fm_events::{EventBus, SessionId, SubscriptionEvent};
    use fm_vfs::ProviderRegistry;
    use fm_vfs_local::LocalFileSystemProvider;

    use super::*;

    fn service(events: &EventBus) -> DirectoryService {
        let mut providers = ProviderRegistry::new();
        providers.register(Arc::new(LocalFileSystemProvider::new()));
        DirectoryService::with_event_bus(providers, events.clone())
    }

    async fn wait_for_watches(service: &DirectoryService, expected: usize) {
        tokio::time::timeout(Duration::from_secs(10), async {
            while service.watches.registration_count().await != expected {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("watch count");
    }

    #[tokio::test]
    async fn reports_new_and_removed_subfolders_but_not_new_files() {
        let root = tempfile::tempdir().expect("temp dir");
        let location = Location::from_native_path(root.path()).expect("location");
        let events = EventBus::default();
        let workspace_id = WorkspaceId::new();
        let mut subscription = events.subscribe_all_workspaces(SessionId::new("test"), None);
        let service = service(&events);
        service
            .set_tree_watches(workspace_id, vec![location.clone()])
            .await;
        // The folder may have changed between its listing and this watch, so the start is told.
        tokio::time::timeout(Duration::from_secs(30), subscription.recv())
            .await
            .expect("baseline event in time")
            .expect("event");

        std::fs::write(root.path().join("note.txt"), b"x").expect("file");
        let quiet = tokio::time::timeout(Duration::from_millis(1500), subscription.recv()).await;
        assert!(quiet.is_err(), "a new file is not the tree's business");

        for create in [true, false] {
            let folder = root.path().join("child");
            if create {
                std::fs::create_dir(&folder).expect("folder");
            } else {
                std::fs::remove_dir(&folder).expect("remove folder");
            }
            let envelope = tokio::time::timeout(Duration::from_secs(30), subscription.recv())
                .await
                .expect("event in time")
                .expect("event");
            let SubscriptionEvent::Event(envelope) = envelope else {
                panic!("unexpected gap");
            };
            assert!(matches!(
                envelope.payload,
                BackendEventPayload::DirectoryChanged { location: ref changed }
                    if *changed == location.clone().into()
            ));
        }

        service.set_tree_watches(workspace_id, Vec::new()).await;
        wait_for_watches(&service, 0).await;
    }
}
