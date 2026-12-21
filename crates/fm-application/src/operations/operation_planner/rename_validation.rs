//! Checks a batch rename before "Rename" is enabled (task 0524): the same rules the executor
//! applies, answered as a list of problems instead of a failed operation.

use super::rename_plan::{
    NameProblem, NameRules, RenameProblem, RenameRequest, check_name, plan_batch,
};
use crate::error::ApplicationError;
use fm_domain::{EntryId, Location};
use fm_transport_dto::{
    RenameProblemDto, RenameProblemKindDto, ValidateRenameBatchRequestDto,
    ValidateRenameBatchResponseDto,
};
use fm_vfs::{EntryRef, ProviderRegistry, VfsError};
use std::collections::HashSet;
use tokio_util::sync::CancellationToken;

fn kind_of(problem: NameProblem) -> RenameProblemKindDto {
    match problem {
        NameProblem::Empty => RenameProblemKindDto::Empty,
        NameProblem::TooLong => RenameProblemKindDto::TooLong,
        NameProblem::ForbiddenCharacter => RenameProblemKindDto::ForbiddenCharacter,
        NameProblem::ReservedName => RenameProblemKindDto::ReservedName,
        NameProblem::TrailingDotOrSpace => RenameProblemKindDto::TrailingDotOrSpace,
    }
}

/// Lists what would stop the batch from running: invalid names for the destination, two renames
/// producing one name, and a target that exists outside the batch.
pub(crate) async fn validate_rename_batch(
    providers: &ProviderRegistry,
    request: ValidateRenameBatchRequestDto,
) -> Result<ValidateRenameBatchResponseDto, ApplicationError> {
    let mut requests = Vec::with_capacity(request.items.len());
    let mut destinations = Vec::with_capacity(request.items.len());
    for item in &request.items {
        let source: Location = item.location.clone().into();
        let parent = source
            .parent()
            .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?
            .ok_or_else(|| ApplicationError::InvalidRequest("a root cannot be renamed".into()))?;
        // A name the location algebra refuses (separators, `..`) is reported as a problem.
        let destination = parent.join(&item.new_name).ok();
        requests.push(RenameRequest {
            source: source.uri.clone(),
            target: destination.as_ref().map_or_else(
                || format!("{}\0{}", parent.uri, item.new_name),
                |d| d.uri.clone(),
            ),
            target_name: item.new_name.clone(),
        });
        destinations.push((source, destination));
    }
    let windows = cfg!(windows)
        && destinations
            .first()
            .is_some_and(|(source, _)| source.provider_id.as_str() == "local");
    let request_names: Vec<String> = request.items.iter().map(|i| i.new_name.clone()).collect();
    let mut problems = Vec::new();
    for (index, (_, destination)) in destinations.iter().enumerate() {
        if destination.is_none() && requests[index].source != requests[index].target {
            let kind = match check_name(&request_names[index], NameRules { windows }) {
                Err(reason) => kind_of(reason),
                Ok(()) => RenameProblemKindDto::ForbiddenCharacter,
            };
            problems.push(RenameProblemDto { index, kind });
        }
    }
    if let Err(found) = plan_batch(&requests, NameRules { windows }) {
        for problem in found {
            let (index, kind) = match problem {
                RenameProblem::DuplicateTarget { index, .. } => {
                    (index, RenameProblemKindDto::DuplicateTarget)
                }
                RenameProblem::InvalidName { index, reason } => (index, kind_of(reason)),
            };
            if !problems
                .iter()
                .any(|existing: &RenameProblemDto| existing.index == index)
            {
                problems.push(RenameProblemDto { index, kind });
            }
        }
    }
    if problems.is_empty() {
        let sources: HashSet<&str> = requests.iter().map(|r| r.source.as_str()).collect();
        for (index, (source, destination)) in destinations.iter().enumerate() {
            let (Some(destination), request) = (destination, &requests[index]) else {
                continue;
            };
            if request.source == request.target
                || request.source.to_lowercase() == request.target.to_lowercase()
                || sources.contains(request.target.as_str())
            {
                continue;
            }
            let provider = providers.resolve(source).map_err(ApplicationError::from)?;
            let entry = EntryRef {
                id: EntryId::new(),
                location: destination.clone(),
            };
            match provider.inspect(&entry, CancellationToken::new()).await {
                Err(VfsError::NotFound { .. }) => {}
                Ok(_) => problems.push(RenameProblemDto {
                    index,
                    kind: RenameProblemKindDto::AlreadyExists,
                }),
                Err(error) => return Err(error.into()),
            }
        }
    }
    problems.sort_by_key(|problem| problem.index);
    Ok(ValidateRenameBatchResponseDto { problems })
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_transport_dto::{LocationDto, RenameItemDto};
    use fm_vfs_local::LocalFileSystemProvider;
    use std::sync::Arc;

    fn registry() -> ProviderRegistry {
        let mut registry = ProviderRegistry::new();
        registry.register(Arc::new(LocalFileSystemProvider));
        registry
    }

    fn item(path: &std::path::Path, name: &str) -> RenameItemDto {
        RenameItemDto {
            location: LocationDto::from(Location::from_native_path(path).expect("location")),
            new_name: name.to_owned(),
        }
    }

    async fn problems(items: Vec<RenameItemDto>) -> Vec<(usize, RenameProblemKindDto)> {
        validate_rename_batch(&registry(), ValidateRenameBatchRequestDto { items })
            .await
            .expect("validates")
            .problems
            .into_iter()
            .map(|problem| (problem.index, problem.kind))
            .collect()
    }

    #[tokio::test]
    async fn a_clean_batch_has_no_problems() {
        let root = tempfile::tempdir().expect("temp dir");
        let a = root.path().join("a.txt");
        std::fs::write(&a, "a").expect("file");
        assert!(problems(vec![item(&a, "b.txt")]).await.is_empty());
    }

    #[tokio::test]
    async fn reports_duplicates_bad_names_and_existing_targets() {
        let root = tempfile::tempdir().expect("temp dir");
        let (a, b, c) = (
            root.path().join("a.txt"),
            root.path().join("b.txt"),
            root.path().join("c.txt"),
        );
        for path in [&a, &b, &c] {
            std::fs::write(path, "x").expect("file");
        }

        let duplicates = problems(vec![item(&a, "same.txt"), item(&b, "same.txt")]).await;
        assert_eq!(duplicates, [(1, RenameProblemKindDto::DuplicateTarget)]);

        let bad = problems(vec![item(&a, ""), item(&b, "x/y")]).await;
        assert_eq!(
            bad,
            [
                (0, RenameProblemKindDto::Empty),
                (1, RenameProblemKindDto::ForbiddenCharacter)
            ]
        );

        let existing = problems(vec![item(&a, "c.txt")]).await;
        assert_eq!(existing, [(0, RenameProblemKindDto::AlreadyExists)]);
        // A target that is itself renamed away is fine.
        assert!(
            problems(vec![item(&a, "c.txt"), item(&c, "d.txt")])
                .await
                .is_empty()
        );
    }
}
