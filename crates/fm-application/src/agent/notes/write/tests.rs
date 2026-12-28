use std::fs;
use std::path::PathBuf;

use chrono::{NaiveDate, TimeZone as _, Utc};
use fm_domain::Location;
use fm_settings::{NotesCaptureTarget, NotesPreferences};

use super::super::store::tests::{location_of, registry};
use super::super::store::{NotesError, NotesStore};
use super::{capture, daily_file_name, daily_note, save_attachment, validate_preferences};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";

async fn folder() -> (tempfile::TempDir, PathBuf, NotesStore) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    fs::create_dir_all(&root).unwrap();
    let store = NotesStore::open(&registry(), &location_of(&root))
        .await
        .unwrap();
    (dir, root, store)
}

fn day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 1, 9).unwrap()
}

fn at(store: &NotesStore, path: &str) -> Location {
    path.split('/')
        .fold(store.root().clone(), |location, part| {
            location.join(part).unwrap()
        })
}

#[test]
fn the_date_format_names_the_file() {
    assert_eq!(daily_file_name("YYYY-MM-DD", day()), "2026-01-09.md");
    assert_eq!(daily_file_name("DD.MM.YY log", day()), "09.01.26 log.md");
}

#[test]
fn preferences_cannot_point_outside_the_folder_or_name_unportable_files() {
    let with = |change: fn(&mut NotesPreferences)| {
        let mut preferences = NotesPreferences::default();
        change(&mut preferences);
        validate_preferences(preferences)
    };
    assert!(with(|_| {}).is_ok());
    for refused in [
        with(|p| p.daily_folder = "../x".into()),
        with(|p| p.daily_folder = ".git".into()),
        with(|p| p.daily_format = "YYYY/MM".into()),
        with(|p| p.daily_format = "HH:mm".into()),
        with(|p| p.daily_format = "  ".into()),
        with(|p| p.attachments_folder = "/abs".into()),
        with(|p| p.daily_template = "../t.md".into()),
        with(|p| p.inbox_path = "inbox".into()),
        with(|p| p.inbox_path = "CON.md".into()),
    ] {
        assert!(matches!(refused, Err(NotesError::InvalidName(_))));
    }
}

#[tokio::test]
async fn todays_note_is_created_from_the_template_once_and_never_replaced() {
    let (_dir, root, store) = folder().await;
    fs::write(root.join("template.md"), "# {{date}} at {{time}}\n").unwrap();
    let preferences = NotesPreferences {
        daily_template: "template.md".into(),
        ..NotesPreferences::default()
    };

    let first = daily_note(&store, &preferences, day(), "08:30")
        .await
        .unwrap();
    assert!(first.created);
    assert_eq!(first.path, "daily/2026-01-09.md");
    let file = root.join("daily").join("2026-01-09.md");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "# 2026-01-09 at 08:30\n"
    );

    fs::write(&file, "mine").unwrap();
    let again = daily_note(&store, &preferences, day(), "09:00")
        .await
        .unwrap();
    assert!(!again.created);
    assert_eq!(fs::read_to_string(&file).unwrap(), "mine");
    assert_eq!(fs::read_dir(root.join("daily")).unwrap().count(), 1);
}

#[tokio::test]
async fn capture_appends_one_line_to_the_inbox_or_todays_note() {
    let (_dir, root, store) = folder().await;
    fs::write(root.join("inbox.md"), "# Inbox\n- old").unwrap();
    let mut preferences = NotesPreferences::default();
    capture(&store, &preferences, day(), "08:00", "  buy\nmilk ")
        .await
        .unwrap();
    assert_eq!(
        fs::read_to_string(root.join("inbox.md")).unwrap(),
        "# Inbox\n- old\n- buy milk\n"
    );

    preferences.capture_target = NotesCaptureTarget::Daily;
    let target = capture(&store, &preferences, day(), "08:00", "call")
        .await
        .unwrap();
    assert_eq!(target.path, "daily/2026-01-09.md");
    assert_eq!(
        fs::read_to_string(root.join("daily").join("2026-01-09.md")).unwrap(),
        "# 2026-01-09\n\n- call\n"
    );
    assert_eq!(
        capture(&store, &preferences, day(), "08:00", " \n ").await,
        Err(NotesError::Empty)
    );
}

