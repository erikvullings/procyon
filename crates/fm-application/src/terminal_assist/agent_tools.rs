//! What the terminal assistant adds to the shared agent tools (tasks 0336, 0338, 0339, 0371): the
//! interrupts that stop a turn for the person, and its registry. File changes run in the turn
//! (see `agent_host::changes`) and are not interrupts.

use fm_agent::{
    CommandRequest, NoteProposal, ToolRegistry, command_registry, register_file_changes,
};

use crate::agent_host::READ_FILE_DESCRIPTION;

/// Why an `ask` turn stopped for the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum TerminalInterrupt {
    /// A note to review.
    Note(NoteProposal),
    /// A command to approve and run in the terminal.
    Command(CommandRequest),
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

/// The registry of the terminal assistant: the shared read-only tools, `run_command`,
/// `write_file` and `edit_file`. The two writing tools are only described to the model when the
/// person allows file changes; a call to either is still understood and answered when not.
pub(super) fn registry(describe_write_file: bool) -> ToolRegistry<TerminalInterrupt> {
    let mut registry = command_registry();
    registry.describe("read_file", READ_FILE_DESCRIPTION);
    register_file_changes(&mut registry, describe_write_file);
    registry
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
