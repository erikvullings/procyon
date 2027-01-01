//! Custom commands and agents from Markdown files (task 0400): `commands/<name>.md` and
//! `agents/<name>.md` in the same `.claude` and `.agents` folders the skills come from, in the
//! project and in the person's home. Each file has front matter and a body:
//!
//! - a **command** is a prompt template: the body, with `$ARGUMENTS` (or `$1`..`$9`) replaced by
//!   what the person typed after `/name`;
//! - an **agent** is a persona: the body is its system prompt and `tools` (a comma-separated,
//!   `[a, b]` or block list) limits the tools it may call; `requires` names those it cannot do
//!   without (task 0573).
//!
//! They are read through the same [`StoreHandle`] as skills, so a project on another machine
//! works too. Everything is read-only and bounded.

use crate::frontmatter::split_front_matter;
use crate::paths::{is_credential_folder, is_secret_name};
use crate::redact::redact_secrets;
use crate::skills::{SkillRoots, SkillSource, first_paragraph, is_valid_name};
use crate::store::{StoreEntryKind, StoreHandle, file_name, join_path};
use crate::text::truncate_to_bytes;

/// Most files looked at in one folder.
const MAX_FILES_PER_FOLDER: usize = 200;
/// Most bytes read of one file.
pub const MAX_CUSTOM_BYTES: usize = 32 * 1024;

/// What a file defines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CustomKind {
    /// A reusable prompt, run as `/name arguments`.
    Command,
    /// A named agent: a system prompt and the tools it may use.
    Agent,
}

impl CustomKind {
    fn folder(self) -> &'static str {
        match self {
            Self::Command => "commands",
            Self::Agent => "agents",
        }
    }

    /// The word shown in a completion list.
    pub fn label(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Agent => "agent",
        }
    }
}

/// One command or agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomEntry {
    /// The name typed after `/`.
    pub name: String,
    /// Command or agent.
    pub kind: CustomKind,
    /// When to use it.
    pub description: String,
    /// A hint for the arguments, such as `[issue number]`.
    pub argument_hint: Option<String>,
    /// For an agent, the tools it may call: `None` sets no limit, an empty list allows none.
    pub tools: Option<Vec<String>>,
    /// For an agent, the tools it cannot do its work without (`requires`, task 0573): a host that
    /// checks them does not start it where one is missing. Empty when it names none.
    pub requires: Vec<String>,
    /// The body: the template of a command, the system prompt of an agent.
    pub body: String,
    /// Project or user.
    pub source: SkillSource,
}

impl CustomEntry {
    /// The text a command sends: the body with the arguments put in. Without a placeholder the
    /// arguments follow the body.
    #[must_use]
    pub fn expand(&self, arguments: &str) -> String {
        let arguments = arguments.trim();
        let words: Vec<&str> = arguments.split_whitespace().collect();
        let mut used = self.body.contains("$ARGUMENTS");
        let mut text = self.body.replace("$ARGUMENTS", arguments);
        // `$9` before `$1`, so a later digit is never read as part of an earlier one.
        for position in (1..=9).rev() {
            let placeholder = format!("${position}");
            if text.contains(&placeholder) {
                used = true;
                text = text.replace(&placeholder, words.get(position - 1).copied().unwrap_or(""));
            }
        }
        if !used && !arguments.is_empty() {
            text.push_str("\n\nArguments: ");
            text.push_str(arguments);
        }
        text
    }
}

/// Most bytes of a skill or command that go into the request it was invoked for.
pub const MAX_INVOKED_BYTES: usize = 16 * 1024;

/// What the request says when the person ran the command `entry` as `/name arguments`.
#[must_use]
pub fn command_prompt(entry: &CustomEntry, arguments: &str) -> String {
    format!(
        "The person ran the command `/{}`; carry it out:\n{}",
        entry.name,
        bounded(&entry.expand(arguments))
    )
}

/// What the request says when the person invoked the skill `name`, whose text is `text`.
#[must_use]
pub fn skill_prompt(name: &str, text: &str) -> String {
    format!(
        "The person invoked the skill `{name}` for this question; follow its instructions:\n{}",
        bounded(text)
    )
}

