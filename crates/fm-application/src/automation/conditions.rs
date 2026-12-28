//! Whether a file meets a rule's conditions.

use chrono::{DateTime, Duration, Utc};
use fm_domain::Location;
use fm_transport_dto::{
    RuleConditionDto, RuleConditionsDto, RuleDateFieldDto, RuleGroupDto, RuleMatchDto,
};
use globset::GlobBuilder;
use regex::RegexBuilder;

use crate::error::ApplicationError;

/// What conditions can look at.
#[derive(Debug, Clone)]
pub(crate) struct FileFacts {
    pub(crate) location: Location,
    pub(crate) name: String,
    pub(crate) folder: bool,
    pub(crate) size: Option<u64>,
    pub(crate) modified: Option<DateTime<Utc>>,
    pub(crate) created: Option<DateTime<Utc>>,
    pub(crate) tags: Vec<String>,
    pub(crate) camera: Option<String>,
}

const MAX_PATTERN_CHARS: usize = 500;

fn glob(pattern: &str) -> Result<globset::GlobMatcher, ApplicationError> {
    GlobBuilder::new(pattern)
        .case_insensitive(true)
        .build()
        .map(|glob| glob.compile_matcher())
        .map_err(|_| invalid(format!("not a name pattern: {pattern}")))
}

fn expression(pattern: &str) -> Result<regex::Regex, ApplicationError> {
    RegexBuilder::new(pattern)
        .case_insensitive(true)
        .size_limit(1 << 20)
        .build()
        .map_err(|_| invalid(format!("not a regular expression: {pattern}")))
}

fn invalid(message: String) -> ApplicationError {
    ApplicationError::InvalidRequest(message)
}

