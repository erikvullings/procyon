//! Automation rules (task 0533): triggers and runs on temp roots, with the clock in hand.

use std::path::Path;
use std::time::Duration as Pause;

use chrono::{DateTime, Duration, Utc};
use fm_application::FileManagerService;
use fm_domain::Location;
use fm_transport_dto::{
    AutomationRuleDto, LocationDto, OperationConflictPolicyDto, OperationKindDto, RecipeBaseDto,
    RecipeConflictDto, RecipeDto, RecipeFailurePolicyDto, RecipeStepDto, RecipeTargetDto,
    RuleConditionDto, RuleConditionsDto, RuleGroupDto, RuleMatchDto, RuleScheduleDto,
    RuleTriggerDto, RuntimeKindDto, StartOperationRequestDto,
};
use uuid::Uuid;

struct Fixture {
    root: tempfile::TempDir,
    service: FileManagerService,
    recipe: Uuid,
}

fn location(path: &Path) -> LocationDto {
    LocationDto::from(Location::from_native_path(path).expect("location"))
}

impl Fixture {
    /// An inbox and a recipe that files into `inbox/done`.
    fn new() -> Self {
        let root = tempfile::tempdir().expect("temporary directory");
        std::fs::create_dir_all(root.path().join("inbox")).expect("inbox");
        let service = FileManagerService::new(
            RuntimeKindDto::BrowserServer,
            root.path().join("workspaces"),
            root.path().join("settings"),
        );
        let recipe = service
            .save_recipe(RecipeDto {
                id: Uuid::new_v4(),
                name: "File".into(),
                steps: vec![RecipeStepDto::Move {
                    target: RecipeTargetDto {
                        base: RecipeBaseDto::ActivePane,
                        sub_path: "done".into(),
                    },
                }],
                conflict_policy: RecipeConflictDto::Ask,
                on_failure: RecipeFailurePolicyDto::Stop,
            })
            .expect("recipe")
            .id;
        Self {
            root,
            service,
            recipe,
        }
    }

    fn inbox(&self, name: &str) -> std::path::PathBuf {
        self.root.path().join("inbox").join(name)
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.inbox(name), text).expect("fixture");
    }

    fn rule(&self, trigger: RuleTriggerDto) -> AutomationRuleDto {
        AutomationRuleDto {
            id: Uuid::new_v4(),
            name: "Invoices".into(),
            enabled: true,
            trigger,
            conditions: RuleConditionsDto {
                mode: RuleMatchDto::All,
                groups: vec![RuleGroupDto {
                    mode: RuleMatchDto::All,
                    conditions: vec![RuleConditionDto::NameGlob {
                        pattern: "*invoice*".into(),
                    }],
                }],
            },
            recipe_id: self.recipe,
            conflict_policy: RecipeConflictDto::RenameNew,
            catch_up: false,
            allow_trash: false,
            paused_reason: None,
        }
    }

    fn folder_rule(&self) -> AutomationRuleDto {
        self.rule(RuleTriggerDto::Folder {
            folder: location(&self.root.path().join("inbox")),
            include_subfolders: false,
        })
    }

    /// Ticks one second apart until the activity log has `runs` entries.
    async fn tick_until(&self, mut now: DateTime<Utc>, runs: usize) -> DateTime<Utc> {
        for _ in 0..200 {
            self.service.automation_tick(now).await;
            if self.service.rule_activity().len() >= runs {
                return now;
            }
            tokio::time::sleep(Pause::from_millis(10)).await;
            now += Duration::seconds(1);
        }
        panic!("the rule did not run: {:?}", self.service.rule_activity());
    }
}

#[tokio::test]
async fn a_new_matching_file_is_filed_and_the_dry_run_said_so() {
    let fixture = Fixture::new();
    let service = &fixture.service;
    fixture.write("old invoice.txt", "old");
    let rule = service.save_rule(fixture.folder_rule()).expect("saved");
    let start = Utc::now();
    service.automation_tick(start).await;

    fixture.write("new invoice.txt", "new");
    fixture.write("letter.txt", "no");
    let preview = service.dry_run_rule(rule).await.expect("dry run");
    assert_eq!(preview.files.len(), 2, "both invoices match");

    fixture.tick_until(start + Duration::seconds(31), 1).await;

    assert!(fixture.inbox("done/new invoice.txt").exists());
    assert!(
        fixture.inbox("old invoice.txt").exists(),
        "what was there before stays"
    );
    assert!(fixture.inbox("letter.txt").exists());
    let activity = service.rule_activity();
    assert_eq!(activity[0].outcome, "completed", "{activity:?}");
    assert_eq!(activity[0].files.len(), 1);
    assert!(!activity[0].operations.is_empty());
    let target = preview.preview.expect("preview").steps[0]
        .items
        .iter()
        .find(|item| item.from == "new invoice.txt")
        .and_then(|item| item.to.clone());
    assert_eq!(
        target,
        Some(location(&fixture.inbox("done/new invoice.txt")))
    );
}

