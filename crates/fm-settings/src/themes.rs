//! The person's own colour themes (task 0511). The frontend owns their meaning: it knows the
//! tokens and ignores values it cannot use, so this only stores them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Theme;

/// Most custom themes kept.
pub const MAX_CUSTOM_THEMES: usize = 64;

/// Terminal colours of a custom theme.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct CustomTerminalColours {
    /// Text colour.
    pub foreground: String,
    /// Background colour.
    pub background: String,
    /// Cursor colour.
    pub cursor: String,
    /// Selection background.
    pub selection: String,
    /// The sixteen ANSI colours in index order.
    pub ansi: Vec<String>,
}

/// A theme copied from a built-in one or imported from another program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomTheme {
    /// Stable identifier.
    pub id: String,
    /// Name shown in the picker.
    pub name: String,
    /// The built-in theme that supplies every colour not overridden here.
    pub based_on: Theme,
    /// Interface colours by token name.
    #[serde(default)]
    pub colours: BTreeMap<String, String>,
    /// Syntax colours by token name.
    #[serde(default)]
    pub syntax: BTreeMap<String, String>,
    /// Terminal colours.
    #[serde(default)]
    pub terminal: CustomTerminalColours,
}

/// Custom themes and which of them is in use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ThemeSettings {
    /// The person's own themes, at most [`MAX_CUSTOM_THEMES`].
    pub custom: Vec<CustomTheme>,
    /// The custom theme shown instead of the built-in choice, if any.
    pub active_custom_id: Option<String>,
}

impl ThemeSettings {
    /// Applies the bound and forgets a selection that no longer exists.
    pub(crate) fn sanitize(&mut self) {
        self.custom.truncate(MAX_CUSTOM_THEMES);
        if let Some(active) = &self.active_custom_id
            && !self.custom.iter().any(|theme| &theme.id == active)
        {
            self.active_custom_id = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme(id: &str) -> CustomTheme {
        CustomTheme {
            id: id.to_owned(),
            name: "Mine".to_owned(),
            based_on: Theme::Dark,
            colours: BTreeMap::from([("--fm-accent".to_owned(), "#ff0000".to_owned())]),
            syntax: BTreeMap::new(),
            terminal: CustomTerminalColours::default(),
        }
    }

    #[test]
    fn custom_themes_round_trip_and_default_to_none() {
        let settings = ThemeSettings {
            custom: vec![theme("a")],
            active_custom_id: Some("a".to_owned()),
        };
        let json = serde_json::to_string(&settings).expect("serialize");
        assert_eq!(
            serde_json::from_str::<ThemeSettings>(&json).expect("parse"),
            settings
        );
        assert_eq!(
            serde_json::from_str::<crate::Settings>("{}")
                .expect("defaults")
                .themes,
            ThemeSettings::default()
        );
    }

    #[test]
    fn sanitizing_bounds_the_list_and_drops_a_missing_selection() {
        let mut settings = ThemeSettings {
            custom: (0..=MAX_CUSTOM_THEMES)
                .map(|index| theme(&index.to_string()))
                .collect(),
            active_custom_id: Some("gone".to_owned()),
        };
        settings.sanitize();
        assert_eq!(settings.custom.len(), MAX_CUSTOM_THEMES);
        assert_eq!(settings.active_custom_id, None);
    }
}
