//! Wire types of the command palette's calculator (task 0570).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// An expression to evaluate, such as `5 km to miles`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CalculateRequestDto {
    /// At most 300 characters.
    pub expression: String,
}

/// The value of an expression.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CalculateResponseDto {
    /// As it is to be shown and copied.
    pub result: String,
}
