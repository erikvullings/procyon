//! The `FileManagerService` capabilities for terminal assist.

use super::*;

impl FileManagerService {
    /// Answers one terminal assistance request through the chat role (tasks 0333, 0336). A
    /// suggested command is returned for the person to approve; the model runs commands itself
    /// only when the person turned that on (task 0392), each through the permission policy.
    pub async fn terminal_assist(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::TerminalAssistRequestDto,
    ) -> Result<fm_transport_dto::TerminalAssistReplyDto, fm_transport_dto::ChatFailureDto> {
        self.ensure_mcp_started().await;
        let notes = self.assistant_notes(access, request.workspace_id).await;
        let records = self.session_records();
        crate::agent::terminal_assist::reply(
            &self.llm_profiles,
            &self.terminal_host(&notes, records.as_ref()),
            request,
        )
        .await
    }

    /// Like [`terminal_assist`](Self::terminal_assist), and for an `ask` reports each finished line
    /// of the answer, and each step, to `on_event` as it happens (task 0336).
    pub async fn terminal_assist_streaming(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::TerminalAssistRequestDto,
        on_event: &mut (dyn FnMut(fm_transport_dto::TerminalAssistEventDto) + Send),
    ) -> Result<fm_transport_dto::TerminalAssistReplyDto, fm_transport_dto::ChatFailureDto> {
        self.ensure_mcp_started().await;
        let notes = self.assistant_notes(access, request.workspace_id).await;
        let records = self.session_records();
        crate::agent::terminal_assist::reply_streaming(
            &self.llm_profiles,
            &self.terminal_host(&notes, records.as_ref()),
            request,
            on_event,
        )
        .await
    }

