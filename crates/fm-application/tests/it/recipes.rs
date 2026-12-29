//! Recipes (task 0167): storage, preflight and runs, in temp roots only.

use std::io::Cursor;
use std::path::Path;
use std::time::Duration;

use fm_application::FileManagerService;
use fm_domain::Location;
use fm_transport_dto::{
    ImageFormatDto, ImageMetadataPolicyDto, ImageTransformDto, LocationDto, RecipeBaseDto,
    RecipeConflictDto, RecipeContextDto, RecipeDto, RecipeFailurePolicyDto, RecipeRunDto,
    RecipeRunStateDto, RecipeStepDto, RecipeTargetDto, RunRecipeRequestDto, RuntimeKindDto,
};
use image::{ImageFormat, RgbImage};
use uuid::Uuid;

fn service(root: &tempfile::TempDir) -> FileManagerService {
    FileManagerService::new(
        RuntimeKindDto::BrowserServer,
        root.path().join("workspaces"),
        root.path().join("settings"),
    )
}

fn location(path: &Path) -> LocationDto {
    LocationDto::from(Location::from_native_path(path).expect("location"))
}

fn recipe(steps: Vec<RecipeStepDto>) -> RecipeDto {
    RecipeDto {
        id: Uuid::new_v4(),
        name: "Invoices".into(),
        steps,
        conflict_policy: RecipeConflictDto::RenameNew,
        on_failure: RecipeFailurePolicyDto::Stop,
    }
}

fn file_under(sub_path: &str) -> RecipeStepDto {
    RecipeStepDto::Move {
        target: RecipeTargetDto {
            base: RecipeBaseDto::OppositePane,
            sub_path: sub_path.into(),
        },
    }
}

fn request(recipe: &RecipeDto, files: &[&Path], opposite: &Path) -> RunRecipeRequestDto {
    RunRecipeRequestDto {
        recipe_id: recipe.id,
        context: RecipeContextDto {
            selection: files.iter().map(|path| location(path)).collect(),
            opposite: Some(location(opposite)),
            ..Default::default()
        },
        confirmed: false,
    }
}

