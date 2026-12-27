//! Saved image batch actions (task 0536), for example "Email: 1600 px, JPEG 80, no location".

use serde::{Deserialize, Serialize};

/// Most presets kept.
pub const MAX_IMAGE_PRESETS: usize = 50;
const MAX_NAME_CHARS: usize = 60;

/// A named image transform. The transform is stored as the host sends it, which validates it
/// again when it runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImagePreset {
    /// Shown in the dialog and the command palette.
    pub name: String,
    /// The options of a `transformImages` operation.
    pub transform: serde_json::Value,
}

/// Drops unnamed and duplicate presets and keeps the list bounded.
pub(crate) fn sanitize_image_presets(presets: &mut Vec<ImagePreset>) {
    let mut names = std::collections::HashSet::new();
    presets.retain_mut(|preset| {
        preset.name = preset.name.trim().chars().take(MAX_NAME_CHARS).collect();
        !preset.name.is_empty() && names.insert(preset.name.clone())
    });
    presets.truncate(MAX_IMAGE_PRESETS);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(name: &str) -> ImagePreset {
        ImagePreset {
            name: name.to_owned(),
            transform: serde_json::json!({ "quality": 80 }),
        }
    }

    #[test]
    fn keeps_one_preset_per_name_and_drops_unnamed_ones() {
        let mut presets = vec![
            preset(" Email "),
            preset(""),
            preset("Email"),
            preset("Web"),
        ];

        sanitize_image_presets(&mut presets);

        let names: Vec<_> = presets.iter().map(|preset| preset.name.as_str()).collect();
        assert_eq!(names, vec!["Email", "Web"]);
    }
}
