//! `editPdf` (task 0537): new files, naming, split name templates, page arrangement, conflicts,
//! reports and undo, in temp roots only.

use std::io::Cursor;
use std::path::Path;
use std::time::Duration;

use fm_application::{ApplicationError, FileManagerService};
use fm_domain::Location;
use fm_events::{BackendEventPayload, SessionId, SubscriptionEvent};
use fm_metadata::load_pdf;
use fm_transport_dto::{
    ConflictResolutionDto, LocationDto, OperationConflictPolicyDto, OperationDto, OperationKindDto,
    OperationStateDto, PdfActionDto, PdfCompressionDto, PdfEditDto, PdfPageDto, PdfPageSizeDto,
    ResolveOperationConflictRequestDto, RuntimeKindDto, StartOperationRequestDto,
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
        name_template: None,
        arrangement: Vec::new(),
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

fn start(
    service: &FileManagerService,
    files: &[&Path],
    edit: PdfEditDto,
) -> Result<OperationDto, ApplicationError> {
    service.start_operation(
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
}

async fn run(service: &FileManagerService, files: &[&Path], edit: PdfEditDto) -> OperationDto {
    let operation = start(service, files, edit).expect("operation accepted");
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

/// A PDF of `count` pages at `path`.
async fn write_pdf(service: &FileManagerService, path: &Path, count: usize) {
    let picture = path.with_extension("png");
    write_picture(&picture);
    let pictures = vec![picture.as_path(); count];
    let mut request = edit(PdfActionDto::ImagesToPdf);
    request.name = Some(
        path.file_name()
            .expect("name")
            .to_string_lossy()
            .into_owned(),
    );
    let done = run(service, &pictures, request).await;
    assert_eq!(done.state, OperationStateDto::Completed);
}

fn split(template: &str) -> PdfEditDto {
    PdfEditDto {
        every: Some(1),
        name_template: Some(template.to_owned()),
        ..edit(PdfActionDto::Split)
    }
}

/// Waits until the operation finishes or asks about a name.
async fn settle(service: &FileManagerService, id: Uuid) -> OperationDto {
    for _ in 0..2_000 {
        let current = service.get_operation(id.into()).expect("operation");
        if matches!(
            current.state,
            OperationStateDto::Completed
                | OperationStateDto::CompletedWithWarnings
                | OperationStateDto::Failed
                | OperationStateDto::WaitingForConflictResolution
        ) {
            return current;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the operation did not settle");
}

#[tokio::test]
async fn split_parts_are_named_from_the_template() {
    let root = tempfile::tempdir().expect("temporary directory");
    let source = root.path().join("scan.pdf");
    let service = service(&root);
    write_pdf(&service, &source, 2).await;

    let done = run(&service, &[&source], split("{n} of {name}")).await;

    assert_eq!(
        done.state,
        OperationStateDto::Completed,
        "{:?}",
        done.errors
    );
    assert_eq!(pages(&root.path().join("1 of scan.pdf")), 1);
    assert_eq!(pages(&root.path().join("2 of scan.pdf")), 1);
}

#[tokio::test]
async fn a_name_that_leaves_the_folder_or_repeats_is_refused() {
    let root = tempfile::tempdir().expect("temporary directory");
    let source = root.path().join("scan.pdf");
    let service = service(&root);
    write_pdf(&service, &source, 2).await;

    for template in [
        "../{n}",
        "a/{n}",
        "a\\{n}",
        "{name}",
        "{n}{page}",
        "{n}\nx",
        "{n",
    ] {
        assert!(
            start(&service, &[&source], split(template)).is_err(),
            "{template:?}"
        );
    }
    for name in ["../out.pdf", "a/out.pdf", ".."] {
        let arrange = PdfEditDto {
            arrangement: vec![PdfPageDto { page: 1, rotate: 0 }],
            name: Some(name.to_owned()),
            ..edit(PdfActionDto::Arrange)
        };
        assert!(start(&service, &[&source], arrange).is_err(), "{name:?}");
    }
}

#[tokio::test]
async fn overwriting_one_part_does_not_overwrite_the_next_unasked() {
    let root = tempfile::tempdir().expect("temporary directory");
    let source = root.path().join("scan.pdf");
    let service = service(&root);
    write_pdf(&service, &source, 2).await;
    let first = root.path().join("scan-1.pdf");
    let second = root.path().join("scan-2.pdf");
    std::fs::write(&first, "mine").expect("existing");
    std::fs::write(&second, "also mine").expect("existing");
    let overwrite = || ResolveOperationConflictRequestDto {
        resolution: ConflictResolutionDto::Overwrite,
        apply_to_all_similar: false,
    };

    let started = start(&service, &[&source], split("{name}-{n}")).expect("accepted");
    let waiting = settle(&service, started.id).await;
    assert_eq!(
        waiting.state,
        OperationStateDto::WaitingForConflictResolution
    );
    service
        .resolve_operation_conflict(started.id.into(), overwrite())
        .expect("resolved");
    for _ in 0..500 {
        if std::fs::read(&first).is_ok_and(|bytes| bytes.starts_with(b"%PDF")) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let waiting = settle(&service, started.id).await;
    assert_eq!(
        waiting.state,
        OperationStateDto::WaitingForConflictResolution
    );
    assert_eq!(std::fs::read_to_string(&second).expect("read"), "also mine");
    service
        .resolve_operation_conflict(started.id.into(), overwrite())
        .expect("resolved");
    assert_eq!(
        wait(&service, started.id).await.state,
        OperationStateDto::Completed
    );
    assert_eq!(pages(&second), 1);
}

#[tokio::test]
async fn overwrite_all_answers_every_part() {
    let root = tempfile::tempdir().expect("temporary directory");
    let source = root.path().join("scan.pdf");
    let service = service(&root);
    write_pdf(&service, &source, 3).await;
    for part in 1..=3 {
        std::fs::write(root.path().join(format!("scan-{part}.pdf")), "old").expect("existing");
    }

    let mut events = service
        .event_bus()
        .subscribe_all_workspaces(SessionId::new("overwrite-all"), None);

    let started = start(&service, &[&source], split("{name}-{n}")).expect("accepted");
    settle(&service, started.id).await;
    service
        .resolve_operation_conflict(
            started.id.into(),
            ResolveOperationConflictRequestDto {
                resolution: ConflictResolutionDto::Overwrite,
                apply_to_all_similar: true,
            },
        )
        .expect("resolved");

    assert_eq!(
        wait(&service, started.id).await.state,
        OperationStateDto::Completed
    );
    for part in 1..=3 {
        assert_eq!(pages(&root.path().join(format!("scan-{part}.pdf"))), 1);
    }
    // Asked once: an answer for all is not asked for, or worked out, again per part.
    let mut asked = 0;
    while let Ok(Ok(SubscriptionEvent::Event(event))) =
        tokio::time::timeout(Duration::from_millis(200), events.recv()).await
    {
        if matches!(event.payload, BackendEventPayload::OperationConflict { .. }) {
            asked += 1;
        }
    }
    assert_eq!(asked, 1);
}

#[tokio::test]
async fn several_files_need_their_own_part_names() {
    let root = tempfile::tempdir().expect("temporary directory");
    let (first, second) = (root.path().join("a.pdf"), root.path().join("b.pdf"));
    let service = service(&root);
    write_pdf(&service, &first, 2).await;
    write_pdf(&service, &second, 2).await;

    assert!(start(&service, &[&first, &second], split("page-{n}")).is_err());
    let done = run(&service, &[&first, &second], split("{name}-{n}")).await;
    assert_eq!(done.state, OperationStateDto::Completed);
}

#[tokio::test]
async fn an_arrangement_is_saved_as_a_new_file() {
    let root = tempfile::tempdir().expect("temporary directory");
    let source = root.path().join("scan.pdf");
    let service = service(&root);
    write_pdf(&service, &source, 3).await;
    let original = std::fs::read(&source).expect("read");
    let arrange = PdfEditDto {
        arrangement: vec![
            PdfPageDto {
                page: 3,
                rotate: 90,
            },
            PdfPageDto { page: 1, rotate: 0 },
        ],
        ..edit(PdfActionDto::Arrange)
    };

    let done = run(&service, &[&source], arrange).await;

    assert_eq!(
        done.state,
        OperationStateDto::Completed,
        "{:?}",
        done.errors
    );
    assert_eq!(pages(&root.path().join("scan-edited.pdf")), 2);
    assert_eq!(std::fs::read(&source).expect("read"), original);
}
