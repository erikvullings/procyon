//! Thin REST adapter for chat conversations and replies (task 0324).

use std::convert::Infallible;

use axum::{
    Json,
    body::{Body, Bytes},
    extract::{Extension, Path, Query, State},
    http::{StatusCode, header},
    response::Response,
};
use fm_transport_dto::{
    AgentCheckpointDto, AgentFrictionReportDto, AgentLessonDto, AgentLessonsDto,
    AgentRewindReportDto, CancelChatReplyRequestDto, ChatConversationDto,
    ChatConversationSummaryDto, ChatReplyEventDto, ChatReplyRequestDto, ChatSkillDto,
    FileApprovalAnswerDto, ForkChatConversationRequestDto, RememberAgentLessonRequestDto,
    RenameChatConversationRequestDto, RewindAgentFilesRequestDto, RewindChatConversationRequestDto,
    SetAgentLessonStatusRequestDto, TerminalAssistFilesDto,
};
use tokio::sync::mpsc;
use tower_http::request_id::RequestId;
use uuid::Uuid;

use crate::error::{ApiError, extract_request_id};
use crate::state::AppState;

/// Lists a workspace's saved chat conversations, most recently changed first.
#[utoipa::path(
    get,
    path = "/api/v1/workspaces/{workspaceId}/chat/conversations",
    operation_id = "listChatConversations",
    params(("workspaceId" = Uuid, Path, description = "The workspace that owns the conversations")),
    responses((status = 200, description = "Conversation summaries", body = Vec<ChatConversationSummaryDto>))
)]
pub(crate) async fn list_chat_conversations(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(workspace_id): Path<Uuid>,
) -> Result<Json<Vec<ChatConversationSummaryDto>>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .list_chat_conversations(workspace_id)
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Starts an empty chat conversation in a workspace.
#[utoipa::path(
    post,
    path = "/api/v1/workspaces/{workspaceId}/chat/conversations",
    operation_id = "createChatConversation",
    params(("workspaceId" = Uuid, Path, description = "The workspace that owns the conversation")),
    responses((status = 200, description = "The new conversation", body = ChatConversationDto))
)]
pub(crate) async fn create_chat_conversation(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(workspace_id): Path<Uuid>,
) -> Result<Json<ChatConversationDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .create_chat_conversation(workspace_id)
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Loads one chat conversation with its messages.
#[utoipa::path(
    get,
    path = "/api/v1/workspaces/{workspaceId}/chat/conversations/{conversationId}",
    operation_id = "getChatConversation",
    params(
        ("workspaceId" = Uuid, Path, description = "The workspace that owns the conversation"),
        ("conversationId" = Uuid, Path, description = "The conversation to load"),
    ),
    responses(
        (status = 200, description = "The conversation", body = ChatConversationDto),
        (status = 404, description = "No such conversation", body = fm_transport_dto::ApplicationErrorDto),
    )
)]
pub(crate) async fn get_chat_conversation(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path((workspace_id, conversation_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<ChatConversationDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .get_chat_conversation(workspace_id, conversation_id)
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Renames a chat conversation.
#[utoipa::path(
    patch,
    path = "/api/v1/workspaces/{workspaceId}/chat/conversations/{conversationId}",
    operation_id = "renameChatConversation",
    params(
        ("workspaceId" = Uuid, Path, description = "The workspace that owns the conversation"),
        ("conversationId" = Uuid, Path, description = "The conversation to rename"),
    ),
    request_body = RenameChatConversationRequestDto,
    responses(
        (status = 200, description = "The renamed conversation", body = ChatConversationDto),
        (status = 404, description = "No such conversation", body = fm_transport_dto::ApplicationErrorDto),
    )
)]
pub(crate) async fn rename_chat_conversation(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path((workspace_id, conversation_id)): Path<(Uuid, Uuid)>,
    Json(request): Json<RenameChatConversationRequestDto>,
) -> Result<Json<ChatConversationDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .rename_chat_conversation(workspace_id, conversation_id, request)
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Starts a new chat conversation with the first messages of another ("fork from here").
#[utoipa::path(
    post,
    path = "/api/v1/workspaces/{workspaceId}/chat/conversations/{conversationId}/fork",
    operation_id = "forkChatConversation",
    params(
        ("workspaceId" = Uuid, Path, description = "The workspace that owns the conversation"),
        ("conversationId" = Uuid, Path, description = "The conversation to fork"),
    ),
    request_body = ForkChatConversationRequestDto,
    responses(
        (status = 200, description = "The new conversation", body = ChatConversationDto),
        (status = 400, description = "The fork point is past the end", body = fm_transport_dto::ApplicationErrorDto),
        (status = 404, description = "No such conversation", body = fm_transport_dto::ApplicationErrorDto),
    )
)]
pub(crate) async fn fork_chat_conversation(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path((workspace_id, conversation_id)): Path<(Uuid, Uuid)>,
    Json(request): Json<ForkChatConversationRequestDto>,
) -> Result<Json<ChatConversationDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .fork_chat_conversation(workspace_id, conversation_id, request)
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// The paths under a chat's folder, for `@` completion (task 0377).
#[utoipa::path(
    get,
    path = "/api/v1/chat/files",
    operation_id = "listChatFiles",
    params(("folder" = String, Query, description = "The folder the chat follows (a location URL)")),
    responses((status = 200, description = "The paths under the folder", body = TerminalAssistFilesDto))
)]
pub(crate) async fn list_chat_files(
    State(state): State<AppState>,
    Query(query): Query<ChatFolderQuery>,
) -> Json<TerminalAssistFilesDto> {
    if !tools_folder_allowed(Some(query.folder.as_str()), &state.accessible_roots) {
        return Json(TerminalAssistFilesDto::default());
    }
    Json(state.service.chat_files(&query.folder).await)
}

