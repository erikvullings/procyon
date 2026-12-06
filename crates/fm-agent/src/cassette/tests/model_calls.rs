//! Cassettes of model calls rather than turns (task 0410): each exchange is keyed by the role and
//! the request that was sent.

use serde_json::json;

use super::*;

fn exchange(role: &str, system: &str, user: &str, reply: &str) -> Exchange {
    Exchange {
        messages: vec![Message::User(user.to_owned())],
        reply: reply.to_owned(),
        role: Some(role.to_owned()),
        system_prompt: Some(system.to_owned()),
        ..Exchange::default()
    }
}

fn key<'a>(role: &'a str, system: &'a str, messages: &'a [Message]) -> RequestKey<'a> {
    RequestKey {
        role,
        system_prompt: system,
        tools: None,
        messages,
    }
}

fn cassette() -> Cassette {
    let mut cassette = Cassette::new("");
    cassette.exchanges = vec![
        exchange("chat", "main", "question", "reply one"),
        exchange("chat", "side", "summarise a.txt", "a summary"),
        exchange("chat", "main", "question", "reply two"),
    ];
    cassette
}

#[test]
fn a_request_finds_the_first_unused_exchange_that_sent_the_same_thing() {
    let cassette = cassette();
    let question = [Message::User("question".to_owned())];
    let mut used = vec![false; 3];
    assert_eq!(
        cassette.find_call(&used, &key("chat", "main", &question)),
        Ok(0)
    );
    used[0] = true;
    // The same request again is the next recording of it.
    assert_eq!(
        cassette.find_call(&used, &key("chat", "main", &question)),
        Ok(2)
    );
    let side = [Message::User("summarise a.txt".to_owned())];
    assert_eq!(
        cassette.find_call(&used, &key("chat", "side", &side)),
        Ok(1)
    );
}

#[test]
fn the_order_of_requests_does_not_matter() {
    let cassette = cassette();
    let side = [Message::User("summarise a.txt".to_owned())];
    let used = vec![false; 3];
    assert_eq!(
        cassette.find_call(&used, &key("chat", "side", &side)),
        Ok(1)
    );
}

#[test]
fn a_changed_system_prompt_names_the_difference() {
    let cassette = cassette();
    let question = [Message::User("question".to_owned())];
    let used = vec![true, true, true];
    let detail = cassette
        .find_call(&used, &key("chat", "main", &question))
        .unwrap_err();
    assert!(
        detail.contains("every recorded exchange was used"),
        "{detail}"
    );
    let used = vec![false; 3];
    let detail = cassette
        .find_call(&used, &key("chat", "main, changed", &question))
        .unwrap_err();
    assert!(detail.contains("system prompt changed"), "{detail}");
    assert!(detail.contains("main, changed"), "{detail}");
}

#[test]
fn a_changed_message_or_tool_list_is_reported_with_an_excerpt() {
    let cassette = cassette();
    let used = vec![false; 3];
    let other = [Message::User("another question".to_owned())];
    let detail = cassette
        .find_call(&used, &key("chat", "main", &other))
        .unwrap_err();
    assert!(detail.contains("message 0 changed"), "{detail}");
    assert!(detail.contains("another question"), "{detail}");
    let question = [Message::User("question".to_owned())];
    let tools = json!([{"name": "read_file"}]);
    let detail = cassette
        .find_call(
            &used,
            &RequestKey {
                tools: Some(&tools),
                ..key("chat", "main", &question)
            },
        )
        .unwrap_err();
    assert!(detail.contains("tool list changed"), "{detail}");
}

#[test]
fn a_role_nothing_was_recorded_for_is_said_so() {
    let cassette = cassette();
    let used = vec![false; 3];
    let question = [Message::User("question".to_owned())];
    let detail = cassette
        .find_call(&used, &key("image", "main", &question))
        .unwrap_err();
    assert!(detail.contains("no exchange of role image"), "{detail}");
}

#[test]
fn a_model_call_cassette_round_trips_and_keeps_what_the_replay_needs() {
    let mut original = cassette();
    original.native_tools = Some(true);
    original.context_window = Some(32_768);
    original.exchanges[0].usage = Some(crate::TokenUsage {
        input: 10,
        output: 2,
        cached: 1,
    });
    original.exchanges[0].tools = Some(json!([{"name": "read_file"}]));
    let read = Cassette::from_json(&original.to_json().unwrap()).unwrap();
    assert_eq!(read, original);
    assert_eq!(read.version, CASSETTE_VERSION);
}

#[test]
fn a_version_1_cassette_still_reads() {
    let json = r#"{"version": 1, "prompt": "p", "exchanges": [
        {"messages": [{"user": "hi"}], "reply": "ok"}]}"#;
    let cassette = Cassette::from_json(json).unwrap();
    assert_eq!(cassette.version, 1);
    assert_eq!(cassette.exchanges[0].reply, "ok");
    assert_eq!(cassette.exchanges[0].role, None);
    assert_eq!(cassette.native_tools, None);
}

#[test]
fn a_model_call_that_holds_a_secret_is_not_written() {
    let mut cassette = cassette();
    cassette.exchanges[1].reply =
        "key sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789".to_owned();
    assert!(matches!(
        cassette.to_json(),
        Err(CassetteError::Secret { .. })
    ));
}