/// What the request says when the person ran the agent `entry`: its body is who to act as.
#[must_use]
pub fn agent_prompt(entry: &CustomEntry) -> String {
    let limit = match &entry.tools {
        None => String::new(),
        Some(listed) if listed.is_empty() => " You may call no tools.".to_owned(),
        Some(listed) => {
            let tools: Vec<&str> = listed.iter().map(|tool| canonical_tool(tool)).collect();
            format!(" You may call only: {}.", tools.join(", "))
        }
    };
    format!(
        "The person invoked the agent `{}` for this question; act as that agent.{limit}\n{}",
        entry.name,
        bounded(&entry.body)
    )
}

/// The harness's name for a tool an agent file lists: files written for Claude Code say `Read`
/// or `Bash`. Other names are returned as they are. A scoped form such as `Bash(git:*)` is not
/// translated: allowing every command for it would widen what the file asks for.
#[must_use]
pub fn canonical_tool(name: &str) -> &str {
    const ALIASES: [(&str, &str); 10] = [
        ("read", "read_file"),
        ("write", "write_file"),
        ("edit", "edit_file"),
        ("multiedit", "multi_edit"),
        ("bash", "exec"),
        ("ls", "list_dir"),
        ("webfetch", "web_fetch"),
        ("websearch", "web_search"),
        ("todowrite", "todo"),
        ("skill", "read_skill"),
    ];
    let name = name.trim();
    ALIASES
        .iter()
        .find(|(alias, _)| alias.eq_ignore_ascii_case(name))
        .map_or(name, |(_, tool)| tool)
}

fn bounded(text: &str) -> String {
    redact_secrets(truncate_to_bytes(text, MAX_INVOKED_BYTES))
}

/// The sibling of a skills folder (`…/.claude/skills` → `…/.claude/commands`); `None` for a folder
/// that is not named `skills`.
fn sibling(skills_root: &str, folder: &str) -> Option<String> {
    let trimmed = skills_root.trim_end_matches(['/', '\\']);
    let parent = trimmed.strip_suffix("skills")?;
    Some(join_path(parent, folder))
}

async fn read_entry(
    store: &StoreHandle,
    path: &str,
    kind: CustomKind,
    source: SkillSource,
) -> Option<CustomEntry> {
    let stem = file_name(path).strip_suffix(".md")?;
    if !may_be_read(store, path, source).await {
        return None;
    }
    let bytes = store.read(path, 0, MAX_CUSTOM_BYTES + 1).await?;
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_CUSTOM_BYTES)]).into_owned();
    parse_entry(stem, kind, source, &text)
}

/// The entry a file's text describes, `stem` naming it unless the front matter does.
fn parse_entry(
    stem: &str,
    kind: CustomKind,
    source: SkillSource,
    text: &str,
) -> Option<CustomEntry> {
    let (front, body) = split_front_matter(text);
    let name = front
        .as_ref()
        .and_then(|front| front.get("name"))
        .map(str::trim)
        .filter(|name| is_valid_name(name))
        .unwrap_or(stem)
        .to_owned();
    if !is_valid_name(&name) || body.trim().is_empty() {
        return None;
    }
    let get = |key: &str| front.as_ref().and_then(|front| front.get(key));
    Some(CustomEntry {
        name,
        kind,
        description: get("description")
            .map(str::to_owned)
            .or_else(|| first_paragraph(body))
            .unwrap_or_default(),
        argument_hint: get("argument-hint").map(str::to_owned),
        tools: front
            .as_ref()
            .and_then(|front| front.list("tools").or_else(|| front.list("allowed-tools"))),
        requires: front
            .as_ref()
            .and_then(|front| front.list("requires"))
            .unwrap_or_default(),
        body: body.trim().to_owned(),
        source,
    })
}

/// Whether the file a link may lead to is one to read: never a secret or a credential, and for a
/// project's entry (which anyone who wrote the project chose) only inside the project.
async fn may_be_read(store: &StoreHandle, path: &str, source: SkillSource) -> bool {
    let Some(real) = store.real_path(path).await else {
        return false;
    };
    let mut parts = real.split(['/', '\\']).rev();
    if parts.next().is_none_or(is_secret_name) || parts.any(is_credential_folder) {
        return false;
    }
    if source != SkillSource::Project {
        return true;
    }
    // `<project>/.claude/commands/<name>.md`: three levels up.
    let project = path.rsplitn(4, ['/', '\\']).nth(3).unwrap_or_default();
    if project.is_empty() {
        return true;
    }
    let Some(project) = store.real_path(project).await else {
        return false;
    };
    real.strip_prefix(project.trim_end_matches(['/', '\\']))
        .is_some_and(|rest| rest.starts_with(['/', '\\']))
}

