//! Colour tags follow Procyon's own operations (task 0330), confined to temporary roots.

use std::{fs, time::Duration};

use fm_application::FileManagerService;
use fm_domain::Location;
use fm_transport_dto::{
    AssignFileTagRequestDto, CreateFileTagRequestDto, GetFileTagsRequestDto, LocationDto,
    OperationConflictPolicyDto, OperationKindDto, OperationStateDto, RuntimeKindDto,
    StartOperationRequestDto, TagColorDto,
};

fn service(root: &tempfile::TempDir) -> FileManagerService {
    FileManagerService::new(
        RuntimeKindDto::BrowserServer,
        root.path().join("workspaces"),
        root.path().join("settings"),
    )
}

fn request(
    kind: OperationKindDto,
    source: &Location,
    destination: Option<&Location>,
) -> StartOperationRequestDto {
    StartOperationRequestDto {
        operation_type: kind,
        sources: vec![source.clone().into()],
        destination: destination.map(|location| location.clone().into()),
        destinations: vec![],
        conflict_policy: OperationConflictPolicyDto::Ask,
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
        permanent_delete_confirmed: true,
        override_read_only: false,
        link: None,
        verify_transfer: false,
        keep_modified_times: None,
        keep_windows_metadata: None,
        allow_partial: false,
    }
}

async fn run(service: &FileManagerService, request: StartOperationRequestDto) {
    let id = service.start_operation(request, None).expect("accepted").id;
    for _ in 0..200 {
        match service.get_operation(id.into()).expect("operation").state {
            OperationStateDto::Completed => return,
            OperationStateDto::Failed => panic!("operation failed"),
            _ => tokio::time::sleep(Duration::from_millis(10)).await,
        }
    }
    panic!("operation did not finish");
}

fn tag_ids(service: &FileManagerService, location: &Location) -> Vec<String> {
    service
        .file_tags(GetFileTagsRequestDto {
            locations: vec![LocationDto::from(location.clone())],
        })
        .expect("tags")
        .tags
        .into_iter()
        .flat_map(|row| row.tag_ids)
        .collect()
}

/// The observer runs just after an operation reaches its terminal state.
async fn eventually(check: impl Fn() -> bool) {
    for _ in 0..200 {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the tags did not follow the operation");
}

fn tag(service: &FileManagerService, location: &Location, name: &str) -> String {
    let id = service
        .create_file_tag(CreateFileTagRequestDto {
            name: name.to_owned(),
            color: TagColorDto::Red,
        })
        .expect("create")
        .id;
    service
        .assign_file_tag(AssignFileTagRequestDto {
            locations: vec![location.clone().into()],
            tag_id: id.clone(),
            assigned: true,
        })
        .expect("assign");
    id
}

#[tokio::test]
async fn a_renamed_file_keeps_its_tag_and_a_deleted_one_loses_it() {
    let root = tempfile::tempdir().expect("temporary root");
    fs::write(root.path().join("a.txt"), b"a").expect("fixture");
    let service = service(&root);
    let before = Location::from_native_path(&root.path().join("a.txt")).unwrap();
    let after = Location::from_native_path(&root.path().join("b.txt")).unwrap();
    let id = tag(&service, &before, "Urgent");

    run(
        &service,
        request(OperationKindDto::Rename, &before, Some(&after)),
    )
    .await;
    eventually(|| tag_ids(&service, &after) == vec![id.clone()]).await;
    assert!(tag_ids(&service, &before).is_empty());

    run(&service, request(OperationKindDto::Delete, &after, None)).await;
    eventually(|| tag_ids(&service, &after).is_empty()).await;
    // The tag itself stays; only its entries are gone.
    assert_eq!(service.list_file_tags().tags[0].count, 0);
}

#[tokio::test]
async fn tags_survive_a_restart() {
    let root = tempfile::tempdir().expect("temporary root");
    let file = Location::from_native_path(&root.path().join("a.txt")).unwrap();
    let id = tag(&service(&root), &file, "Done");
    let reopened = service(&root);
    assert_eq!(tag_ids(&reopened, &file), vec![id]);
    assert_eq!(reopened.list_file_tags().tags[0].tag.name, "Done");
}
