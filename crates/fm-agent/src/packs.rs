//! Tool packs (task 0386): the groups of tools a host offers, each with its own rule for when it
//! is installed. A host lists its packs and one [`PackPolicy`] instead of registering everything
//! and then removing, hiding or re-describing tools by name.

use std::borrow::Cow;

use crate::exec::register_exec;
use crate::file_changes::{register_file_changes, register_file_ops};
use crate::registry::ToolRegistry;
use crate::skill_tools::{FindSkill, ReadSkill, ReadSkillFile};
use crate::skills::SkillCatalogue;
use crate::source::{Installed, SourceRegistry};
use crate::summarize::SummarizeFile;
use crate::tool::Typed;
use crate::tools::{
    Glob, Grep, ListDir, ProposeNote, ProposeNoteUpdate, ReadFile, ReadNote, RunCommand,
    SearchNotes,
};
use crate::web::{WebFetch, WebSearchTool};
use crate::{CommandRequest, NoteProposal};

/// What the person and the host allow, which decides what each pack installs. A minimal set of
/// switches; the permission [`Policy`](crate::Policy) decides separately what runs unasked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PackPolicy {
    /// `web_fetch` may read web pages.
    pub web: bool,
    /// The model is told about the file-changing tools (they stay understood either way).
    pub file_changes: bool,
    /// The model may run commands itself (`exec`, `process_output`, `process_stop`).
    pub exec: bool,
    /// The model may start sub-agents (`task`).
    pub sub_agents: bool,
    /// Plan mode is on: the model ends it with `exit_plan_mode`.
    pub plan_mode: bool,
    /// The model says a multi-step task is done by calling `complete` (task 0471).
    pub complete_tool: bool,
    /// The model may write short scripts that call the read-only tools (`run_code`, task 0469).
    /// Off by default; installs nothing unless `sendril-agent` is built with the `run-code` feature.
    pub run_code: bool,
}

/// A group of tools installed together.
pub trait ToolPack<I>: Send + Sync {
    /// Adds the pack's tools to `registry` as `policy` allows. What a pack learned that the
    /// person should hear about comes back in the [`Installed`] it returns.
    fn install(&self, registry: &mut ToolRegistry<I>, policy: &PackPolicy) -> Installed;
}

impl<I> ToolRegistry<I> {
    /// A registry holding what `packs` install under `policy`, with what they reported.
    pub fn from_packs(packs: &[&dyn ToolPack<I>], policy: &PackPolicy) -> (Self, Installed) {
        let mut registry = Self::new();
        let mut total = Installed::default();
        for pack in packs {
            let installed = pack.install(&mut registry, policy);
            total.notes.extend(installed.notes);
            total.tools += installed.tools;
        }
        (registry, total)
    }
}

/// `list_dir`, `read_file`, `summarize_file`, `grep` and `glob`.
#[derive(Debug, Clone, Default)]
pub struct FilesPack {
    read_file_description: Option<Cow<'static, str>>,
}

impl FilesPack {
    /// Tells the model what `read_file` does here, for a host that knows more (say, which
    /// document formats it converts).
    #[must_use]
    pub fn describing_read_file(mut self, description: impl Into<Cow<'static, str>>) -> Self {
        self.read_file_description = Some(description.into());
        self
    }
}

impl<I: Send + 'static> ToolPack<I> for FilesPack {
    fn install(&self, registry: &mut ToolRegistry<I>, _: &PackPolicy) -> Installed {
        registry
            .register(Typed(ListDir))
            .register(Typed(ReadFile))
            .register(Typed(SummarizeFile))
            .register(Typed(Grep))
            .register(Typed(Glob));
        if let Some(description) = &self.read_file_description {
            registry.describe("read_file", description.clone());
        }
        Installed::default()
    }
}

/// `search_notes`, `read_note` and the `propose_note*` drafts the person reviews.
#[derive(Debug, Clone, Copy, Default)]
pub struct NotesPack;

impl<I: From<NoteProposal> + Send + 'static> ToolPack<I> for NotesPack {
    fn install(&self, registry: &mut ToolRegistry<I>, _: &PackPolicy) -> Installed {
        registry
            .register(Typed(SearchNotes))
            .register(Typed(ReadNote))
            .register(Typed(ProposeNote))
            .register(Typed(ProposeNoteUpdate));
        Installed::default()
    }
}

/// `read_skill` and `read_skill_file`.
#[derive(Debug, Clone, Copy, Default)]
pub struct SkillsPack;

