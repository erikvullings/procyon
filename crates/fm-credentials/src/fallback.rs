//! Keeps credentials in memory while the persistent store cannot be reached, and offers to save
//! them once it can (task 0522).

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use tokio::sync::{Mutex, OnceCell};

use crate::error::CredentialError;
use crate::ids::CredentialRef;
use crate::key_file::KeyFileStore;
use crate::store::{
    CredentialStorageKind, CredentialStore, ResolvedCredential, StoreCredentialRequest,
};

/// A persistent store that can take over a credential under the reference it already has, so
/// saved connections keep pointing at it.
#[async_trait]
pub trait KeepsReferences: CredentialStore {
    /// Stores `request` under `reference`, replacing what is there.
    async fn store_as(
        &self,
        reference: CredentialRef,
        request: StoreCredentialRequest,
    ) -> Result<(), CredentialError>;
}

/// Why the persistent store could not be connected.
#[derive(Debug)]
pub enum ConnectError {
    /// This computer has no such store at all, as opposed to one that is not answering.
    Absent(String),
    /// Anything else; [`CredentialError::Unavailable`] counts as not answering.
    Failed(CredentialError),
}

impl From<CredentialError> for ConnectError {
    fn from(error: CredentialError) -> Self {
        Self::Failed(error)
    }
}

/// The pending connection to the persistent store.
pub type Connecting =
    Pin<Box<dyn Future<Output = Result<Arc<dyn KeepsReferences>, ConnectError>> + Send>>;

/// What the persistent store can be asked right now.
enum Persistent<'a> {
    Connected(&'a Arc<dyn KeepsReferences>),
    Absent,
    Unreachable,
}

/// Connects to the persistent store; asked again after it was unreachable.
pub type Connect = Box<dyn Fn() -> Connecting + Send + Sync>;

/// How long one attempt to reach the store may take, an unlock prompt included.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// How long after a failed attempt the next operation leaves the store alone.
const RETRY_AFTER: Duration = Duration::from_secs(10);

/// A persistent store that is connected on first use, with memory standing in while it cannot
/// be reached.
///
/// Only [`CredentialError::Unavailable`] falls back. Any other failure (a lost key, a locked or
/// damaged file) is returned, so a bad configuration never turns into session-only storage.
pub struct FallbackStore {
    intended: CredentialStorageKind,
    connect: Connect,
    persistent: OnceCell<Arc<dyn KeepsReferences>>,
    session: Mutex<HashMap<CredentialRef, StoreCredentialRequest>>,
    fell_back: AtomicBool,
    retry_after: Duration,
    /// When the last attempt failed, and whether there was no store at all.
    last_failure: std::sync::Mutex<Option<(Instant, bool)>>,
    /// Used where there is no store at all, and read whenever it has been.
    key_file: Option<KeyFileStore>,
    /// One save at a time; `session` itself is never held while the store is busy.
    saving: Mutex<()>,
}

impl FallbackStore {
    /// A store that reports `intended` until it knows better. Nothing connects until first use.
    #[must_use]
    pub fn new(intended: CredentialStorageKind, connect: Connect) -> Self {
        Self {
            intended,
            connect,
            persistent: OnceCell::new(),
            session: Mutex::new(HashMap::new()),
            fell_back: AtomicBool::new(false),
            retry_after: RETRY_AFTER,
            last_failure: std::sync::Mutex::new(None),
            saving: Mutex::new(()),
            key_file: None,
        }
    }

    /// A store already open, such as a file with a configured key, that also reads what was put
    /// in `directory`'s key file before it was configured.
    #[must_use]
    pub fn over(store: Arc<dyn KeepsReferences>, directory: std::path::PathBuf) -> Self {
        Self::new(
            store.storage_kind(),
            Box::new(move || {
                let store = store.clone();
                Box::pin(async move { Ok(store) })
            }),
        )
        .with_key_file(directory)
    }

    /// Where there is no persistent store at all, keeps credentials in `directory`, encrypted
    /// with a key file it creates there.
    #[must_use]
    pub fn with_key_file(mut self, directory: std::path::PathBuf) -> Self {
        self.key_file = Some(KeyFileStore::new(directory));
        self
    }

