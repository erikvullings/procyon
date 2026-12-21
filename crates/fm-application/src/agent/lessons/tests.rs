use std::collections::VecDeque;
use std::path::Path;
use std::sync::Mutex as StdMutex;

use sendril_agent::OnPrompt;
use serde_json::json;
use tempfile::TempDir;

use super::*;
use crate::agent::notes::{test_location, test_registry};

/// Answers the side calls from a script and records what it was asked.
struct FakeModel {
    replies: StdMutex<VecDeque<Result<String, SideModelError>>>,
    seen: StdMutex<Vec<(String, String)>>,
}

impl FakeModel {
    fn new(replies: &[&str]) -> Arc<Self> {
        Arc::new(Self {
            replies: StdMutex::new(
                replies
                    .iter()
                    .map(|reply| Ok((*reply).to_owned()))
                    .collect(),
            ),
            seen: StdMutex::default(),
        })
    }

    fn calls(&self) -> Vec<(String, String)> {
        self.seen.lock().unwrap().clone()
    }
}

#[async_trait]
impl SideModel for FakeModel {
    fn input_bytes(&self) -> usize {
        4096
    }

    async fn complete(&self, system: &str, prompt: &str) -> Result<String, SideModelError> {
        self.seen
            .lock()
            .unwrap()
            .push((system.to_owned(), prompt.to_owned()));
        self.replies
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Err(SideModelError("no more replies".to_owned())))
    }
}

struct Fixture {
    notes: TempDir,
    data: TempDir,
    settings: Arc<Mutex<Settings>>,
    lessons: Arc<Lessons>,
}

fn fixture(on: bool, auto: bool, model: Option<Arc<dyn SideModel>>) -> Fixture {
    let notes = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let settings = Arc::new(Mutex::new(Settings {
        notes_root: Some(test_location(notes.path())),
        agent_lessons: on,
        agent_lessons_auto_activate: auto,
        ..Settings::default()
    }));
    let lessons = Arc::new(
        Lessons::new(test_registry(), Arc::clone(&settings), data.path(), model).without_trash(),
    );
    Fixture {
        notes,
        data,
        settings,
        lessons,
    }
}

fn lesson(tool: Option<&str>, when: &str, do_: &str, status: LessonStatus) -> Lesson {
    Lesson {
        when: when.to_owned(),
        do_: do_.to_owned(),
        tool: tool.map(str::to_owned),
        status,
        source: LessonSource::Recovery,
        created: "2026-12-01".to_owned(),
        uses: 0,
        successes: 0,
    }
}

