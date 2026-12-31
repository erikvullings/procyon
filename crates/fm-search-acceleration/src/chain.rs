//! Several indexes asked in turn.

use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use crate::{
    SearchAcceleration, SearchAccelerationCapabilities, SearchAccelerationError,
    SearchAccelerationPredicate, SearchAccelerationRequest, SearchAccelerationResult,
};

/// Asks each index in order until one answers.
pub struct ChainedSearchAccelerator(Vec<Arc<dyn SearchAcceleration>>);

impl ChainedSearchAccelerator {
    /// The indexes in the order they are asked.
    #[must_use]
    pub fn new(accelerators: Vec<Arc<dyn SearchAcceleration>>) -> Self {
        Self(accelerators)
    }
}

impl SearchAcceleration for ChainedSearchAccelerator {
    fn capabilities(&self) -> SearchAccelerationCapabilities {
        let mut all = SearchAccelerationCapabilities::default();
        for capabilities in self.0.iter().map(|one| one.capabilities()) {
            for predicate in capabilities.supported_predicates {
                if !all.supported_predicates.contains(&predicate) {
                    all.supported_predicates.push(predicate);
                }
            }
            for scope in capabilities.supported_scopes {
                if !all.supported_scopes.contains(&scope) {
                    all.supported_scopes.push(scope);
                }
            }
        }
        all
    }

    fn search(
        &self,
        request: &SearchAccelerationRequest,
        cancellation: &CancellationToken,
    ) -> Result<Vec<SearchAccelerationResult>, SearchAccelerationError> {
        let predicate = if request.case_sensitive {
            SearchAccelerationPredicate::CaseSensitiveNameSubstring
        } else {
            SearchAccelerationPredicate::NameSubstring
        };
        let mut last = SearchAccelerationError::Unsupported;
        for one in &self.0 {
            if !one.capabilities().supports(predicate, request.scope) {
                continue;
            }
            match one.search(request, cancellation) {
                Err(SearchAccelerationError::Cancelled) => {
                    return Err(SearchAccelerationError::Cancelled);
                }
                Err(error) => last = error,
                Ok(results) => return Ok(results),
            }
        }
        Err(last)
    }
}
