//! The operation engine working inside an unlocked Cryptomator vault (task 0535).
#![allow(clippy::unwrap_used)]

use std::{fs, time::Duration};

use fm_application::FileManagerService;
use fm_domain::Location;
use fm_transport_dto::{
    EncryptedFolderOpenRequestDto, LocationDto, OperationStateDto, RuntimeKindDto,
    StartOperationRequestDto,
};
use serde_json::{Value, json};

async fn run(service: &FileManagerService, request: Value) {
    let request: StartOperationRequestDto = serde_json::from_value(request).unwrap();
    let started = service.start_operation(request, None).unwrap();
    for _ in 0..1000 {
        let operation = service.get_operation(started.id.into()).unwrap();
        match operation.state {
            OperationStateDto::Completed => return,
            OperationStateDto::Failed | OperationStateDto::CompletedWithWarnings => {
                panic!("{operation:?}")
            }
            _ => tokio::time::sleep(Duration::from_millis(10)).await,
        }
    }
    panic!("the operation did not finish");
}

fn child(location: &LocationDto, name: &str) -> Value {
    let uri = format!("{}/{name}", location.uri.trim_end_matches('/'));
    json!({ "providerId": location.provider_id, "uri": uri })
}

#[tokio::test]
async fn files_are_copied_moved_and_duplicated_inside_a_vault() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("safe");
    fs::create_dir(&folder).unwrap();
    let outside = root.path().join("letter.txt");
    fs::write(&outside, b"dear").unwrap();
    let service = FileManagerService::new(
        RuntimeKindDto::BrowserServer,
        root.path().join("workspaces"),
        root.path().join("settings"),
    );
    let vault = service
        .create_encrypted_folder(EncryptedFolderOpenRequestDto {
            folder: Location::from_native_path(&folder.canonicalize().unwrap())
                .unwrap()
                .into(),
            passphrase: Some("correct horse".to_owned()),
            remember: false,
            name: None,
        })
        .await
        .unwrap()
        .location;
    let outside: LocationDto = Location::from_native_path(&outside).unwrap().into();

    let start = |kind: &str, sources: Value, destination: Value| {
        json!({
            "type": kind,
            "sources": sources,
            "destination": destination,
            "conflictPolicy": "ask",
        })
    };
    run(&service, start("copy", json!([outside]), json!(vault))).await;
    run(
        &service,
        json!({
            "type": "createDirectory",
            "sources": [],
            "destination": vault,
            "name": "kept",
            "conflictPolicy": "ask",
        }),
    )
    .await;
    let kept = child(&vault, "kept");
    run(
        &service,
        start("copy", json!([child(&vault, "letter.txt")]), kept.clone()),
    )
    .await;
    run(
        &service,
        start(
            "duplicate",
            json!([child(&vault, "letter.txt")]),
            Value::Null,
        ),
    )
    .await;
    run(
        &service,
        start("move", json!([child(&vault, "letter (1).txt")]), kept),
    )
    .await;

    let out = root.path().join("out");
    fs::create_dir(&out).unwrap();
    let out_location: LocationDto = Location::from_native_path(&out).unwrap().into();
    run(
        &service,
        start("copy", json!([child(&vault, "kept")]), json!(out_location)),
    )
    .await;
    assert_eq!(fs::read(out.join("kept/letter.txt")).unwrap(), b"dear");
    assert_eq!(fs::read(out.join("kept/letter (1).txt")).unwrap(), b"dear");
}

#[tokio::test]
async fn the_assistant_does_not_see_into_an_unlocked_vault() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("safe");
    fs::create_dir(&folder).unwrap();
    let outside = root.path().join("letter.txt");
    fs::write(&outside, b"dear").unwrap();
    let service = FileManagerService::new(
        RuntimeKindDto::BrowserServer,
        root.path().join("workspaces"),
        root.path().join("settings"),
    );
    let vault = service
        .create_encrypted_folder(EncryptedFolderOpenRequestDto {
            folder: Location::from_native_path(&folder.canonicalize().unwrap())
                .unwrap()
                .into(),
            passphrase: Some("correct horse".to_owned()),
            remember: false,
            name: None,
        })
        .await
        .unwrap()
        .location;
    let outside: LocationDto = Location::from_native_path(&outside).unwrap().into();
    run(
        &service,
        json!({
            "type": "copy",
            "sources": [outside],
            "destination": vault,
            "conflictPolicy": "ask",
        }),
    )
    .await;

    let plain = Location::from_native_path(root.path()).unwrap();
    assert!(!service.chat_files(&plain.uri).await.files.is_empty());
    assert!(service.chat_files(&vault.uri).await.files.is_empty());
    assert!(
        service
            .terminal_assist_files(&vault.uri)
            .await
            .files
            .is_empty()
    );
}
