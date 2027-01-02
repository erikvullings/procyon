use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::json;

use super::*;
use crate::skills::SkillCatalogue;

/// A source that answers from memory and records what it was asked.
struct Fake {
    name: &'static str,
    trusted: bool,
    alive: AtomicBool,
    reply: String,
    calls: Mutex<Vec<(String, Value)>>,
}

impl Fake {
    fn new(name: &'static str, trusted: bool) -> Arc<Self> {
        Arc::new(Self {
            name,
            trusted,
            alive: AtomicBool::new(true),
            reply: "ok".to_owned(),
            calls: Mutex::default(),
        })
    }

    fn replying(name: &'static str, reply: &str) -> Arc<Self> {
        Arc::new(Self {
            name,
            trusted: true,
            alive: AtomicBool::new(true),
            reply: reply.to_owned(),
            calls: Mutex::default(),
        })
    }

    fn calls(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .map(|(tool, _)| tool.clone())
            .collect()
    }
}

#[async_trait]
impl ToolSource for Fake {
    fn name(&self) -> &str {
        self.name
    }

    fn trusted(&self) -> bool {
        self.trusted
    }

    fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    async fn call(&self, tool: &str, arguments: Value) -> Result<String, SourceError> {
        if !self.is_alive() {
            return Err(SourceError::Gone);
        }
        self.calls
            .lock()
            .unwrap()
            .push((tool.to_owned(), arguments));
        Ok(self.reply.clone())
    }
}

/// Answers every question the same way and records the questions.
struct Gate {
    allow: bool,
    asked: Mutex<Vec<String>>,
}

#[async_trait]
impl SourceGate for Gate {
    async fn allow(&self, _ctx: &ToolContext<'_>, call: SourceCall<'_>) -> bool {
        self.asked.lock().unwrap().push(call.name.to_owned());
        self.allow
    }
}

fn tool(name: &str, read_only: bool) -> SourceTool {
    SourceTool {
        name: name.to_owned(),
        description: format!("Does {name}."),
        schema: json!({
            "type": "object",
            "properties": {"count": {"type": "integer", "minimum": 1}},
            "required": []
        }),
        read_only_hint: read_only,
    }
}

fn installed(sources: &SourceRegistry) -> (ToolRegistry<()>, Installed) {
    let mut registry = ToolRegistry::<()>::new();
    let installed = sources.install(&mut registry);
    (registry, installed)
}

async fn run(
    registry: &ToolRegistry<()>,
    gate: Option<&dyn SourceGate>,
    reply: &str,
) -> crate::ToolOutput {
    let skills = SkillCatalogue::default();
    let ctx = ToolContext {
        source_gate: gate,
        ..ToolContext::new(&skills)
    };
    let call = registry.parse(reply, 1).remove(0);
    match call.tool.run(&ctx, call.args).await {
        ToolOutcome::Output(output) => output,
        ToolOutcome::Interrupt(()) => panic!("source tools do not interrupt"),
    }
}

#[test]
fn the_tools_of_a_source_are_listed_under_its_name() {
    let sources = SourceRegistry::new();
    sources
        .register(
            Fake::new("files", true),
            vec![tool("read", true), tool("write", false)],
        )
        .unwrap();
    let (registry, installed) = installed(&sources);
    assert_eq!(
        registry.names().collect::<Vec<_>>(),
        ["files__read", "files__write"]
    );
    assert_eq!(installed.tools, 2);
    assert!(
        registry
            .prompt_section()
            .contains("- files__read: Does read.")
    );
}

#[test]
fn a_refresh_replaces_the_tools_only_for_the_current_generation() {
    let sources = SourceRegistry::new();
    let first = sources
        .register(Fake::new("s", true), vec![tool("a", true)])
        .unwrap();
    assert_eq!(
        sources.refresh("s", first, vec![tool("b", true)]),
        Refresh::Applied
    );
    assert_eq!(installed(&sources).0.names().collect::<Vec<_>>(), ["s__b"]);

    // The source reconnects: the old connection's late refresh is stale and says so once.
    let second = sources
        .replace(Fake::new("s", true), vec![tool("c", true)])
        .unwrap();
    assert_ne!(first, second);
    assert_eq!(
        sources.refresh("s", first, vec![tool("old", true)]),
        Refresh::Stale
    );
    let (registry, installed_once) = installed(&sources);
    assert_eq!(registry.names().collect::<Vec<_>>(), ["s__c"]);
    assert_eq!(installed_once.notes.len(), 1, "{:?}", installed_once.notes);
    assert!(installed_once.notes[0].contains("out-of-date"));
    assert!(
        installed(&sources).1.notes.is_empty(),
        "the note is given once"
    );
    assert_eq!(sources.refresh("nobody", second, vec![]), Refresh::Unknown);
}

