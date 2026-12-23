//! The plan board and its tools (task 0396): a todo list the model keeps for long tasks, and plan
//! mode's ending, a plan the person approves before anything is changed.
//!
//! The board belongs to the host's conversation or session, so it outlives a request. Hosts put
//! [`PlanBoard::prompt_section`] in the system prompt, which is how the plan and the todo list
//! survive compaction of the conversation.

use std::sync::{Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::policy::{PermissionRequest, ToolClass};
use crate::tool::{ToolContext, ToolEffect, ToolOutcome, TypedTool};

/// Most items on the todo list.
pub(crate) const MAX_TODOS: usize = 40;
/// Longest todo item, in characters.
pub(crate) const MAX_TODO_CHARS: usize = 200;
/// Longest plan, in bytes.
pub(crate) const MAX_PLAN_BYTES: usize = 32 * 1024;

/// Where one todo item stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TodoStatus {
    /// Not started.
    #[default]
    Pending,
    /// Being worked on now.
    InProgress,
    /// Done.
    Completed,
}

/// One item of the todo list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TodoItem {
    /// What to do, in a short imperative sentence.
    pub content: String,
    /// Where it stands.
    #[serde(default)]
    pub status: TodoStatus,
}

#[derive(Debug, Default)]
struct Inner {
    todos: Vec<TodoItem>,
    plan: Option<String>,
    approved: bool,
}

/// The todo list and approved plan of one conversation or session.
#[derive(Debug, Default)]
pub struct PlanBoard {
    inner: Mutex<Inner>,
}

impl PlanBoard {
    /// An empty board.
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The todo list, in order.
    pub fn todos(&self) -> Vec<TodoItem> {
        self.lock().todos.clone()
    }

    /// Replaces the todo list.
    pub fn set_todos(&self, todos: Vec<TodoItem>) {
        self.lock().todos = todos;
    }

    /// The plan the person approved, if any.
    pub fn plan(&self) -> Option<String> {
        self.lock().plan.clone()
    }

    /// Records an approved plan; the rest of this turn may change things.
    pub fn approve(&self, plan: String) {
        let mut inner = self.lock();
        inner.plan = Some(plan);
        inner.approved = true;
    }

    /// Whether a plan was approved during this turn.
    pub fn is_approved(&self) -> bool {
        self.lock().approved
    }

    /// Starts a request: an approval lasts for the turn it was given in.
    pub fn begin_turn(&self) {
        self.lock().approved = false;
    }

    /// The todo list as a checklist, one item a line.
    pub fn render_todos(&self) -> String {
        render(&self.lock().todos)
    }

    /// The items still to do: pending or in progress, in list order (task 0471).
    pub fn open_items(&self) -> Vec<String> {
        self.todos()
            .into_iter()
            .filter(|item| item.status != TodoStatus::Completed)
            .map(|item| item.content)
            .collect()
    }

    /// The approved plan and the todo list, for the system prompt; empty when there are neither.
    pub fn prompt_section(&self) -> String {
        let inner = self.lock();
        let mut text = String::new();
        if let Some(plan) = &inner.plan {
            text.push_str("The plan the person approved:\n");
            text.push_str(plan);
        }
        if !inner.todos.is_empty() {
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str("Your todo list (keep it current with the todo tool):\n");
            text.push_str(&render(&inner.todos));
        }
        text
    }
}

