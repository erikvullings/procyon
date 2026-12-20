use serde_json::json;

use super::*;
use crate::skills::SkillCatalogue;
use crate::tool::{AgentTool, Typed};

#[derive(Debug, PartialEq)]
struct Asked(Question);

impl From<Question> for Asked {
    fn from(question: Question) -> Self {
        Self(question)
    }
}

async fn ask(args: serde_json::Value) -> ToolOutcome<Asked> {
    let skills = SkillCatalogue::default();
    AgentTool::<Asked>::run(&Typed(AskPerson), &ToolContext::new(&skills), args).await
}

#[tokio::test]
async fn a_question_stops_the_turn_with_its_options() {
    let outcome =
        ask(json!({"question": "  Which config?  ", "options": ["a.toml", " b.toml ", ""]})).await;
    assert_eq!(
        outcome,
        ToolOutcome::Interrupt(Asked(Question {
            text: "Which config?".into(),
            options: vec!["a.toml".into(), "b.toml".into()],
        }))
    );
    let open = ask(json!({"question": "What should it be called?"})).await;
    assert_eq!(
        open,
        ToolOutcome::Interrupt(Asked(Question {
            text: "What should it be called?".into(),
            options: vec![]
        }))
    );
}

#[tokio::test]
async fn an_empty_question_and_too_many_options_are_sent_back() {
    assert!(
        ask(json!({"question": "  "}))
            .await
            .expect_text()
            .contains("give `question`")
    );
    let many = ask(json!({"question": "?", "options": ["1", "2", "3", "4", "5"]})).await;
    assert!(many.expect_text().contains("at most 4 options"));
}

#[tokio::test]
async fn long_text_is_cut() {
    let outcome = ask(json!({"question": "q".repeat(5000), "options": ["o".repeat(1000)]})).await;
    let ToolOutcome::Interrupt(Asked(question)) = outcome else {
        panic!("expected a question")
    };
    assert_eq!(question.text.chars().count(), 600);
    assert_eq!(question.options[0].chars().count(), 120);
}

#[test]
fn prose_numbers_the_options() {
    let question = Question {
        text: "Which?".into(),
        options: vec!["x".into(), "y".into()],
    };
    assert_eq!(
        question.as_prose(),
        "Which?\n\n1. x\n2. y\n\nAnswer with a number, or in your own words."
    );
    assert_eq!(
        Question {
            text: "Name?".into(),
            options: vec![]
        }
        .as_prose(),
        "Name?"
    );
}

#[test]
fn the_pack_registers_the_tool_and_it_asks_nobody_for_permission() {
    use crate::packs::{AskPersonPack, PackPolicy, ToolPack as _};
    let mut registry = crate::ToolRegistry::<Asked>::new();
    AskPersonPack.install(&mut registry, &PackPolicy::default());
    assert!(registry.names().any(|name| name == "ask_person"));
}