#[tokio::test]
async fn a_pasted_image_is_saved_beside_the_note_and_linked_without_overwriting() {
    let (_dir, root, store) = folder().await;
    fs::create_dir_all(root.join("ops")).unwrap();
    fs::write(root.join("ops").join("My Note.md"), "x").unwrap();
    let preferences = NotesPreferences::default();
    let now = Utc.with_ymd_and_hms(2026, 1, 9, 8, 0, 5).unwrap();
    let note = at(&store, "ops/My Note.md");

    let (first, markdown) = save_attachment(&store, &preferences, &note, PNG, now)
        .await
        .unwrap();
    assert_eq!(markdown, "![](attachments/my-note-20260109-080005.png)");
    assert_eq!(
        first,
        at(&store, "ops/attachments/my-note-20260109-080005.png")
    );
    let (_, again) = save_attachment(&store, &preferences, &note, PNG, now)
        .await
        .unwrap();
    assert_eq!(again, "![](attachments/my-note-20260109-080005-2.png)");
    assert_eq!(
        fs::read(root.join("ops/attachments/my-note-20260109-080005.png")).unwrap(),
        PNG
    );
}

#[tokio::test]
async fn attachments_refuse_other_data_and_notes_outside_the_folder() {
    let (dir, root, store) = folder().await;
    fs::write(root.join("a.md"), "x").unwrap();
    fs::write(dir.path().join("outside.md"), "x").unwrap();
    let preferences = NotesPreferences::default();
    let now = Utc::now();
    let note = at(&store, "a.md");
    assert_eq!(
        save_attachment(&store, &preferences, &note, b"<svg/>", now).await,
        Err(NotesError::InvalidImage)
    );
    let outside = location_of(dir.path()).join("outside.md").unwrap();
    assert!(matches!(
        save_attachment(&store, &preferences, &outside, PNG, now).await,
        Err(NotesError::NotAvailable(_))
    ));
}

#[cfg(unix)]
#[tokio::test]
async fn nothing_is_written_through_a_link_out_of_the_folder() {
    let (dir, root, store) = folder().await;
    let elsewhere = dir.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::write(root.join("a.md"), "x").unwrap();
    for name in ["attachments", "daily"] {
        std::os::unix::fs::symlink(&elsewhere, root.join(name)).unwrap();
    }
    fs::write(elsewhere.join("inbox.md"), "keep").unwrap();
    std::os::unix::fs::symlink(elsewhere.join("inbox.md"), root.join("inbox.md")).unwrap();
    let preferences = NotesPreferences::default();

    assert!(
        save_attachment(&store, &preferences, &at(&store, "a.md"), PNG, Utc::now())
            .await
            .is_err()
    );
    assert!(
        daily_note(&store, &preferences, day(), "08:00")
            .await
            .is_err()
    );
    assert!(
        capture(&store, &preferences, day(), "08:00", "x")
            .await
            .is_err()
    );
    assert_eq!(
        fs::read_to_string(elsewhere.join("inbox.md")).unwrap(),
        "keep"
    );
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 1);
}

#[tokio::test]
async fn a_capture_keeps_windows_line_endings() {
    let (_dir, root, store) = folder().await;
    fs::write(root.join("Inbox.md"), "# Inbox\r\n\r\nno end").unwrap();
    let preferences = NotesPreferences {
        inbox_path: "Inbox.md".into(),
        capture_target: NotesCaptureTarget::Inbox,
        ..NotesPreferences::default()
    };
    capture(&store, &preferences, day(), "09:00", "line")
        .await
        .unwrap();
    assert_eq!(
        fs::read_to_string(root.join("Inbox.md")).unwrap(),
        "# Inbox\r\n\r\nno end\r\n- line\r\n"
    );
}
