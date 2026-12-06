//! `fm-cli agent`: one agent turn without the desktop app (task 0399), for scripts, CI and
//! cassette evals. It is a thin adapter over the chat reply of `fm-application`, which runs the
//! shared agent session; the loop, tools, permissions and token counts are not copied here.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use fm_application::{FileManagerService, ServiceConfig};
use fm_transport_dto::{
    AgentPermissionModeDto, CancelChatReplyRequestDto, ChatFailureDto, ChatReplyEventDto,
    ChatReplyRequestDto, LlmRoleDto, SaveLlmRoleRequestDto,
};
use serde::Serialize;
use uuid::Uuid;

/// What the person asked for.
#[derive(Debug, Clone)]
pub(crate) struct AgentArgs {
    /// The folder the agent works in.
    pub folder: PathBuf,
    /// The question or task.
    pub prompt: String,
    /// Name or id of the profile to use for the chat role; the role's current one when absent.
    pub profile: Option<String>,
    /// Let the agent create and edit files in the folder (otherwise the turn is read-only).
    pub allow_edits: bool,
    /// Let the agent read public web pages.
    pub allow_web: bool,
    /// Where the app keeps its settings and profiles; the app's own directory when absent.
    pub config_dir: Option<PathBuf>,
}

/// How a run ended, for printing and for the exit code.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct AgentOutcome {
    /// The turn ended with an answer.
    pub ok: bool,
    /// The answer, when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    /// What the agent did, in order; the last line gives the tokens used.
    pub steps: Vec<String>,
    /// Files the agent changed, relative to the folder.
    pub changes: Vec<String>,
    /// Why the turn did not end with an answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// The reason shown for a failed reply.
fn failure_text(reason: &ChatFailureDto) -> &'static str {
    match reason {
        ChatFailureDto::InvalidRequest => "the request was invalid",
        ChatFailureDto::NotFound => "the conversation was not found",
        ChatFailureDto::RoleNotAssigned => {
            "no model is assigned to the chat role; pick one with --profile or in the app's settings"
        }
        ChatFailureDto::ConsentRequired => {
            "the chat endpoint is a cloud host that needs consent in the app's settings"
        }
        ChatFailureDto::Unavailable => "the model endpoint failed or is unreachable",
        ChatFailureDto::Empty => "the model returned no text",
        ChatFailureDto::Cancelled => "the request was stopped",
        ChatFailureDto::ImagesNotSupported => "the chat endpoint does not take images",
        ChatFailureDto::Timeout => "the model did not answer in time",
        ChatFailureDto::ReplyCutOff => "the model stopped at its output limit",
    }
}

/// The request for one turn: read-only unless edits are allowed.
fn reply_request(
    args: &AgentArgs,
    folder: &Path,
    workspace: Uuid,
    conversation: Uuid,
    request_id: Uuid,
) -> Result<ChatReplyRequestDto> {
    let folder_url = url::Url::from_directory_path(folder)
        .map_err(|()| anyhow::anyhow!("{} is not an absolute folder path", folder.display()))?;
    Ok(ChatReplyRequestDto {
        request_id,
        workspace_id: workspace,
        conversation_id: conversation,
        content: args.prompt.clone(),
        context: None,
        images: Vec::new(),
        retry: false,
        tools_folder: Some(folder_url.to_string()),
        skill: None,
        allow_web: args.allow_web,
        allow_file_writes: args.allow_edits,
        auto_approve: false,
        permission_mode: Some(if args.allow_edits {
            AgentPermissionModeDto::AcceptEdits
        } else {
            AgentPermissionModeDto::Plan
        }),
        thinking: None,
    })
}

/// Chooses the profile for the chat role, as the settings screen does.
fn assign_profile(service: &FileManagerService, wanted: &str) -> Result<()> {
    let profiles = service.list_llm_profiles()?;
    let profile = profiles
        .iter()
        .find(|profile| {
            profile.id.to_string() == wanted || profile.name.eq_ignore_ascii_case(wanted)
        })
        .with_context(|| {
            let names: Vec<&str> = profiles
                .iter()
                .map(|profile| profile.name.as_str())
                .collect();
            format!("no profile named {wanted:?} (have: {})", names.join(", "))
        })?;
    service.set_llm_role(
        LlmRoleDto::Chat,
        SaveLlmRoleRequestDto {
            profile_id: profile.id,
            model: profile.model.clone(),
            allow_cloud: false,
            thinking: None,
        },
    )?;
    Ok(())
}

