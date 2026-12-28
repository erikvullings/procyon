//! `editPdf` (task 0537): new files, naming, reports and undo, in temp roots only.

use std::io::Cursor;
use std::path::Path;
use std::time::Duration;

use fm_application::FileManagerService;
use fm_domain::Location;
use fm_metadata::load_pdf;
use fm_transport_dto::{
    LocationDto, OperationConflictPolicyDto, OperationDto, OperationKindDto, OperationStateDto,
    PdfActionDto, PdfCompressionDto, PdfEditDto, PdfPageSizeDto, RuntimeKindDto,
    StartOperationRequestDto,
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

fn write_picture(path: &Path) {
    let mut bytes = Vec::new();
    RgbImage::new(40, 20)
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .expect("encode");
    std::fs::write(path, bytes).expect("fixture");
}

fn edit(action: PdfActionDto) -> PdfEditDto {
    PdfEditDto {
        action,
        pages: String::new(),
        every: None,
        degrees: None,
        page_size: PdfPageSizeDto::Fit,
        compression: PdfCompressionDto::Email,
        password: None,
        remove_protection: false,
        name: None,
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

async fn run(service: &FileManagerService, files: &[&Path], edit: PdfEditDto) -> OperationDto {
    let operation = service
        .start_operation(
            StartOperationRequestDto {
                operation_type: OperationKindDto::EditPdf,
                sources: files.iter().map(|path| location(path)).collect(),
                destination: None,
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
                pdf_edit: Some(edit),
                audio_tag_edit: None,
                git_commit: None,
                symlink_policy: Default::default(),
                permanent_delete_confirmed: false,
                override_read_only: false,
                link: None,
                verify_transfer: false,
                keep_modified_times: None,
                allow_partial: false,
            },
            None,
        )
        .expect("operation accepted");
    wait(service, operation.id).await
}

fn pages(path: &Path) -> u32 {
    load_pdf(&std::fs::read(path).expect("read"), None)
        .expect("pdf")
        .page_count()
}

#[tokio::test]
async fn pictures_become_a_pdf_that_splits_merges_and_can_be_undone() {
    let root = tempfile::tempdir().expect("temporary directory");
    let (first, second, third) = (
        root.path().join("a.png"),
        root.path().join("b.png"),
        root.path().join("c.png"),
    );
    for path in [&first, &second, &third] {
        write_picture(path);
    }
    let service = service(&root);

    let done = run(
        &service,
        &[&first, &second, &third],
        edit(PdfActionDto::ImagesToPdf),
    )
    .await;
    assert_eq!(
        done.state,
        OperationStateDto::Completed,
        "{:?}",
        done.errors
    );
    let album = root.path().join("a.pdf");
    assert_eq!(pages(&album), 3);

    let mut split = edit(PdfActionDto::Split);
    split.every = Some(2);
    let done = run(&service, &[&album], split).await;
    assert_eq!(
        done.state,
        OperationStateDto::Completed,
        "{:?}",
        done.errors
    );
    let parts = [
        root.path().join("a-part1.pdf"),
        root.path().join("a-part2.pdf"),
    ];
    assert_eq!((pages(&parts[0]), pages(&parts[1])), (2, 1));

    let mut merge = edit(PdfActionDto::Merge);
    merge.name = Some("all.pdf".into());
    let done = run(&service, &[&parts[0], &parts[1]], merge).await;
    assert_eq!(
        done.state,
        OperationStateDto::Completed,
        "{:?}",
        done.errors
    );
    assert_eq!(pages(&root.path().join("all.pdf")), 3);

    let undo = service
        .undo_operation(done.id.into())
        .expect("undo accepted");
    assert_eq!(
        wait(&service, undo.id).await.state,
        OperationStateDto::Completed
    );
    assert!(!root.path().join("all.pdf").exists());
}

#[tokio::test]
async fn a_file_that_is_not_a_pdf_is_reported_and_the_others_are_done() {
    let root = tempfile::tempdir().expect("temporary directory");
    let picture = root.path().join("a.png");
    write_picture(&picture);
    let service = service(&root);
    run(&service, &[&picture], edit(PdfActionDto::ImagesToPdf)).await;
    let broken = root.path().join("broken.pdf");
    std::fs::write(&broken, "nothing").expect("fixture");
    let mut rotate = edit(PdfActionDto::Rotate);
    rotate.degrees = Some(90);

    let done = run(&service, &[&broken, &root.path().join("a.pdf")], rotate).await;

    assert_eq!(done.state, OperationStateDto::CompletedWithWarnings);
    assert!(
        done.errors
            .iter()
            .any(|error| error.message.contains("broken.pdf"))
    );
    assert!(root.path().join("a-rotated.pdf").exists());
}