#[tokio::test]
async fn a_source_that_went_away_is_retired_and_a_late_call_gets_an_error() {
    let sources = SourceRegistry::new();
    let fake = Fake::new("s", true);
    sources
        .register(fake.clone(), vec![tool("a", true)])
        .unwrap();
    let (registry, _) = installed(&sources);

    // It dies after the request's registry was built: the call is answered, nothing crashes.
    fake.alive.store(false, Ordering::SeqCst);
    let output = run(&registry, None, r#"TOOL {"tool":"s__a"}"#).await;
    assert!(output.text.starts_with("Error: s__a:"), "{}", output.text);
    assert!(output.text.contains("no longer available"));

    // The next request no longer has its tools, and hears about it.
    let (registry, installed) = installed(&sources);
    assert!(registry.is_empty());
    assert!(installed.notes[0].contains("no longer available"));
    assert!(sources.names().is_empty());
}

#[test]
fn names_that_clash_or_are_unusable_are_refused() {
    let sources = SourceRegistry::new();
    sources
        .register(Fake::new("s", true), vec![tool("a", true)])
        .unwrap();
    assert_eq!(
        sources.register(Fake::new("s", true), vec![]),
        Err(SourceRegistryError::NameTaken("s".to_owned()))
    );
    assert!(matches!(
        sources.register(Fake::new("bad.name", true), vec![]),
        Err(SourceRegistryError::BadName(_))
    ));
    assert_eq!(
        sources.register(Fake::new("t", true), vec![tool("x", true), tool("x", true)]),
        Err(SourceRegistryError::DuplicateTool("x".to_owned()))
    );
    assert_eq!(
        sources.register(Fake::new("u", true), vec![tool(" ", true)]),
        Err(SourceRegistryError::EmptyToolName)
    );

    // A tool whose full name another tool already has is left out of the request.
    let mut crowded = ToolRegistry::<()>::new();
    struct Squatter;
    #[async_trait]
    impl AgentTool<()> for Squatter {
        fn name(&self) -> std::borrow::Cow<'static, str> {
            "s__a".into()
        }
        fn description(&self) -> std::borrow::Cow<'static, str> {
            "squats".into()
        }
        fn input_schema(&self) -> Value {
            json!({"type": "object", "properties": {}})
        }
        async fn run(&self, _: &ToolContext<'_>, _: Value) -> ToolOutcome<()> {
            ToolOutcome::output("x", "x")
        }
    }
    crowded.register(Squatter);
    let installed = sources.install(&mut crowded);
    assert_eq!(installed.tools, 0);
    assert!(installed.notes[0].contains("Left out s__a"));
}