/// Every command and agent of `roots`' neighbours, project first (a name already taken keeps its
/// earlier entry, ignoring case). Entries of different kinds may share a name only if their
/// kinds differ in the caller's lookup.
pub async fn discover_custom(store: &StoreHandle, roots: &SkillRoots) -> Vec<CustomEntry> {
    let mut found: Vec<CustomEntry> = Vec::new();
    let mut scanned = Vec::new();
    for (root, source) in roots
        .project
        .iter()
        .map(|root| (root, SkillSource::Project))
        .chain(roots.user.iter().map(|root| (root, SkillSource::User)))
    {
        for kind in [CustomKind::Command, CustomKind::Agent] {
            let Some(folder) = sibling(root, kind.folder()) else {
                continue;
            };
            let real = store
                .real_path(&folder)
                .await
                .unwrap_or_else(|| folder.clone());
            if scanned.contains(&real) {
                continue;
            }
            scanned.push(real);
            let Some(entries) = store.list(&folder).await else {
                continue;
            };
            let mut names: Vec<String> = entries
                .into_iter()
                .filter(|entry| {
                    entry.kind == StoreEntryKind::File
                        && entry.name.ends_with(".md")
                        && !entry.name.starts_with('.')
                })
                .map(|entry| entry.name)
                .collect();
            names.sort();
            for name in names.into_iter().take(MAX_FILES_PER_FOLDER) {
                let path = join_path(&folder, &name);
                if let Some(entry) = read_entry(store, &path, kind, source).await
                    && !found.iter().any(|known| {
                        known.kind == entry.kind && known.name.eq_ignore_ascii_case(&entry.name)
                    })
                {
                    found.push(entry);
                }
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &std::path::Path, relative: &str, text: &str) {
        let path = dir.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn roots(project: &std::path::Path, user: &std::path::Path) -> SkillRoots {
        SkillRoots {
            project: vec![
                project
                    .join(".claude/skills")
                    .to_string_lossy()
                    .into_owned(),
            ],
            user: vec![user.join(".claude/skills").to_string_lossy().into_owned()],
        }
    }

    #[test]
    fn an_agent_names_the_tools_it_requires() {
        let agent = |front: &str| {
            parse_entry(
                "deployer",
                CustomKind::Agent,
                SkillSource::Project,
                &format!("---\n{front}\n---\nYou deploy."),
            )
            .unwrap()
        };
        assert_eq!(
            agent("requires: Bash, web_fetch").requires,
            ["Bash", "web_fetch"]
        );
        assert!(agent("tools: Bash").requires.is_empty());
    }

    #[tokio::test]
    async fn commands_and_agents_are_read_from_the_project_and_the_person_with_the_project_first() {
        let project = tempfile::tempdir().unwrap();
        let user = tempfile::tempdir().unwrap();
        write(
            project.path(),
            ".claude/commands/fix.md",
            "---\ndescription: Fix an issue\nargument-hint: [issue]\n---\nFix issue $1 carefully.\n",
        );
        write(
            user.path(),
            ".claude/commands/fix.md",
            "Older fix $ARGUMENTS",
        );
        write(
            user.path(),
            ".claude/commands/notes.md",
            "Summarise: $ARGUMENTS",
        );
        write(
            project.path(),
            ".claude/agents/reviewer.md",
            "---\nname: reviewer\ndescription: Reviews code\ntools: read_file, grep\n---\nYou review code.\n",
        );
        write(
            project.path(),
            ".claude/commands/empty.md",
            "---\nname: empty\n---\n",
        );
        write(project.path(), ".claude/commands/.hidden.md", "x");
        write(project.path(), ".claude/commands/readme.txt", "x");

        let found =
            discover_custom(&StoreHandle::local(), &roots(project.path(), user.path())).await;
        let named = |name: &str, kind| found.iter().find(|e| e.name == name && e.kind == kind);
        let fix = named("fix", CustomKind::Command).unwrap();
        assert_eq!(fix.source, SkillSource::Project, "the project's wins");
        assert_eq!(fix.description, "Fix an issue");
        assert_eq!(fix.argument_hint.as_deref(), Some("[issue]"));
        assert!(named("notes", CustomKind::Command).is_some());
        let reviewer = named("reviewer", CustomKind::Agent).unwrap();
        assert_eq!(
            reviewer.tools,
            Some(vec!["read_file".to_owned(), "grep".to_owned()])
        );
        assert_eq!(reviewer.body, "You review code.");
        assert_eq!(found.len(), 3, "{found:?}");
    }

    #[test]
    fn a_command_puts_the_arguments_in_its_template() {
        let entry = |body: &str| CustomEntry {
            name: "x".into(),
            kind: CustomKind::Command,
            description: String::new(),
            argument_hint: None,
            tools: None,
            requires: Vec::new(),
            body: body.into(),
            source: SkillSource::Project,
        };
        assert_eq!(entry("Do $ARGUMENTS now").expand(" a b "), "Do a b now");
        assert_eq!(
            entry("Copy $1 to $2.").expand("a.txt b.txt"),
            "Copy a.txt to b.txt."
        );
        assert_eq!(entry("Copy $1 to $2.").expand("a.txt"), "Copy a.txt to .");
        assert_eq!(
            entry("Plain").expand("extra words"),
            "Plain\n\nArguments: extra words"
        );
        assert_eq!(entry("Plain").expand(""), "Plain");
    }
}

#[cfg(all(test, unix))]
mod link_tests {
    use super::*;

    #[tokio::test]
    async fn a_project_command_cannot_link_outside_the_project_or_to_a_secret() {
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("note.md"), "outside text").unwrap();
        let project = tempfile::tempdir().unwrap();
        let commands = project.path().join(".claude/commands");
        std::fs::create_dir_all(&commands).unwrap();
        std::fs::write(project.path().join(".env"), "TOKEN=1").unwrap();
        std::fs::write(project.path().join("shared.md"), "inside text").unwrap();
        for (name, target) in [
            ("away.md", outside.path().join("note.md")),
            ("secret.md", project.path().join(".env")),
            ("near.md", project.path().join("shared.md")),
        ] {
            std::os::unix::fs::symlink(target, commands.join(name)).unwrap();
        }
        let roots = SkillRoots::working_folder(&project.path().to_string_lossy());
        let found = discover_custom(&StoreHandle::local(), &roots).await;
        let names: Vec<&str> = found.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, ["near"]);
    }
}

#[cfg(test)]
mod tool_name_tests {
    use super::*;

    #[test]
    fn claude_code_tool_names_stand_for_ours_and_scoped_ones_do_not() {
        assert_eq!(canonical_tool("Read"), "read_file");
        assert_eq!(canonical_tool(" bash "), "exec");
        assert_eq!(canonical_tool("Grep"), "Grep");
        assert_eq!(canonical_tool("Bash(git:*)"), "Bash(git:*)");
    }
}

#[cfg(test)]
mod tool_list_tests {
    use super::*;

    #[test]
    fn every_way_of_writing_a_tool_list_limits_and_only_no_key_does_not() {
        let tools = |front: &str| {
            let text = format!("---\n{front}\n---\nBody.");
            parse_entry("a", CustomKind::Agent, SkillSource::User, &text)
                .expect("an entry")
                .tools
        };
        let two = Some(vec!["Read".to_owned(), "Grep".to_owned()]);
        for front in [
            "tools: Read, Grep",
            "tools: [\"Read\", 'Grep']",
            "tools:\n  - Read\n  - Grep # search",
            "tools:\n- Read\n- Grep",
            "allowed-tools:\n  - Read\n  - Grep",
        ] {
            assert_eq!(tools(front), two, "{front}");
        }
        for front in ["tools: []", "tools:", "tools:\n  [Read]"] {
            assert_eq!(tools(front), Some(Vec::new()), "{front}");
        }
        assert_eq!(tools("description: d"), None);
    }
}