/// The skills a chat in a folder can invoke with `/name`; a folder outside the accessible roots has none.
#[utoipa::path(
    get,
    path = "/api/v1/chat/skills",
    operation_id = "listChatSkills",
    params(("folder" = Option<String>, Query, description = "The folder the chat follows (a location URL), if any")),
    responses((status = 200, description = "The skills", body = Vec<ChatSkillDto>))
)]
pub(crate) async fn list_chat_skills(
    State(state): State<AppState>,
    Query(query): Query<ChatSkillsQuery>,
) -> Json<Vec<ChatSkillDto>> {
    if !tools_folder_allowed(query.folder.as_deref(), &state.accessible_roots) {
        return Json(Vec::new());
    }
    let access = state.semantic_access.clone();
    Json(
        state
            .service
            .chat_skills(&access, query.folder.as_deref())
            .await,
    )
}

#[derive(Debug, serde::Deserialize)]
pub(crate) struct ChatSkillsQuery {
    folder: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
pub(crate) struct ChatFolderQuery {
    folder: String,
}

/// Drops the messages of a chat conversation from a point on, in place ("rewind").
#[utoipa::path(
    post,
    path = "/api/v1/workspaces/{workspaceId}/chat/conversations/{conversationId}/rewind",
    operation_id = "rewindChatConversation",
    params(
        ("workspaceId" = Uuid, Path, description = "The workspace that owns the conversation"),
        ("conversationId" = Uuid, Path, description = "The conversation to rewind"),
    ),
    request_body = RewindChatConversationRequestDto,
    responses(
        (status = 200, description = "The conversation, cut short", body = ChatConversationDto),
        (status = 400, description = "The rewind point is past the end", body = fm_transport_dto::ApplicationErrorDto),
        (status = 404, description = "No such conversation", body = fm_transport_dto::ApplicationErrorDto),
    )
)]
pub(crate) async fn rewind_chat_conversation(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path((workspace_id, conversation_id)): Path<(Uuid, Uuid)>,
    Json(request): Json<RewindChatConversationRequestDto>,
) -> Result<Json<ChatConversationDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .rewind_chat_conversation(workspace_id, conversation_id, request)
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[derive(Debug, serde::Deserialize)]
pub(crate) struct AgentCheckpointsQuery {
    key: String,
}

/// Lists the turns of a chat conversation or terminal session that changed files (task 0397).
#[utoipa::path(
    get,
    path = "/api/v1/agent/checkpoints",
    operation_id = "listAgentCheckpoints",
    params(("key" = String, Query, description = "The conversation id or terminal session id")),
    responses((status = 200, description = "Turns that changed files, oldest first", body = Vec<AgentCheckpointDto>))
)]
pub(crate) async fn list_agent_checkpoints(
    State(state): State<AppState>,
    Query(query): Query<AgentCheckpointsQuery>,
) -> Json<Vec<AgentCheckpointDto>> {
    Json(state.service.list_agent_checkpoints(&query.key))
}