/// Runs one turn on `service`. `on_step` sees each step as it happens.
pub(crate) async fn run_with(
    service: &FileManagerService,
    args: &AgentArgs,
    on_step: &mut (dyn FnMut(&str) + Send),
) -> Result<AgentOutcome> {
    let folder = args
        .folder
        .canonicalize()
        .with_context(|| format!("cannot open the folder {}", args.folder.display()))?;
    if !folder.is_dir() {
        bail!("{} is not a folder", folder.display());
    }
    if args.prompt.trim().is_empty() {
        bail!("the prompt is empty");
    }
    if let Some(profile) = &args.profile {
        assign_profile(service, profile)?;
    }
    // A scratch workspace: nothing the person keeps refers to it, and it is deleted afterwards.
    let workspace = Uuid::new_v4();
    let conversation = service.create_chat_conversation(workspace)?.id;
    let request_id = Uuid::new_v4();
    let request = reply_request(args, &folder, workspace, conversation, request_id)?;
    let mut outcome = AgentOutcome::default();
    let mut waiting: Option<String> = None;
    service
        .stream_chat_reply(
            &fm_application::semantic_library::SemanticAccessContext::Host,
            request,
            &mut |event| match event {
                ChatReplyEventDto::Step { text } => {
                    on_step(&text);
                    outcome.steps.push(text);
                }
                ChatReplyEventDto::FileChanged { path, .. } => outcome.changes.push(path),
                ChatReplyEventDto::Approval { approval } => {
                    // Nobody is here to answer: stop the turn and say what it wanted.
                    waiting = Some(approval.path);
                    service.cancel_chat_reply(CancelChatReplyRequestDto { request_id });
                }
                ChatReplyEventDto::Done { text } => {
                    outcome.ok = true;
                    outcome.answer = Some(text);
                }
                ChatReplyEventDto::Failed { reason } => {
                    outcome.error = Some(failure_text(&reason).to_owned());
                }
                ChatReplyEventDto::Delta { .. }
                | ChatReplyEventDto::Progress { .. }
                | ChatReplyEventDto::NoteProposal { .. } => {}
            },
        )
        .await;
    if let Some(path) = waiting {
        outcome.ok = false;
        outcome.answer = None;
        outcome.error = Some(format!(
            "the agent needs approval for {path}; run again with --allow-edits, or approve in the app"
        ));
    }
    if let Err(error) = service.delete_chat_conversation(workspace, conversation) {
        eprintln!("warning: the scratch conversation was not removed: {error}");
    }
    Ok(outcome)
}

/// Runs one turn against the app's own settings (or `--config-dir`).
pub(crate) async fn run(
    args: &AgentArgs,
    on_step: &mut (dyn FnMut(&str) + Send),
) -> Result<AgentOutcome> {
    let config_dir = args.config_dir.clone().unwrap_or_else(|| {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from(".procyon-config"))
            .join("procyon")
    });
    let workspace_dir = args.config_dir.as_ref().map_or_else(
        fm_application::workspace::JsonFileWorkspaceRepository::default_directory,
        |dir| dir.join("workspaces"),
    );
    let service = FileManagerService::from_config(
        ServiceConfig::new(
            fm_transport_dto::RuntimeKindDto::Mock,
            workspace_dir,
            config_dir,
        )
        .events(fm_events::EventBus::default()),
    );
    run_with(&service, args, on_step).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(folder: &Path) -> AgentArgs {
        AgentArgs {
            folder: folder.to_owned(),
            prompt: "what is here?".to_owned(),
            profile: None,
            allow_edits: false,
            allow_web: false,
            config_dir: None,
        }
    }

    #[test]
    fn a_turn_is_read_only_unless_edits_are_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let ids = (Uuid::nil(), Uuid::nil(), Uuid::nil());
        let read_only = reply_request(&args(dir.path()), dir.path(), ids.0, ids.1, ids.2).unwrap();
        assert_eq!(
            read_only.permission_mode,
            Some(AgentPermissionModeDto::Plan)
        );
        assert!(!read_only.allow_file_writes);
        assert!(read_only.tools_folder.unwrap().starts_with("file://"));
        let editing = AgentArgs {
            allow_edits: true,
            ..args(dir.path())
        };
        let request = reply_request(&editing, dir.path(), ids.0, ids.1, ids.2).unwrap();
        assert_eq!(
            request.permission_mode,
            Some(AgentPermissionModeDto::AcceptEdits)
        );
        assert!(request.allow_file_writes);
        assert!(!request.auto_approve, "approvals are never skipped");
    }

    #[tokio::test]
    async fn without_a_model_the_run_fails_and_says_why() {
        let data = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let service = FileManagerService::from_config(ServiceConfig::new(
            fm_transport_dto::RuntimeKindDto::Mock,
            data.path().join("workspaces"),
            data.path().join("settings"),
        ));
        let outcome = run_with(&service, &args(folder.path()), &mut |_| {})
            .await
            .unwrap();
        assert!(!outcome.ok);
        assert_eq!(outcome.answer, None);
        assert!(outcome.error.unwrap().contains("chat role"));
    }

    #[tokio::test]
    async fn a_bad_folder_prompt_or_profile_is_refused_before_any_model_call() {
        let data = tempfile::tempdir().unwrap();
        let service = FileManagerService::from_config(ServiceConfig::new(
            fm_transport_dto::RuntimeKindDto::Mock,
            data.path().join("workspaces"),
            data.path().join("settings"),
        ));
        let missing = args(&data.path().join("nope"));
        assert!(run_with(&service, &missing, &mut |_| {}).await.is_err());
        let empty = AgentArgs {
            prompt: "  ".into(),
            ..args(data.path())
        };
        assert!(run_with(&service, &empty, &mut |_| {}).await.is_err());
        let unknown = AgentArgs {
            profile: Some("nobody".into()),
            ..args(data.path())
        };
        let error = run_with(&service, &unknown, &mut |_| {}).await.unwrap_err();
        assert!(error.to_string().contains("no profile named"));
    }

    #[test]
    fn the_json_outcome_omits_what_is_absent() {
        let outcome = AgentOutcome {
            ok: true,
            answer: Some("Hi".into()),
            steps: vec!["Read a.txt".into()],
            ..AgentOutcome::default()
        };
        assert_eq!(
            serde_json::to_string(&outcome).unwrap(),
            r#"{"ok":true,"answer":"Hi","steps":["Read a.txt"],"changes":[]}"#
        );
    }
}
