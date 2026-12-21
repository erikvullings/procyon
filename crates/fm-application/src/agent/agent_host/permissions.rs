//! The permission policy of one assistant request (task 0391): the person's rules from the
//! settings and the mode of the conversation or terminal session.

use fm_settings::{AgentPermission, AgentPermissionMode, AgentPermissionSettings};
use fm_transport_dto::AgentPermissionModeDto;
use sendril_agent::{Permission, PermissionMode, PermissionRule, Policy};

/// The policy of a request: the mode it asks for, else the settings' default raised to accepting
/// edits while the older auto-approve switch is on; and the settings' rules.
pub(crate) fn request_policy(
    settings: &AgentPermissionSettings,
    requested: Option<AgentPermissionModeDto>,
    auto_approve: bool,
) -> Policy {
    let mode = match requested {
        Some(mode) => mode_from_dto(mode),
        None if auto_approve => settings.default_mode.max(AgentPermissionMode::AcceptEdits),
        None => settings.default_mode,
    };
    Policy {
        mode: harness_mode(mode),
        rules: settings
            .rules
            .iter()
            .map(|rule| PermissionRule {
                tool: rule.tool.clone(),
                pattern: rule.pattern.clone(),
                permission: match rule.permission {
                    AgentPermission::Allow => Permission::Allow,
                    AgentPermission::Ask => Permission::Ask,
                    AgentPermission::Deny => Permission::Deny,
                },
            })
            .collect(),
        // The person's setting (task 0476); off by default.
        sandboxed_auto: settings.sandboxed_auto,
    }
}

pub(crate) fn mode_from_dto(mode: AgentPermissionModeDto) -> AgentPermissionMode {
    match mode {
        AgentPermissionModeDto::Plan => AgentPermissionMode::Plan,
        AgentPermissionModeDto::Ask => AgentPermissionMode::Ask,
        AgentPermissionModeDto::AcceptEdits => AgentPermissionMode::AcceptEdits,
        AgentPermissionModeDto::Auto => AgentPermissionMode::Auto,
    }
}

pub(crate) fn mode_to_dto(mode: AgentPermissionMode) -> AgentPermissionModeDto {
    match mode {
        AgentPermissionMode::Plan => AgentPermissionModeDto::Plan,
        AgentPermissionMode::Ask => AgentPermissionModeDto::Ask,
        AgentPermissionMode::AcceptEdits => AgentPermissionModeDto::AcceptEdits,
        AgentPermissionMode::Auto => AgentPermissionModeDto::Auto,
    }
}

fn harness_mode(mode: AgentPermissionMode) -> PermissionMode {
    match mode {
        AgentPermissionMode::Plan => PermissionMode::Plan,
        AgentPermissionMode::Ask => PermissionMode::Ask,
        AgentPermissionMode::AcceptEdits => PermissionMode::AcceptEdits,
        AgentPermissionMode::Auto => PermissionMode::Auto,
    }
}

#[cfg(test)]
mod tests {
    use fm_settings::AgentPermissionRule;

    use super::*;

    fn settings(default_mode: AgentPermissionMode) -> AgentPermissionSettings {
        AgentPermissionSettings {
            default_mode,
            rules: vec![AgentPermissionRule {
                tool: "edit_file".to_owned(),
                pattern: Some("*.env".to_owned()),
                permission: AgentPermission::Deny,
                learned: false,
            }],
            allow_commands: false,
            ..Default::default()
        }
    }

    #[test]
    fn the_sandbox_shortcut_follows_the_setting() {
        let mut settings = settings(AgentPermissionMode::Ask);
        assert!(!request_policy(&settings, None, false).sandboxed_auto);
        settings.sandboxed_auto = true;
        assert!(request_policy(&settings, None, false).sandboxed_auto);
    }

    #[test]
    fn the_requested_mode_wins_and_the_rules_carry_over() {
        let policy = request_policy(
            &settings(AgentPermissionMode::Auto),
            Some(AgentPermissionModeDto::Plan),
            true,
        );
        assert_eq!(policy.mode, PermissionMode::Plan);
        assert_eq!(
            policy.rules,
            [PermissionRule {
                tool: "edit_file".to_owned(),
                pattern: Some("*.env".to_owned()),
                permission: Permission::Deny,
            }]
        );
    }

    #[test]
    fn auto_approve_raises_the_default_to_accepting_edits_and_never_lowers_it() {
        let mode = |default, auto| request_policy(&settings(default), None, auto).mode;
        assert_eq!(mode(AgentPermissionMode::Ask, false), PermissionMode::Ask);
        assert_eq!(
            mode(AgentPermissionMode::Ask, true),
            PermissionMode::AcceptEdits
        );
        assert_eq!(
            mode(AgentPermissionMode::Plan, true),
            PermissionMode::AcceptEdits
        );
        assert_eq!(mode(AgentPermissionMode::Auto, true), PermissionMode::Auto);
    }

    #[test]
    fn modes_round_trip_through_the_dto() {
        for mode in [
            AgentPermissionMode::Plan,
            AgentPermissionMode::Ask,
            AgentPermissionMode::AcceptEdits,
            AgentPermissionMode::Auto,
        ] {
            assert_eq!(mode_from_dto(mode_to_dto(mode)), mode);
        }
    }
}
