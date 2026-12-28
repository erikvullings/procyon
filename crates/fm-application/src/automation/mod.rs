//! Automation recipes (task 0167): storage and validation, preflight, and the runner that turns
//! steps into ordinary operations.

mod plan;
mod recipes;
mod runner;

pub(crate) use recipes::RecipeStore;
pub(crate) use runner::AutomationCoordinator;
