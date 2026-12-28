//! Culling against real files: what is written where, what is read back, and undo (task 0518).

use std::fs;
use std::path::Path;

use fm_domain::Location;
use fm_metadata::{CullingProperty, read_culling_xmp, read_embedded_culling};
use fm_transport_dto::{
    OperationConflictPolicyDto, OperationDto, OperationKindDto, OperationStateDto,
    PhotoColorLabelDto, PhotoCullingChangeDto, PhotoFlagDto, ReadPhotoCullingRequestDto,
    RuntimeKindDto, StartOperationRequestDto,
};
use tempfile::TempDir;

use crate::FileManagerService;

fn location(dir: &Path, name: &str) -> Location {
    Location::from_native_path(&dir.join(name)).expect("location")
}

fn jpeg() -> Vec<u8> {
    let mut bytes = Vec::new();
    image::DynamicImage::new_rgb8(8, 8)
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Jpeg,
        )
        .expect("encode");
    bytes
}

fn request(dir: &Path, names: &[&str], change: PhotoCullingChangeDto) -> StartOperationRequestDto {
    let mut request: StartOperationRequestDto = serde_json::from_value(serde_json::json!({
        "type": "cullPhotos",
        "sources": [],
        "conflictPolicy": "ask",
    }))
    .expect("request");
    request.operation_type = OperationKindDto::CullPhotos;
    request.conflict_policy = OperationConflictPolicyDto::Ask;
    request.sources = names
        .iter()
        .map(|name| location(dir, name).into())
        .collect();
    request.photo_culling = Some(change);
    request
}

fn service(dir: &Path) -> FileManagerService {
    FileManagerService::new(
        RuntimeKindDto::BrowserServer,
        dir.join(".state/workspaces"),
        dir.join(".state/settings"),
    )
}

