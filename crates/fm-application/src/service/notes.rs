//! The `FileManagerService` capabilities for notes.

use fm_settings::{NotesCaptureTarget, NotesPreferences};

use crate::agent::notes::{NotesError, notes_error};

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

    /// Every note in the notes folder (task 0571).
    pub async fn list_notes(&self) -> Result<fm_transport_dto::NoteListDto, ApplicationError> {
        let store = self
            .notes
            .store()
            .await
            .map_err(crate::agent::notes::notes_error)?;
        Ok(self.notes.list(&store).await)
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

    /// Daily note, quick capture and attachment settings (task 0531).
    pub fn notes_preferences(&self) -> fm_transport_dto::NotesPreferencesDto {
        preferences_dto(self.notes.preferences())
    }

    /// Stores those settings; paths leaving the notes folder are refused.
    pub fn set_notes_preferences(
        &self,
        request: fm_transport_dto::NotesPreferencesDto,
    ) -> Result<fm_transport_dto::NotesPreferencesDto, ApplicationError> {
        self.notes
            .set_preferences(preferences_from(request))
            .map(preferences_dto)
            .map_err(notes_error)
    }

    /// The notes that link to a note.
    pub async fn note_backlinks(
        &self,
        request: fm_transport_dto::NoteBacklinksRequestDto,
    ) -> Result<fm_transport_dto::NoteBacklinksDto, ApplicationError> {
        let found = self
            .notes
            .backlinks(&request.location.into())
            .await
            .map_err(notes_error)?;
        let Some((path, links, truncated)) = found else {
            return Ok(fm_transport_dto::NoteBacklinksDto {
                path: None,
                backlinks: Vec::new(),
                truncated: false,
            });
        };
        Ok(fm_transport_dto::NoteBacklinksDto {
            path: Some(path),
            backlinks: links
                .into_iter()
                .map(|link| fm_transport_dto::NoteBacklinkDto {
                    location: link.file.location.into(),
                    path: link.file.path,
                    title: link.title,
                    snippet: link.snippet,
                    line: u32::try_from(link.line).unwrap_or(u32::MAX),
                })
                .collect(),
            truncated,
        })
    }

    /// What renaming or moving a note would change. Nothing is written.
    pub async fn preview_note_rename(
        &self,
        request: fm_transport_dto::NoteRenameRequestDto,
    ) -> Result<fm_transport_dto::NoteRenamePreviewDto, ApplicationError> {
        let plan = self
            .notes
            .plan_rename(&request.from.into(), &request.to.into())
            .await
            .map_err(notes_error)?;
        Ok(fm_transport_dto::NoteRenamePreviewDto {
            from_path: plan.from_path,
            to_path: plan.to_path,
            changes: plan
                .rewrites
                .into_iter()
                .map(|rewrite| fm_transport_dto::NoteRewriteDto {
                    path: rewrite.path,
                    lines: rewrite
                        .lines
                        .into_iter()
                        .map(|line| fm_transport_dto::NoteLineChangeDto {
                            line: u32::try_from(line.line).unwrap_or(u32::MAX),
                            before: line.before,
                            after: line.after,
                        })
                        .collect(),
                })
                .collect(),
            token: plan.token,
        })
    }

    /// Applies a previewed rename as one undoable operation; refused when the notes changed.
    pub async fn rename_note(
        &self,
        request: fm_transport_dto::ApplyNoteRenameRequestDto,
    ) -> Result<fm_transport_dto::OperationDto, ApplicationError> {
        let plan = self
            .notes
            .plan_rename(&request.from.into(), &request.to.into())
            .await
            .map_err(notes_error)?;
        if plan.token != request.token {
            return Err(notes_error(NotesError::Changed));
        }
        let source = fm_vfs::EntryRef {
            id: fm_domain::EntryId::new(),
            location: plan.from.clone(),
        };
        let destination = plan.to.parent().ok().flatten();
        let executor = crate::agent::notes::rename_executor::NoteRenameExecutor::new(
            self.providers.clone(),
            plan,
        );
        self.operations.submit_prepared(
            fm_operations::OperationKind::Rename,
            vec![source],
            destination,
            std::sync::Arc::new(executor),
        )
    }

    /// Opens today's note, creating it from the template when missing.
    pub async fn open_daily_note(
        &self,
        request: fm_transport_dto::DailyNoteRequestDto,
    ) -> Result<fm_transport_dto::NoteTargetDto, ApplicationError> {
        self.notes
            .daily_note(request.date.as_deref())
            .await
            .map(target_dto)
            .map_err(notes_error)
    }

    /// Appends a line to the inbox or today's note.
    pub async fn capture_note(
        &self,
        request: fm_transport_dto::CaptureNoteRequestDto,
    ) -> Result<fm_transport_dto::NoteTargetDto, ApplicationError> {
        self.notes
            .capture(request.date.as_deref(), &request.text)
            .await
            .map(target_dto)
            .map_err(notes_error)
    }

    /// Saves a pasted or dropped image beside a note.
    pub async fn save_note_attachment(
        &self,
        request: fm_transport_dto::SaveNoteAttachmentRequestDto,
    ) -> Result<fm_transport_dto::NoteAttachmentDto, ApplicationError> {
        let (location, markdown) = self
            .notes
            .save_attachment(&request.note.into(), &request.data_base64)
            .await
            .map_err(notes_error)?;
        Ok(fm_transport_dto::NoteAttachmentDto {
            location: location.into(),
            markdown,
        })
    }
}

fn target_dto(target: crate::agent::notes::NoteTarget) -> fm_transport_dto::NoteTargetDto {
    fm_transport_dto::NoteTargetDto {
        location: target.location.into(),
        path: target.path,
        created: target.created,
    }
}

fn preferences_dto(preferences: NotesPreferences) -> fm_transport_dto::NotesPreferencesDto {
    fm_transport_dto::NotesPreferencesDto {
        daily_folder: preferences.daily_folder,
        daily_format: preferences.daily_format,
        daily_template: preferences.daily_template,
        attachments_folder: preferences.attachments_folder,
        capture_target: match preferences.capture_target {
            NotesCaptureTarget::Inbox => fm_transport_dto::NotesCaptureTargetDto::Inbox,
            NotesCaptureTarget::Daily => fm_transport_dto::NotesCaptureTargetDto::Daily,
        },
        inbox_path: preferences.inbox_path,
        capture_shortcut: preferences.capture_shortcut,
    }
}

fn preferences_from(request: fm_transport_dto::NotesPreferencesDto) -> NotesPreferences {
    NotesPreferences {
        daily_folder: request.daily_folder,
        daily_format: request.daily_format,
        daily_template: request.daily_template,
        attachments_folder: request.attachments_folder,
        capture_target: match request.capture_target {
            fm_transport_dto::NotesCaptureTargetDto::Inbox => NotesCaptureTarget::Inbox,
            fm_transport_dto::NotesCaptureTargetDto::Daily => NotesCaptureTarget::Daily,
        },
        inbox_path: request.inbox_path,
        capture_shortcut: request.capture_shortcut,
    }
}
