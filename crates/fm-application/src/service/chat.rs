//! The `FileManagerService` capabilities for chat.

use super::*;

impl FileManagerService {
    /// Streams the next file-assistant reply through a saved LLM profile (task 0321): fragments as
    /// they arrive, then one final event. Nothing is written to disk here.
    pub async fn stream_file_assistant_reply(
        &self,
        request: fm_transport_dto::FileAssistantRequestDto,
        on_event: &mut (dyn FnMut(fm_transport_dto::FileAssistantEventDto) + Send),
    ) {
        self.file_assistant
            .stream(&self.llm_profiles, request, on_event)
            .await;
    }

    /// Cancels one running file-assistant reply. Returns whether it was still running.
    pub fn cancel_file_assistant_reply(
        &self,
        request: fm_transport_dto::CancelFileAssistantRequestDto,
    ) -> bool {
        self.file_assistant.cancel(request.request_id)
    }

    /// Lists the saved chat conversations of a workspace (task 0324), without their messages.
    pub fn list_chat_conversations(
        &self,
        workspace_id: Uuid,
    ) -> Result<Vec<fm_transport_dto::ChatConversationSummaryDto>, ApplicationError> {
        Ok(self
            .chat_conversations
            .list(workspace_id)?
            .iter()
            .map(crate::agent::chat_conversations::summary_to_dto)
            .collect())
    }

    /// Starts an empty chat conversation in a workspace.
    pub fn create_chat_conversation(
        &self,
        workspace_id: Uuid,
    ) -> Result<fm_transport_dto::ChatConversationDto, ApplicationError> {
        Ok(crate::agent::chat_conversations::conversation_to_dto(
            self.chat_conversations.create(workspace_id)?,
        ))
    }

    /// Loads one chat conversation with its messages.
    pub fn get_chat_conversation(
        &self,
        workspace_id: Uuid,
        conversation_id: Uuid,
    ) -> Result<fm_transport_dto::ChatConversationDto, ApplicationError> {
        Ok(crate::agent::chat_conversations::conversation_to_dto(
            self.chat_conversations.get(workspace_id, conversation_id)?,
        ))
    }

    /// Renames a chat conversation.
    pub fn rename_chat_conversation(
        &self,
        workspace_id: Uuid,
        conversation_id: Uuid,
        request: fm_transport_dto::RenameChatConversationRequestDto,
    ) -> Result<fm_transport_dto::ChatConversationDto, ApplicationError> {
        Ok(crate::agent::chat_conversations::conversation_to_dto(
            self.chat_conversations
                .rename(workspace_id, conversation_id, &request.title)?,
        ))
    }

    /// The paths under a chat's folder, for `@` completion (task 0377).
    pub async fn chat_files(&self, folder: &str) -> fm_transport_dto::TerminalAssistFilesDto {
        crate::agent::terminal_assist::files(&self.model_files, folder).await
    }

    /// The skills a chat in a folder can invoke with `/name` (task 0377).
    pub async fn chat_skills(
        &self,
        access: &SemanticAccessContext,
        working_directory: Option<&str>,
    ) -> Vec<fm_transport_dto::ChatSkillDto> {
        let notes = self.assistant_notes(access, None).await;
        crate::agent::agent_host::list_skills(
            &self.skill_index,
            &self.model_files,
            Some(&notes),
            working_directory,
            chat_skill_scope(access),
        )
        .await
    }

    /// Starts a new chat conversation with the first messages of another (task 0359); the
    /// original is not changed.
    pub fn fork_chat_conversation(
        &self,
        workspace_id: Uuid,
        conversation_id: Uuid,
        request: fm_transport_dto::ForkChatConversationRequestDto,
    ) -> Result<fm_transport_dto::ChatConversationDto, ApplicationError> {
        let keep = usize::try_from(request.keep).unwrap_or(usize::MAX);
        Ok(crate::agent::chat_conversations::conversation_to_dto(
            self.chat_conversations
                .fork(workspace_id, conversation_id, keep)?,
        ))
    }

    /// Drops the messages of a chat conversation from `request.keep` on; the conversation keeps its id.
    pub fn rewind_chat_conversation(
        &self,
        workspace_id: Uuid,
        conversation_id: Uuid,
        request: fm_transport_dto::RewindChatConversationRequestDto,
    ) -> Result<fm_transport_dto::ChatConversationDto, ApplicationError> {
        let keep = usize::try_from(request.keep).unwrap_or(usize::MAX);
        Ok(crate::agent::chat_conversations::conversation_to_dto(
            self.chat_conversations
                .rewind(workspace_id, conversation_id, keep)?,
        ))
    }