impl<I: Send + 'static> ToolPack<I> for SkillsPack {
    fn install(&self, registry: &mut ToolRegistry<I>, _: &PackPolicy) -> Installed {
        registry
            .register(Typed(ReadSkill))
            .register(Typed(ReadSkillFile))
            .register(Typed(FindSkill));
        // Offered by the host when the catalogue is cut (`offer_skill_search`).
        registry.set_hidden("find_skill", true);
        Installed::default()
    }
}

/// Tells the model about `find_skill` when the catalogue in the prompt leaves skills out.
pub fn offer_skill_search<I>(registry: &mut ToolRegistry<I>, skills: &SkillCatalogue) {
    registry.set_hidden("find_skill", !skills.is_cut());
}

/// `web_fetch`, only when [`PackPolicy::web`].
#[derive(Debug, Clone, Copy, Default)]
pub struct WebPack;

impl<I: Send + 'static> ToolPack<I> for WebPack {
    fn install(&self, registry: &mut ToolRegistry<I>, policy: &PackPolicy) -> Installed {
        if policy.web {
            registry
                .register(Typed(WebFetch))
                .register(Typed(WebSearchTool));
        }
        Installed::default()
    }
}

/// `write_file`, `edit_file` and `multi_edit`: always registered, so a call is answered "changing
/// files is turned off" rather than reported unknown, but described only when
/// [`PackPolicy::file_changes`].
#[derive(Debug, Clone, Copy, Default)]
pub struct FileChangesPack;

impl<I: Send + 'static> ToolPack<I> for FileChangesPack {
    fn install(&self, registry: &mut ToolRegistry<I>, policy: &PackPolicy) -> Installed {
        register_file_changes(registry, policy.file_changes);
        Installed::default()
    }
}

/// `move_file`, `copy_file` and `delete_file`, for hosts whose `FileChanges` can do them.
#[derive(Debug, Clone, Copy, Default)]
pub struct FileOpsPack;

impl<I: Send + 'static> ToolPack<I> for FileOpsPack {
    fn install(&self, registry: &mut ToolRegistry<I>, policy: &PackPolicy) -> Installed {
        register_file_ops(registry, policy.file_changes);
        Installed::default()
    }
}

/// `exec`, `process_output` and `process_stop`, only when [`PackPolicy::exec`].
#[derive(Debug, Clone, Copy, Default)]
pub struct ExecPack;

impl<I: Send + 'static> ToolPack<I> for ExecPack {
    fn install(&self, registry: &mut ToolRegistry<I>, policy: &PackPolicy) -> Installed {
        if policy.exec {
            register_exec(registry);
        }
        Installed::default()
    }
}

/// `todo` always, and `exit_plan_mode` when [`PackPolicy::plan_mode`].
#[derive(Debug, Clone, Copy, Default)]
pub struct PlanPack;

impl<I: Send + 'static> ToolPack<I> for PlanPack {
    fn install(&self, registry: &mut ToolRegistry<I>, policy: &PackPolicy) -> Installed {
        registry.register(Typed(crate::plan::Todo));
        if policy.plan_mode {
            registry.register(Typed(crate::plan::ExitPlanMode));
        }
        Installed::default()
    }
}

/// `complete`, only when [`PackPolicy::complete_tool`]: with it, the loop asks a model that
/// stops after tool work without calling it to say whether it is done (task 0471).
#[derive(Debug, Clone, Copy, Default)]
pub struct CompletePack;

impl<I: Send + 'static> ToolPack<I> for CompletePack {
    fn install(&self, registry: &mut ToolRegistry<I>, policy: &PackPolicy) -> Installed {
        if policy.complete_tool {
            registry.register(Typed(crate::plan::Complete));
        }
        Installed::default()
    }
}

/// `run_code`, only when [`PackPolicy::run_code`] and `sendril-agent` is built with the `run-code`
/// feature (task 0469). Install it **last**: the script may call the read-only tools registered
/// before it, MCP tools included.
#[derive(Debug, Clone, Copy, Default)]
pub struct RunCodePack;

impl<I: Send + 'static> ToolPack<I> for RunCodePack {
    #[cfg_attr(not(feature = "run-code"), allow(unused_variables))]
    fn install(&self, registry: &mut ToolRegistry<I>, policy: &PackPolicy) -> Installed {
        #[cfg(feature = "run-code")]
        if policy.run_code {
            let inner = registry.clone();
            registry.register(Typed(crate::run_code::RunCode::new(inner)));
        }
        Installed::default()
    }
}

/// `task`, only when [`PackPolicy::sub_agents`].
#[derive(Debug, Clone, Copy, Default)]
pub struct SubAgentsPack;

impl<I: Send + 'static> ToolPack<I> for SubAgentsPack {
    fn install(&self, registry: &mut ToolRegistry<I>, policy: &PackPolicy) -> Installed {
        if policy.sub_agents {
            registry.register(Typed(crate::subagent::Task));
        }
        Installed::default()
    }
}

