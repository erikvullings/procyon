//! The MCP servers of the agent (task 0370): runs the ones the settings enable, keeps their tools
//! in one [`SourceRegistry`] that chat and terminal requests read, and holds their secrets in the
//! credential store. Secrets are resolved only when a connection is made and never logged.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fm_credentials::{
    CredentialError, CredentialRef, CredentialStore, SecretMaterial, StoreCredentialRequest,
};
use fm_settings::{McpSecretSetting, McpServerSettings, McpTransportSettings};
use fm_transport_dto::{McpServerStateDto, McpServerStatusDto};
use sendril_agent::SourceRegistry;
use sendril_mcp::{
    ClientOptions, HttpConfig, HttpTransport, McpError, McpHandle, Policy, SourceStatus,
    StdioConfig, StdioTransport, Transport, TransportFactory, spawn_source,
};
use uuid::Uuid;

struct Running {
    config: McpServerSettings,
    handle: McpHandle,
}

/// The running MCP servers and their tools.
pub(crate) struct McpManager {
    credentials: Arc<dyn CredentialStore>,
    sources: Arc<SourceRegistry>,
    running: Mutex<HashMap<String, Running>>,
    /// The servers the settings ask for, as of the latest save.
    desired: Mutex<Vec<McpServerSettings>>,
    /// Secrets this manager stored, which a saved server may refer to.
    issued: Mutex<HashSet<Uuid>>,
    /// Serialises changes, so a restart finishes stopping the old connection before the new one
    /// registers its tools under the same name.
    changing: tokio::sync::Mutex<()>,
    started: AtomicBool,
}

impl McpManager {
    pub(crate) fn new(credentials: Arc<dyn CredentialStore>) -> Self {
        Self {
            credentials,
            sources: Arc::new(SourceRegistry::new()),
            running: Mutex::default(),
            desired: Mutex::default(),
            issued: Mutex::default(),
            changing: tokio::sync::Mutex::new(()),
            started: AtomicBool::new(false),
        }
    }

    /// The tools of the running servers, for the requests of chat and terminal.
    pub(crate) fn sources(&self) -> &SourceRegistry {
        &self.sources
    }

    /// Records the servers the settings ask for. Starting and stopping follow in
    /// [`apply_latest`](Self::apply_latest), which reads this list when it runs, so the order in
    /// which two quick saves reach the manager cannot leave an older list running.
    pub(crate) fn set_desired(&self, servers: &[McpServerSettings]) {
        *self
            .desired
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = servers.to_vec();
    }

    /// Starts the enabled servers the first time a request needs them (the settings were loaded
    /// before any runtime existed to run them on). A request that arrives while the first one
    /// starts them waits for it.
    pub(crate) async fn ensure_started(&self) {
        let _changing = self.changing.lock().await;
        if !self.started.swap(true, Ordering::SeqCst) {
            self.reconcile().await;
        }
    }

    /// Makes the running servers match the latest desired list.
    pub(crate) async fn apply_latest(&self) {
        let _changing = self.changing.lock().await;
        self.started.store(true, Ordering::SeqCst);
        self.reconcile().await;
    }

    /// Stops those removed, disabled or changed, then starts the enabled ones that are not
    /// running. The caller holds the `changing` lock.
    async fn reconcile(&self) {
        let servers = self
            .desired
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let stale: Vec<Running> = {
            let mut running = self.lock();
            let names: Vec<String> = running
                .iter()
                .filter(|(name, running)| {
                    !servers.iter().any(|server| {
                        server.enabled && &server.name == *name && server == &running.config
                    })
                })
                .map(|(name, _)| name.clone())
                .collect();
            names
                .iter()
                .filter_map(|name| running.remove(name))
                .collect()
        };
        for server in stale {
            server.handle.shutdown().await;
        }
        for server in servers.iter().filter(|server| server.enabled) {
            if self.lock().contains_key(&server.name) {
                continue;
            }
            let handle = spawn_source(
                &server.name,
                server.trusted,
                self.factory(server.clone()),
                Arc::clone(&self.sources),
                Policy {
                    client: ClientOptions {
                        call_timeout: Duration::from_secs(u64::from(server.call_timeout_secs)),
                        ..ClientOptions::default()
                    },
                    ..Policy::default()
                },
            );
            self.lock().insert(
                server.name.clone(),
                Running {
                    config: server.clone(),
                    handle,
                },
            );
        }
    }