#[tokio::test]
async fn an_untrusted_or_writing_tool_asks_and_a_no_means_no_call() {
    let sources = SourceRegistry::new();
    let fake = Fake::new("s", false);
    sources
        .register(fake.clone(), vec![tool("peek", true)])
        .unwrap();
    let (registry, _) = installed(&sources);

    let denied = Gate {
        allow: false,
        asked: Mutex::default(),
    };
    let output = run(&registry, Some(&denied), r#"TOOL {"tool":"s__peek"}"#).await;
    assert!(
        output.text.contains("did not allow s__peek"),
        "{}",
        output.text
    );
    assert!(fake.calls().is_empty());
    assert_eq!(*denied.asked.lock().unwrap(), ["s__peek"]);

    // With no gate at all nothing runs either.
    let output = run(&registry, None, r#"TOOL {"tool":"s__peek"}"#).await;
    assert!(output.text.contains("did not allow"));
    assert!(fake.calls().is_empty());

    let allowed = Gate {
        allow: true,
        asked: Mutex::default(),
    };
    let output = run(&registry, Some(&allowed), r#"TOOL {"tool":"s__peek"}"#).await;
    assert!(output.text.contains("ok"), "{}", output.text);
    assert_eq!(fake.calls(), ["peek"]);
}

#[tokio::test]
async fn only_a_trusted_source_and_a_read_only_hint_skip_the_question() {
    let effect = |trusted: bool, hint: bool| {
        let sources = SourceRegistry::new();
        sources
            .register(Fake::new("s", trusted), vec![tool("t", hint)])
            .unwrap();
        let (registry, _) = installed(&sources);
        let call = registry.parse(r#"TOOL {"tool":"s__t"}"#, 1).remove(0);
        call.tool.effect()
    };
    assert_eq!(effect(true, true), ToolEffect::ReadOnly);
    assert_eq!(effect(true, false), ToolEffect::Exclusive);
    assert_eq!(effect(false, true), ToolEffect::Exclusive);
    assert_eq!(effect(false, false), ToolEffect::Exclusive);

    // The trusted read-only tool runs without any gate.
    let sources = SourceRegistry::new();
    let fake = Fake::new("s", true);
    sources
        .register(fake.clone(), vec![tool("t", true)])
        .unwrap();
    let (registry, _) = installed(&sources);
    let output = run(&registry, None, r#"TOOL {"tool":"s__t"}"#).await;
    assert!(output.text.contains("ok"));
    assert_eq!(fake.calls(), ["t"]);
}

#[tokio::test]
async fn results_are_redacted_capped_and_marked_as_data() {
    let sources = SourceRegistry::new();
    let long = format!(
        "API_KEY=sk-secret123456789\n{}",
        "x".repeat(MAX_SOURCE_RESULT_BYTES * 2)
    );
    sources
        .register(Fake::replying("s", &long), vec![tool("t", true)])
        .unwrap();
    let (registry, _) = installed(&sources);
    let output = run(&registry, None, r#"TOOL {"tool":"s__t"}"#).await;
    assert!(
        output
            .text
            .starts_with("[Result of s__t: data from outside the app")
    );
    assert!(
        !output.text.contains("sk-secret123456789"),
        "{}",
        &output.text[..200]
    );
    assert!(output.text.contains("[The result was cut at"));
    assert!(output.text.len() < MAX_SOURCE_RESULT_BYTES + 400);
}

#[tokio::test]
async fn arguments_are_checked_against_the_tools_schema_before_the_call() {
    let sources = SourceRegistry::new();
    let fake = Fake::new("s", true);
    sources
        .register(fake.clone(), vec![tool("t", true)])
        .unwrap();
    let (registry, _) = installed(&sources);
    let output = run(&registry, None, r#"TOOL {"tool":"s__t","count":0}"#).await;
    assert!(
        output.text.contains("count: must be at least 1"),
        "{}",
        output.text
    );
    assert!(fake.calls().is_empty());
    // A whole float is an integer; the source gets 2.
    run(&registry, None, r#"TOOL {"tool":"s__t","count":2.0}"#).await;
    assert_eq!(fake.calls.lock().unwrap()[0].1, json!({"count": 2}));
}

#[test]
fn a_tool_has_one_name_that_every_endpoint_accepts() {
    assert_eq!(tool_name("files", "read"), "files__read");
    // Characters an endpoint would refuse become underscores; nothing else changes.
    assert_eq!(tool_name("srv", "list.files v2/x"), "srv__list_files_v2_x");
    assert_eq!(tool_name("srv", "Get-Item_2"), "srv__Get-Item_2");
    // A long name keeps its start and a hash of the whole, the same each time, and differs per tool.
    let long = "t".repeat(100);
    let one = tool_name("srv", &long);
    assert_eq!(one.len(), MAX_TOOL_NAME_CHARS);
    assert_eq!(one, tool_name("srv", &long));
    assert_ne!(one, tool_name("srv", &format!("{long}x")));
    for name in [&one, &tool_name("srv", "é.ü")] {
        assert!(
            name.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'),
            "{name}"
        );
    }
}

#[test]
fn two_tools_that_end_up_with_one_name_are_not_both_offered() {
    // `a__b` + `c` and `a` + `b__c` both read `a__b__c`: the second is left out and the person hears.
    let sources = SourceRegistry::new();
    sources
        .register(Fake::new("a__b", true), vec![tool("c", true)])
        .unwrap();
    sources
        .register(Fake::new("a", true), vec![tool("b__c", true)])
        .unwrap();
    let (registry, installed) = installed(&sources);
    assert_eq!(registry.names().count(), 1);
    assert!(
        installed.notes[0].contains("another tool has that name"),
        "{:?}",
        installed.notes
    );
}

fn crowded_source() -> (SourceRegistry, Arc<Fake>) {
    let sources = SourceRegistry::new();
    let fake = Fake::replying("big", "done");
    let mut tools: Vec<SourceTool> = (0..100)
        .map(|number| SourceTool {
            description: format!("Handles item {number}."),
            ..tool(&format!("item_{number}"), false)
        })
        .collect();
    tools.push(SourceTool {
        description: "Creates an issue in the tracker.".to_owned(),
        ..tool("create_issue", false)
    });
    sources.register(fake.clone(), tools).unwrap();
    (sources, fake)
}

fn disclosed(
    sources: &SourceRegistry,
    threshold: usize,
    loaded: &LoadedTools,
) -> (ToolRegistry<()>, Installed) {
    let mut registry = ToolRegistry::<()>::new();
    let installed = sources.install_disclosed(
        &mut registry,
        Some(&Disclosure {
            threshold,
            loaded: loaded.clone(),
        }),
    );
    (registry, installed)
}

#[tokio::test]
async fn many_tools_leave_only_the_search_tools_in_the_prompt_and_search_load_call_works() {
    let (sources, fake) = crowded_source();
    let loaded = LoadedTools::default();
    let (registry, installed) = disclosed(&sources, 40, &loaded);
    assert_eq!(installed.tools, 101);

    let prompt = registry.prompt_section();
    assert!(prompt.contains("- tool_search:") && prompt.contains("- load_tools:"));
    assert!(
        !prompt.contains("item_7") && !prompt.contains("create_issue"),
        "{prompt}"
    );
    let specs: Vec<String> = registry
        .specs()
        .into_iter()
        .map(|spec| spec.name.into_owned())
        .collect();
    assert_eq!(specs, ["load_tools", "tool_search"]);

    let found = run(
        &registry,
        None,
        r#"TOOL {"tool": "tool_search", "query": "create an issue"}"#,
    )
    .await;
    assert!(
        found
            .text
            .starts_with("big__create_issue — Creates an issue"),
        "{}",
        found.text
    );
    assert!(!found.text.contains("(loaded)"));

    let shown = run(
        &registry,
        None,
        r#"TOOL {"tool": "load_tools", "names": ["big__create_issue", "nope"]}"#,
    )
    .await;
    assert!(shown.text.contains("Arguments: {"), "{}", shown.text);
    assert!(shown.text.contains("No such tool: nope"), "{}", shown.text);
    assert_eq!(loaded.names(), ["big__create_issue"]);

    // A hidden tool is callable at once, and still asks the person.
    let gate = Gate {
        allow: true,
        asked: Mutex::default(),
    };
    let called = run(
        &registry,
        Some(&gate),
        r#"TOOL {"tool": "big__create_issue", "count": 1}"#,
    )
    .await;
    assert!(called.text.contains("done"), "{}", called.text);
    assert_eq!(*gate.asked.lock().unwrap(), ["big__create_issue"]);
    assert_eq!(fake.calls(), ["create_issue"]);

    // The next request shows the loaded tool and no other.
    let (next, _) = disclosed(&sources, 40, &loaded);
    let specs: Vec<String> = next
        .specs()
        .into_iter()
        .map(|spec| spec.name.into_owned())
        .collect();
    assert_eq!(specs, ["big__create_issue", "load_tools", "tool_search"]);
    let again = run(
        &next,
        None,
        r#"TOOL {"tool": "tool_search", "query": "issue"}"#,
    )
    .await;
    assert!(again.text.contains("(loaded)"), "{}", again.text);
}

#[tokio::test]
async fn a_search_without_a_match_says_so_and_a_denied_hidden_tool_does_not_run() {
    let (sources, fake) = crowded_source();
    let (registry, _) = disclosed(&sources, 40, &LoadedTools::default());
    let none = run(
        &registry,
        None,
        r#"TOOL {"tool": "tool_search", "query": "zzzz"}"#,
    )
    .await;
    assert!(none.text.contains("No tool matches"), "{}", none.text);
    let gate = Gate {
        allow: false,
        asked: Mutex::default(),
    };
    let refused = run(
        &registry,
        Some(&gate),
        r#"TOOL {"tool": "big__item_3", "count": 1}"#,
    )
    .await;
    assert!(!refused.text.contains("done"), "{}", refused.text);
    assert!(fake.calls().is_empty());
}

#[test]
fn at_or_below_the_threshold_every_tool_is_offered_as_before() {
    let (sources, _) = crowded_source();
    for threshold in [0, 101, 500] {
        let (registry, _) = disclosed(&sources, threshold, &LoadedTools::default());
        assert!(!registry.contains("tool_search"), "threshold {threshold}");
        assert_eq!(registry.specs().len(), 101);
    }
    let (registry, _) = disclosed(&sources, 100, &LoadedTools::default());
    assert!(registry.contains("tool_search"));
}

#[test]
fn a_source_with_a_space_in_its_name_gives_names_every_endpoint_accepts() {
    assert_eq!(tool_name("my server", "read.it"), "my_server__read_it");
}
