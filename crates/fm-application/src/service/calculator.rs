//! The `FileManagerService` capability of the command palette's calculator.

use super::*;

impl FileManagerService {
    /// Evaluates an expression with units, offline (task 0570).
    pub async fn calculate(
        &self,
        request: fm_transport_dto::CalculateRequestDto,
    ) -> Result<fm_transport_dto::CalculateResponseDto, ApplicationError> {
        let result = crate::calculator::evaluate(request.expression).await?;
        Ok(fm_transport_dto::CalculateResponseDto { result })
    }
}
