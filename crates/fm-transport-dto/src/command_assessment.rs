//! What a shell command does, as Procyon's own classifier worked it out (task 0429): the effects
//! summary, why it still asks in auto-approve mode, and whether it is read-only. The backend alone
//! decides these; the approval cards and the terminal only render them.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Why a command still asks in auto-approve mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum CommandDangerKindDto {
    /// It deletes, moves or recursively changes the root, the home folder or an ancestor of it.
    Home,
    /// It changes something in a system folder.
    System,
    /// It deletes or moves the working folder itself.
    WorkingFolder,
    /// It changes a path that cannot be worked out before it runs.
    Unresolved,
    /// It writes to a disk device, or formats or partitions a disk.
    Disk,
    /// It runs as another user (`sudo`, `doas`, `su`).
    Privilege,
    /// It shuts down or restarts the machine.
    Power,
    /// It pipes a download into a shell or interpreter.
    RemoteScript,
    /// It is a fork bomb.
    ForkBomb,
    /// The line could not be read as shell words (an unclosed quote, for example).
    Unparsed,
}

/// The language of a scanned script.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ScriptLanguageDto {
    /// `python`, `python3`.
    Python,
    /// `node`.
    Node,
}

/// What one piece of code (inline or a file) a command runs does, as far as a scan can tell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ScriptEffectsDto {
    /// The language it was scanned as.
    pub language: ScriptLanguageDto,
    /// The file it was read from; absent for inline code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Its length in lines.
    pub lines: u32,
    /// Whether the whole text was available to scan.
    pub known: bool,
    /// It writes files.
    pub writes: bool,
    /// It deletes or moves files.
    pub deletes: bool,
    /// It uses the network.
    pub network: bool,
    /// It starts other programs.
    pub subprocess: bool,
    /// It builds or loads code at run time, so it cannot be checked.
    pub dynamic_code: bool,
    /// It names paths outside the working folder, the home folder or the environment.
    pub outside_folder: bool,
    /// Modules it imports that are not known to only read.
    pub modules: Vec<String>,
    /// The backend's verdict: the script only reads inside the working folder.
    pub read_only: bool,
}

/// What a whole command line does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CommandEffectsDto {
    /// Whether the line could be read as shell words.
    pub readable: bool,
    /// The programs it runs, in order.
    pub programs: Vec<String>,
    /// Paths it writes.
    pub writes: Vec<String>,
    /// Paths it deletes or moves away.
    pub deletes: Vec<String>,
    /// It uses the network.
    pub network: bool,
    /// It runs as another user.
    pub privilege: bool,
    /// The `python` / `node` code it runs.
    pub scripts: Vec<ScriptEffectsDto>,
}

/// What the backend found out about a command line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CommandAssessmentDto {
    /// What the command does.
    pub effects: CommandEffectsDto,
    /// Why it must be approved even in auto-approve mode; absent when it may run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub danger: Option<CommandDangerKindDto>,
    /// Whether the command is read-only, so that it may run without asking.
    pub read_only: bool,
    /// Whether it runs in the operating-system sandbox (task 0476); absent where that is no
    /// question, as for a command in the person's own terminal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandboxed: Option<bool>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The HTTP adapter and the Tauri channel both carry this serde form, so it is the contract.
    #[test]
    fn an_assessment_has_the_wire_form_both_adapters_read() {
        let assessment = CommandAssessmentDto {
            effects: CommandEffectsDto {
                readable: true,
                programs: vec!["python3".into()],
                writes: vec![],
                deletes: vec!["build".into()],
                network: false,
                privilege: false,
                scripts: vec![ScriptEffectsDto {
                    language: ScriptLanguageDto::Python,
                    path: Some("a.py".into()),
                    lines: 3,
                    known: true,
                    writes: false,
                    deletes: false,
                    network: false,
                    subprocess: false,
                    dynamic_code: true,
                    outside_folder: false,
                    modules: vec![],
                    read_only: false,
                }],
            },
            danger: Some(CommandDangerKindDto::WorkingFolder),
            read_only: false,
            sandboxed: Some(true),
        };
        let json = serde_json::to_value(&assessment).unwrap();
        assert_eq!(json["danger"], "workingFolder");
        assert_eq!(json["readOnly"], false);
        assert_eq!(json["effects"]["scripts"][0]["dynamicCode"], true);
        assert_eq!(json["effects"]["scripts"][0]["language"], "python");
        assert_eq!(json["effects"]["scripts"][0]["readOnly"], false);
        let without = CommandAssessmentDto {
            danger: None,
            ..assessment
        };
        assert!(
            serde_json::to_value(&without)
                .unwrap()
                .get("danger")
                .is_none()
        );
        assert_eq!(json["sandboxed"], true);
        let unknown = CommandAssessmentDto {
            sandboxed: None,
            ..without
        };
        assert!(
            serde_json::to_value(&unknown)
                .unwrap()
                .get("sandboxed")
                .is_none()
        );
    }
}