fn lesson_files(notes: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(notes.join(LESSONS_FOLDER)) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn input(
    tool: &str,
    arguments: serde_json::Value,
    outcome: RecoveryOutcome,
    error: &str,
) -> RecoveryInput {
    RecoveryInput {
        tool: tool.to_owned(),
        arguments,
        outcome,
        error_text: error.to_owned(),
    }
}

/// A scripted turn: `read_file` fails on a made-up path, then works.
fn recovery_turn() -> (Vec<RecoveryInput>, Vec<TurnSignal>) {
    let calls = vec![
        input(
            "read_file",
            json!({"path": "nots.txt"}),
            RecoveryOutcome::ToolError { category: "failed" },
            "Error: nots.txt is not available",
        ),
        input(
            "read_file",
            json!({"path": "notes.txt"}),
            RecoveryOutcome::Ok,
            "",
        ),
    ];
    let signals = vec![
        TurnSignal::ToolError {
            tool: "read_file".to_owned(),
            category: "failed",
        },
        TurnSignal::Ok {
            tool: "read_file".to_owned(),
        },
        TurnSignal::TurnEnd { kind: "answer" },
    ];
    (calls, signals)
}

const DRAFT: &str = r#"{"when":"a file name is a guess","do":"list the folder before reading a file","tool":"read_file"}"#;

#[tokio::test]
async fn the_writer_stays_inert_while_disabled() {
    let model = FakeModel::new(&[DRAFT]);
    let fixture = fixture(false, false, Some(model.clone()));
    let (calls, signals) = recovery_turn();
    fixture.lessons.after_turn(
        fixture.lessons.begin_turn(vec!["read_file".into()]).await,
        &calls,
        signals,
    );
    fixture.lessons.idle().await;
    assert!(model.calls().is_empty(), "no model call while off");
    assert!(!fixture.notes.path().join(LESSONS_FOLDER).exists());
    assert!(!fixture.data.path().join(BASELINES_FILE).exists());
    assert!(
        fixture
            .lessons
            .begin_turn(vec!["read_file".into()])
            .await
            .is_none()
    );
    assert!(matches!(
        fixture.lessons.remember(None, "always ask first").await,
        Err(LessonsError::Disabled)
    ));
    assert!(model.calls().is_empty());
}

#[tokio::test]
async fn a_lesson_round_trips_through_its_note() {
    let fixture = fixture(true, false, None);
    let first = lesson(Some("read_file"), "big files", "page", LessonStatus::Active);
    let stored = fixture.lessons.store(first).await.unwrap().into_lesson();
    assert_eq!(stored.id, "read_file-big-files");
    assert_eq!(stored.path, "lessons/read_file-big-files.md");
    let text = std::fs::read_to_string(fixture.notes.path().join(&stored.path)).unwrap();
    assert!(text.starts_with("---\nwhen: \"big files\"\n"), "{text}");
    assert_eq!(Lesson::parse(&text).unwrap(), stored.lesson);
    assert_eq!(fixture.lessons.list().await.unwrap(), [stored]);
    // No temporary file is left behind.
    assert!(
        lesson_files(fixture.notes.path())
            .iter()
            .all(|name| name.ends_with(".md"))
    );
}

#[tokio::test]
async fn a_slug_taken_by_another_lesson_is_suffixed() {
    let fixture = fixture(true, false, None);
    let a = lesson(Some("a"), "x", "do a", LessonStatus::Active);
    let b = lesson(None, "a x", "do b", LessonStatus::Active);
    assert_eq!(
        slug(a.tool.as_deref(), &a.when),
        slug(b.tool.as_deref(), &b.when)
    );
    fixture.lessons.store(a).await.unwrap();
    let stored = fixture.lessons.store(b).await.unwrap().into_lesson();
    assert_eq!(stored.id, "a-x-2");
    assert_eq!(lesson_files(fixture.notes.path()), ["a-x-2.md", "a-x.md"]);
}

#[tokio::test]
async fn a_recovery_is_learned_as_proposed_or_active_by_the_setting() {
    for (auto, expected) in [
        (false, LessonStatus::Proposed),
        (true, LessonStatus::Active),
    ] {
        let model = FakeModel::new(&[DRAFT]);
        let fixture = fixture(true, auto, Some(model.clone()));
        let (calls, signals) = recovery_turn();
        fixture.lessons.after_turn(None, &calls, signals);
        fixture.lessons.idle().await;
        assert_eq!(model.calls().len(), 1);
        let listed = fixture.lessons.list().await.unwrap();
        assert_eq!(listed.len(), 1, "auto={auto}");
        let learned = &listed[0].lesson;
        assert_eq!(learned.status, expected, "auto={auto}");
        assert_eq!(learned.source, LessonSource::Recovery);
        assert_eq!(learned.tool.as_deref(), Some("read_file"));
        assert_eq!(learned.when, "a file name is a guess");
    }
}

#[tokio::test]
async fn an_answer_that_is_not_a_lesson_makes_none() {
    for reply in [
        "I cannot help with that.",
        r#"{"when":"","do":"x"}"#,
        r#"{"foo":1}"#,
    ] {
        let model = FakeModel::new(&[reply]);
        let fixture = fixture(true, true, Some(model.clone()));
        let (calls, signals) = recovery_turn();
        fixture.lessons.after_turn(None, &calls, signals);
        fixture.lessons.idle().await;
        assert_eq!(model.calls().len(), 1);
        assert!(lesson_files(fixture.notes.path()).is_empty(), "{reply}");
    }
}

#[tokio::test]
async fn the_side_call_sees_filtered_arguments_and_the_schema_but_no_content() {
    let model = FakeModel::new(&[DRAFT]);
    let fixture = fixture(true, false, Some(model.clone()));
    let calls = vec![
        input(
            "edit_file",
            json!({"path": "a.txt", "old_text": "SECRET OLD TEXT", "new_text": "SECRET NEW TEXT"}),
            RecoveryOutcome::ToolError {
                category: "edit_no_match",
            },
            "Error: the old text was not found",
        ),
        input(
            "edit_file",
            json!({"path": "a.txt", "old_text": "SECRET OLD TEXT 2", "new_text": "SECRET NEW TEXT 2"}),
            RecoveryOutcome::Ok,
            "",
        ),
    ];
    fixture
        .lessons
        .after_turn(None, &calls, vec![TurnSignal::TurnEnd { kind: "answer" }]);
    fixture.lessons.idle().await;
    let seen = model.calls();
    assert_eq!(seen.len(), 1);
    let (system, user) = &seen[0];
    assert!(user.contains("edit_no_match"), "{user}");
    assert!(user.contains("a.txt"), "{user}");
    assert!(!user.contains("SECRET"), "{user}");
    assert!(
        system.contains("\"when\""),
        "the schema is in the prompt: {system}"
    );
}

#[tokio::test]
async fn a_near_duplicate_is_merged_instead_of_added() {
    let fixture = fixture(true, false, None);
    let mut old = lesson(
        Some("read_file"),
        "a file name is a guess",
        "list first",
        LessonStatus::Proposed,
    );
    old.uses = 3;
    fixture.lessons.store(old).await.unwrap();
    let mut recovery = lesson(
        Some("read_file"),
        "a file name is a guess here",
        "list the folder",
        LessonStatus::Proposed,
    );
    recovery.uses = 0;
    let merged = fixture.lessons.store(recovery).await.unwrap();
    assert!(matches!(merged, Stored::Merged(_)), "{merged:?}");
    assert_eq!(lesson_files(fixture.notes.path()).len(), 1);
    // The person says it again: their words win and the proposal is activated.
    let mut person = lesson(
        Some("read_file"),
        "a file name is a guess",
        "always list the folder first",
        LessonStatus::Active,
    );
    person.source = LessonSource::Person;
    let merged = fixture.lessons.store(person).await.unwrap().into_lesson();
    assert_eq!(merged.lesson.status, LessonStatus::Active);
    assert_eq!(merged.lesson.do_, "always list the folder first");
    assert_eq!(merged.lesson.uses, 3);
    assert_eq!(fixture.lessons.list().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_retired_lesson_is_not_learned_again_but_the_person_can_bring_it_back() {
    let fixture = fixture(true, true, None);
    fixture
        .lessons
        .store(lesson(
            Some("read_file"),
            "a file name is a guess",
            "list first",
            LessonStatus::Retired,
        ))
        .await
        .unwrap();
    fixture
        .lessons
        .store(lesson(
            Some("read_file"),
            "a file name is a guess",
            "list first",
            LessonStatus::Active,
        ))
        .await
        .unwrap();
    let listed = fixture.lessons.list().await.unwrap();
    assert_eq!(
        (listed.len(), listed[0].lesson.status),
        (1, LessonStatus::Retired)
    );
    let mut person = lesson(
        Some("read_file"),
        "a file name is a guess",
        "list first",
        LessonStatus::Active,
    );
    person.source = LessonSource::Person;
    fixture.lessons.store(person).await.unwrap();
    assert_eq!(
        fixture.lessons.list().await.unwrap()[0].lesson.status,
        LessonStatus::Active
    );
}

#[tokio::test]
async fn remember_makes_an_active_lesson_from_the_persons_words() {
    let model =
        FakeModel::new(&[r#"{"when":"summarising a contract","do":"quote the clause numbers"}"#]);
    let fixture = fixture(true, false, Some(model.clone()));
    let stored = fixture
        .lessons
        .remember(
            Some("summarize_file"),
            "  always quote the clause numbers  ",
        )
        .await
        .unwrap()
        .into_lesson();
    assert_eq!(stored.lesson.status, LessonStatus::Active);
    assert_eq!(stored.lesson.source, LessonSource::Person);
    assert_eq!(
        stored.lesson.tool.as_deref(),
        Some("summarize_file"),
        "the trigger's tool is the fallback"
    );
    assert!(
        model.calls()[0]
            .1
            .contains("The person said: always quote the clause numbers")
    );
    assert!(matches!(
        fixture.lessons.remember(None, "   ").await,
        Err(LessonsError::EmptyWords)
    ));
}

#[tokio::test]
async fn remember_without_a_model_uses_the_persons_words_directly() {
    let direct = fixture(true, false, None);
    let stored = direct
        .lessons
        .remember(None, "Prefer metric units")
        .await
        .unwrap()
        .into_lesson();
    assert_eq!(stored.lesson.do_, "Prefer metric units");
    assert_eq!(stored.lesson.status, LessonStatus::Active);
    // A model that fails or answers nonsense gives the same.
    let model = FakeModel::new(&["no json here"]);
    let other = fixture(true, false, Some(model));
    let stored = other
        .lessons
        .remember(None, "Use tabs")
        .await
        .unwrap()
        .into_lesson();
    assert_eq!(stored.lesson.do_, "Use tabs");
}

#[tokio::test]
async fn a_turn_with_injected_lessons_scores_them_and_feeds_the_baseline_only_for_other_tools() {
    let fixture = fixture(true, false, None);
    let stored = fixture
        .lessons
        .store(lesson(
            Some("read_file"),
            "a file name is a guess",
            "list first",
            LessonStatus::Active,
        ))
        .await
        .unwrap()
        .into_lesson();
    let signals = vec![
        TurnSignal::Ok {
            tool: "read_file".into(),
        },
        TurnSignal::Ok {
            tool: "grep".into(),
        },
        TurnSignal::TurnEnd { kind: "answer" },
    ];
    fixture
        .lessons
        .score_turn(std::slice::from_ref(&stored.id), &signals)
        .await
        .unwrap();
    let after = fixture.lessons.list().await.unwrap().remove(0).lesson;
    assert_eq!((after.uses, after.successes), (1, 1));
    // A failing turn counts as a use, not a success.
    let failing = vec![
        TurnSignal::ToolError {
            tool: "read_file".into(),
            category: "failed",
        },
        TurnSignal::TurnEnd { kind: "answer" },
    ];
    fixture
        .lessons
        .score_turn(std::slice::from_ref(&stored.id), &failing)
        .await
        .unwrap();
    let after = fixture.lessons.list().await.unwrap().remove(0).lesson;
    assert_eq!((after.uses, after.successes), (2, 1));
    // The baseline of grep (no lesson injected) got both turns' ... only the turns that used it;
    // read_file's baseline got none, since a lesson of that tool was injected each time.
    let document = fixture.lessons.baselines.load().unwrap();
    assert_eq!(
        document.tools.get("grep"),
        Some(&ToolBaseline {
            turns: 1,
            successes: 1
        })
    );
    assert!(!document.tools.contains_key("read_file"));
    // Both turns had a lesson about a tool, so the tool-less baseline counts them too (no
    // tool-less lesson was injected).
    assert_eq!(document.general.turns, 2);
}

#[tokio::test]
async fn a_lesson_doing_worse_than_its_tool_baseline_is_retired_after_enough_uses() {
    let fixture = fixture(true, false, None);
    let mut worn = lesson(
        Some("read_file"),
        "a file name is a guess",
        "list first",
        LessonStatus::Active,
    );
    worn.uses = 9;
    worn.successes = 3;
    let stored = fixture.lessons.store(worn).await.unwrap().into_lesson();
    // Turns without a lesson of read_file went well ten times out of ten.
    for _ in 0..10 {
        fixture
            .lessons
            .score_turn(
                &[],
                &[
                    TurnSignal::Ok {
                        tool: "read_file".into(),
                    },
                    TurnSignal::TurnEnd { kind: "answer" },
                ],
            )
            .await
            .unwrap();
    }
    let signals = vec![
        TurnSignal::Ok {
            tool: "read_file".into(),
        },
        TurnSignal::TurnEnd { kind: "answer" },
    ];
    fixture
        .lessons
        .score_turn(std::slice::from_ref(&stored.id), &signals)
        .await
        .unwrap();
    let after = fixture.lessons.list().await.unwrap().remove(0).lesson;
    assert_eq!((after.uses, after.successes), (10, 4));
    assert_eq!(after.status, LessonStatus::Retired);
}

#[tokio::test]
async fn the_cap_retires_the_least_used_active_lessons() {
    let fixture = fixture(true, false, None);
    for number in 0..(DEFAULT_MAX_ACTIVE + 2) {
        let mut lesson = lesson(
            Some("read_file"),
            &format!("unique-{number}-alpha{number} beta{number} gamma{number}"),
            "do",
            LessonStatus::Active,
        );
        lesson.uses = u32::try_from(number).unwrap() + 1;
        fixture.lessons.store(lesson).await.unwrap();
    }
    let listed = fixture.lessons.list().await.unwrap();
    let retired: Vec<_> = listed
        .iter()
        .filter(|item| item.lesson.status == LessonStatus::Retired)
        .map(|item| item.lesson.uses)
        .collect();
    assert_eq!(listed.len(), DEFAULT_MAX_ACTIVE + 2);
    let mut retired = retired;
    retired.sort_unstable();
    assert_eq!(retired, [1, 2]);
}

#[tokio::test]
async fn the_hook_injects_only_active_lessons_that_fit_and_only_while_on() {
    let fixture = fixture(true, false, None);
    fixture
        .lessons
        .store(lesson(
            Some("read_file"),
            "a file name is a guess",
            "list the folder first",
            LessonStatus::Active,
        ))
        .await
        .unwrap();
    fixture
        .lessons
        .store(lesson(
            Some("read_file"),
            "pdf pages are many",
            "ask for a page range",
            LessonStatus::Proposed,
        ))
        .await
        .unwrap();
    fixture
        .lessons
        .store(lesson(
            Some("exec"),
            "tests are slow",
            "run one test",
            LessonStatus::Active,
        ))
        .await
        .unwrap();
    let turn = fixture
        .lessons
        .begin_turn(vec!["read_file".to_owned()])
        .await
        .unwrap();
    let note = match turn
        .hook()
        .on_prompt("read the file whose name is a guess")
        .await
        .unwrap()
    {
        OnPrompt::Note(note) => note,
        OnPrompt::Continue => panic!("a lesson fits"),
    };
    assert!(note.contains("list the folder first"), "{note}");
    assert!(note.starts_with("Hints"), "framed as hints: {note}");
    assert!(
        !note.contains("page range"),
        "proposed lessons are not injected: {note}"
    );
    assert!(
        !note.contains("run one test"),
        "a lesson of a tool the turn lacks: {note}"
    );
    assert_eq!(turn.injected().len(), 1);

    // Nothing fits an unrelated prompt of a tool-less turn: no note.
    let quiet = fixture.lessons.begin_turn(Vec::new()).await.unwrap();
    assert_eq!(
        quiet.hook().on_prompt("hello").await.unwrap(),
        OnPrompt::Continue
    );

    // Switched off, no turn lessons at all.
    fixture.settings.lock().unwrap().agent_lessons = false;
    assert!(
        fixture
            .lessons
            .begin_turn(vec!["read_file".to_owned()])
            .await
            .is_none()
    );
}

#[tokio::test]
async fn status_changes_and_deletes_keep_what_the_person_wrote_in_the_note() {
    let fixture = fixture(true, false, None);
    let stored = fixture
        .lessons
        .store(lesson(
            Some("read_file"),
            "a file name is a guess",
            "list first",
            LessonStatus::Proposed,
        ))
        .await
        .unwrap()
        .into_lesson();
    let path = fixture.notes.path().join(&stored.path);
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push_str("\nMy own remark.\n");
    std::fs::write(&path, text).unwrap();

    let activated = fixture
        .lessons
        .set_status(&stored.id, LessonStatus::Active)
        .await
        .unwrap();
    assert_eq!(activated.lesson.status, LessonStatus::Active);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("status: active"), "{text}");
    assert!(text.contains("My own remark."), "{text}");

    assert!(matches!(
        fixture
            .lessons
            .set_status("nope", LessonStatus::Active)
            .await,
        Err(LessonsError::NotFound(_))
    ));
    fixture.lessons.delete(&stored.id).await.unwrap();
    assert!(lesson_files(fixture.notes.path()).is_empty());
    assert!(matches!(
        fixture.lessons.delete(&stored.id).await,
        Err(LessonsError::NotFound(_))
    ));
}

#[tokio::test]
async fn a_baselines_file_of_a_newer_version_is_left_alone() {
    let fixture = fixture(true, false, None);
    let path = fixture.data.path().join(BASELINES_FILE);
    std::fs::write(
        &path,
        r#"{"version":99,"general":{"turns":1,"successes":1},"tools":{}}"#,
    )
    .unwrap();
    fixture
        .lessons
        .score_turn(
            &[],
            &[
                TurnSignal::Ok {
                    tool: "grep".into(),
                },
                TurnSignal::TurnEnd { kind: "answer" },
            ],
        )
        .await
        .unwrap();
    assert!(std::fs::read_to_string(&path).unwrap().contains("99"));
}

#[tokio::test]
async fn without_a_notes_folder_nothing_is_stored() {
    let fixture = fixture(true, false, None);
    fixture.settings.lock().unwrap().notes_root = None;
    assert!(!fixture.lessons.enabled());
    let dto = list_dto(&fixture.lessons).await.unwrap();
    assert!(dto.enabled && !dto.notes_configured && dto.lessons.is_empty());
    assert!(fixture.lessons.begin_turn(vec![]).await.is_none());
}