    /// Deletes a chat conversation and everything saved in it.
    pub fn delete_chat_conversation(
        &self,
        workspace_id: Uuid,
        conversation_id: Uuid,
    ) -> Result<(), ApplicationError> {
        self.chat_conversations
            .delete(workspace_id, conversation_id)?;
        // What the person allowed in it goes with it.
        self.chat_grants.forget(conversation_id);
        self.agent_ledger.forget(&conversation_id.to_string());
        self.agent_processes
            .stop_owner(&conversation_id.to_string());
        Ok(())
    }

    /// Adds the skill the person invoked with `/name` to the question's attached context.
    pub(super) async fn attach_invoked_skill(
        &self,
        access: &SemanticAccessContext,
        request: &mut fm_transport_dto::ChatReplyRequestDto,
    ) {
        let Some(name) = request.skill.take().filter(|name| !name.trim().is_empty()) else {
            return;
        };
        if request.retry {
            return;
        }
        let notes = self
            .assistant_notes(access, Some(request.workspace_id))
            .await;
        let invoked = crate::agent::agent_host::invoked_skill_text(
            &self.skill_index,
            &self.model_files,
            Some(&notes),
            request.tools_folder.as_deref(),
            crate::agent::agent_host::Invocation {
                name: &name,
                arguments: &request.content,
            },
            chat_skill_scope(access),
        )
        .await;
        // An agent that lists its tools limits this turn to them (task 0400); only a
        // conversation with tools runs an agent turn.
        if let Some(tools) = invoked
            .as_ref()
            .and_then(|invoked| invoked.only_tools.clone())
            && request.tools_folder.is_some()
        {
            self.agent_ledger
                .limit_tools_for_next_turn(&request.conversation_id.to_string(), tools);
        }
        let text = invoked.map_or_else(
            || format!("There is no skill called `{}`.", name.trim()),
            |invoked| invoked.text,
        );
        request.context = Some(match request.context.take() {
            Some(context) => format!("{context}\n\n{text}"),
            None => text,
        });
    }

    /// What the chat agent may use for one request, when the conversation has a tools folder.
    pub(super) fn chat_tooling<'a>(
        &'a self,
        access: &SemanticAccessContext,
        notes: &'a crate::agent::notes::AssistantNotes<'a>,
    ) -> crate::agent::chat_agent::ChatTooling<'a> {
        crate::agent::chat_agent::ChatTooling {
            providers: &self.model_files,
            notes: Some(notes as &dyn sendril_agent::NotesAccess),
            skill_scope: chat_skill_scope(access),
            skills: &self.skill_index,
            approvals: &self.file_approvals,
            grants: &self.chat_grants,
            sources: self.mcp.sources(),
            tool_search_threshold: self.mcp_tool_search_threshold(),
            permissions: self.agent_permissions(),
            processes: &self.agent_processes,
            ledger: &self.agent_ledger,
            friction: self.friction_stats(),
            learned: Some(self.learning_tooling()),
            lessons: self.lessons(),
        }
    }

    /// Streams the next reply in a saved conversation through the chat role (task 0324): fragments
    /// as they arrive, then one final event. Nothing is written to disk except the conversation.
    pub async fn stream_chat_reply(
        &self,
        access: &SemanticAccessContext,
        mut request: fm_transport_dto::ChatReplyRequestDto,
        on_event: &mut (dyn FnMut(fm_transport_dto::ChatReplyEventDto) + Send),
    ) {
        self.attach_invoked_skill(access, &mut request).await;
        if request.tools_folder.is_some() {
            self.ensure_mcp_started().await;
        }
        let notes = match request.tools_folder {
            Some(_) => Some(
                self.assistant_notes(access, Some(request.workspace_id))
                    .await,
            ),
            None => None,
        };
        let tooling = notes.as_ref().map(|notes| self.chat_tooling(access, notes));
        let records = self.session_records();
        self.chat
            .stream_with_records(
                &self.llm_profiles,
                &self.chat_conversations,
                tooling.as_ref(),
                records.as_ref(),
                request,
                on_event,
            )
            .await;
    }

    /// Stops one running chat reply. Returns whether it was still running.
    pub fn cancel_chat_reply(&self, request: fm_transport_dto::CancelChatReplyRequestDto) -> bool {
        self.file_approvals
            .decline_owner(&crate::agent::agent_host::ApprovalOwner::new(
                request.request_id.to_string(),
            ));
        self.chat.cancel(request)
    }
}
