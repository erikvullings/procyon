//! Automation recipes (task 0167): storage and validation, preflight, and the runner that turns
//! steps into ordinary operations.

mod conditions;
mod engine;
pub(crate) mod plan;
mod recipes;
mod rules;
mod runner;
mod triggers;

pub(crate) use engine::RuleEngine;
pub(crate) use rules::RuleStore;

pub(crate) use recipes::RecipeStore;
pub(crate) use runner::AutomationCoordinator;