    fn failed_at(&self) -> std::sync::MutexGuard<'_, Option<(Instant, bool)>> {
        self.last_failure
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    async fn connect_once(&self) -> Result<Arc<dyn KeepsReferences>, ConnectError> {
        if let Some((at, absent)) = *self.failed_at()
            && at.elapsed() < self.retry_after
        {
            let reason = "it could not be reached a moment ago".to_owned();
            return Err(if absent {
                ConnectError::Absent(reason)
            } else {
                CredentialError::Unavailable(reason).into()
            });
        }
        let connected = tokio::time::timeout(CONNECT_TIMEOUT, (self.connect)())
            .await
            .unwrap_or_else(|_| {
                Err(CredentialError::Unavailable("it did not answer".into()).into())
            });
        match &connected {
            Err(ConnectError::Absent(_)) => *self.failed_at() = Some((Instant::now(), true)),
            Err(ConnectError::Failed(CredentialError::Unavailable(_))) => {
                *self.failed_at() = Some((Instant::now(), false));
            }
            _ => {}
        }
        connected
    }

    async fn persistent(&self) -> Result<Persistent<'_>, CredentialError> {
        let (state, reason) = match self
            .persistent
            .get_or_try_init(|| self.connect_once())
            .await
        {
            Ok(store) => return Ok(Persistent::Connected(store)),
            Err(ConnectError::Absent(reason)) => (Persistent::Absent, reason),
            Err(ConnectError::Failed(CredentialError::Unavailable(reason))) => {
                (Persistent::Unreachable, reason)
            }
            Err(ConnectError::Failed(error)) => return Err(error),
        };
        let to_memory = !matches!(state, Persistent::Absent) || self.key_file.is_none();
        if to_memory && !self.fell_back.swap(true, Ordering::Relaxed) {
            // `fm-credentials` has no logging dependency.
            eprintln!(
                "warning: the credential store is not available ({reason}); saved passwords are kept in memory for this session only"
            );
        }
        Ok(state)
    }

    /// The key file store, if one has ever been made.
    async fn key_file(
        &self,
    ) -> Result<Option<&crate::EncryptedFileCredentialStore>, CredentialError> {
        match &self.key_file {
            Some(key_file) => key_file.existing().await,
            None => Ok(None),
        }
    }
}

#[async_trait]
impl CredentialStore for FallbackStore {
    fn storage_kind(&self) -> CredentialStorageKind {
        match self.persistent.get() {
            Some(store) => store.storage_kind(),
            None if self.fell_back.load(Ordering::Relaxed) => CredentialStorageKind::Session,
            None if self.key_file.as_ref().is_some_and(KeyFileStore::is_open) => {
                CredentialStorageKind::EncryptedFile
            }
            None => self.intended,
        }
    }

    async fn store(
        &self,
        request: StoreCredentialRequest,
    ) -> Result<CredentialRef, CredentialError> {
        match self.persistent().await? {
            Persistent::Connected(store) => return store.store(request).await,
            Persistent::Absent => {
                if let Some(key_file) = &self.key_file {
                    return key_file.open().await?.store(request).await;
                }
            }
            Persistent::Unreachable => {}
        }
        let reference = CredentialRef::new();
        self.session.lock().await.insert(reference, request);
        Ok(reference)
    }

    async fn resolve(
        &self,
        reference: &CredentialRef,
    ) -> Result<ResolvedCredential, CredentialError> {
        if let Some(held) = self.session.lock().await.get(reference) {
            return Ok(ResolvedCredential {
                secret: held.secret.clone(),
            });
        }
        // A key file that cannot be opened must not hide what the store holds.
        let file_failure = match self.key_file().await {
            Ok(Some(file)) => match file.resolve(reference).await {
                Err(CredentialError::NotFound { .. }) => None,
                found => return found,
            },
            Ok(None) => None,
            Err(error) => Some(error),
        };
        let found = match self.persistent().await? {
            Persistent::Connected(store) => store.resolve(reference).await,
            _ => Err(CredentialError::NotFound {
                reference: *reference,
            }),
        };
        match (found, file_failure) {
            (Err(CredentialError::NotFound { .. }), Some(failure)) => Err(failure),
            (found, _) => found,
        }
    }

    async fn delete(&self, reference: &CredentialRef) -> Result<(), CredentialError> {
        if self.session.lock().await.remove(reference).is_some() {
            return Ok(());
        }
        let file_failure = match self.key_file().await {
            Ok(Some(file)) => match file.delete(reference).await {
                Err(CredentialError::NotFound { .. }) => None,
                done => return done,
            },
            Ok(None) => None,
            Err(error) => Some(error),
        };
        let done = match self.persistent().await? {
            Persistent::Connected(store) => store.delete(reference).await,
            // The store may well hold it, so it must not read as already gone.
            _ => Err(CredentialError::Unavailable(
                "the store holding this credential cannot be reached".into(),
            )),
        };
        match (done, file_failure) {
            (Err(CredentialError::NotFound { .. }), Some(failure)) => Err(failure),
            (done, _) => done,
        }
    }

