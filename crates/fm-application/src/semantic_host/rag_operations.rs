//! Cancellation of grounded Ask operations, owned by the service (task 0417).
//!
//! A host names each preview or answer with an operation id and may cancel it by that id, before
//! or after it starts. Knowledge searches and answers already work this way inside the knowledge
//! services; this gives grounded Ask the same registry (`fm_knowledge::knowledge_search::
//! CancellationRegistry`) so no host keeps its own: a duplicate id is rejected rather than taking
//! over a running operation, a cancel that arrives first is remembered (bounded in count and age),
//! and the registration is released when the operation ends or its future is dropped.

use std::sync::Mutex;

use fm_knowledge::knowledge_search::{CancellationRegistry, RegistrationGuard};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::ApplicationError;

/// The cancellation registry of grounded Ask operations.
#[derive(Default)]
pub(crate) struct RagOperations {
    registry: Mutex<CancellationRegistry>,
}

/// One registered operation: its token, and its registration until dropped.
pub(crate) struct RagOperation<'registry> {
    pub(crate) cancellation: CancellationToken,
    _registration: RegistrationGuard<'registry>,
}

impl RagOperations {
    /// Registers `operation_id`; a cancel that arrived earlier cancels the token at once.
    pub(crate) fn begin(&self, operation_id: Uuid) -> Result<RagOperation<'_>, ApplicationError> {
        let cancellation = CancellationToken::new();
        let registration = RegistrationGuard::claim(&self.registry, operation_id, &cancellation)
            .ok_or_else(|| {
                ApplicationError::InvalidRequest(format!(
                    "operation {operation_id} is already running"
                ))
            })?;
        Ok(RagOperation {
            cancellation,
            _registration: registration,
        })
    }

    /// Cancels a running operation, or remembers the cancel for one that has not started.
    pub(crate) fn cancel(&self, operation_id: Uuid) -> bool {
        self.registry
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .cancel(operation_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelling_a_running_operation_cancels_its_token() {
        let operations = RagOperations::default();
        let id = Uuid::new_v4();
        let running = operations.begin(id).expect("begin");
        assert!(!running.cancellation.is_cancelled());
        assert!(operations.cancel(id));
        assert!(running.cancellation.is_cancelled());
    }

    #[test]
    fn a_cancel_that_arrives_first_cancels_the_operation_when_it_starts() {
        let operations = RagOperations::default();
        let id = Uuid::new_v4();
        assert!(!operations.cancel(id));
        let late = operations.begin(id).expect("begin");
        assert!(late.cancellation.is_cancelled());
    }

    #[test]
    fn a_duplicate_operation_id_is_rejected_until_the_first_ends() {
        let operations = RagOperations::default();
        let id = Uuid::new_v4();
        let first = operations.begin(id).expect("begin");
        assert!(matches!(
            operations.begin(id),
            Err(ApplicationError::InvalidRequest(_))
        ));
        drop(first);
        assert!(operations.begin(id).is_ok());
    }

    #[test]
    fn cancelling_one_operation_leaves_others_running() {
        let operations = RagOperations::default();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let first = operations.begin(a).expect("begin a");
        let second = operations.begin(b).expect("begin b");
        operations.cancel(a);
        assert!(first.cancellation.is_cancelled());
        assert!(!second.cancellation.is_cancelled());
    }
}
