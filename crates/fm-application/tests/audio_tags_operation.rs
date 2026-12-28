//! `editAudioTags` (task 0538): per-file changes, undo and cover extraction, in temp roots only.

use std::path::Path;
use std::time::Duration;

use fm_application::FileManagerService;
use fm_domain::Location;
use fm_transport_dto::{
    AudioTagChangesDto, AudioTagEditDto, LocationDto, OperationDto, OperationStateDto,
    ReadAudioTagsRequestDto, RuntimeKindDto, StartOperationRequestDto,
};
use uuid::Uuid;

fn location(path: &Path) -> LocationDto {
    LocationDto::from(Location::from_native_path(path).expect("location"))
}

/// Silent MPEG frames: enough for a tag to be written to.
fn write_song(path: &Path) {
    let mut frame = vec![0xFF, 0xFB, 0x90, 0x00];
    frame.resize(417, 0);
    std::fs::write(path, [frame.clone(), frame].concat()).expect("fixture");
}

async fn finished(service: &FileManagerService, id: Uuid) -> OperationDto {
    loop {
        let current = service.get_operation(id.into()).expect("operation");
        if matches!(
            current.state,
            OperationStateDto::Completed
                | OperationStateDto::CompletedWithWarnings
                | OperationStateDto::Failed
        ) {
            return current;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn edits_common_and_per_file_fields_and_can_be_undone() {
    let root = tempfile::tempdir().expect("temporary directory");
    let (first, second) = (root.path().join("a.mp3"), root.path().join("b.mp3"));
    write_song(&first);
    write_song(&second);
    let notes = root.path().join("notes.mp3");
    std::fs::write(&notes, "not audio").expect("fixture");
    let original = std::fs::read(&first).expect("read");
    let service = FileManagerService::new(
        RuntimeKindDto::BrowserServer,
        root.path().join("workspaces"),
        root.path().join("settings"),
    );
    let track = |number| AudioTagChangesDto {
        track: Some(number),
        ..Default::default()
    };
    let mut request: StartOperationRequestDto = serde_json::from_value(serde_json::json!({
        "type": "editAudioTags",
        "sources": [location(&first), location(&second), location(&notes)],
        "conflictPolicy": "ask",
    }))
    .expect("request");
    request.audio_tag_edit = Some(AudioTagEditDto {
        common: AudioTagChangesDto {
            album: Some("Notes".into()),
            ..Default::default()
        },
        per_file: vec![track(1), track(2), track(3)],
        backup_original: true,
    });

    let operation = service.start_operation(request, None).expect("started");
    let operation = finished(&service, operation.id).await;

    assert_eq!(
        operation.state,
        OperationStateDto::CompletedWithWarnings,
        "{:?}",
        operation.errors
    );
    let tags = service
        .read_audio_tags(ReadAudioTagsRequestDto {
            locations: vec![location(&first), location(&second), location(&notes)],
        })
        .await
        .expect("tags");
    assert_eq!(
        (tags[0].album.as_deref(), tags[0].track),
        (Some("Notes"), Some(1))
    );
    assert_eq!(
        (tags[1].album.as_deref(), tags[1].track),
        (Some("Notes"), Some(2))
    );
    assert!(!tags[2].readable);

    let undo = service.undo_operation(operation.id.into()).expect("undo");
    let undone = finished(&service, undo.id).await;

    assert_eq!(
        undone.state,
        OperationStateDto::Completed,
        "{:?}",
        undone.errors
    );
    assert_eq!(std::fs::read(&first).expect("read"), original);
}

#[tokio::test]
async fn extracts_the_cover_beside_the_song_without_replacing_anything() {
    let root = tempfile::tempdir().expect("temporary directory");
    let song = root.path().join("a.mp3");
    write_song(&song);
    let picture = [0xFF, 0xD8, 0xFF, 0xD9];
    let tagged = fm_metadata::apply_audio_edit(
        &std::fs::read(&song).expect("read"),
        &fm_metadata::AudioTagEdit {
            cover: fm_metadata::TagChange::Set(picture.to_vec()),
            ..Default::default()
        },
    )
    .expect("tagged");
    std::fs::write(&song, tagged).expect("write");
    let service = FileManagerService::new(
        RuntimeKindDto::BrowserServer,
        root.path().join("workspaces"),
        root.path().join("settings"),
    );

    let first = service.extract_audio_cover(location(&song)).await;
    let second = service.extract_audio_cover(location(&song)).await;

    assert!(first.is_ok() && second.is_ok(), "{first:?} {second:?}");
    for name in ["a cover.jpg", "a cover 2.jpg"] {
        assert_eq!(std::fs::read(root.path().join(name)).expect(name), picture);
    }
}