    /// How many credentials are only in memory although they could be saved now.
    async fn savable_count(&self) -> usize {
        let held = self.session.lock().await.len();
        if held == 0 || !matches!(self.persistent().await, Ok(Persistent::Connected(_))) {
            return 0;
        }
        held
    }

    async fn save_session(&self) -> Result<(), CredentialError> {
        // Asked for by hand, so an earlier failure is no reason to wait.
        *self.failed_at() = None;
        let Persistent::Connected(store) = self.persistent().await? else {
            return Err(CredentialError::Unavailable(
                "there is still no store to save to".into(),
            ));
        };
        let _saving = self.saving.lock().await;
        let references: Vec<CredentialRef> = self.session.lock().await.keys().copied().collect();
        for reference in references {
            // Saving may wait on an unlock prompt; other credentials stay usable meanwhile.
            let Some(request) = self.session.lock().await.get(&reference).cloned() else {
                continue;
            };
            store.store_as(reference, request).await?;
            if self.session.lock().await.remove(&reference).is_none() {
                // Deleted while it was being saved.
                store.delete(&reference).await?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{InMemoryCredentialStore, SecretMaterial};

    #[derive(Default)]
    struct Keeper {
        saved: Mutex<HashMap<CredentialRef, StoreCredentialRequest>>,
        fresh: InMemoryCredentialStore,
    }

    #[async_trait]
    impl CredentialStore for Keeper {
        async fn store(
            &self,
            request: StoreCredentialRequest,
        ) -> Result<CredentialRef, CredentialError> {
            self.fresh.store(request).await
        }

        async fn resolve(
            &self,
            reference: &CredentialRef,
        ) -> Result<ResolvedCredential, CredentialError> {
            match self.saved.lock().await.get(reference) {
                Some(held) => Ok(ResolvedCredential {
                    secret: held.secret.clone(),
                }),
                None => self.fresh.resolve(reference).await,
            }
        }

        async fn delete(&self, reference: &CredentialRef) -> Result<(), CredentialError> {
            self.fresh.delete(reference).await
        }

        fn storage_kind(&self) -> CredentialStorageKind {
            CredentialStorageKind::SecretService
        }
    }

    #[async_trait]
    impl KeepsReferences for Keeper {
        async fn store_as(
            &self,
            reference: CredentialRef,
            request: StoreCredentialRequest,
        ) -> Result<(), CredentialError> {
            self.saved.lock().await.insert(reference, request);
            Ok(())
        }
    }

    fn store_that(reachable: Arc<AtomicBool>) -> (FallbackStore, Arc<Keeper>) {
        let keeper = Arc::new(Keeper::default());
        let connected = keeper.clone();
        let mut store = FallbackStore::new(
            CredentialStorageKind::SecretService,
            Box::new(move || {
                let reachable = reachable.load(Ordering::Relaxed);
                let keeper = connected.clone();
                Box::pin(async move {
                    if reachable {
                        Ok(keeper as Arc<dyn KeepsReferences>)
                    } else {
                        Err(CredentialError::Unavailable("no service".into()).into())
                    }
                })
            }),
        );
        store.retry_after = Duration::ZERO;
        (store, keeper)
    }

    fn password() -> StoreCredentialRequest {
        StoreCredentialRequest::new("Home", SecretMaterial::password("hunter2"))
    }

    #[tokio::test]
    async fn what_was_held_in_memory_is_saved_under_its_reference_once_a_store_appears() {
        let reachable = Arc::new(AtomicBool::new(false));
        let (store, keeper) = store_that(reachable.clone());
        let reference = store.store(password()).await.expect("store");
        assert_eq!(store.storage_kind(), CredentialStorageKind::Session);
        assert_eq!(store.savable_count().await, 0, "nowhere to save it yet");
        assert!(store.save_session().await.is_err());

        reachable.store(true, Ordering::Relaxed);
        assert_eq!(store.savable_count().await, 1);
        assert_eq!(store.storage_kind(), CredentialStorageKind::SecretService);
        store.save_session().await.expect("save");

        assert_eq!(store.savable_count().await, 0);
        assert!(keeper.saved.lock().await.contains_key(&reference));
        assert_eq!(
            store.resolve(&reference).await.expect("resolve").secret,
            SecretMaterial::password("hunter2")
        );
    }

    #[tokio::test]
    async fn a_credential_held_in_memory_still_resolves_after_the_store_appears() {
        let reachable = Arc::new(AtomicBool::new(false));
        let (store, _keeper) = store_that(reachable.clone());
        let held = store.store(password()).await.expect("store");
        reachable.store(true, Ordering::Relaxed);
        let persisted = store.store(password()).await.expect("store");

        store.resolve(&held).await.expect("held in memory");
        store.resolve(&persisted).await.expect("persisted");
        store.delete(&held).await.expect("delete");
        assert!(store.resolve(&held).await.is_err());
        assert_eq!(store.savable_count().await, 0);
    }

    #[tokio::test]
    async fn a_delete_the_store_cannot_be_asked_about_is_not_reported_as_already_done() {
        let (store, _keeper) = store_that(Arc::new(AtomicBool::new(false)));
        assert!(matches!(
            store.delete(&CredentialRef::new()).await,
            Err(CredentialError::Unavailable(_))
        ));
    }

    fn without_a_store(directory: &std::path::Path) -> FallbackStore {
        FallbackStore::new(
            CredentialStorageKind::SecretService,
            Box::new(|| Box::pin(async { Err(ConnectError::Absent("no bus".into())) })),
        )
        .with_key_file(directory.to_owned())
    }

    #[tokio::test]
    async fn without_any_store_passwords_outlast_a_restart_in_a_private_key_file() {
        let directory = tempfile::tempdir().expect("dir");
        let first = without_a_store(directory.path());
        let reference = first.store(password()).await.expect("store");
        assert_eq!(first.storage_kind(), CredentialStorageKind::EncryptedFile);
        drop(first);

        let second = without_a_store(directory.path());
        assert_eq!(
            second.resolve(&reference).await.expect("resolve").secret,
            SecretMaterial::password("hunter2")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let key = std::fs::metadata(directory.path().join("credentials.key")).expect("key");
            assert_eq!(key.permissions().mode() & 0o777, 0o600);
        }
        second.delete(&reference).await.expect("delete");
        assert!(second.resolve(&reference).await.is_err());
    }

    #[tokio::test]
    async fn what_the_key_file_holds_stays_readable_once_a_store_appears() {
        let directory = tempfile::tempdir().expect("dir");
        let reference = without_a_store(directory.path())
            .store(password())
            .await
            .expect("store");

        let (later, _keeper) = store_that(Arc::new(AtomicBool::new(true)));
        let later = later.with_key_file(directory.path().to_owned());

        later.resolve(&reference).await.expect("from the file");
        later.delete(&reference).await.expect("delete");
    }

    #[tokio::test]
    async fn a_store_that_only_does_not_answer_gets_no_key_file() {
        let directory = tempfile::tempdir().expect("dir");
        let (store, _keeper) = store_that(Arc::new(AtomicBool::new(false)));
        let store = store.with_key_file(directory.path().to_owned());

        store.store(password()).await.expect("held");

        assert_eq!(store.storage_kind(), CredentialStorageKind::Session);
        assert!(!directory.path().join("credentials.key").exists());
    }

    #[tokio::test]
    async fn a_damaged_key_file_does_not_hide_what_the_store_holds() {
        let directory = tempfile::tempdir().expect("dir");
        std::fs::write(directory.path().join("credentials.key"), "not a key").expect("write");
        let (store, _keeper) = store_that(Arc::new(AtomicBool::new(true)));
        let store = store.with_key_file(directory.path().to_owned());

        let reference = store.store(password()).await.expect("store");

        store.resolve(&reference).await.expect("from the store");
        assert!(store.resolve(&CredentialRef::new()).await.is_err());
    }

    #[tokio::test]
    async fn a_lost_key_is_not_replaced_while_its_file_remains() {
        let directory = tempfile::tempdir().expect("dir");
        without_a_store(directory.path())
            .store(password())
            .await
            .expect("store");
        std::fs::remove_file(directory.path().join("credentials.key")).expect("lose");

        let error = without_a_store(directory.path())
            .store(password())
            .await
            .expect_err("refused");

        assert!(
            error.to_string().contains("credentials-local.enc"),
            "{error}"
        );
        assert!(!directory.path().join("credentials.key").exists());
    }

    #[tokio::test]
    async fn a_failure_other_than_an_unreachable_store_is_reported() {
        let store = FallbackStore::new(
            CredentialStorageKind::EncryptedFile,
            Box::new(|| {
                Box::pin(async { Err(CredentialError::Backend("wrong key".into()).into()) })
            }),
        );
        assert!(store.store(password()).await.is_err());
        assert_eq!(store.storage_kind(), CredentialStorageKind::EncryptedFile);
    }
}