async fn finished(service: &FileManagerService, id: Uuid) -> RecipeRunDto {
    loop {
        let run = service.get_recipe_run(id).expect("run");
        if run.state != RecipeRunStateDto::Running {
            return run;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn renames_then_files_under_new_folders_and_previews_the_same() {
    let root = tempfile::tempdir().expect("temporary directory");
    let inbox = root.path().join("inbox");
    let archive = root.path().join("archive");
    std::fs::create_dir_all(&inbox).expect("inbox");
    std::fs::create_dir_all(&archive).expect("archive");
    let (first, second) = (inbox.join("a.txt"), inbox.join("b.txt"));
    std::fs::write(&first, "1").expect("fixture");
    std::fs::write(&second, "2").expect("fixture");
    let service = service(&root);
    let recipe = service
        .save_recipe(recipe(vec![
            RecipeStepDto::Rename {
                template: "{counter} {name}.{ext}".into(),
            },
            file_under("Admin/Invoices"),
        ]))
        .expect("saved");
    let request = request(&recipe, &[&first, &second], &archive);

    let preview = service
        .preview_recipe(request.clone())
        .await
        .expect("preview");
    assert!(preview.runnable, "{preview:?}");
    assert!(first.exists(), "a preview changes nothing");
    let target = archive.join("Admin/Invoices/001 a.txt");
    assert_eq!(preview.steps[1].items[0].to, Some(location(&target)));

    let run = service.run_recipe(request).await.expect("started");
    let run = finished(&service, run.id).await;

    assert_eq!(run.state, RecipeRunStateDto::Completed, "{:?}", run.problem);
    assert_eq!(std::fs::read_to_string(&target).expect("filed"), "1");
    assert!(archive.join("Admin/Invoices/002 b.txt").exists());
}

#[tokio::test]
async fn nothing_starts_when_a_later_step_cannot_run() {
    let root = tempfile::tempdir().expect("temporary directory");
    let file = root.path().join("a.txt");
    std::fs::write(&file, "1").expect("fixture");
    let service = service(&root);
    let recipe = service
        .save_recipe(recipe(vec![
            RecipeStepDto::Rename {
                template: "renamed.{ext}".into(),
            },
            file_under(""),
        ]))
        .expect("saved");
    let mut request = request(&recipe, &[&file], root.path());
    request.context.opposite = None;

    let error = service.run_recipe(request).await;

    assert!(error.is_err());
    assert!(file.exists());
}

#[tokio::test]
async fn the_trash_needs_a_yes_and_ends_the_recipe() {
    let root = tempfile::tempdir().expect("temporary directory");
    let file = root.path().join("a.txt");
    std::fs::write(&file, "1").expect("fixture");
    let service = service(&root);
    assert!(
        service
            .save_recipe(recipe(vec![RecipeStepDto::Trash, file_under("")]))
            .is_err()
    );
    let recipe = service
        .save_recipe(recipe(vec![RecipeStepDto::Trash]))
        .expect("saved");

    let preview = service
        .preview_recipe(request(&recipe, &[&file], root.path()))
        .await
        .expect("preview");
    let run = service
        .run_recipe(request(&recipe, &[&file], root.path()))
        .await;

    assert!(preview.steps[0].requires_confirmation);
    assert!(run.is_err());
    assert!(file.exists());
}

#[test]
fn imports_refuse_unknown_steps_newer_versions_and_paths_that_escape() {
    let root = tempfile::tempdir().expect("temporary directory");
    let service = service(&root);
    let document = |version: u32, step: &str| {
        format!(
            r#"{{"schemaVersion":{version},"recipes":[{{"id":"{}","name":"x","steps":[{step}]}}]}}"#,
            Uuid::new_v4()
        )
    };
    for bad in [
        document(1, r#"{"type":"shell","command":"rm -rf /"}"#),
        document(2, r#"{"type":"trash"}"#),
        document(
            1,
            r#"{"type":"move","target":{"base":{"type":"activePane"},"subPath":"../.."}}"#,
        ),
        "not json".to_owned(),
    ] {
        assert!(service.import_recipes(&bad).is_err(), "{bad}");
    }
    assert!(service.list_recipes().expect("list").is_empty());

    let imported = service
        .import_recipes(&document(
            1,
            r#"{"type":"editPdf","edit":{"action":"compress","password":"secret"}}"#,
        ))
        .expect("imported");

    let stored = std::fs::read_to_string(root.path().join("settings/recipes.json")).expect("file");
    assert_eq!(imported.len(), 1);
    assert!(!stored.contains("secret"));
}

fn convert_then_file() -> Vec<RecipeStepDto> {
    vec![
        RecipeStepDto::TransformImages {
            transform: ImageTransformDto {
                turn: None,
                rotate_pixels: false,
                unaligned: None,
                color: None,
                resize: None,
                format: Some(ImageFormatDto::Jpeg),
                quality: 80,
                metadata: ImageMetadataPolicyDto::Keep,
                keep: Vec::new(),
                suffix: "-small".into(),
            },
        },
        file_under("done"),
    ]
}

#[tokio::test]
async fn a_failed_item_stops_the_recipe_or_is_left_behind() {
    for (on_failure, state, moved) in [
        (
            RecipeFailurePolicyDto::Stop,
            RecipeRunStateDto::Failed,
            false,
        ),
        (
            RecipeFailurePolicyDto::Continue,
            RecipeRunStateDto::Completed,
            true,
        ),
    ] {
        let root = tempfile::tempdir().expect("temporary directory");
        let good = root.path().join("good.png");
        let broken = root.path().join("broken.png");
        let out = root.path().join("out");
        std::fs::create_dir_all(&out).expect("target");
        let mut picture = Vec::new();
        RgbImage::new(4, 4)
            .write_to(&mut Cursor::new(&mut picture), ImageFormat::Png)
            .expect("encode");
        std::fs::write(&good, picture).expect("fixture");
        std::fs::write(&broken, "not a picture").expect("fixture");
        let service = service(&root);
        let mut recipe = recipe(convert_then_file());
        recipe.on_failure = on_failure;
        let recipe = service.save_recipe(recipe).expect("saved");

        let run = service
            .run_recipe(request(&recipe, &[&good, &broken], &out))
            .await
            .expect("started");
        let run = finished(&service, run.id).await;

        assert_eq!(run.state, state, "{:?}", run.problem);
        assert_eq!(out.join("done/good-small.jpg").exists(), moved);
        assert!(broken.exists());
    }
}

#[tokio::test]
async fn a_cancelled_run_changes_nothing_more() {
    let root = tempfile::tempdir().expect("temporary directory");
    let file = root.path().join("a.txt");
    std::fs::write(&file, "1").expect("fixture");
    let service = service(&root);
    let recipe = service
        .save_recipe(recipe(vec![RecipeStepDto::Rename {
            template: "renamed.{ext}".into(),
        }]))
        .expect("saved");

    // On this single-threaded runtime the run has not begun when it is cancelled.
    let run = service
        .run_recipe(request(&recipe, &[&file], root.path()))
        .await
        .expect("started");
    service.cancel_recipe_run(run.id).expect("cancelled");
    let run = finished(&service, run.id).await;

    assert_eq!(run.state, RecipeRunStateDto::Cancelled);
    assert!(file.exists());
}
