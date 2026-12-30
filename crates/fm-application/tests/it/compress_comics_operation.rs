//! `compressComics` (task 0562): copies, overwrites with undo and folder discovery, in temp roots
//! only. The library's own rules are tested in its repository; these pin the Procyon side.

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use fm_application::FileManagerService;
use fm_domain::Location;
use fm_transport_dto::{
    ComicCompressionDto, ComicCopyNamingDto, ComicFormatDto, ComicLandscapeDto, ComicOutputDto,
    ComicResizeModeDto, LocationDto, OperationConflictPolicyDto, OperationDto, OperationKindDto,
    OperationStateDto, RuntimeKindDto, StartOperationRequestDto,
};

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

/// A CBZ with two PNG pages, so the library has real images to re-encode.
fn comic_bytes() -> Vec<u8> {
    let mut pages = Vec::new();
    for shade in [40u8, 200] {
        let image = image::RgbImage::from_fn(64, 90, |x, y| {
            image::Rgb([shade, (x % 256) as u8, (y % 256) as u8])
        });
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(image)
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("encode page");
        pages.push(png);
    }
    let mut bytes = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(Cursor::new(&mut bytes));
        let options = zip::write::SimpleFileOptions::default();
        for (index, page) in pages.iter().enumerate() {
            zip.start_file(format!("{index:03}.png"), options)
                .expect("entry");
            zip.write_all(page).expect("page bytes");
        }
        zip.finish().expect("zip");
    }
    bytes
}

fn comic_dto(output: ComicOutputDto) -> ComicCompressionDto {
    ComicCompressionDto {
        quality: 80,
        target_height: 90,
        max_dimension: 64,
        resize_mode: ComicResizeModeDto::Height,
        format: ComicFormatDto::Webp,
        landscape: ComicLandscapeDto::Keep,
        skip_compression: false,
        // Zero writes the result even when it is no smaller, so the tests always have output.
        min_savings: 0.0,
        output,
        copy_naming: ComicCopyNamingDto::Optimized,
    }
}

async fn wait(service: &FileManagerService, id: uuid::Uuid) -> OperationDto {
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

async fn compress(
    service: &FileManagerService,
    sources: &[PathBuf],
    options: ComicCompressionDto,
) -> OperationDto {
    let operation = service
        .start_operation(
            StartOperationRequestDto {
                operation_type: OperationKindDto::CompressComics,
                sources: sources.iter().map(|path| location(path)).collect(),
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
                pdf_edit: None,
                audio_tag_edit: None,
                comic_compression: Some(options),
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
async fn copy_writes_a_new_cbr_and_undo_removes_it() {
    let root = tempfile::tempdir().expect("temporary directory");
    let book = root.path().join("Book.cbz");
    let original = comic_bytes();
    std::fs::write(&book, &original).expect("fixture");
    let service = service(&root);

    let done = compress(
        &service,
        std::slice::from_ref(&book),
        comic_dto(ComicOutputDto::Copy),
    )
    .await;
    assert_eq!(
        done.state,
        OperationStateDto::Completed,
        "{:?}",
        done.errors
    );
    let copy = root.path().join("Book optimized_webp_q80.cbr");
    assert!(copy.is_file(), "the copy should exist");
    assert_eq!(
        std::fs::read(&book).expect("input"),
        original,
        "input untouched"
    );
    assert!(done.undo.available, "{:?}", done.undo.reason);

    let undo = service
        .undo_operation(done.id.into())
        .expect("undo accepted");
    assert_eq!(
        wait(&service, undo.id).await.state,
        OperationStateDto::Completed
    );
    assert!(!copy.exists(), "undo removes the copy");
    assert_eq!(std::fs::read(&book).expect("input"), original);
}

#[tokio::test]
async fn overwrite_replaces_the_comic_and_undo_restores_the_original() {
    let root = tempfile::tempdir().expect("temporary directory");
    let book = root.path().join("Book.cbz");
    let original = comic_bytes();
    std::fs::write(&book, &original).expect("fixture");
    let service = service(&root);

    let done = compress(
        &service,
        std::slice::from_ref(&book),
        comic_dto(ComicOutputDto::Overwrite),
    )
    .await;
    assert_eq!(
        done.state,
        OperationStateDto::Completed,
        "{:?}",
        done.errors
    );
    let replaced = root.path().join("Book.cbr");
    let backup = root.path().join("Book_original.cbz");
    assert!(replaced.is_file(), "the result takes the name with .cbr");
    assert!(!book.exists(), "the original moved out of the way");
    assert_eq!(std::fs::read(&backup).expect("backup"), original);
    assert!(done.undo.available, "{:?}", done.undo.reason);

    let undo = service
        .undo_operation(done.id.into())
        .expect("undo accepted");
    assert_eq!(
        wait(&service, undo.id).await.state,
        OperationStateDto::Completed
    );
    assert!(!replaced.exists());
    assert!(!backup.exists());
    assert_eq!(std::fs::read(&book).expect("restored"), original);
}

#[tokio::test]
async fn an_existing_copy_is_never_replaced() {
    let root = tempfile::tempdir().expect("temporary directory");
    let book = root.path().join("Book.cbz");
    let original = comic_bytes();
    std::fs::write(&book, &original).expect("fixture");
    let existing = root.path().join("Book optimized_webp_q80.cbr");
    std::fs::write(&existing, b"keep me").expect("existing copy");
    let service = service(&root);

    let done = compress(&service, &[book], comic_dto(ComicOutputDto::Copy)).await;
    assert_eq!(done.state, OperationStateDto::CompletedWithWarnings);
    assert_eq!(done.errors.len(), 1);
    assert_eq!(done.errors[0].code.as_deref(), Some("comicOutputExists"));
    assert_eq!(std::fs::read(&existing).expect("existing"), b"keep me");
}

#[tokio::test]
async fn a_folder_compresses_its_comics_and_ignores_other_files() {
    let root = tempfile::tempdir().expect("temporary directory");
    let shelf = root.path().join("Shelf");
    std::fs::create_dir(&shelf).expect("folder");
    std::fs::write(shelf.join("One.cbz"), comic_bytes()).expect("comic");
    std::fs::write(shelf.join("Two.cbz"), comic_bytes()).expect("comic");
    std::fs::write(shelf.join("notes.txt"), b"not a comic").expect("text");
    let service = service(&root);

    let done = compress(
        &service,
        std::slice::from_ref(&shelf),
        comic_dto(ComicOutputDto::Copy),
    )
    .await;
    assert_eq!(
        done.state,
        OperationStateDto::Completed,
        "{:?}",
        done.errors
    );
    assert!(shelf.join("One optimized_webp_q80.cbr").is_file());
    assert!(shelf.join("Two optimized_webp_q80.cbr").is_file());
    assert!(!shelf.join("notes optimized_webp_q80.cbr").exists());
}

#[tokio::test]
async fn a_folder_without_comics_is_refused_as_nothing_to_do() {
    let root = tempfile::tempdir().expect("temporary directory");
    let empty = root.path().join("Empty");
    std::fs::create_dir(&empty).expect("folder");
    std::fs::write(empty.join("readme.txt"), b"no comics").expect("text");
    let service = service(&root);

    let done = compress(&service, &[empty], comic_dto(ComicOutputDto::Copy)).await;
    assert_eq!(done.state, OperationStateDto::Failed);
}
