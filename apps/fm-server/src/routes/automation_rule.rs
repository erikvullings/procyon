//! Thin REST adapter for automation rules (task 0533).

use axum::{
    Json,
    extract::{Extension, Path, State},
    http::StatusCode,
};
use fm_transport_dto::{
    ApplicationErrorDto, AutomationRuleDto, ImportRulesRequestDto, RuleActivityDto, RuleDryRunDto,
    RuleTriggerDto,
};
use tower_http::request_id::RequestId;
use uuid::Uuid;

use crate::{
    error::{ApiError, extract_request_id, require_within_roots},
    state::AppState,
};

/// A rule may only watch inside the accessible roots; what it then touches is checked as it runs.
fn require_trigger_within_roots(
    state: &AppState,
    rule: &AutomationRuleDto,
    correlation_id: Uuid,
) -> Result<(), ApiError> {
    match &rule.trigger {
        RuleTriggerDto::Folder { folder, .. } | RuleTriggerDto::Schedule { folder, .. } => {
            require_within_roots(folder, &state.accessible_roots, correlation_id)
        }
        RuleTriggerDto::VolumeMounted { .. } | RuleTriggerDto::OperationCompleted { .. } => Ok(()),
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/automation-rules",
    operation_id = "listRules",
    responses((status = 200, description = "The stored rules", body = Vec<AutomationRuleDto>))
)]
pub(crate) async fn list_rules(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
) -> Result<Json<Vec<AutomationRuleDto>>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    state
        .service
        .list_rules()
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    put,
    path = "/api/v1/automation-rules",
    operation_id = "saveRule",
    request_body = AutomationRuleDto,
    responses(
        (status = 200, description = "The stored rule", body = AutomationRuleDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn save_rule(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(rule): Json<AutomationRuleDto>,
) -> Result<Json<AutomationRuleDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    require_trigger_within_roots(&state, &rule, correlation_id)?;
    state
        .service
        .save_rule(rule)
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    delete,
    path = "/api/v1/automation-rules/{ruleId}",
    operation_id = "deleteRule",
    params(("ruleId" = Uuid, Path, description = "The rule")),
    responses((status = 204, description = "The rule is gone"))
)]
pub(crate) async fn delete_rule(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(rule_id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    state
        .service
        .delete_rule(rule_id)
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/automation-rules/import",
    operation_id = "importRules",
    request_body = ImportRulesRequestDto,
    responses(
        (status = 200, description = "The added rules, disabled", body = Vec<AutomationRuleDto>),
        (status = 400, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn import_rules(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ImportRulesRequestDto>,
) -> Result<Json<Vec<AutomationRuleDto>>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    state
        .service
        .import_rules(&request.document)
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/automation-rules/dry-run",
    operation_id = "dryRunRule",
    request_body = AutomationRuleDto,
    responses(
        (status = 200, description = "What the rule would do now", body = RuleDryRunDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn dry_run_rule(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(rule): Json<AutomationRuleDto>,
) -> Result<Json<RuleDryRunDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    require_trigger_within_roots(&state, &rule, correlation_id)?;
    state
        .service
        .dry_run_rule(rule)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    get,
    path = "/api/v1/automation-rules/activity",
    operation_id = "ruleActivity",
    responses((status = 200, description = "What rules did, newest first", body = Vec<RuleActivityDto>))
)]
pub(crate) async fn rule_activity(State(state): State<AppState>) -> Json<Vec<RuleActivityDto>> {
    Json(state.service.rule_activity())
}
