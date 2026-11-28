//! Transport types for the window toolbar layout. The frontend owns the shipped default; a stored
//! layout is only what the person changed, so the read returns `null` until they do.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// How a toolbar button shows its action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ToolbarLabelModeDto {
    /// Icon only.
    Icon,
    /// Icon with its text label.
    IconText,
}

/// One toolbar entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ToolbarLayoutItemDto {
    /// A registered action, placed on the bar.
    Action {
        /// Id of the action in the action registry.
        #[serde(rename = "actionId")]
        action_id: String,
        /// Label mode of the button.
        labels: ToolbarLabelModeDto,
    },
    /// A visual divider between groups.
    Separator,
    /// Entries after this marker move into the overflow menu.
    Overflow,
}

/// A complete user-chosen toolbar layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ToolbarLayoutDto {
    /// Entries in display order.
    pub items: Vec<ToolbarLayoutItemDto>,
    /// Action ids listed in the sidebar, in display order.
    #[schema(required = true)]
    #[serde(default)]
    pub sidebar: Vec<String>,
}
