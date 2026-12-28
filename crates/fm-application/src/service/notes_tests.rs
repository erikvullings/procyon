//! Renaming a note with its links (task 0531), through the operation engine.

use std::fs;
use std::path::Path;

use fm_domain::Location;
use fm_transport_dto::{
    ApplyNoteRenameRequestDto, NoteRenameRequestDto, OperationStateDto, RuntimeKindDto,
    SetNotesRootRequestDto,
};

use super::service_tests::wait_for_terminal_operation;
use super::{FileManagerService, ServiceConfig};
use crate::agent::notes::test_location;
use crate::error::ApplicationError;

struct Fixture {
    _dir: tempfile::TempDir,
    notes: std::path::PathBuf,
    root: Location,
    service: FileManagerService,
}

async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("temp dir");
    let notes = dir.path().join("notes");
    fs::create_dir_all(notes.join("sub")).expect("notes");
    fs::write(notes.join("old.md"), "# Old\n[b](b.md)\n").expect("fixture");
    fs::write(notes.join("b.md"), "see [[old]] and [o](old.md)\n").expect("fixture");
    fs::write(notes.join("c.md"), "nothing\n").expect("fixture");
    let service = FileManagerService::from_config(ServiceConfig::new(
        RuntimeKindDto::Tauri,
        dir.path().join("workspaces"),
        dir.path().join("settings"),
    ));
    let root = test_location(&notes);
    service
        .set_notes_root(SetNotesRootRequestDto {
            location: root.clone().into(),
        })
        .await
        .expect("root");
    Fixture {
        _dir: dir,
        notes,
        root,
        service,
    }
}

fn request(root: &Location, from: &str, to: &str) -> NoteRenameRequestDto {
    let at = |path: &str| {
        path.split('/')
            .fold(root.clone(), |l, part| l.join(part).expect("join"))
            .into()
    };
    NoteRenameRequestDto {
        from: at(from),
        to: at(to),
    }
}

fn read(folder: &Path, name: &str) -> String {
    fs::read_to_string(folder.join(name)).expect("read")
}

async fn apply(
    fixture: &Fixture,
    request: &NoteRenameRequestDto,
    token: String,
) -> Result<fm_transport_dto::OperationDto, ApplicationError> {
    fixture
        .service
        .rename_note(ApplyNoteRenameRequestDto {
            from: request.from.clone(),
            to: request.to.clone(),
            token,
        })
        .await
}

fn reason(error: ApplicationError) -> String {
    match error {
        ApplicationError::Rejected(rejection) => rejection.reason.to_owned(),
        other => panic!("expected a rejection, got {other:?}"),
    }
}

#[tokio::test]
async fn a_rename_rewrites_links_and_one_undo_puts_everything_back() {
    let fixture = fixture().await;
    let request = request(&fixture.root, "old.md", "sub/new.md");
    let preview = fixture
        .service
        .preview_note_rename(request.clone())
        .await
        .expect("preview");
    assert_eq!(preview.to_path, "sub/new.md");
    let paths: Vec<&str> = preview.changes.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(paths, ["b.md", "old.md"]);
    assert_eq!(
        read(&fixture.notes, "b.md"),
        "see [[old]] and [o](old.md)\n"
    );

    let started = apply(&fixture, &request, preview.token)
        .await
        .expect("rename");
    let done = wait_for_terminal_operation(&fixture.service, started.id.into()).await;
    assert_eq!(done.state, OperationStateDto::Completed);
    assert!(done.undo.available);
    assert_eq!(
        read(&fixture.notes, "b.md"),
        "see [[new]] and [o](sub/new.md)\n"
    );
    assert_eq!(read(&fixture.notes, "sub/new.md"), "# Old\n[b](../b.md)\n");
    assert!(!fixture.notes.join("old.md").exists());

    let undo = fixture
        .service
        .undo_operation(started.id.into())
        .expect("undo");
    let undone = wait_for_terminal_operation(&fixture.service, undo.id.into()).await;
    assert_eq!(undone.state, OperationStateDto::Completed);
    assert_eq!(
        read(&fixture.notes, "b.md"),
        "see [[old]] and [o](old.md)\n"
    );
    assert_eq!(read(&fixture.notes, "old.md"), "# Old\n[b](b.md)\n");
    assert!(!fixture.notes.join("sub/new.md").exists());
    assert_eq!(
        fs::read_dir(fixture.notes.join(".procyon-backups"))
            .expect("backups")
            .count(),
        0
    );
}

#[tokio::test]
async fn a_note_changed_since_the_preview_refuses_the_rename() {
    let fixture = fixture().await;
    let request = request(&fixture.root, "old.md", "new.md");
    let preview = fixture
        .service
        .preview_note_rename(request.clone())
        .await
        .expect("preview");
    fs::write(fixture.notes.join("b.md"), "[[old]] edited\n").expect("edit");

    let refused = apply(&fixture, &request, preview.token)
        .await
        .expect_err("changed");
    assert_eq!(reason(refused), "notesChanged");
    assert!(fixture.notes.join("old.md").exists());
    assert_eq!(read(&fixture.notes, "b.md"), "[[old]] edited\n");
}

#[tokio::test]
async fn a_note_changed_after_the_rename_refuses_the_undo() {
    let fixture = fixture().await;
    let request = request(&fixture.root, "old.md", "new.md");
    let preview = fixture
        .service
        .preview_note_rename(request.clone())
        .await
        .expect("preview");
    let started = apply(&fixture, &request, preview.token)
        .await
        .expect("rename");
    wait_for_terminal_operation(&fixture.service, started.id.into()).await;
    fs::write(fixture.notes.join("b.md"), "my later edit\n").expect("edit");

    let undo = fixture
        .service
        .undo_operation(started.id.into())
        .expect("undo");
    let undone = wait_for_terminal_operation(&fixture.service, undo.id.into()).await;
    assert_eq!(undone.state, OperationStateDto::Failed);
    assert!(fixture.notes.join("new.md").exists());
    assert_eq!(read(&fixture.notes, "b.md"), "my later edit\n");
}

#[tokio::test]
async fn a_rename_cannot_replace_a_note_or_leave_the_folder() {
    let fixture = fixture().await;
    for (to, expected) in [
        ("c.md", "notesExists"),
        ("missing/x.md", "notesPathUnavailable"),
        ("x.exe", "notesInvalidName"),
        (".hidden.md", "notesInvalidName"),
    ] {
        let refused = fixture
            .service
            .preview_note_rename(request(&fixture.root, "old.md", to))
            .await
            .expect_err(to);
        assert_eq!(reason(refused), expected, "{to}");
    }
    let mut outside = request(&fixture.root, "old.md", "x.md");
    outside.to = test_location(
        fixture
            ._dir
            .path()
            .join("settings")
            .parent()
            .expect("parent"),
    )
    .join("x.md")
    .expect("join")
    .into();
    let refused = fixture
        .service
        .preview_note_rename(outside)
        .await
        .expect_err("outside");
    assert_eq!(reason(refused), "notesInvalidName");
}
