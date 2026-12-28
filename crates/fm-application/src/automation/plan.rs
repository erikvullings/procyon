//! Resolves a recipe's steps against what it works on, without changing anything. The preflight
//! shows the result and the runner uses the same functions, so they cannot disagree.

use chrono::{DateTime, Datelike, Local, Utc};
use fm_domain::Location;
use fm_transport_dto::{RecipeBaseDto, RecipeContextDto, RecipeProblemDto, RecipeTargetDto};

const TOKENS: [&str; 7] = ["name", "ext", "date", "year", "month", "day", "counter"];

/// Tokens in `template` that do not exist.
pub(crate) fn unknown_tokens(template: &str) -> Vec<String> {
    template
        .split('{')
        .skip(1)
        .map(|rest| rest.split_once('}').map_or(rest, |(token, _)| token))
        .filter(|token| !TOKENS.contains(token))
        .map(str::to_owned)
        .collect()
}

/// Whether `name` can be one file name.
pub(crate) fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name != "."
        && name != ".."
        && !name
            .chars()
            .any(|character| character.is_control() || "/\\:*?\"<>|".contains(character))
}

/// Whether `path` is empty or folder names separated by `/`, staying below its base.
pub(crate) fn valid_sub_path(path: &str) -> bool {
    path.is_empty() || path.split('/').all(valid_name)
}

/// Fills the tokens of a template for one item.
pub(crate) fn expand(
    template: &str,
    item_name: &str,
    modified: Option<DateTime<Utc>>,
    counter: usize,
) -> String {
    let (stem, extension) = match item_name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, extension),
        _ => (item_name, ""),
    };
    let date = modified.unwrap_or_else(Utc::now).with_timezone(&Local);
    let expanded = template
        .replace("{name}", stem)
        .replace("{ext}", extension)
        .replace("{date}", &date.format("%Y-%m-%d").to_string())
        .replace("{year}", &date.year().to_string())
        .replace("{month}", &format!("{:02}", date.month()))
        .replace("{day}", &format!("{:02}", date.day()))
        .replace("{counter}", &format!("{counter:03}"));
    // `{name}.{ext}` of a file without an extension must not end in a dot.
    if extension.is_empty() {
        expanded.trim_end_matches('.').to_owned()
    } else {
        expanded
    }
}

pub(crate) fn problem(code: &str, subject: impl Into<String>) -> RecipeProblemDto {
    RecipeProblemDto {
        code: code.to_owned(),
        subject: subject.into(),
    }
}

/// The base folder of a target for one item.
fn base_of(
    target: &RecipeTargetDto,
    item: &Location,
    context: &RecipeContextDto,
) -> Result<Location, RecipeProblemDto> {
    let pane = |location: &Option<fm_transport_dto::LocationDto>, code: &str| {
        location
            .clone()
            .map(Location::from)
            .ok_or_else(|| problem(code, ""))
    };
    match &target.base {
        RecipeBaseDto::SameFolder => item
            .parent()
            .ok()
            .flatten()
            .ok_or_else(|| problem("noFolder", item.name().unwrap_or_default())),
        RecipeBaseDto::ActivePane => pane(&context.active, "noActivePane"),
        RecipeBaseDto::OppositePane => pane(&context.opposite, "noOppositePane"),
        RecipeBaseDto::Folder { location } => Ok(location.clone().into()),
        RecipeBaseDto::Prompt { name } => context
            .folders
            .get(name)
            .cloned()
            .map(Location::from)
            .ok_or_else(|| problem("folderNotChosen", name)),
    }
}

/// A target folder for one item: the base and the folders below it, outermost first.
pub(crate) fn target_folders(
    target: &RecipeTargetDto,
    item: &Location,
    modified: Option<DateTime<Utc>>,
    counter: usize,
    context: &RecipeContextDto,
) -> Result<(Location, Vec<Location>), RecipeProblemDto> {
    let name = item.name().unwrap_or_default();
    let mut folder = base_of(target, item, context)?;
    let mut below = Vec::new();
    for segment in target.sub_path.split('/').filter(|part| !part.is_empty()) {
        let segment = expand(segment, &name, modified, counter);
        if !valid_name(&segment) {
            return Err(problem("invalidName", segment));
        }
        folder = folder
            .join(&segment)
            .map_err(|_| problem("invalidName", &segment))?;
        below.push(folder.clone());
    }
    Ok((folder, below))
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone as _;

    use super::*;

    #[test]
    fn tokens_come_from_the_item_and_its_date() {
        let modified = Utc.with_ymd_and_hms(2026, 3, 9, 12, 0, 0).single();

        assert_eq!(
            expand(
                "{date} {name} {counter}.{ext}",
                "bill.final.pdf",
                modified,
                7
            ),
            "2026-03-09 bill.final 007.pdf"
        );
        assert_eq!(expand("{name}.{ext}", ".env", modified, 1), ".env");
        assert_eq!(expand("{year}/{month}", "a", modified, 1), "2026/03");
    }

    #[test]
    fn templates_cannot_leave_their_folder_or_use_unknown_tokens() {
        for name in ["", "..", "a/b", "a\\b", "a:b"] {
            assert!(!valid_name(name), "{name}");
        }
        assert!(!valid_sub_path("a/../b"));
        assert!(!valid_sub_path("/etc"));
        assert_eq!(unknown_tokens("{name}{shell}"), vec!["shell".to_owned()]);
    }
}