    /// Stops every server; a stdio child does not outlive the app.
    pub(crate) async fn shutdown(&self) {
        self.set_desired(&[]);
        self.apply_latest().await;
    }

    /// Where each configured server stands.
    pub(crate) fn statuses(&self, servers: &[McpServerSettings]) -> Vec<McpServerStatusDto> {
        let running = self.lock();
        servers
            .iter()
            .map(|server| {
                let (state, tools, detail) = match running.get(&server.name) {
                    _ if !server.enabled => (McpServerStateDto::Disabled, 0, None),
                    None => (McpServerStateDto::Connecting, 0, None),
                    Some(running) => match running.handle.status() {
                        SourceStatus::Connecting => (McpServerStateDto::Connecting, 0, None),
                        SourceStatus::Connected { tools } => (
                            McpServerStateDto::Connected,
                            u32::try_from(tools).unwrap_or(u32::MAX),
                            None,
                        ),
                        SourceStatus::Reconnecting { attempt } => (
                            McpServerStateDto::Reconnecting,
                            0,
                            Some(format!("attempt {attempt}")),
                        ),
                        SourceStatus::Unavailable { reason } => {
                            (McpServerStateDto::Unavailable, 0, Some(reason))
                        }
                        SourceStatus::Stopped => (McpServerStateDto::Stopped, 0, None),
                    },
                };
                McpServerStatusDto {
                    name: server.name.clone(),
                    state,
                    tools,
                    detail,
                }
            })
            .collect()
    }

    /// Keeps a secret value in the credential store and returns the reference to put in settings.
    pub(crate) async fn store_secret(
        &self,
        label: &str,
        value: &str,
    ) -> Result<Uuid, CredentialError> {
        let secret = self
            .credentials
            .store(StoreCredentialRequest::new(
                label,
                SecretMaterial::password(value),
            ))
            .await
            .map(CredentialRef::into_inner)?;
        self.issued
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(secret);
        Ok(secret)
    }