fn render(todos: &[TodoItem]) -> String {
    todos
        .iter()
        .map(|item| {
            let mark = match item.status {
                TodoStatus::Pending => "[ ]",
                TodoStatus::InProgress => "[~]",
                TodoStatus::Completed => "[x]",
            };
            format!("{mark} {}", item.content)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Arguments of `todo`.
#[derive(Debug, Deserialize, JsonSchema)]
pub(crate) struct TodoArgs {
    /// The whole list, in order; it replaces the one before. Mark one item `in_progress` while
    /// you work on it and `completed` when it is done.
    todos: Vec<TodoItem>,
}

/// Keeps the todo list of a long task, shown to the person as it changes.
pub(crate) struct Todo;

#[async_trait]
impl<I: Send + 'static> TypedTool<I> for Todo {
    type Args = TodoArgs;

    fn name(&self) -> &'static str {
        "todo"
    }

    fn description(&self) -> &'static str {
        "Keeps a todo list the person follows, for work with several different stages, such as \
         investigate, change, test. Do not use it for one change, or for the same change to many \
         files. Send the whole list, in order, with one item in_progress, and only when a stage \
         ends, not after each file or call."
    }

    /// The list is shared state, so calls do not run side by side; the tool changes nothing else,
    /// so every mode allows it.
    fn effect(&self) -> ToolEffect {
        ToolEffect::Exclusive
    }

    fn class(&self) -> ToolClass {
        ToolClass::Read
    }

    async fn run_typed(&self, ctx: &ToolContext<'_>, args: TodoArgs) -> ToolOutcome<I> {
        const STEP: &str = "Todo list";
        let Some(board) = ctx.plan else {
            return ToolOutcome::error(STEP, "a todo list is not available here.");
        };
        if args.todos.len() > MAX_TODOS {
            return ToolOutcome::error(STEP, format!("keep the list to {MAX_TODOS} items."));
        }
        let mut todos = args.todos;
        for item in &mut todos {
            item.content = item.content.trim().chars().take(MAX_TODO_CHARS).collect();
        }
        if todos.iter().any(|item| item.content.is_empty()) {
            return ToolOutcome::error(STEP, "an item has no text.");
        }
        let done = todos
            .iter()
            .filter(|item| item.status == TodoStatus::Completed)
            .count();
        let total = todos.len();
        board.set_todos(todos);
        ToolOutcome::output(
            format!("{STEP}: {done} of {total} done\n{}", board.render_todos()),
            format!("Todo list updated: {done} of {total} done."),
        )
    }
}

/// Arguments of `complete`.
#[derive(Debug, Deserialize, JsonSchema)]
pub(crate) struct CompleteArgs {
    /// A short summary of what was done.
    summary: String,
}

/// Lets the model say a multi-step task is done (task 0471). A reply without calls after tool
/// work then needs no nudge; without this call it gets one.
pub(crate) struct Complete;

#[async_trait]
impl<I: Send + 'static> TypedTool<I> for Complete {
    type Args = CompleteArgs;

    fn name(&self) -> &'static str {
        "complete"
    }

    fn description(&self) -> &'static str {
        "Call this when the whole task is done, with a short summary of the result, and then give \
         the final answer. Do not call it while steps are left."
    }

    fn effect(&self) -> ToolEffect {
        ToolEffect::Exclusive
    }

    fn class(&self) -> ToolClass {
        ToolClass::Read
    }

    async fn run_typed(&self, _ctx: &ToolContext<'_>, args: CompleteArgs) -> ToolOutcome<I> {
        ToolOutcome::output(
            "Task complete",
            format!(
                "Recorded: {}. Now give the final answer.",
                args.summary.trim()
            ),
        )
    }
}

/// Arguments of `exit_plan_mode`.
#[derive(Debug, Deserialize, JsonSchema)]
pub(crate) struct ExitPlanArgs {
    /// The plan, in Markdown: what you will change and how, in order. The person reads it.
    plan: String,
}

/// Ends plan mode with a plan the person approves.
pub(crate) struct ExitPlanMode;

