//! What the terminal assistant adds to the shared agent tools (tasks 0336, 0338, 0339, 0371): the
//! interrupts that stop a turn for the person, and its registry. File changes run in the turn
//! (see `agent_host::changes`) and are not interrupts.

use sendril_agent::{CommandRequest, NoteProposal};

/// Why an `ask` turn stopped for the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum TerminalInterrupt {
    /// A note to review.
    Note(NoteProposal),
    /// A command to approve and run in the terminal.
    Command(CommandRequest),
    /// A question for the person (`ask_person`, task 0472).
    Question(sendril_agent::Question),
}

impl From<sendril_agent::Question> for TerminalInterrupt {
    fn from(question: sendril_agent::Question) -> Self {
        Self::Question(question)
    }
}

impl From<NoteProposal> for TerminalInterrupt {
    fn from(proposal: NoteProposal) -> Self {
        Self::Note(proposal)
    }
}

impl From<CommandRequest> for TerminalInterrupt {
    fn from(request: CommandRequest) -> Self {
        Self::Command(request)
    }
}

/// The registry of the terminal assistant as `AgentSession::open` builds it: the standard packs
/// plus `run_command`. The writing tools are only described to the model when the person allows
/// file changes; a call to one is still understood and answered when not.
#[cfg(test)]
pub(super) fn registry(
    describe_write_file: bool,
) -> sendril_agent::ToolRegistry<TerminalInterrupt> {
    use sendril_agent::{
        FileChangesPack, FilesPack, NotesPack, PackPolicy, RunCommandPack, SkillsPack, ToolPack,
        ToolRegistry, WebPack,
    };
    let files =
        FilesPack::default().describing_read_file(crate::agent::agent_host::READ_FILE_DESCRIPTION);
    let packs: [&dyn ToolPack<TerminalInterrupt>; 6] = [
        &files,
        &NotesPack,
        &SkillsPack,
        &WebPack,
        &FileChangesPack,
        &RunCommandPack,
    ];
    let policy = PackPolicy {
        web: true,
        file_changes: describe_write_file,
        exec: false,
        sub_agents: false,
        plan_mode: false,
        complete_tool: false,
        run_code: false,
    };
    ToolRegistry::from_packs(&packs, &policy).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_file_is_described_only_when_allowed() {
        assert!(registry(true).prompt_section().contains("- write_file:"));
        assert!(!registry(false).prompt_section().contains("write_file"));
        assert!(registry(false).contains("write_file"));
        assert!(registry(false).prompt_section().contains("PowerPoint"));
    }
}