async fn settled(service: &FileManagerService, id: uuid::Uuid) -> OperationDto {
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        loop {
            let operation = service.get_operation(id.into()).expect("operation");
            if matches!(
                operation.state,
                OperationStateDto::Completed
                    | OperationStateDto::CompletedWithWarnings
                    | OperationStateDto::Failed
                    | OperationStateDto::Cancelled
            ) {
                return operation;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("operation settles")
}

async fn cull(
    service: &FileManagerService,
    dir: &Path,
    names: &[&str],
    change: PhotoCullingChangeDto,
) -> OperationDto {
    let started = service
        .start_operation(request(dir, names, change), None)
        .expect("start");
    settled(service, started.id).await
}

async fn undo(service: &FileManagerService, operation: &OperationDto) -> OperationDto {
    let started = service.undo_operation(operation.id.into()).expect("undo");
    settled(service, started.id).await
}

async fn state(
    service: &FileManagerService,
    dir: &Path,
    name: &str,
) -> (u8, PhotoFlagDto, PhotoColorLabelDto) {
    let response = service
        .read_photo_culling(ReadPhotoCullingRequestDto {
            locations: vec![location(dir, name).into()],
        })
        .await
        .expect("read");
    let item = &response.items[0];
    (item.rating, item.flag, item.label)
}

fn rating(stars: u8) -> PhotoCullingChangeDto {
    PhotoCullingChangeDto {
        rating: Some(stars),
        ..Default::default()
    }
}

fn flag(flag: PhotoFlagDto) -> PhotoCullingChangeDto {
    PhotoCullingChangeDto {
        flag: Some(flag),
        ..Default::default()
    }
}

#[tokio::test]
async fn a_raw_rating_goes_to_a_stem_sidecar_and_undo_removes_it() {
    let dir = TempDir::new().expect("temp");
    fs::write(dir.path().join("IMG_1.CR3"), b"raw bytes").expect("raw");
    let service = service(dir.path());

    let done = cull(&service, dir.path(), &["IMG_1.CR3"], rating(4)).await;

    assert_eq!(done.state, OperationStateDto::Completed);
    let sidecar = fs::read(dir.path().join("IMG_1.xmp")).expect("sidecar");
    assert_eq!(
        read_culling_xmp(&sidecar).expect("xmp")[&CullingProperty::Rating],
        "4"
    );
    assert_eq!(
        fs::read(dir.path().join("IMG_1.CR3")).expect("raw"),
        b"raw bytes"
    );
    assert_eq!(state(&service, dir.path(), "IMG_1.CR3").await.0, 4);

    assert_eq!(
        undo(&service, &done).await.state,
        OperationStateDto::Completed
    );
    assert!(!dir.path().join("IMG_1.xmp").exists());
}

#[tokio::test]
async fn an_existing_sidecar_is_merged_and_undo_restores_it() {
    let dir = TempDir::new().expect("temp");
    fs::write(dir.path().join("a.nef"), b"raw").expect("raw");
    let original = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/" xmp:Rating="2" crs:Exposure2012="+0.35"/></rdf:RDF></x:xmpmeta>"#;
    fs::write(dir.path().join("a.nef.xmp"), original).expect("sidecar");
    let service = service(dir.path());

    let done = cull(&service, dir.path(), &["a.nef"], flag(PhotoFlagDto::Reject)).await;

    assert_eq!(done.state, OperationStateDto::Completed);
    let written = fs::read_to_string(dir.path().join("a.nef.xmp")).expect("sidecar");
    assert!(written.contains("crs:Exposure2012=\"+0.35\""), "{written}");
    assert!(written.contains("xmp:Rating=\"-1\""), "{written}");
    assert!(!dir.path().join("a.xmp").exists(), "no second sidecar");
    assert_eq!(
        state(&service, dir.path(), "a.nef").await.1,
        PhotoFlagDto::Reject
    );

    assert_eq!(
        undo(&service, &done).await.state,
        OperationStateDto::Completed
    );
    let restored = fs::read_to_string(dir.path().join("a.nef.xmp")).expect("sidecar");
    assert!(restored.contains("xmp:Rating=\"2\""), "{restored}");
    assert!(!restored.contains("xmpDM:pick>"), "{restored}");
    assert_eq!(
        state(&service, dir.path(), "a.nef").await,
        (2, PhotoFlagDto::None, PhotoColorLabelDto::None)
    );
}

#[tokio::test]
async fn a_jpeg_is_written_in_place_and_undo_restores_the_values() {
    let dir = TempDir::new().expect("temp");
    fs::write(dir.path().join("b.jpg"), jpeg()).expect("jpeg");
    let service = service(dir.path());

    let first = cull(&service, dir.path(), &["b.jpg"], rating(3)).await;
    let second = cull(
        &service,
        dir.path(),
        &["b.jpg"],
        PhotoCullingChangeDto {
            label: Some(PhotoColorLabelDto::Green),
            flag: Some(PhotoFlagDto::Pick),
            ..Default::default()
        },
    )
    .await;

    assert_eq!(first.state, OperationStateDto::Completed);
    assert_eq!(second.state, OperationStateDto::Completed);
    let embedded =
        read_embedded_culling(&fs::read(dir.path().join("b.jpg")).expect("jpeg")).expect("xmp");
    assert_eq!(embedded[&CullingProperty::Rating], "3");
    assert_eq!(embedded[&CullingProperty::Label], "Green");
    assert!(!dir.path().join("b.jpg.xmp").exists());
    assert!(!dir.path().join("b.xmp").exists());
    assert_eq!(
        state(&service, dir.path(), "b.jpg").await,
        (3, PhotoFlagDto::Pick, PhotoColorLabelDto::Green)
    );

    assert_eq!(
        undo(&service, &second).await.state,
        OperationStateDto::Completed
    );
    assert_eq!(
        state(&service, dir.path(), "b.jpg").await,
        (3, PhotoFlagDto::None, PhotoColorLabelDto::None)
    );
}

#[tokio::test]
async fn undo_refuses_values_changed_afterwards() {
    let dir = TempDir::new().expect("temp");
    fs::write(dir.path().join("c.jpg"), jpeg()).expect("jpeg");
    let service = service(dir.path());
    let first = cull(&service, dir.path(), &["c.jpg"], rating(1)).await;
    cull(&service, dir.path(), &["c.jpg"], rating(5)).await;

    let undone = service.undo_operation(first.id.into());
    let refused = match undone {
        Err(_) => true,
        Ok(started) => settled(&service, started.id).await.state == OperationStateDto::Failed,
    };

    assert!(refused);
    assert_eq!(state(&service, dir.path(), "c.jpg").await.0, 5);
}

#[tokio::test]
async fn a_raw_jpeg_pair_is_rated_together_and_undone_together() {
    let dir = TempDir::new().expect("temp");
    fs::write(dir.path().join("d.jpg"), jpeg()).expect("jpeg");
    fs::write(dir.path().join("d.cr2"), b"raw").expect("raw");
    let service = service(dir.path());

    let done = cull(&service, dir.path(), &["d.cr2", "d.jpg"], rating(2)).await;

    assert_eq!(done.state, OperationStateDto::Completed);
    assert_eq!(state(&service, dir.path(), "d.cr2").await.0, 2);
    assert_eq!(state(&service, dir.path(), "d.jpg").await.0, 2);
    assert_eq!(
        undo(&service, &done).await.state,
        OperationStateDto::Completed
    );
    assert!(!dir.path().join("d.xmp").exists());
    assert_eq!(state(&service, dir.path(), "d.jpg").await.0, 0);
}

#[tokio::test]
async fn a_broken_sidecar_leaves_the_photo_untouched() {
    let dir = TempDir::new().expect("temp");
    let original = jpeg();
    fs::write(dir.path().join("e.jpg"), &original).expect("jpeg");
    fs::write(dir.path().join("e.xmp"), "not xmp").expect("sidecar");
    let service = service(dir.path());

    let done = cull(&service, dir.path(), &["e.jpg"], rating(5)).await;

    assert_eq!(done.state, OperationStateDto::CompletedWithWarnings);
    assert_eq!(fs::read(dir.path().join("e.jpg")).expect("jpeg"), original);
    assert_eq!(
        fs::read_to_string(dir.path().join("e.xmp")).expect("xmp"),
        "not xmp"
    );
}

#[tokio::test]
async fn clearing_an_in_camera_value_of_a_raw_is_overridden_in_the_sidecar() {
    let dir = TempDir::new().expect("temp");
    let embedded = br#"raw<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmp:Label="Red"/></rdf:RDF></x:xmpmeta>raw"#;
    fs::write(dir.path().join("f.arw"), embedded).expect("raw");
    let service = service(dir.path());

    cull(
        &service,
        dir.path(),
        &["f.arw"],
        PhotoCullingChangeDto {
            label: Some(PhotoColorLabelDto::None),
            ..Default::default()
        },
    )
    .await;

    assert_eq!(
        state(&service, dir.path(), "f.arw").await.2,
        PhotoColorLabelDto::None
    );
    assert_eq!(fs::read(dir.path().join("f.arw")).expect("raw"), embedded);
}

#[tokio::test]
async fn a_stem_sidecar_is_not_shared_between_unrelated_files_of_one_name() {
    let dir = TempDir::new().expect("temp");
    fs::write(dir.path().join("a.jpg"), jpeg()).expect("jpeg");
    fs::write(dir.path().join("a.png"), b"png").expect("png");
    fs::write(dir.path().join("a.mov"), b"mov").expect("mov");
    let shared = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmp:Rating="-1"/></rdf:RDF></x:xmpmeta>"#;
    fs::write(dir.path().join("a.xmp"), shared).expect("sidecar");
    let service = service(dir.path());

    assert_eq!(
        state(&service, dir.path(), "a.jpg").await.1,
        PhotoFlagDto::None
    );
    assert_eq!(
        state(&service, dir.path(), "a.png").await.1,
        PhotoFlagDto::None
    );
    let done = cull(&service, dir.path(), &["a.png"], rating(2)).await;

    assert_eq!(done.state, OperationStateDto::Completed);
    assert_eq!(
        fs::read_to_string(dir.path().join("a.xmp")).expect("sidecar"),
        shared
    );
    assert!(dir.path().join("a.png.xmp").exists());
}

#[tokio::test]
async fn a_raw_and_its_developed_partner_share_the_stem_sidecar() {
    let dir = TempDir::new().expect("temp");
    fs::write(dir.path().join("a.heic"), b"heic").expect("heic");
    fs::write(dir.path().join("a.cr3"), b"raw").expect("raw");
    fs::write(dir.path().join("a.mov"), b"mov").expect("mov");
    let service = service(dir.path());

    cull(&service, dir.path(), &["a.cr3"], rating(5)).await;

    assert_eq!(state(&service, dir.path(), "a.heic").await.0, 5);
}

#[tokio::test]
async fn a_rewritten_file_gets_a_new_modification_time() {
    let dir = TempDir::new().expect("temp");
    let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    for (name, bytes) in [("b.jpg", jpeg()), ("c.cr3", b"raw".to_vec())] {
        fs::write(dir.path().join(name), bytes).expect("photo");
    }
    let service = service(dir.path());
    cull(&service, dir.path(), &["c.cr3"], rating(1)).await;
    for name in ["b.jpg", "c.xmp"] {
        fs::File::options()
            .write(true)
            .open(dir.path().join(name))
            .and_then(|file| file.set_modified(old))
            .expect("age");
    }
    let modified = |name: &str| {
        fs::metadata(dir.path().join(name))
            .and_then(|metadata| metadata.modified())
            .expect("mtime")
    };

    let done = cull(&service, dir.path(), &["b.jpg", "c.cr3"], rating(3)).await;
    assert!(modified("b.jpg") > old);
    assert!(modified("c.xmp") > old);

    for name in ["b.jpg", "c.xmp"] {
        fs::File::options()
            .write(true)
            .open(dir.path().join(name))
            .and_then(|file| file.set_modified(old))
            .expect("age");
    }
    undo(&service, &done).await;
    assert!(modified("b.jpg") > old);
    assert!(modified("c.xmp") > old);
}
