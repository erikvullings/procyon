//! What the terminal's `@` and `/` completion and its session commands need (task 0343): the
//! files under a session's root, the skills that can be invoked, the instructions of an invoked
//! skill, and `/compact`.

use std::collections::VecDeque;

use fm_domain::{EntryKind, Location};
use fm_transport_dto::{ChatFailureDto, TerminalAssistFilesDto, TerminalAssistSkillDto};
use fm_vfs::{ListOptions, ProviderRegistry};
use tokio_util::sync::CancellationToken;

use super::{Sessions, TerminalHost};
use crate::agent::agent_host::{
    MAX_NOTE_SKILLS, SkillScope, chat_failure, invoked_skill_text, project_context,
};
use crate::agent::chat_generator::ChatGenerator;
use crate::agent::llm_profiles::LlmRole;
use sendril_llm::{LlmChatGeneration, ReplyFormat};

/// Most paths listed under a root.
const MAX_FILES: usize = 5000;
/// Deepest folder level listed under a root.
const MAX_DEPTH: usize = 8;
/// Entries read from one folder.
const PAGE: usize = 1000;
/// Folders never listed: build output, dependencies and caches.
const SKIPPED_FOLDERS: [&str; 9] = [
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    "__pycache__",
    "venv",
    "vendor",
    "coverage",
];
/// Most bytes of conversation summarised by `/compact`.
const MAX_COMPACTED_BYTES: usize = 200 * 1024;

const COMPACT_PROMPT: &str = "You summarise a terminal assistant conversation so it can continue \
     from the summary alone. Keep the person's goals, the decisions made, the facts learned \
     (paths, commands, errors and their causes), files created or changed, and what is still to \
     do. Leave out greetings and anything superseded. Write plain text under 400 words.";

/// The paths under `root` (relative, `/`-separated, folders ending with `/`), breadth first and
/// bounded. Hidden entries, links and the usual build and dependency folders are left out.
pub(crate) async fn list_files(providers: &ProviderRegistry, root: &str) -> TerminalAssistFilesDto {
    let Ok(location) = providers.parse(root) else {
        return TerminalAssistFilesDto::default();
    };
    let Ok(provider) = providers.resolve(&location) else {
        return TerminalAssistFilesDto::default();
    };
    let mut files = Vec::new();
    let mut truncated = false;
    let mut pending: VecDeque<(Location, String, usize)> =
        VecDeque::from([(location, String::new(), 0)]);
    'walk: while let Some((folder, prefix, depth)) = pending.pop_front() {
        let Ok(page) = provider
            .list(
                &folder,
                ListOptions {
                    page_size: PAGE,
                    continuation_token: None,
                },
                CancellationToken::new(),
            )
            .await
        else {
            continue;
        };
        truncated |= page.has_more;
        let mut entries = page.entries;
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        for entry in entries {
            if entry.name.starts_with('.') || entry.hidden {
                continue;
            }
            if files.len() >= MAX_FILES {
                truncated = true;
                break 'walk;
            }
            let path = format!("{prefix}{}", entry.name);
            match entry.kind {
                EntryKind::Directory => {
                    if SKIPPED_FOLDERS.contains(&entry.name.as_str()) {
                        continue;
                    }
                    files.push(format!("{path}/"));
                    if depth < MAX_DEPTH {
                        pending.push_back((entry.location, format!("{path}/"), depth + 1));
                    } else {
                        truncated = true;
                    }
                }
                EntryKind::File => files.push(path),
                _ => {}
            }
        }
    }
    TerminalAssistFilesDto { files, truncated }
}

/// The skills `/` can invoke in `working_directory`: folder skills, notes, then commands and
/// agents (task 0400).
pub(crate) async fn list_skills(
    terminal: &TerminalHost<'_>,
    working_directory: &str,
) -> Vec<TerminalAssistSkillDto> {
    let project = project_context(
        terminal.skills,
        terminal.providers,
        None,
        working_directory,
        "",
        SkillScope::HostWide,
    )
    .await;
    let mut catalogue = project.skills;
    if let Some(notes) = terminal.notes {
        catalogue.add_notes(notes.list_skills(MAX_NOTE_SKILLS).await);
    }
    let mut listed: Vec<TerminalAssistSkillDto> = catalogue
        .skills()
        .iter()
        .map(|skill| TerminalAssistSkillDto {
            name: skill.name.clone(),
            description: skill.description.clone(),
            source: skill.source.label().to_owned(),
        })
        .collect();
    listed.extend(
        crate::agent::agent_host::custom_listing(&project.custom, &catalogue)
            .into_iter()
            .map(|skill| TerminalAssistSkillDto {
                name: skill.name,
                description: skill.description,
                source: skill.source,
            }),
    );
    listed
}

/// The instructions of the skill invoked with `/name`, worded for the person's context; `None`
/// when there is no such skill.
pub(crate) async fn invoked_skill(
    terminal: &TerminalHost<'_>,
    working_directory: &str,
    invocation: crate::agent::agent_host::Invocation<'_>,
) -> Option<crate::agent::agent_host::Invoked> {
    invoked_skill_text(
        terminal.skills,
        terminal.providers,
        terminal.notes,
        Some(working_directory),
        invocation,
        SkillScope::HostWide,
    )
    .await
}

/// Replaces a session's conversation with a summary the model writes (`/compact`).
pub(crate) async fn compact(
    generator: &impl ChatGenerator,
    sessions: &Sessions,
    id: &str,
) -> Result<Option<String>, ChatFailureDto> {
    let conversation = sessions.render_within(id, MAX_COMPACTED_BYTES);
    if conversation.trim().is_empty() {
        return Ok(None);
    }
    let summary = generator
        .generate_for_role(
            LlmRole::Chat,
            LlmChatGeneration {
                followups: Vec::new(),
                tools: Vec::new(),
                system_prompt: COMPACT_PROMPT.to_owned(),
                user_prompt: conversation,
                images: Vec::new(),
                maximum_tokens: None,
                context_window: None,
                temperature: None,
                reply: ReplyFormat::Text,
                thinking: sendril_llm::ThinkingRequest::Background,
            },
            &CancellationToken::new(),
            &mut |_| {},
        )
        .await
        .map_err(chat_failure)?;
    let summary = summary.trim();
    if summary.is_empty() {
        return Err(ChatFailureDto::Empty);
    }
    sessions.replace_with_summary(id, summary);
    Ok(Some(summary.to_owned()))
}

#[cfg(test)]
mod tests;
