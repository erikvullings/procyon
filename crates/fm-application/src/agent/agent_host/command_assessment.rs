//! The command classifier's verdicts as the wire carries them (task 0429), and the site a command
//! is judged for. The classifier itself lives in `sendril-agent`; the hosts only map.

use std::path::Path;

use fm_transport_dto::{
    CommandAssessmentDto, CommandDangerKindDto, CommandEffectsDto, ScriptEffectsDto,
    ScriptLanguageDto,
};
use sendril_agent::command_effects::{
    CommandAssessment, CommandEffects, CommandSite, DangerKind, ScriptEffects, ScriptLanguage,
};

fn danger_dto(kind: DangerKind) -> CommandDangerKindDto {
    match kind {
        DangerKind::Home => CommandDangerKindDto::Home,
        DangerKind::System => CommandDangerKindDto::System,
        DangerKind::WorkingFolder => CommandDangerKindDto::WorkingFolder,
        DangerKind::Unresolved => CommandDangerKindDto::Unresolved,
        DangerKind::Disk => CommandDangerKindDto::Disk,
        DangerKind::Privilege => CommandDangerKindDto::Privilege,
        DangerKind::Power => CommandDangerKindDto::Power,
        DangerKind::RemoteScript => CommandDangerKindDto::RemoteScript,
        DangerKind::ForkBomb => CommandDangerKindDto::ForkBomb,
        DangerKind::Unparsed => CommandDangerKindDto::Unparsed,
    }
}

fn script_dto(script: &ScriptEffects) -> ScriptEffectsDto {
    ScriptEffectsDto {
        language: match script.language {
            ScriptLanguage::Python => ScriptLanguageDto::Python,
            ScriptLanguage::Node => ScriptLanguageDto::Node,
        },
        path: script.path.clone(),
        lines: script.lines,
        known: script.known,
        writes: script.writes,
        deletes: script.deletes,
        network: script.network,
        subprocess: script.subprocess,
        dynamic_code: script.dynamic_code,
        outside_folder: script.outside_folder,
        modules: script.modules.clone(),
        read_only: script.reads_only(),
    }
}

fn effects_dto(effects: &CommandEffects) -> CommandEffectsDto {
    CommandEffectsDto {
        readable: effects.readable,
        programs: effects.programs.clone(),
        writes: effects.writes.clone(),
        deletes: effects.deletes.clone(),
        network: effects.network,
        privilege: effects.privilege,
        scripts: effects.scripts.iter().map(script_dto).collect(),
    }
}

/// The classifier's verdicts on one command line, for the wire.
pub(crate) fn assessment_dto(assessment: &CommandAssessment) -> CommandAssessmentDto {
    CommandAssessmentDto {
        effects: effects_dto(&assessment.effects),
        danger: assessment.danger.map(danger_dto),
        read_only: assessment.read_only,
        sandboxed: assessment.sandboxed,
    }
}

/// The person's home folder on this computer.
fn home_folder() -> Option<String> {
    dirs::home_dir().map(|path| path.to_string_lossy().into_owned())
}

/// The site of commands that run in `root`, a folder on this computer (`None` for one on another
/// machine, where nothing runs here).
pub(crate) fn site_of_folder(root: Option<&Path>) -> CommandSite {
    CommandSite {
        cwd: root.map(|root| root.to_string_lossy().into_owned()),
        home: root.and(home_folder()),
    }
}

/// The site of a command the terminal shows for approval: the shell's working folder as a native
/// path (a `file:` or `sftp:` location), and this computer's home folder only when the shell runs
/// on this computer.
pub(crate) fn site_of_location(location: &str) -> CommandSite {
    let Ok(url) = url::Url::parse(location) else {
        return CommandSite::default();
    };
    match url.scheme() {
        "file" => site_of_folder(url.to_file_path().ok().as_deref()),
        "sftp" => CommandSite {
            cwd: percent_encoding::percent_decode_str(url.path())
                .decode_utf8()
                .ok()
                .map(|path| path.into_owned()),
            home: None,
        },
        _ => CommandSite::default(),
    }
}
