//! Ordering and validating a batch rename (task 0524).
//!
//! Pure: no filesystem access, no locks. The executor feeds it names and runs the steps.

use std::collections::{HashMap, HashSet};

/// What one executed step does for a rename of the batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StepKind {
    /// Source straight to its final name.
    Direct,
    /// Source to a unique temporary name in its folder (breaks a cycle or a case-only rename).
    ToTemp,
    /// Temporary name to the final name.
    FromTemp,
}

/// One step of the plan: rename number `index` of the batch, in the way `kind` says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RenameStep {
    pub(super) index: usize,
    pub(super) kind: StepKind,
}

/// One rename as the planner sees it: keys identify a full location, `target_name` is the new file
/// name (checked for validity).
#[derive(Debug, Clone)]
pub(super) struct RenameRequest {
    pub(super) source: String,
    pub(super) target: String,
    pub(super) target_name: String,
}

/// Why a batch cannot run as proposed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum RenameProblem {
    /// Two renames produce the same name.
    DuplicateTarget { index: usize, other: usize },
    /// The new name is not valid for the destination.
    InvalidName { index: usize, reason: NameProblem },
}

/// What is wrong with a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NameProblem {
    Empty,
    TooLong,
    ForbiddenCharacter,
    ReservedName,
    TrailingDotOrSpace,
}

/// Which name rules apply at the destination.
#[derive(Debug, Clone, Copy)]
pub(super) struct NameRules {
    /// Windows, SMB and exFAT: reserved device names, `<>:"|?*`, trailing dot or space.
    pub(super) windows: bool,
}

const RESERVED: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];

/// Checks one file name against the rules of its destination.
pub(super) fn check_name(name: &str, rules: NameRules) -> Result<(), NameProblem> {
    if name.is_empty() {
        return Err(NameProblem::Empty);
    }
    if name.len() > 255 {
        return Err(NameProblem::TooLong);
    }
    if name.contains(['/', '\0']) {
        return Err(NameProblem::ForbiddenCharacter);
    }
    if rules.windows {
        if name.contains(['\\', '<', '>', ':', '"', '|', '?', '*'])
            || name.chars().any(char::is_control)
        {
            return Err(NameProblem::ForbiddenCharacter);
        }
        if name.ends_with(['.', ' ']) {
            return Err(NameProblem::TrailingDotOrSpace);
        }
        let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
        let numbered = |prefix: &str| {
            stem.strip_prefix(prefix)
                .is_some_and(|rest| matches!(rest.as_bytes(), [b'1'..=b'9']))
        };
        if RESERVED.contains(&stem.as_str()) || numbered("COM") || numbered("LPT") {
            return Err(NameProblem::ReservedName);
        }
    }
    Ok(())
}

