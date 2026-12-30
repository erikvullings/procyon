//! `transformImages` (task 0536): new files, conflicts, report and undo, in temp roots only.

use std::io::Cursor;
use std::path::Path;
use std::time::Duration;

use fm_application::FileManagerService;
use fm_domain::Location;
use fm_transport_dto::{
    ImageFormatDto, ImageMetadataPolicyDto, ImageResizeDto, ImageResizeModeDto, ImageTransformDto,
    LocationDto, OperationConflictPolicyDto, OperationDto, OperationKindDto, OperationStateDto,
    RuntimeKindDto, StartOperationRequestDto,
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

fn write_picture(path: &Path, width: u32, height: u32) {
    let mut bytes = Vec::new();
    RgbImage::new(width, height)
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .expect("encode");
    std::fs::write(path, bytes).expect("fixture");
}

fn shrink_to(value: u32) -> ImageTransformDto {
    ImageTransformDto {
        turn: None,
        rotate_pixels: false,
        unaligned: None,
        color: None,
        resize: Some(ImageResizeDto {
            mode: ImageResizeModeDto::LongestSide,
            value,
            only_shrink: true,
        }),
        format: Some(ImageFormatDto::Jpeg),
        quality: 80,
        metadata: ImageMetadataPolicyDto::Keep,
        keep: Vec::new(),
        suffix: "-small".into(),
    }
}

async fn wait(service: &FileManagerService, id: Uuid) -> OperationDto {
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

async fn transform(
    service: &FileManagerService,
    files: &[&Path],
    plan: ImageTransformDto,
    policy: OperationConflictPolicyDto,
) -> OperationDto {
    let operation = service
        .start_operation(
            StartOperationRequestDto {
                operation_type: OperationKindDto::TransformImages,
                sources: files.iter().map(|path| location(path)).collect(),
                destination: None,
                destinations: vec![],
                conflict_policy: policy,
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
                image_transform: Some(plan),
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
            },
            None,
        )
        .expect("operation accepted");
    wait(service, operation.id).await
}

#[tokio::test]
async fn writes_new_files_beside_the_sources_and_can_be_undone() {
    let root = tempfile::tempdir().expect("temporary directory");
    let source = root.path().join("shot.png");
    write_picture(&source, 40, 20);
    let original = std::fs::read(&source).expect("read");
    let service = service(&root);

    let done = transform(
        &service,
        &[&source],
        shrink_to(10),
        OperationConflictPolicyDto::Ask,
    )
    .await;

    assert_eq!(
        done.state,
        OperationStateDto::Completed,
        "{:?}",
        done.errors
    );
    let output = image::open(root.path().join("shot-small.jpg")).expect("output");
    assert_eq!((output.width(), output.height()), (10, 5));
    assert_eq!(std::fs::read(&source).expect("read"), original);
    let undo = service
        .undo_operation(done.id.into())
        .expect("undo accepted");
    assert_eq!(
        wait(&service, undo.id).await.state,
        OperationStateDto::Completed
    );
    assert!(!root.path().join("shot-small.jpg").exists());
}

#[tokio::test]
async fn a_taken_name_is_never_overwritten_silently() {
    let root = tempfile::tempdir().expect("temporary directory");
    let source = root.path().join("shot.png");
    write_picture(&source, 40, 20);
    let existing = root.path().join("shot-small.jpg");
    std::fs::write(&existing, "mine").expect("existing");
    let service = service(&root);

    transform(
        &service,
        &[&source],
        shrink_to(10),
        OperationConflictPolicyDto::Skip,
    )
    .await;

    assert_eq!(std::fs::read_to_string(&existing).expect("read"), "mine");
}

#[tokio::test]
async fn a_picture_with_nothing_to_change_is_reported_not_copied() {
    let root = tempfile::tempdir().expect("temporary directory");
    let small = root.path().join("small.png");
    write_picture(&small, 4, 2);
    let large = root.path().join("large.png");
    write_picture(&large, 40, 20);
    let service = service(&root);
    let mut plan = shrink_to(10);
    plan.format = None;

    let done = transform(
        &service,
        &[&small, &large],
        plan,
        OperationConflictPolicyDto::Ask,
    )
    .await;

    assert_eq!(done.state, OperationStateDto::CompletedWithWarnings);
    assert!(
        done.errors
            .iter()
            .any(|error| error.message.contains("nothing to change"))
    );
    assert!(!root.path().join("small-small.png").exists());
    assert!(root.path().join("large-small.png").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_batch_computed_in_parallel_still_reports_and_resolves_each_file() {
    let root = tempfile::tempdir().expect("root");
    let service = service(&root);
    let pictures: Vec<_> = (0..24)
        .map(|at| root.path().join(format!("p{at:02}.png")))
        .collect();
    for (at, path) in pictures.iter().enumerate() {
        write_picture(path, 40 + at as u32, 20);
    }
    // One is not a picture, and one result name is taken.
    std::fs::write(&pictures[5], b"not an image").expect("broken");
    std::fs::write(root.path().join("p07-small.jpg"), b"mine").expect("taken");

    let files: Vec<&Path> = pictures.iter().map(std::path::PathBuf::as_path).collect();
    let done = transform(
        &service,
        &files,
        shrink_to(16),
        OperationConflictPolicyDto::RenameNew,
    )
    .await;

    assert_eq!(done.state, OperationStateDto::CompletedWithWarnings);
    assert_eq!(done.errors.len(), 1, "{:?}", done.errors);
    assert_eq!(done.progress.completed_items, 24);
    for at in (0..24).filter(|at| *at != 5 && *at != 7) {
        let written = root.path().join(format!("p{at:02}-small.jpg"));
        let (width, _) = image::image_dimensions(&written).expect("written");
        assert_eq!(width, 16, "{at}");
    }
    assert_eq!(
        std::fs::read(root.path().join("p07-small.jpg")).expect("kept"),
        b"mine"
    );
}