#[tokio::test]
async fn a_missed_schedule_runs_once_when_asked_to_catch_up() {
    for (catch_up, moved) in [(true, true), (false, false)] {
        let fixture = Fixture::new();
        fixture.write("invoice.txt", "1");
        let mut rule = fixture.rule(RuleTriggerDto::Schedule {
            folder: location(&fixture.root.path().join("inbox")),
            schedule: RuleScheduleDto::EveryHours { hours: 2 },
        });
        rule.catch_up = catch_up;
        let id = rule.id;
        fixture.service.save_rule(rule).expect("saved");
        let start = Utc::now();
        // As if it last fired long before this start.
        std::fs::write(
            fixture.root.path().join("settings/rule_state.json"),
            format!(
                r#"{{"{id}":"{}"}}"#,
                (start - Duration::hours(9)).to_rfc3339()
            ),
        )
        .expect("state");

        if moved {
            fixture.tick_until(start, 1).await;
        } else {
            fixture.service.automation_tick(start).await;
        }

        assert_eq!(fixture.inbox("done/invoice.txt").exists(), moved);
    }
}

#[tokio::test]
async fn a_rule_is_checked_and_imported_disabled() {
    let fixture = Fixture::new();
    let service = &fixture.service;
    let trash = service
        .save_recipe(RecipeDto {
            id: Uuid::new_v4(),
            name: "Bin".into(),
            steps: vec![RecipeStepDto::Trash],
            conflict_policy: RecipeConflictDto::Ask,
            on_failure: RecipeFailurePolicyDto::Stop,
        })
        .expect("recipe");
    let mut rule = fixture.folder_rule();
    rule.recipe_id = trash.id;
    assert!(service.save_rule(rule.clone()).is_err(), "trash unagreed");
    rule.recipe_id = Uuid::new_v4();
    assert!(service.save_rule(rule).is_err(), "unknown recipe");

    let document = serde_json::json!({"schemaVersion": 1, "rules": [fixture.folder_rule()]});
    let imported = service
        .import_rules(&document.to_string())
        .expect("imported");

    assert!(!imported[0].enabled);
    assert!(service.import_rules("not json").is_err());
}

#[tokio::test]
async fn what_an_operation_produces_is_filed_once() {
    let fixture = Fixture::new();
    let service = &fixture.service;
    let mut rule = fixture.rule(RuleTriggerDto::OperationCompleted {
        kind: OperationKindDto::Copy,
    });
    rule.name = "After copying".into();
    service.save_rule(rule).expect("saved");
    let start = Utc::now();
    service.automation_tick(start).await;

    std::fs::create_dir_all(fixture.root.path().join("source")).expect("source");
    let source = fixture.root.path().join("source/invoice.txt");
    std::fs::write(&source, "1").expect("fixture");
    let request = StartOperationRequestDto {
        operation_type: OperationKindDto::Copy,
        sources: vec![location(&source)],
        destination: Some(location(&fixture.root.path().join("inbox"))),
        destinations: vec![],
        conflict_policy: OperationConflictPolicyDto::Skip,
        name: None,
        archive_format: None,
        archive_compression_level: None,
        archive_options: None,
        create_intermediate_directories: false,
        initial_content: None,
        source_url: None,
        skip_space_check: false,
        image_metadata_edit: None,
        photo_write_back: None,
        photo_culling: None,
        attribute_change: None,
        split_file: None,
        geo_transform: None,
        image_transform: None,
        pdf_edit: None,
        audio_tag_edit: None,
        comic_compression: None,
        git_commit: None,
        symlink_policy: Default::default(),
        permanent_delete_confirmed: false,
        override_read_only: false,
        link: None,
        verify_transfer: false,
        keep_modified_times: None,
        keep_windows_metadata: None,
        allow_partial: false,
    };
    service.start_operation(request, None).expect("copy");

    // The recipe files into a folder beside what it is given: there is no watched folder here.
    fixture.tick_until(start + Duration::seconds(1), 1).await;

    let activity = service.rule_activity();
    assert_eq!(activity[0].files.len(), 1, "{activity:?}");
}