/// Validates the batch and orders it so that every step finds its target free.
///
/// Renames whose source already equals their target are left out. A chain (`1→2, 2→3`) runs tail
/// first; a cycle (`a→b, b→a`) goes through a temporary name for one member; a case-only rename
/// (`IMG→img`) always goes through one, since on a case-insensitive volume the target "exists".
pub(super) fn plan_batch(
    renames: &[RenameRequest],
    rules: NameRules,
) -> Result<Vec<RenameStep>, Vec<RenameProblem>> {
    let mut problems = Vec::new();
    let mut by_target: HashMap<&str, usize> = HashMap::new();
    for (index, rename) in renames.iter().enumerate() {
        if rename.source == rename.target {
            continue;
        }
        if let Err(reason) = check_name(&rename.target_name, rules) {
            problems.push(RenameProblem::InvalidName { index, reason });
        }
        if let Some(other) = by_target.insert(rename.target.as_str(), index) {
            problems.push(RenameProblem::DuplicateTarget { index, other });
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }

    let active: Vec<usize> = (0..renames.len())
        .filter(|&index| renames[index].source != renames[index].target)
        .collect();
    let by_source: HashMap<&str, usize> = active
        .iter()
        .map(|&index| (renames[index].source.as_str(), index))
        .collect();
    let mut steps = Vec::with_capacity(active.len() + 2);
    let mut done: HashSet<usize> = HashSet::new();
    let mut deferred = Vec::new();
    // Case-only renames cannot be one step: the name they want is their own.
    for &index in &active {
        let rename = &renames[index];
        if rename.source.to_lowercase() == rename.target.to_lowercase() {
            steps.push(RenameStep {
                index,
                kind: StepKind::ToTemp,
            });
            deferred.push(index);
            done.insert(index);
        }
    }
    while done.len() < active.len() {
        let blocked_by = |index: usize| by_source.get(renames[index].target.as_str()).copied();
        let ready = active.iter().copied().find(|&index| {
            !done.contains(&index)
                && blocked_by(index).is_none_or(|blocker| done.contains(&blocker))
        });
        match ready {
            Some(index) => {
                steps.push(RenameStep {
                    index,
                    kind: StepKind::Direct,
                });
                done.insert(index);
            }
            None => {
                // Only cycles are left: park one member, which frees its source for the next.
                let index = active
                    .iter()
                    .copied()
                    .find(|index| !done.contains(index))
                    .expect("an unfinished rename remains");
                steps.push(RenameStep {
                    index,
                    kind: StepKind::ToTemp,
                });
                deferred.push(index);
                done.insert(index);
            }
        }
    }
    steps.extend(deferred.into_iter().map(|index| RenameStep {
        index,
        kind: StepKind::FromTemp,
    }));
    Ok(steps)
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNIX: NameRules = NameRules { windows: false };
    const WINDOWS: NameRules = NameRules { windows: true };

    fn request(source: &str, target: &str) -> RenameRequest {
        RenameRequest {
            source: source.into(),
            target: target.into(),
            target_name: target.into(),
        }
    }

    fn order(steps: &[RenameStep]) -> Vec<(usize, StepKind)> {
        steps.iter().map(|step| (step.index, step.kind)).collect()
    }

    #[test]
    fn a_renumber_chain_runs_tail_first() {
        let batch = [
            request("01", "02"),
            request("02", "03"),
            request("03", "04"),
        ];
        let steps = plan_batch(&batch, UNIX).expect("valid");
        assert_eq!(
            order(&steps),
            [
                (2, StepKind::Direct),
                (1, StepKind::Direct),
                (0, StepKind::Direct)
            ]
        );
    }

    #[test]
    fn independent_renames_keep_their_order() {
        let batch = [request("a", "x"), request("b", "y")];
        let steps = plan_batch(&batch, UNIX).expect("valid");
        assert_eq!(
            order(&steps),
            [(0, StepKind::Direct), (1, StepKind::Direct)]
        );
    }

    #[test]
    fn a_swap_goes_through_one_temporary_name() {
        let steps = plan_batch(&[request("a", "b"), request("b", "a")], UNIX).expect("valid");
        assert_eq!(
            order(&steps),
            [
                (0, StepKind::ToTemp),
                (1, StepKind::Direct),
                (0, StepKind::FromTemp)
            ]
        );
    }

    #[test]
    fn a_three_cycle_goes_through_one_temporary_name() {
        let batch = [request("a", "b"), request("b", "c"), request("c", "a")];
        let steps = plan_batch(&batch, UNIX).expect("valid");
        assert_eq!(steps.len(), 4);
        assert_eq!(
            steps.iter().filter(|s| s.kind == StepKind::ToTemp).count(),
            1
        );
        // Replaying the steps never lands on an occupied name.
        let mut present: HashSet<String> = ["a", "b", "c"].map(String::from).into();
        for step in &steps {
            let rename = &batch[step.index];
            let (from, to) = match step.kind {
                StepKind::Direct => (rename.source.clone(), rename.target.clone()),
                StepKind::ToTemp => (rename.source.clone(), "tmp".to_owned()),
                StepKind::FromTemp => ("tmp".to_owned(), rename.target.clone()),
            };
            assert!(present.remove(&from), "{from} must exist");
            assert!(present.insert(to.clone()), "{to} must be free");
        }
        assert_eq!(present, ["a", "b", "c"].map(String::from).into());
    }

    #[test]
    fn a_case_only_rename_goes_through_a_temporary_name() {
        let steps = plan_batch(&[request("IMG.JPG", "img.jpg")], UNIX).expect("valid");
        assert_eq!(
            order(&steps),
            [(0, StepKind::ToTemp), (0, StepKind::FromTemp)]
        );
    }

    #[test]
    fn an_unchanged_name_is_left_out() {
        let steps = plan_batch(&[request("a", "a"), request("b", "c")], UNIX).expect("valid");
        assert_eq!(order(&steps), [(1, StepKind::Direct)]);
    }

    #[test]
    fn two_renames_to_one_name_are_a_problem() {
        let problems = plan_batch(&[request("a", "z"), request("b", "z")], UNIX).unwrap_err();
        assert_eq!(
            problems,
            [RenameProblem::DuplicateTarget { index: 1, other: 0 }]
        );
    }

    #[test]
    fn invalid_names_are_problems() {
        let cases = [
            ("", NameProblem::Empty, UNIX),
            ("a/b", NameProblem::ForbiddenCharacter, UNIX),
            ("a:b", NameProblem::ForbiddenCharacter, WINDOWS),
            ("CON", NameProblem::ReservedName, WINDOWS),
            ("com1.txt", NameProblem::ReservedName, WINDOWS),
            ("name.", NameProblem::TrailingDotOrSpace, WINDOWS),
            ("name ", NameProblem::TrailingDotOrSpace, WINDOWS),
        ];
        for (name, expected, rules) in cases {
            assert_eq!(check_name(name, rules), Err(expected), "{name:?}");
        }
        assert_eq!(
            check_name(&"x".repeat(256), UNIX),
            Err(NameProblem::TooLong)
        );
        assert_eq!(check_name("a:b", UNIX), Ok(()));
        assert_eq!(check_name("console.txt", WINDOWS), Ok(()));
        assert_eq!(check_name("com10", WINDOWS), Ok(()));
    }
}