/// Ranks the agent's tools by how often their calls fail, are repaired or repeat (task 0408):
/// counts over the last 30 days, names and error categories only.
#[utoipa::path(
    get,
    path = "/api/v1/agent/friction",
    operation_id = "getAgentFriction",
    responses((status = 200, description = "Tool friction, worst first", body = AgentFrictionReportDto))
)]
pub(crate) async fn get_agent_friction(
    State(state): State<AppState>,
) -> Json<AgentFrictionReportDto> {
    Json(state.service.agent_friction_report())
}

/// Lists the lessons the assistants learned, kept as notes in `lessons/` of the notes folder
/// (task 0410).
#[utoipa::path(
    get,
    path = "/api/v1/agent/lessons",
    operation_id = "listAgentLessons",
    responses(
        (status = 200, description = "The lessons with their status and statistics", body = AgentLessonsDto),
        (status = 404, description = "The notes folder is not available", body = fm_transport_dto::ApplicationErrorDto),
    )
)]
pub(crate) async fn list_agent_lessons(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
) -> Result<Json<AgentLessonsDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .agent_lessons()
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// "Remember this": an active lesson in the person's own words (task 0410).
#[utoipa::path(
    post,
    path = "/api/v1/agent/lessons",
    operation_id = "rememberAgentLesson",
    request_body = RememberAgentLessonRequestDto,
    responses(
        (status = 200, description = "The lesson, merged into a near-duplicate when there was one", body = AgentLessonDto),
        (status = 400, description = "Learning lessons is off or there are no words", body = fm_transport_dto::ApplicationErrorDto),
    )
)]
pub(crate) async fn remember_agent_lesson(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<RememberAgentLessonRequestDto>,
) -> Result<Json<AgentLessonDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .remember_agent_lesson(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Activates or retires one lesson (task 0410).
#[utoipa::path(
    put,
    path = "/api/v1/agent/lessons/{id}/status",
    operation_id = "setAgentLessonStatus",
    params(("id" = String, Path, description = "The lesson's id")),
    request_body = SetAgentLessonStatusRequestDto,
    responses(
        (status = 200, description = "The lesson after the change", body = AgentLessonDto),
        (status = 404, description = "No such lesson", body = fm_transport_dto::ApplicationErrorDto),
    )
)]
pub(crate) async fn set_agent_lesson_status(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
    Json(request): Json<SetAgentLessonStatusRequestDto>,
) -> Result<Json<AgentLessonDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .set_agent_lesson_status(&id, request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Deletes one lesson's note (task 0410).
#[utoipa::path(
    delete,
    path = "/api/v1/agent/lessons/{id}",
    operation_id = "deleteAgentLesson",
    params(("id" = String, Path, description = "The lesson's id")),
    responses(
        (status = 204, description = "The lesson was deleted"),
        (status = 404, description = "No such lesson", body = fm_transport_dto::ApplicationErrorDto),
    )
)]
pub(crate) async fn delete_agent_lesson(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .delete_agent_lesson(&id)
        .await
        .map_err(|error| ApiError::new(error, request_id))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Puts back the files an agent changed, from a turn on; a file edited since is reported and
/// nothing is written unless forced (task 0397).
#[utoipa::path(
    post,
    path = "/api/v1/agent/rewind-files",
    operation_id = "rewindAgentFiles",
    request_body = RewindAgentFilesRequestDto,
    responses(
        (status = 200, description = "What the rewind did", body = AgentRewindReportDto),
        (status = 503, description = "The folder cannot be reached", body = fm_transport_dto::ApplicationErrorDto),
    )
)]
pub(crate) async fn rewind_agent_files(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<RewindAgentFilesRequestDto>,
) -> Result<Json<AgentRewindReportDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .rewind_agent_files(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Deletes a chat conversation and everything saved in it.
#[utoipa::path(
    delete,
    path = "/api/v1/workspaces/{workspaceId}/chat/conversations/{conversationId}",
    operation_id = "deleteChatConversation",
    params(
        ("workspaceId" = Uuid, Path, description = "The workspace that owns the conversation"),
        ("conversationId" = Uuid, Path, description = "The conversation to delete"),
    ),
    responses(
        (status = 204, description = "The conversation was deleted"),
        (status = 404, description = "No such conversation", body = fm_transport_dto::ApplicationErrorDto),
    )
)]
pub(crate) async fn delete_chat_conversation(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path((workspace_id, conversation_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .delete_chat_conversation(workspace_id, conversation_id)
        .map_err(|error| ApiError::new(error, request_id))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Streams the next reply of a chat conversation as newline-delimited JSON events: fragments as
/// they arrive, then exactly one `done` or `failed` event. Every outcome, including a refused
/// request, arrives as an event on this 200 response.
#[utoipa::path(
    post,
    path = "/api/v1/chat/reply/stream",
    operation_id = "streamChatReply",
    request_body = ChatReplyRequestDto,
    responses(
        (
            status = 200,
            description = "Newline-delimited JSON chat events.",
            content_type = "application/x-ndjson",
            body = ChatReplyEventDto
        )
    )
)]
pub(crate) async fn stream_chat_reply(
    State(state): State<AppState>,
    Json(request): Json<ChatReplyRequestDto>,
) -> Response {
    let (sender, receiver) = mpsc::unbounded_channel::<ChatReplyEventDto>();
    let service = state.service.clone();
    let request_id = request.request_id;
    let access = state.semantic_access.clone();
    let allowed = tools_folder_allowed(request.tools_folder.as_deref(), &state.accessible_roots);
    tokio::spawn(async move {
        if !allowed {
            let _ = sender.send(ChatReplyEventDto::Failed {
                reason: fm_transport_dto::ChatFailureDto::InvalidRequest,
            });
            return;
        }
        let canceller = service.clone();
        service
            .stream_chat_reply(&access, request, &mut |event| {
                // The client went away: stop the reply instead of paying for an unread one.
                if sender.send(event).is_err() {
                    canceller.cancel_chat_reply(CancelChatReplyRequestDto { request_id });
                }
            })
            .await;
    });
    let lines = futures::stream::unfold(receiver, |mut receiver| async move {
        let event = receiver.recv().await?;
        let mut line = serde_json::to_vec(&event).unwrap_or_default();
        line.push(b'\n');
        Some((Ok::<_, Infallible>(Bytes::from(line)), receiver))
    });
    Response::builder()
        .header(header::CONTENT_TYPE, "application/x-ndjson")
        .body(Body::from_stream(lines))
        .unwrap_or_default()
}

/// Whether the folder the tools may look into is inside the accessible roots. A request without
/// tools always passes. An archive is checked by the file it reads; other folders that are not
/// local are only checked by the provider that serves them, like every other file route. The
/// folder is parsed as the service parses it, so `..` cannot mean one thing here and another there.
fn tools_folder_allowed(folder: Option<&str>, roots: &[std::path::PathBuf]) -> bool {
    folder.is_none_or(|folder| {
        fm_domain::Location::parse(folder).is_ok_and(|location| {
            crate::accessible_roots::validate_location(&location.into(), roots).is_ok()
        })
    })
}

/// Stops one running chat reply. The person's message stays saved; no reply is saved.
#[utoipa::path(
    post,
    path = "/api/v1/chat/reply/cancel",
    operation_id = "cancelChatReply",
    request_body = CancelChatReplyRequestDto,
    responses((status = 204))
)]
pub(crate) async fn cancel_chat_reply(
    State(state): State<AppState>,
    Json(request): Json<CancelChatReplyRequestDto>,
) -> StatusCode {
    state.service.cancel_chat_reply(request);
    StatusCode::NO_CONTENT
}

/// Gives the person's answer to a file change a chat reply waits for (task 0371). The reply goes
/// on once it arrives; `404` when nothing waits for it any more (the reply ended or was stopped).
#[utoipa::path(
    post,
    path = "/api/v1/chat/file-approvals",
    operation_id = "decideFileApproval",
    request_body = FileApprovalAnswerDto,
    responses((status = 204), (status = 404, description = "Nothing waits for this approval"))
)]
pub(crate) async fn decide_file_approval(
    State(state): State<AppState>,
    Json(answer): Json<FileApprovalAnswerDto>,
) -> StatusCode {
    if state.service.decide_file_approval(answer) {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::NOT_FOUND
    }
}