#[async_trait]
impl<I: Send + 'static> TypedTool<I> for ExitPlanMode {
    type Args = ExitPlanArgs;

    fn name(&self) -> &'static str {
        "exit_plan_mode"
    }

    fn description(&self) -> &'static str {
        "Plan mode is on: you may only read. When you have investigated enough, call this with \
         your plan; the person approves it or sends you back to revise it. Nothing changes \
         before they approve."
    }

    fn effect(&self) -> ToolEffect {
        ToolEffect::Exclusive
    }

    /// Asks the person itself, whatever the mode.
    fn class(&self) -> ToolClass {
        ToolClass::Read
    }

    async fn run_typed(&self, ctx: &ToolContext<'_>, args: ExitPlanArgs) -> ToolOutcome<I> {
        const STEP: &str = "Plan";
        let (Some(board), Some(gate)) = (ctx.plan, ctx.permission_gate) else {
            return ToolOutcome::error(STEP, "plans cannot be approved here.");
        };
        let plan = args.plan.trim();
        if plan.is_empty() || plan.len() > MAX_PLAN_BYTES {
            return ToolOutcome::error(
                STEP,
                format!("give a plan of at most {MAX_PLAN_BYTES} bytes."),
            );
        }
        let shown = Value::String(plan.to_owned());
        let request = PermissionRequest {
            tool: "exit_plan_mode",
            subjects: &[],
            arguments: &shown,
        };
        if gate.allow(ctx, request).await {
            board.approve(plan.to_owned());
            ToolOutcome::output(
                "Plan approved",
                "The person approved the plan. Plan mode is over: carry it out now, keeping the \
                 todo list current.",
            )
        } else {
            ToolOutcome::error(
                "Plan not approved",
                "the person did not approve the plan. Do not start. Wait for their next message \
                 and revise the plan.",
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use serde_json::json;

    use super::*;
    use crate::policy::PermissionGate;
    use crate::skills::SkillCatalogue;
    use crate::tool::{AgentTool, Typed};

    struct Gate(bool, AtomicBool);

    #[async_trait]
    impl PermissionGate for Gate {
        async fn allow(&self, _: &ToolContext<'_>, request: PermissionRequest<'_>) -> bool {
            assert_eq!(request.arguments, &json!("1. Do it"));
            self.1.store(true, Ordering::SeqCst);
            self.0
        }
    }

    fn step(outcome: ToolOutcome<()>) -> String {
        match outcome {
            ToolOutcome::Output(output) => format!("{}|{}", output.step, output.text),
            ToolOutcome::Interrupt(()) => "interrupt".into(),
        }
    }

    #[tokio::test]
    async fn the_todo_list_is_replaced_shown_and_part_of_the_prompt() {
        let board = PlanBoard::new();
        let skills = SkillCatalogue::default();
        let mut ctx = ToolContext::new(&skills);
        ctx.plan = Some(&board);
        let out = Typed(Todo)
            .run(
                &ctx,
                json!({"todos": [
                    {"content": "Read it", "status": "completed"},
                    {"content": "Fix it", "status": "in_progress"},
                    {"content": "Test it"}]}),
            )
            .await;
        let text = step(out);
        assert!(text.starts_with("Todo list: 1 of 3 done\n[x] Read it\n[~] Fix it\n[ ] Test it|"));
        assert!(board.prompt_section().contains("[~] Fix it"));
        let blank = Typed(Todo)
            .run(&ctx, json!({"todos": [{"content": " "}]}))
            .await;
        assert!(step(blank).contains("no text"));
        assert_eq!(board.todos().len(), 3);
    }

    #[tokio::test]
    async fn a_plan_is_approved_by_the_person_or_sent_back() {
        for (yes, expected) in [(true, "approved the plan"), (false, "did not approve")] {
            let board = PlanBoard::new();
            let gate = Gate(yes, AtomicBool::new(false));
            let skills = SkillCatalogue::default();
            let mut ctx = ToolContext::new(&skills);
            ctx.plan = Some(&board);
            ctx.permission_gate = Some(&gate);
            let out = Typed(ExitPlanMode)
                .run(&ctx, json!({"plan": "1. Do it"}))
                .await;
            assert!(step(out).contains(expected));
            assert!(gate.1.load(Ordering::SeqCst));
            assert_eq!(board.is_approved(), yes);
            assert_eq!(board.plan().is_some(), yes);
            board.begin_turn();
            assert!(!board.is_approved());
        }
    }

    #[tokio::test]
    async fn without_a_board_the_model_is_told() {
        let skills = SkillCatalogue::default();
        let ctx = ToolContext::new(&skills);
        let out = Typed(Todo).run(&ctx, json!({"todos": []})).await;
        assert!(step(out).contains("not available"));
    }
}