pub(crate) fn validate(conditions: &RuleConditionsDto) -> Result<(), ApplicationError> {
    for condition in conditions.groups.iter().flat_map(|group| &group.conditions) {
        match condition {
            RuleConditionDto::NameGlob { pattern } | RuleConditionDto::NameRegex { pattern }
                if pattern.is_empty() || pattern.chars().count() > MAX_PATTERN_CHARS =>
            {
                return Err(invalid("a name pattern is empty or too long".into()));
            }
            RuleConditionDto::NameGlob { pattern } => drop(glob(pattern)?),
            RuleConditionDto::NameRegex { pattern } => drop(expression(pattern)?),
            RuleConditionDto::Extension { extensions } if extensions.is_empty() => {
                return Err(invalid("name at least one extension".into()));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Whether the rule needs the files' Procyon tags.
pub(crate) fn needs_tags(conditions: &RuleConditionsDto) -> bool {
    any_condition(conditions, |condition| {
        matches!(condition, RuleConditionDto::Tag { .. })
    })
}

/// Whether the rule needs the files' EXIF summary.
pub(crate) fn needs_camera(conditions: &RuleConditionsDto) -> bool {
    any_condition(conditions, |condition| {
        matches!(condition, RuleConditionDto::Camera { .. })
    })
}

fn any_condition(conditions: &RuleConditionsDto, test: fn(&RuleConditionDto) -> bool) -> bool {
    conditions
        .groups
        .iter()
        .flat_map(|group| &group.conditions)
        .any(test)
}

pub(crate) fn matches(
    file: &FileFacts,
    conditions: &RuleConditionsDto,
    now: DateTime<Utc>,
) -> bool {
    let mut groups = conditions
        .groups
        .iter()
        .filter(|group| !group.conditions.is_empty())
        .peekable();
    if groups.peek().is_none() {
        return true;
    }
    match conditions.mode {
        RuleMatchDto::All => groups.all(|group| group_matches(file, group, now)),
        RuleMatchDto::Any => groups.any(|group| group_matches(file, group, now)),
    }
}

fn group_matches(file: &FileFacts, group: &RuleGroupDto, now: DateTime<Utc>) -> bool {
    let test = |condition: &RuleConditionDto| condition_matches(file, condition, now);
    match group.mode {
        RuleMatchDto::All => group.conditions.iter().all(test),
        RuleMatchDto::Any => group.conditions.iter().any(test),
    }
}

fn condition_matches(file: &FileFacts, condition: &RuleConditionDto, now: DateTime<Utc>) -> bool {
    match condition {
        RuleConditionDto::NameGlob { pattern } => {
            glob(pattern).is_ok_and(|glob| glob.is_match(&file.name))
        }
        RuleConditionDto::NameRegex { pattern } => {
            expression(pattern).is_ok_and(|expression| expression.is_match(&file.name))
        }
        RuleConditionDto::Extension { extensions } => {
            !file.folder
                && file.name.rsplit_once('.').is_some_and(|(_, extension)| {
                    extensions.iter().any(|wanted| {
                        wanted
                            .trim_start_matches('.')
                            .eq_ignore_ascii_case(extension)
                    })
                })
        }
        RuleConditionDto::Size { min, max } => {
            !file.folder
                && file.size.is_some_and(|size| {
                    min.is_none_or(|min| size >= min) && max.is_none_or(|max| size <= max)
                })
        }
        RuleConditionDto::Age {
            field,
            older_than_days,
            newer_than_days,
        } => {
            let date = match field {
                RuleDateFieldDto::Modified => file.modified,
                RuleDateFieldDto::Created => file.created,
            };
            date.is_some_and(|date| {
                let age = now - date;
                let days = |days: &u32| Duration::days(i64::from(*days));
                older_than_days
                    .as_ref()
                    .is_none_or(|limit| age >= days(limit))
                    && newer_than_days
                        .as_ref()
                        .is_none_or(|limit| age < days(limit))
            })
        }
        RuleConditionDto::Kind { folder } => file.folder == *folder,
        RuleConditionDto::Tag { tag } => file
            .tags
            .iter()
            .any(|carried| carried.eq_ignore_ascii_case(tag)),
        RuleConditionDto::Camera { contains } => file
            .camera
            .as_ref()
            .is_some_and(|camera| camera.to_lowercase().contains(&contains.to_lowercase())),
        RuleConditionDto::Location { under } => {
            let under = Location::from(under.clone());
            let prefix = format!("{}/", under.uri.trim_end_matches('/'));
            file.location.provider_id == under.provider_id && file.location.uri.starts_with(&prefix)
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone as _;
    use fm_transport_dto::LocationDto;

    use super::*;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 28, 12, 0, 0)
            .single()
            .expect("date")
    }

    fn location(path: &str) -> Location {
        Location::from(LocationDto {
            provider_id: "local".into(),
            uri: format!("mem:///{path}"),
        })
    }

    fn file() -> FileFacts {
        FileFacts {
            location: location("Downloads/March Invoice.PDF"),
            name: "March Invoice.PDF".into(),
            folder: false,
            size: Some(2_000),
            modified: Some(now() - Duration::days(3)),
            created: None,
            tags: vec!["Work".into()],
            camera: Some("Fuji X100".into()),
        }
    }

    fn holds(condition: RuleConditionDto) -> bool {
        let conditions = RuleConditionsDto {
            mode: RuleMatchDto::All,
            groups: vec![RuleGroupDto {
                mode: RuleMatchDto::All,
                conditions: vec![condition],
            }],
        };
        matches(&file(), &conditions, now())
    }

    #[test]
    fn each_condition_accepts_and_refuses() {
        let text = |value: &str| value.to_owned();
        let cases = [
            (
                RuleConditionDto::NameGlob {
                    pattern: text("*invoice*.pdf"),
                },
                true,
            ),
            (
                RuleConditionDto::NameGlob {
                    pattern: text("*receipt*"),
                },
                false,
            ),
            (
                RuleConditionDto::NameRegex {
                    pattern: text("^march\\s"),
                },
                true,
            ),
            (
                RuleConditionDto::NameRegex {
                    pattern: text("\\d{4}"),
                },
                false,
            ),
            (
                RuleConditionDto::Extension {
                    extensions: vec![text(".pdf")],
                },
                true,
            ),
            (
                RuleConditionDto::Extension {
                    extensions: vec![text("jpg")],
                },
                false,
            ),
            (
                RuleConditionDto::Size {
                    min: Some(1_000),
                    max: Some(2_000),
                },
                true,
            ),
            (
                RuleConditionDto::Size {
                    min: Some(3_000),
                    max: None,
                },
                false,
            ),
            (
                RuleConditionDto::Age {
                    field: RuleDateFieldDto::Modified,
                    older_than_days: Some(2),
                    newer_than_days: Some(4),
                },
                true,
            ),
            (
                RuleConditionDto::Age {
                    field: RuleDateFieldDto::Created,
                    older_than_days: None,
                    newer_than_days: Some(4),
                },
                false,
            ),
            (RuleConditionDto::Kind { folder: false }, true),
            (RuleConditionDto::Kind { folder: true }, false),
            (RuleConditionDto::Tag { tag: text("work") }, true),
            (RuleConditionDto::Tag { tag: text("home") }, false),
            (
                RuleConditionDto::Camera {
                    contains: text("x100"),
                },
                true,
            ),
            (
                RuleConditionDto::Camera {
                    contains: text("nikon"),
                },
                false,
            ),
            (
                RuleConditionDto::Location {
                    under: location("Downloads").into(),
                },
                true,
            ),
            (
                RuleConditionDto::Location {
                    under: location("Down").into(),
                },
                false,
            ),
        ];
        for (condition, expected) in cases {
            assert_eq!(holds(condition.clone()), expected, "{condition:?}");
        }
    }

    #[test]
    fn groups_combine_with_all_or_any() {
        let group = |folder: bool| RuleGroupDto {
            mode: RuleMatchDto::All,
            conditions: vec![RuleConditionDto::Kind { folder }],
        };
        let mut conditions = RuleConditionsDto {
            mode: RuleMatchDto::Any,
            groups: vec![group(true), group(false)],
        };
        assert!(matches(&file(), &conditions, now()));
        conditions.mode = RuleMatchDto::All;
        assert!(!matches(&file(), &conditions, now()));
        assert!(matches(&file(), &RuleConditionsDto::default(), now()));
    }
}
