//! The `FileManagerService` capabilities for notes.

use super::*;

impl FileManagerService {
    /// Where notes live, whether that folder exists, and what setup suggests (task 0337).
    pub async fn notes_setup(&self) -> fm_transport_dto::NotesSetupDto {
        self.notes.setup().await
    }

    /// Stores an existing folder as the notes folder; files are never moved.
    pub async fn set_notes_root(
        &self,
        request: fm_transport_dto::SetNotesRootRequestDto,
    ) -> Result<fm_transport_dto::NotesSetupDto, ApplicationError> {
        self.notes
            .set_root(request.location.into())
            .await
            .map_err(crate::agent::notes::notes_error)
    }

    /// Searches the notes folder: through its semantic index when a workspace's consent covers
    /// it, by text otherwise.
    pub async fn search_notes(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::SearchNotesRequestDto,
    ) -> Result<fm_transport_dto::NotesSearchResultDto, ApplicationError> {
        let store = self
            .notes
            .store()
            .await
            .map_err(crate::agent::notes::notes_error)?;
        let semantic = self
            .notes_index(access, request.workspace_id, store.root())
            .await;
        Ok(self
            .notes
            .search(
                &store,
                semantic
                    .as_ref()
                    .map(|index| index as &dyn crate::agent::notes::SemanticNotes),
                &request,
            )
            .await)
    }

    /// Reads one note inside the notes folder, with the revision the editor save expects.
    pub async fn read_note(
        &self,
        request: fm_transport_dto::ReadNoteRequestDto,
    ) -> Result<fm_transport_dto::NoteDto, ApplicationError> {
        let store = self
            .notes
            .store()
            .await
            .map_err(crate::agent::notes::notes_error)?;
        let location = store
            .locate(&request.path)
            .await
            .map_err(crate::agent::notes::notes_error)?;
        let path = store.path_of(&location).await.unwrap_or(request.path);
        let loaded = self
            .editor
            .load(
                fm_transport_dto::LoadEditableFileRequestDto {
                    location: location.clone().into(),
                    encoding: None,
                },
                crate::agent::notes::MAX_NOTE_BYTES,
            )
            .await?;
        Ok(fm_transport_dto::NoteDto {
            location: location.into(),
            path,
            content: loaded.content,
            revision: loaded.revision,
        })
    }

    /// Drafts a note from a terminal assistant session for the person to review (desktop host,
    /// like the terminal). Nothing is written.
    pub async fn draft_note(
        &self,
        request: fm_transport_dto::DraftNoteRequestDto,
    ) -> Result<fm_transport_dto::NoteDraftDto, fm_transport_dto::ChatFailureDto> {
        let conversation = request
            .session_id
            .as_deref()
            .map(|id| self.terminal_sessions.transcript(id))
            .unwrap_or_default();
        self.notes
            .draft(&self.llm_profiles, conversation, request)
            .await
    }

    /// The notes folder as the terminal assistant may use it for one request.
    pub(super) async fn assistant_notes<'a>(
        &'a self,
        access: &'a SemanticAccessContext,
        workspace_id: Option<uuid::Uuid>,
    ) -> crate::agent::notes::AssistantNotes<'a> {
        let store = self.notes.store().await.ok();
        let semantic = match &store {
            Some(store) => self
                .notes_index(access, workspace_id, store.root())
                .await
                .map(|index| Box::new(index) as Box<dyn crate::agent::notes::SemanticNotes + 'a>),
            None => None,
        };
        crate::agent::notes::AssistantNotes { store, semantic }
    }

    /// The notes folder's semantic index for a workspace's consent; `None` without a workspace.
    pub(super) async fn notes_index<'a>(
        &'a self,
        access: &'a SemanticAccessContext,
        workspace_id: Option<uuid::Uuid>,
        folder: &Location,
    ) -> Option<crate::agent::notes::KnowledgeNotesIndex<'a>> {
        let workspace_id = self.semantic_workspace_uuid(workspace_id?).await;
        Some(crate::agent::notes::KnowledgeNotesIndex {
            knowledge: &self.knowledge,
            library: self.semantic_library().await,
            access,
            workspace_id,
            folder: folder.clone(),
        })
    }
}
