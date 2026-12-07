//! The `FileManagerService` capability for the agent's tool-call statistics (task 0408). The
//! counting and ranking live in [`crate::agent::friction`]; this is only the settings gate and the
//! thin delegation the hosts call.

use super::*;

impl FileManagerService {
    /// Where the assistants count their tool calls, unless the person turned the statistics off.
    pub(super) fn friction_stats(&self) -> Option<&crate::agent::friction::FrictionStats> {
        self.friction_enabled().then_some(&self.agent_friction)
    }

    fn friction_enabled(&self) -> bool {
        self.settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .agent_friction_stats
    }

    /// Which tools lose the assistants the most time, over the last 30 days: names, counts and
    /// stable error categories only, ranked by friction. Still readable when collection is off.
    pub fn agent_friction_report(&self) -> fm_transport_dto::AgentFrictionReportDto {
        self.agent_friction.report(self.friction_enabled())
    }
}