/// `run_command`, which asks the person to run one line in their terminal.
#[derive(Debug, Clone, Copy, Default)]
pub struct RunCommandPack;

impl<I: From<CommandRequest> + Send + 'static> ToolPack<I> for RunCommandPack {
    fn install(&self, registry: &mut ToolRegistry<I>, _: &PackPolicy) -> Installed {
        registry.register(Typed(RunCommand));
        Installed::default()
    }
}

/// `ask_person`, which stops the turn with a question for the person.
#[derive(Debug, Clone, Copy, Default)]
pub struct AskPersonPack;

impl<I: From<crate::Question> + Send + 'static> ToolPack<I> for AskPersonPack {
    fn install(&self, registry: &mut ToolRegistry<I>, _: &PackPolicy) -> Installed {
        registry.register(Typed(crate::ask::AskPerson));
        Installed::default()
    }
}

/// The tools of the live [`SourceRegistry`] sources (MCP servers, plugins).
#[derive(Clone, Copy)]
pub struct SourcesPack<'a>(pub &'a SourceRegistry);

impl<I: Send + 'static> ToolPack<I> for SourcesPack<'_> {
    fn install(&self, registry: &mut ToolRegistry<I>, _: &PackPolicy) -> Installed {
        self.0.install(registry)
    }
}

/// [`SourcesPack`] that hides the tools of a crowded catalogue behind `tool_search` and
/// `load_tools` (task 0470).
#[derive(Clone)]
pub struct DisclosedSourcesPack<'a> {
    /// The sources.
    pub sources: &'a SourceRegistry,
    /// When to hide, and what the conversation has loaded.
    pub disclosure: crate::source::Disclosure,
}

impl<I: Send + 'static> ToolPack<I> for DisclosedSourcesPack<'_> {
    fn install(&self, registry: &mut ToolRegistry<I>, _: &PackPolicy) -> Installed {
        self.sources
            .install_disclosed(registry, Some(&self.disclosure))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names<I>(registry: &ToolRegistry<I>) -> Vec<String> {
        registry.names().map(str::to_owned).collect()
    }

    #[cfg(feature = "run-code")]
    #[test]
    fn run_code_installs_last_with_the_read_only_tools_before_it_and_only_when_asked() {
        let packs: [&dyn ToolPack<NoteProposal>; 3] =
            [&FilesPack::default(), &FileChangesPack, &RunCodePack];
        let (off, _) = ToolRegistry::from_packs(&packs, &PackPolicy::default());
        assert!(!off.contains("run_code"));
        let policy = PackPolicy {
            run_code: true,
            ..PackPolicy::default()
        };
        let (on, _) = ToolRegistry::from_packs(&packs, &policy);
        assert!(on.contains("run_code"));
        assert!(on.prompt_section().contains("- run_code:"));
    }

    #[test]
    fn packs_install_by_policy() {
        let packs: [&dyn ToolPack<NoteProposal>; 4] =
            [&FilesPack::default(), &WebPack, &ExecPack, &FileChangesPack];
        let (off, _) = ToolRegistry::from_packs(&packs, &PackPolicy::default());
        assert!(!off.contains("web_fetch") && !off.contains("exec"));
        // Changing tools stay understood, but the model is not told about them.
        assert!(off.contains("write_file"));
        assert!(!off.prompt_section().contains("write_file"));

        let all = PackPolicy {
            web: true,
            file_changes: true,
            exec: true,
            sub_agents: true,
            plan_mode: true,
            complete_tool: true,
            run_code: true,
        };
        let (on, _) = ToolRegistry::from_packs(&packs, &all);
        assert!(names(&on).contains(&"web_fetch".to_owned()));
        assert!(names(&on).contains(&"exec".to_owned()));
        assert!(on.prompt_section().contains("- write_file:"));
    }

    #[test]
    fn files_pack_can_describe_read_file() {
        let pack = FilesPack::default().describing_read_file("Reads anything.");
        let packs: [&dyn ToolPack<()>; 1] = [&pack];
        let (registry, _) = ToolRegistry::from_packs(&packs, &PackPolicy::default());
        assert!(registry.prompt_section().contains("Reads anything."));
    }

    #[test]
    fn sources_pack_reports_what_the_sources_say() {
        let sources = SourceRegistry::new();
        let packs: [&dyn ToolPack<()>; 1] = [&SourcesPack(&sources)];
        let (registry, installed) = ToolRegistry::from_packs(&packs, &PackPolicy::default());
        assert!(registry.is_empty());
        assert_eq!(installed.tools, 0);
    }
}