    /// Deletes a secret that was stored for a server that is not saved: one this manager stored
    /// and no saved server refers to (`referenced`, asked again after the secret stopped counting
    /// as ours, so a save that raced with this call keeps it). Anything else is left alone, so this
    /// can never remove another credential or one a server still uses. `true` when it was deleted.
    pub(crate) async fn discard_secret(
        &self,
        secret: Uuid,
        referenced: impl Fn() -> HashSet<Uuid>,
    ) -> bool {
        if referenced().contains(&secret) {
            return false;
        }
        let was_issued = self
            .issued
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&secret);
        if !was_issued {
            return false;
        }
        // From here a save that names the secret is refused (it is no longer ours). One that landed
        // just before is seen now, and the secret stays.
        if referenced().contains(&secret) {
            self.issued
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(secret);
            return false;
        }
        self.delete_secrets([secret]).await;
        true
    }

    /// Whether `secret` is one this manager stored. A saved server may refer only to such a
    /// secret or one its settings already held: otherwise a client could point a server at any
    /// credential in the store (an SFTP password) and have it sent to that server.
    pub(crate) fn issued(&self, secret: Uuid) -> bool {
        self.issued
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(&secret)
    }

    /// Rejects a settings replacement whose servers refer to a secret that was not stored for
    /// them: a server may refer only to MCP secrets, never to another credential.
    pub(crate) fn validate_secret_references(
        &self,
        current: &[McpServerSettings],
        replacement: &[McpServerSettings],
    ) -> Result<(), crate::error::ApplicationError> {
        let known: HashSet<Uuid> = current
            .iter()
            .flat_map(McpServerSettings::secrets)
            .collect();
        if replacement
            .iter()
            .flat_map(McpServerSettings::secrets)
            .any(|secret| !known.contains(&secret) && !self.issued(secret))
        {
            return Err(crate::error::ApplicationError::InvalidRequest(
                "an MCP server refers to a secret that was not stored for it".to_owned(),
            ));
        }
        Ok(())
    }

    /// Follows a saved settings replacement: servers removed or changed lose the secrets nothing
    /// refers to any more, and the running servers follow the new list (task 0370).
    pub(crate) fn follow_settings_change(
        self: &Arc<Self>,
        current: &[McpServerSettings],
        replacement: &[McpServerSettings],
    ) {
        let kept: HashSet<Uuid> = replacement
            .iter()
            .flat_map(McpServerSettings::secrets)
            .collect();
        let orphaned: Vec<Uuid> = current
            .iter()
            .flat_map(McpServerSettings::secrets)
            .filter(|secret| !kept.contains(secret))
            .collect();
        // The list is recorded now and applied later, so the order of two quick saves does not
        // matter: whichever task runs reads the latest list.
        self.set_desired(replacement);
        if replacement != current
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            let mcp = Arc::clone(self);
            runtime.spawn(async move {
                mcp.apply_latest().await;
                mcp.delete_secrets(orphaned).await;
            });
        }
    }

    /// Deletes secrets nothing refers to any more; one that is already gone is not an error.
    pub(crate) async fn delete_secrets(&self, secrets: impl IntoIterator<Item = Uuid>) {
        for secret in secrets {
            let _ = self.credentials.delete(&CredentialRef::from(secret)).await;
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Running>> {
        self.running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Makes the transport for one connection attempt, resolving the secrets just now.
    fn factory(&self, server: McpServerSettings) -> TransportFactory {
        let credentials = Arc::clone(&self.credentials);
        Arc::new(move || {
            let credentials = Arc::clone(&credentials);
            let transport = server.transport.clone();
            Box::pin(async move {
                match transport {
                    McpTransportSettings::Stdio { command, args, env } => {
                        let mut env = resolve(&credentials, &env).await?;
                        hide_secrets(&mut env);
                        let transport = StdioTransport::spawn(&StdioConfig {
                            command,
                            args,
                            env,
                            cwd: None,
                        })?;
                        Ok(Arc::new(transport) as Arc<dyn Transport>)
                    }
                    McpTransportSettings::Http { url, headers } => {
                        let headers = resolve(&credentials, &headers).await?;
                        Ok(Arc::new(HttpTransport::new(HttpConfig { url, headers }))
                            as Arc<dyn Transport>)
                    }
                }
            })
        })
    }
}

/// The values behind a server's secret references.
async fn resolve(
    credentials: &Arc<dyn CredentialStore>,
    entries: &[McpSecretSetting],
) -> Result<Vec<(String, String)>, McpError> {
    let mut resolved = Vec::with_capacity(entries.len());
    for entry in entries {
        let credential = credentials
            .resolve(&CredentialRef::from(entry.secret))
            .await
            .map_err(|_| {
                McpError::Connect(format!(
                    "the value of {} is missing from the credential store",
                    entry.name
                ))
            })?;
        let SecretMaterial::Password { password } = credential.secret else {
            return Err(McpError::Connect(format!(
                "the value of {} is not a plain secret",
                entry.name
            )));
        };
        resolved.push((entry.name.clone(), password.to_string()));
    }
    Ok(resolved)
}

/// A server is a third party's program: it gets this process's secret variables empty, unless its
/// configuration names them.
fn hide_secrets(env: &mut Vec<(String, String)>) {
    for variable in fm_credentials::SECRET_ENVIRONMENT_VARIABLES {
        if !env.iter().any(|(name, _)| name == variable) {
            env.push((variable.to_owned(), String::new()));
        }
    }
}

#[cfg(test)]
mod tests {
    use fm_credentials::InMemoryCredentialStore;

    use super::*;

    fn manager() -> (McpManager, Arc<InMemoryCredentialStore>) {
        let store = Arc::new(InMemoryCredentialStore::default());
        (McpManager::new(store.clone()), store)
    }

    fn server(name: &str, enabled: bool) -> McpServerSettings {
        McpServerSettings {
            name: name.to_owned(),
            // Nothing listens here, so a connection attempt fails fast.
            transport: McpTransportSettings::Http {
                url: "http://127.0.0.1:9/mcp".to_owned(),
                headers: Vec::new(),
            },
            enabled,
            trusted: false,
            call_timeout_secs: 60,
        }
    }

    #[tokio::test]
    async fn a_secret_is_stored_resolved_and_deleted() {
        let (manager, store) = manager();
        let secret = manager
            .store_secret("MCP files: API_KEY", "hunter2")
            .await
            .unwrap();
        let resolved = resolve(
            &(store.clone() as Arc<dyn CredentialStore>),
            &[McpSecretSetting {
                name: "API_KEY".to_owned(),
                secret,
            }],
        )
        .await
        .unwrap();
        assert_eq!(resolved, [("API_KEY".to_owned(), "hunter2".to_owned())]);
        manager.delete_secrets([secret]).await;
        // A missing secret is a connection error that names the variable, not the value.
        let error = resolve(
            &(store as Arc<dyn CredentialStore>),
            &[McpSecretSetting {
                name: "API_KEY".to_owned(),
                secret,
            }],
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("API_KEY"), "{error}");
        assert!(!error.to_string().contains("hunter2"));
    }

    #[tokio::test]
    async fn only_an_unreferenced_secret_this_manager_stored_can_be_discarded() {
        let (manager, store) = manager();
        let secret = manager.store_secret("MCP x: K", "v").await.unwrap();
        let foreign = store
            .store(StoreCredentialRequest::new(
                "an SFTP password",
                SecretMaterial::password("p"),
            ))
            .await
            .unwrap()
            .into_inner();
        let in_use: HashSet<Uuid> = [secret].into();
        // A saved server still uses it, and a credential that is not ours is never touched.
        assert!(!manager.discard_secret(secret, || in_use.clone()).await);
        assert!(!manager.discard_secret(foreign, HashSet::new).await);
        assert!(store.resolve(&CredentialRef::from(foreign)).await.is_ok());
        // Unsaved, it goes, once.
        assert!(manager.discard_secret(secret, HashSet::new).await);
        assert!(store.resolve(&CredentialRef::from(secret)).await.is_err());
        assert!(!manager.discard_secret(secret, HashSet::new).await);
        // A save that lands while the secret is being discarded keeps it.
        let racing = manager.store_secret("MCP y: K", "w").await.unwrap();
        let calls = std::cell::Cell::new(0);
        let saved_meanwhile = || {
            calls.set(calls.get() + 1);
            if calls.get() == 1 {
                HashSet::new()
            } else {
                [racing].into()
            }
        };
        assert!(!manager.discard_secret(racing, saved_meanwhile).await);
        assert!(manager.issued(racing));
        assert!(store.resolve(&CredentialRef::from(racing)).await.is_ok());
    }

    #[tokio::test]
    async fn a_disabled_server_is_not_started_and_is_reported_as_disabled() {
        let (manager, _) = manager();
        let servers = vec![server("off", false)];
        manager.set_desired(&servers);
        manager.apply_latest().await;
        let statuses = manager.statuses(&servers);
        assert_eq!(statuses[0].state, McpServerStateDto::Disabled);
        assert!(manager.sources().names().is_empty());
    }

    #[tokio::test]
    async fn an_enabled_server_that_cannot_be_reached_is_tried_and_stopping_it_clears_it() {
        let (manager, _) = manager();
        let servers = vec![server("down", true)];
        manager.set_desired(&servers);
        manager.apply_latest().await;
        assert!(matches!(
            manager.statuses(&servers)[0].state,
            McpServerStateDto::Connecting | McpServerStateDto::Reconnecting
        ));
        // Turning it off stops it for good.
        let off = vec![server("down", false)];
        manager.set_desired(&off);
        manager.apply_latest().await;
        assert_eq!(manager.statuses(&off)[0].state, McpServerStateDto::Disabled);
        assert!(manager.lock().is_empty());
        manager.shutdown().await;
    }
}
