//! When the `FileManagerService` labels in the background (task 0485): after a vocabulary is
//! attached and after a folder has been indexed, plus whenever a vocabulary view asks.

use fm_events::{BackendEventPayload, SessionId, SubscriptionEvent};
use fm_transport_dto::{
    AttachSemanticVocabularyRequestDto, CancelLabellingJobRequestDto, LabellingJobsDto,
    RagScopeDto, RagScopeKindDto,
};
use uuid::Uuid;

use super::*;

impl FileManagerService {
    /// The latest labelling job of every vocabulary.
    #[must_use]
    pub fn labelling_jobs(&self) -> LabellingJobsDto {
        self.labelling.status()
    }

    /// Stops a labelling job; the labels published before it stay.
    pub fn cancel_labelling_job(
        &self,
        request: &CancelLabellingJobRequestDto,
    ) -> Result<LabellingJobsDto, ApplicationError> {
        self.ensure_semantic_shared_store_writable()?;
        Ok(self.labelling.cancel(&request.vocabulary_id))
    }

    /// Labels what a new attachment covers. A failure is logged: the attachment stands, and the
    /// vocabulary view starts the job again.
    pub(super) async fn label_attached_vocabulary(
        &self,
        access: &SemanticAccessContext,
        request: &AttachSemanticVocabularyRequestDto,
    ) {
        let workspace_id = request
            .workspace_id
            .as_deref()
            .and_then(|id| Uuid::parse_str(id).ok());
        let scope = match &request.root_id {
            Some(root_id) => root_scope(workspace_id.unwrap_or_default(), root_id.clone()),
            None => scope_of(
                RagScopeKindDto::EntireLibrary,
                workspace_id.unwrap_or_default(),
                Vec::new(),
            ),
        };
        self.label_scope(access, &request.vocabulary_id, &scope)
            .await;
    }

    /// Labels an indexed folder with every vocabulary attached to it or to one of its workspaces.
    async fn label_indexed_root(&self, root_id: &str) {
        let access = SemanticAccessContext::Host;
        let Ok(status) = self.semantic_library_status(&access).await else {
            return;
        };
        let Some(root) = status.roots.iter().find(|root| root.id == root_id) else {
            return;
        };
        let vocabularies = match self.vocabularies.open().and_then(|store| store.list()) {
            Ok(vocabularies) => vocabularies,
            Err(error) => {
                tracing::warn!(error = %error, "vocabularies unreadable; indexed text not labelled");
                return;
            }
        };
        for vocabulary in vocabularies {
            let attached = vocabulary.root_ids.contains(root_id)
                || vocabulary.workspace_ids.iter().any(|workspace| {
                    root.workspace_references.is_empty()
                        || root
                            .workspace_references
                            .iter()
                            .any(|id| id.to_string() == *workspace)
                });
            if attached {
                let workspace_id = root
                    .workspace_references
                    .first()
                    .and_then(|id| Uuid::parse_str(&id.to_string()).ok())
                    .unwrap_or_default();
                let scope = root_scope(workspace_id, root_id.to_owned());
                self.label_scope(&access, vocabulary.id.as_str(), &scope)
                    .await;
            }
        }
    }

    async fn label_scope(
        &self,
        access: &SemanticAccessContext,
        vocabulary_id: &str,
        scope: &RagScopeDto,
    ) {
        let resolved = self.resolve_corpus_theme_scope(access, scope, &[]).await;
        let vocabulary = self
            .vocabularies
            .open()
            .and_then(|store| store.get(vocabulary_id));
        match (resolved, vocabulary) {
            (Ok((scope, _)), Ok(vocabulary)) => {
                if !scope.source_ids.is_empty() {
                    self.labelling
                        .start(self.corpus_themes.clone(), scope, vocabulary);
                }
            }
            (Err(error), _) => {
                tracing::warn!(error = %error, "background labelling not started");
            }
            (_, Err(error)) => {
                tracing::warn!(error = %error, "background labelling not started");
            }
        }
    }

    /// Labels each folder once its index run completes, until `shutdown`. Trusted hosts that run
    /// the indexer spawn this once.
    pub async fn label_after_indexing(&self, shutdown: tokio_util::sync::CancellationToken) {
        let mut events = self
            .events
            .subscribe_all_workspaces(SessionId::new("vocabulary-labelling"), None);
        loop {
            let event = tokio::select! {
                event = events.recv() => event,
                () = shutdown.cancelled() => return,
            };
            let Ok(event) = event else {
                return;
            };
            if let SubscriptionEvent::Event(published) = event
                && let BackendEventPayload::SemanticIngestionProgress { job_id, stage, .. } =
                    &published.payload
                && stage == "complete"
                && let Some(root_id) = job_id.strip_prefix("root:")
            {
                self.label_indexed_root(root_id).await;
            }
        }
    }
}

fn scope_of(kind: RagScopeKindDto, workspace_id: Uuid, roots: Vec<String>) -> RagScopeDto {
    RagScopeDto {
        kind,
        workspace_id,
        label: String::new(),
        selected_files: Vec::new(),
        folder: None,
        semantic_source_ids: Vec::new(),
        enrolled_root_ids: roots,
    }
}

fn root_scope(workspace_id: Uuid, root_id: String) -> RagScopeDto {
    scope_of(RagScopeKindDto::EnrolledRoots, workspace_id, vec![root_id])
}