    pub(super) fn terminal_host<'a>(
        &'a self,
        notes: &'a crate::agent::notes::AssistantNotes<'_>,
        records: Option<&'a crate::agent::notes::SessionRecords>,
    ) -> crate::agent::terminal_assist::TerminalHost<'a> {
        crate::agent::terminal_assist::TerminalHost {
            providers: &self.model_files,
            sessions: &self.terminal_sessions,
            approvals: &self.file_approvals,
            sources: self.mcp.sources(),
            tool_search_threshold: self.mcp_tool_search_threshold(),
            notes: Some(notes),
            skills: &self.skill_index,
            records,
            permissions: self.agent_permissions(),
            processes: &self.agent_processes,
            ledger: &self.agent_ledger,
            friction: self.friction_stats(),
            learned: Some(self.learning_tooling()),
            lessons: self.lessons(),
        }
    }

    /// The person's permission rules and default mode for the assistants (task 0391).
    pub(super) fn agent_permissions(&self) -> fm_settings::AgentPermissionSettings {
        self.settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .agent_permissions
            .clone()
    }

    pub(super) fn mcp_tool_search_threshold(&self) -> u32 {
        self.settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .mcp_tool_search_threshold
    }

    /// The writer of session records, when the person turned them on and a notes folder is set
    /// (task 0358).
    pub(super) fn session_records(&self) -> Option<crate::agent::notes::SessionRecords> {
        let settings = self
            .settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        crate::agent::notes::SessionRecords::for_settings(&settings, &self.model_files)
    }

    /// The files under a terminal session's root, for `@` completion (task 0343).
    pub async fn terminal_assist_files(
        &self,
        root: &str,
    ) -> fm_transport_dto::TerminalAssistFilesDto {
        crate::agent::terminal_assist::files(&self.model_files, root).await
    }

    /// The skills (folder skills and notes) `/` can invoke in a terminal's folder (task 0343).
    pub async fn terminal_assist_skills(
        &self,
        access: &SemanticAccessContext,
        working_directory: &str,
    ) -> Vec<fm_transport_dto::TerminalAssistSkillDto> {
        let notes = self.assistant_notes(access, None).await;
        crate::agent::terminal_assist::skills(&self.terminal_host(&notes, None), working_directory)
            .await
    }

    /// Replaces a terminal session's conversation with a model-written summary (`/compact`,
    /// task 0343).
    pub async fn terminal_assist_compact(
        &self,
        session_id: &str,
    ) -> Result<(), fm_transport_dto::ChatFailureDto> {
        let records = self.session_records();
        crate::agent::terminal_assist::compact(
            &self.llm_profiles,
            &self.terminal_sessions,
            session_id,
            records.as_ref(),
        )
        .await
    }

    /// Forgets one terminal tab's assistant session, when the tab closes.
    /// With session records on, the session's summary is written in the background (task
    /// 0358), so this returns at once; it must run inside the async runtime.
    pub fn terminal_assist_close(&self, session_id: &str) {
        self.agent_processes.stop_owner(session_id);
        let _ = crate::agent::terminal_assist::close(
            std::sync::Arc::new(self.llm_profiles.clone()),
            &self.terminal_sessions,
            session_id,
            self.session_records(),
        );
    }

    /// The saved terminal assistant sessions, most recent first (`/resume`, task 0354).
    pub fn terminal_assist_saved_sessions(&self) -> Vec<fm_transport_dto::TerminalSavedSessionDto> {
        self.terminal_sessions
            .saved()
            .into_iter()
            .map(crate::agent::terminal_assist::saved_session_dto)
            .collect()
    }

    /// Continues a saved session in a tab's session; the saved original stays as it was.
    /// `None` when no such session is saved.
    pub fn terminal_assist_resume(
        &self,
        saved_id: &str,
        session_id: &str,
    ) -> Option<fm_transport_dto::TerminalSavedSessionDto> {
        self.terminal_sessions
            .resume(saved_id, session_id)
            .map(crate::agent::terminal_assist::saved_session_dto)
    }

    /// Deletes a saved terminal assistant session (`/resume delete`, task 0359).
    pub fn terminal_assist_delete_saved(&self, saved_id: &str) -> bool {
        self.terminal_sessions.delete_saved(saved_id)
    }

    /// The questions of a terminal tab's assistant session, oldest first (`/fork`, task 0359).
    pub fn terminal_assist_questions(&self, session_id: &str) -> Vec<String> {
        self.terminal_sessions.questions(session_id)
    }

    /// Starts the tab session `into` with the history of `session_id` before its `question`-th
    /// question (1-based), and returns that question; the original is not changed.
    pub fn terminal_assist_fork(
        &self,
        session_id: &str,
        question: u32,
        into: &str,
    ) -> Option<String> {
        let question = usize::try_from(question).ok()?;
        self.terminal_sessions.fork(session_id, question, into)
    }

    /// What a command the assistant asks to run does, described by a model call that sees only
    /// the command and the scripts it runs, not the conversation (task 0364).
    pub async fn terminal_assist_describe_command(
        &self,
        command: &str,
        working_directory: &str,
    ) -> Option<String> {
        crate::agent::terminal_assist::describe_command(
            &self.llm_profiles,
            &self.model_files,
            command,
            working_directory,
        )
        .await
    }

    /// Gives a terminal tab's running request a message the person sent meanwhile; the model sees
    /// it after the current tool calls (task 0355). `false` when it was not queued.
    pub fn terminal_assist_steer(&self, session_id: &str, text: &str) -> bool {
        crate::agent::terminal_assist::steer(&self.terminal_sessions, session_id, text)
    }

    /// Takes back a message given to a terminal tab's running request before the model read it
    /// (task 0355). `false` when it was already read.
    pub fn terminal_assist_withdraw(&self, session_id: &str, text: &str) -> bool {
        crate::agent::terminal_assist::withdraw(&self.terminal_sessions, session_id, text)
    }

    /// Stops the request a terminal tab's assistant is running (its tool loop ends).
    pub fn terminal_assist_cancel(&self, session_id: &str) {
        self.terminal_sessions.cancel(session_id);
        // A change that waits for an answer is declined, so the loop can end.
        self.file_approvals
            .decline_owner(&crate::agent::agent_host::ApprovalOwner::new(session_id));
    }

    /// Gives the person's answer to a file change a chat reply or terminal question waits for
    /// (task 0371). Returns whether something was still waiting for it.
    pub fn decide_file_approval(&self, answer: fm_transport_dto::FileApprovalAnswerDto) -> bool {
        self.file_approvals.decide(
            &answer.id,
            &crate::agent::agent_host::ApprovalOwner::new(answer.owner),
            answer.decision,
        )
    }
}
