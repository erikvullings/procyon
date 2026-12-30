//! Archive copy/delete integration tests through the ordinary operation engine.

use std::{fs, io::Write, time::Duration};

use fm_application::FileManagerService;
use fm_domain::Location;
use fm_transport_dto::{
    OperationConflictPolicyDto, OperationKindDto, OperationStateDto, RuntimeKindDto,
    StartOperationRequestDto,
};
use fm_vfs::FileSystemProvider;
use zip::{ZipWriter, write::SimpleFileOptions};

fn service(root: &tempfile::TempDir) -> FileManagerService {
    FileManagerService::new(
        RuntimeKindDto::BrowserServer,
        root.path().join("workspaces"),
        root.path().join("settings"),
    )
}

fn archive_root(path: &std::path::Path) -> Location {
    let file = Location::from_native_path(path).expect("absolute temporary path");
    Location::parse(&format!("archive://{}!", &file.uri["file://".len()..]))
        .expect("valid archive root")
}

async fn run(
    service: &FileManagerService,
    kind: OperationKindDto,
    sources: Vec<Location>,
    destination: Option<Location>,
) -> fm_transport_dto::OperationDto {
    let started = service
        .start_operation(
            StartOperationRequestDto {
                operation_type: kind,
                sources: sources.into_iter().map(Into::into).collect(),
                destination: destination.map(Into::into),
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
            },
            None,
        )
        .expect("operation accepted");
    for _ in 0..1_000 {
        let operation = service
            .get_operation(started.id.into())
            .expect("operation exists");
        if matches!(
            operation.state,
            OperationStateDto::Completed
                | OperationStateDto::CompletedWithWarnings
                | OperationStateDto::Failed
                | OperationStateDto::Cancelled
                | OperationStateDto::WaitingForConflictResolution
        ) {
            return operation;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("archive operation did not finish")
}

#[tokio::test]
async fn ordinary_engine_copies_into_within_and_out_of_zip_then_deletes() {
    let root = tempfile::tempdir().expect("temporary root");
    let archive_path = root.path().join("sample.zip");
    let file = fs::File::create(&archive_path).expect("create ZIP");
    let mut writer = ZipWriter::new(file);
    writer
        .start_file("existing.txt", SimpleFileOptions::default())
        .expect("start entry");
    writer.write_all(b"existing").expect("write entry");
    writer
        .add_directory("folder/", SimpleFileOptions::default())
        .expect("add directory");
    writer.finish().expect("finish ZIP");
    let input = root.path().join("input.txt");
    fs::write(&input, b"archive engine").expect("write source");
    let tree = root.path().join("tree");
    fs::create_dir_all(tree.join("nested")).expect("create source tree");
    fs::write(tree.join("nested/leaf.txt"), b"tree leaf").expect("write tree leaf");
    let output = root.path().join("output");
    fs::create_dir(&output).expect("create output directory");
    let service = service(&root);
    let archive = archive_root(&archive_path);

    let copied_in = run(
        &service,
        OperationKindDto::Copy,
        vec![Location::from_native_path(&input).expect("source location")],
        Some(archive.clone()),
    )
    .await;
    assert_eq!(
        copied_in.state,
        OperationStateDto::Completed,
        "{copied_in:?}"
    );

    let tree_in = run(
        &service,
        OperationKindDto::Copy,
        vec![Location::from_native_path(&tree).expect("tree location")],
        Some(archive.clone()),
    )
    .await;
    assert_eq!(tree_in.state, OperationStateDto::Completed, "{tree_in:?}");

    let tree_out = run(
        &service,
        OperationKindDto::Copy,
        vec![archive.join("tree").expect("archived tree")],
        Some(Location::from_native_path(&output).expect("output location")),
    )
    .await;
    assert_eq!(tree_out.state, OperationStateDto::Completed, "{tree_out:?}");
    assert_eq!(
        fs::read(output.join("tree/nested/leaf.txt")).expect("read extracted tree leaf"),
        b"tree leaf"
    );

    let copied_within = run(
        &service,
        OperationKindDto::Copy,
        vec![archive.join("input.txt").expect("archive entry")],
        Some(archive.join("folder").expect("archive directory")),
    )
    .await;
    assert_eq!(
        copied_within.state,
        OperationStateDto::Completed,
        "{copied_within:?}"
    );

    let copied_out = run(
        &service,
        OperationKindDto::Copy,
        vec![
            archive
                .join("folder")
                .expect("archive directory")
                .join("input.txt")
                .expect("nested archive entry"),
        ],
        Some(Location::from_native_path(&output).expect("output location")),
    )
    .await;
    assert_eq!(
        copied_out.state,
        OperationStateDto::Completed,
        "{copied_out:?}"
    );
    assert_eq!(
        fs::read(output.join("input.txt")).expect("read extracted copy"),
        b"archive engine"
    );

    let deleted = run(
        &service,
        OperationKindDto::Delete,
        vec![archive.join("folder").expect("archive directory")],
        None,
    )
    .await;
    assert_eq!(deleted.state, OperationStateDto::Completed);
}

#[tokio::test]
async fn selected_files_can_be_packaged_as_zip_or_7z_operations() {
    let root = tempfile::tempdir().expect("temporary root");
    let source = root.path().join("report.txt");
    fs::write(&source, b"packed content").expect("write source");
    let service = service(&root);

    for name in ["reports.zip", "reports.7z"] {
        let archive = root.path().join(name);
        let operation = run(
            &service,
            OperationKindDto::CreateArchive,
            vec![Location::from_native_path(&source).expect("source location")],
            Some(Location::from_native_path(&archive).expect("archive location")),
        )
        .await;
        assert_eq!(
            operation.state,
            OperationStateDto::Completed,
            "{operation:?}"
        );
        let provider = fm_archive::ArchiveFileSystemProvider::new();
        let entries = provider
            .list(
                &archive_root(&archive),
                Default::default(),
                tokio_util::sync::CancellationToken::new(),
            )
            .await
            .expect("created archive is readable");
        assert_eq!(entries.entries[0].name, "report.txt");
    }
}

#[tokio::test]
async fn archive_creation_validates_format_and_compression_options() {
    let root = tempfile::tempdir().expect("temporary root");
    let source = root.path().join("report.txt");
    fs::write(&source, b"packed content").expect("write source");
    let service = service(&root);

    let invalid = service.start_operation(
        StartOperationRequestDto {
            operation_type: OperationKindDto::CreateArchive,
            sources: vec![
                Location::from_native_path(&source)
                    .expect("source location")
                    .into(),
            ],
            destination: Some(
                Location::from_native_path(&root.path().join("reports.7z"))
                    .expect("destination")
                    .into(),
            ),
            destinations: vec![],
            conflict_policy: OperationConflictPolicyDto::Ask,
            name: None,
            archive_format: Some(fm_transport_dto::ArchiveFormatDto::Zip),
            archive_compression_level: Some(9),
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
            permanent_delete_confirmed: false,
            override_read_only: false,
            link: None,
            verify_transfer: false,
            keep_modified_times: None,
            keep_windows_metadata: None,
            allow_partial: false,
        },
        None,
    );
    assert!(invalid.is_err(), "mismatched format must be rejected");

    let invalid_level = service.start_operation(
        StartOperationRequestDto {
            operation_type: OperationKindDto::CreateArchive,
            sources: vec![
                Location::from_native_path(&source)
                    .expect("source location")
                    .into(),
            ],
            destination: Some(
                Location::from_native_path(&root.path().join("reports.zip"))
                    .expect("destination")
                    .into(),
            ),
            destinations: vec![],
            conflict_policy: OperationConflictPolicyDto::Ask,
            name: None,
            archive_format: Some(fm_transport_dto::ArchiveFormatDto::Zip),
            archive_compression_level: Some(10),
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
            permanent_delete_confirmed: false,
            override_read_only: false,
            link: None,
            verify_transfer: false,
            keep_modified_times: None,
            keep_windows_metadata: None,
            allow_partial: false,
        },
        None,
    );
    assert!(
        invalid_level.is_err(),
        "invalid ZIP compression must be rejected"
    );
}

#[tokio::test]
async fn move_to_archive_removes_sources_only_after_a_readable_archive_is_created() {
    let root = tempfile::tempdir().expect("temporary root");
    let source = root.path().join("report.txt");
    fs::write(&source, b"packed content").expect("write source");
    let archive = root.path().join("reports.zip");
    let service = service(&root);

    let operation = run(
        &service,
        OperationKindDto::MoveToArchive,
        vec![Location::from_native_path(&source).expect("source location")],
        Some(Location::from_native_path(&archive).expect("archive location")),
    )
    .await;

    assert_eq!(
        operation.state,
        OperationStateDto::Completed,
        "{operation:?}"
    );
    assert!(
        !source.exists(),
        "source is removed after the archive succeeds"
    );
    let provider = fm_archive::ArchiveFileSystemProvider::new();
    let entries = provider
        .list(
            &archive_root(&archive),
            Default::default(),
            tokio_util::sync::CancellationToken::new(),
        )
        .await
        .expect("created archive is readable");
    assert_eq!(entries.entries[0].name, "report.txt");
}

#[tokio::test]
async fn archive_creation_never_overwrites_an_existing_archive() {
    let root = tempfile::tempdir().expect("temporary root");
    let source = root.path().join("report.txt");
    let archive = root.path().join("reports.zip");
    fs::write(&source, b"new content").expect("write source");
    fs::write(&archive, b"existing archive bytes").expect("write destination");
    let service = service(&root);

    let operation = run(
        &service,
        OperationKindDto::CreateArchive,
        vec![Location::from_native_path(&source).expect("source location")],
        Some(Location::from_native_path(&archive).expect("archive location")),
    )
    .await;

    assert_eq!(operation.state, OperationStateDto::Failed, "{operation:?}");
    assert_eq!(
        fs::read(&archive).expect("read existing archive"),
        b"existing archive bytes"
    );
}

#[tokio::test]
async fn moving_a_zip_entry_to_the_folder_holding_the_zip_extracts_and_removes_it() {
    let root = tempfile::tempdir().expect("temporary root");
    let archive_path = root.path().join("sample.zip");
    let file = fs::File::create(&archive_path).expect("create ZIP");
    let mut writer = ZipWriter::new(file);
    writer
        .start_file("note.txt", SimpleFileOptions::default())
        .expect("start entry");
    writer.write_all(b"note").expect("write entry");
    writer.finish().expect("finish ZIP");
    let service = service(&root);
    let archive = archive_root(&archive_path);

    let moved = run(
        &service,
        OperationKindDto::Move,
        vec![archive.join("note.txt").expect("archive entry")],
        Some(Location::from_native_path(root.path()).expect("parent folder")),
    )
    .await;

    assert_eq!(moved.state, OperationStateDto::Completed, "{moved:?}");
    assert_eq!(
        fs::read(root.path().join("note.txt")).expect("extracted file"),
        b"note"
    );
}

#[tokio::test]
async fn compressed_tar_copy_preserves_existing_file_at_conflict() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("sample.tar.gz");
    let gzip = flate2::write::GzEncoder::new(
        fs::File::create(&path).unwrap(),
        flate2::Compression::fast(),
    );
    let mut tar = tar::Builder::new(gzip);
    for name in ["existing.txt", "fresh.txt"] {
        let mut header = tar::Header::new_ustar();
        header.set_mode(0o644);
        header.set_size(3);
        tar.append_data(&mut header, name, &b"new"[..]).unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap();
    let output = root.path().join("output");
    fs::create_dir(&output).unwrap();
    fs::write(output.join("existing.txt"), b"keep").unwrap();
    let service = service(&root);
    let archive = archive_root(&path);
    let destination = Location::from_native_path(&output).unwrap();
    let result = run(
        &service,
        OperationKindDto::Copy,
        vec![
            archive.join("fresh.txt").unwrap(),
            archive.join("existing.txt").unwrap(),
        ],
        Some(destination),
    )
    .await;
    assert_eq!(
        result.state,
        OperationStateDto::WaitingForConflictResolution
    );
    assert_eq!(fs::read(output.join("fresh.txt")).unwrap(), b"new");
    assert_eq!(fs::read(output.join("existing.txt")).unwrap(), b"keep");
}

#[tokio::test]
async fn compressed_tar_undo_checks_content_even_when_size_and_time_match() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("sample.tar.gz");
    let gzip = flate2::write::GzEncoder::new(
        fs::File::create(&path).unwrap(),
        flate2::Compression::fast(),
    );
    let mut tar = tar::Builder::new(gzip);
    let mut header = tar::Header::new_ustar();
    header.set_mode(0o644);
    header.set_size(3);
    tar.append_data(&mut header, "entry.txt", &b"old"[..])
        .unwrap();
    tar.into_inner().unwrap().finish().unwrap();
    let output = root.path().join("output");
    fs::create_dir(&output).unwrap();
    let service = service(&root);
    let result = run(
        &service,
        OperationKindDto::Copy,
        vec![archive_root(&path).join("entry.txt").unwrap()],
        Some(Location::from_native_path(&output).unwrap()),
    )
    .await;
    assert_eq!(result.state, OperationStateDto::Completed);
    assert!(result.undo.available);
    let copied = output.join("entry.txt");
    let mtime = fs::metadata(&copied).unwrap().modified().unwrap();
    fs::write(&copied, b"new").unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&copied)
        .unwrap()
        .set_modified(mtime)
        .unwrap();
    assert_eq!(fs::metadata(&copied).unwrap().modified().unwrap(), mtime);

    let undo = service.undo_operation(result.id.into()).unwrap();
    for _ in 0..1_000 {
        let state = service.get_operation(undo.id.into()).unwrap().state;
        if state == OperationStateDto::Failed {
            assert_eq!(fs::read(copied).unwrap(), b"new");
            return;
        }
        assert!(!matches!(
            state,
            OperationStateDto::Completed | OperationStateDto::CompletedWithWarnings
        ));
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("archive undo did not finish");
}

fn archive_request(
    source: &std::path::Path,
    destination: &std::path::Path,
    format: fm_transport_dto::ArchiveFormatDto,
    options: Option<fm_transport_dto::ArchiveCreateOptionsDto>,
) -> StartOperationRequestDto {
    StartOperationRequestDto {
        operation_type: OperationKindDto::CreateArchive,
        sources: vec![Location::from_native_path(source).expect("source").into()],
        destination: Some(
            Location::from_native_path(destination)
                .expect("destination")
                .into(),
        ),
        destinations: vec![],
        conflict_policy: OperationConflictPolicyDto::Ask,
        name: None,
        archive_format: Some(format),
        archive_compression_level: None,
        archive_options: options,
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
        permanent_delete_confirmed: false,
        override_read_only: false,
        link: None,
        verify_transfer: false,
        keep_modified_times: None,
        keep_windows_metadata: None,
        allow_partial: false,
    }
}

async fn finished(service: &FileManagerService, id: uuid::Uuid) -> fm_transport_dto::OperationDto {
    for _ in 0..2_000 {
        let operation = service.get_operation(id.into()).expect("operation exists");
        if matches!(
            operation.state,
            OperationStateDto::Completed | OperationStateDto::Failed | OperationStateDto::Cancelled
        ) {
            return operation;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("archive operation did not finish")
}

/// Task 0498: the planned size is the bytes to read, and the operation reports them all.
#[tokio::test]
async fn archive_creation_plans_and_reports_the_bytes_it_reads() {
    let root = tempfile::tempdir().expect("temporary root");
    let source = root.path().join("tree");
    fs::create_dir_all(source.join("sub")).expect("tree");
    fs::write(source.join("a.bin"), vec![3_u8; 300_000]).expect("a");
    fs::write(source.join("sub/b.bin"), vec![4_u8; 12_345]).expect("b");
    let service = service(&root);
    for (name, format) in [
        ("out.tar.gz", fm_transport_dto::ArchiveFormatDto::TarGz),
        ("out.zip", fm_transport_dto::ArchiveFormatDto::Zip),
    ] {
        let started = service
            .start_operation(
                archive_request(&source, &root.path().join(name), format, None),
                None,
            )
            .expect("accepted");
        let operation = finished(&service, started.id).await;
        assert_eq!(
            operation.state,
            OperationStateDto::Completed,
            "{name}: {operation:?}"
        );
        assert_eq!(operation.progress.total_bytes, Some(312_345), "{name}");
        assert_eq!(operation.progress.completed_bytes, 312_345, "{name}");
        assert!(root.path().join(name).exists(), "{name}");
    }
}

/// Task 0498: a password, name encryption and volumes travel from the request to the archive.
#[tokio::test]
async fn archive_creation_applies_password_and_volume_options() {
    let root = tempfile::tempdir().expect("temporary root");
    let source = root.path().join("tree");
    fs::create_dir_all(&source).expect("tree");
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let noise: Vec<u8> = (0..2_500_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u8
        })
        .collect();
    fs::write(source.join("noise.bin"), noise).expect("noise");
    let service = service(&root);
    let options = fm_transport_dto::ArchiveCreateOptionsDto {
        password: Some("hunter2".into()),
        encrypt_names: true,
        split_megabytes: Some(1),
        store_compressed: false,
    };
    let destination = root.path().join("secret.7z");
    let started = service
        .start_operation(
            archive_request(
                &source,
                &destination,
                fm_transport_dto::ArchiveFormatDto::SevenZip,
                Some(options),
            ),
            None,
        )
        .expect("accepted");
    let operation = finished(&service, started.id).await;
    assert_eq!(
        operation.state,
        OperationStateDto::Completed,
        "{operation:?}"
    );
    assert!(!destination.exists());
    assert!(fm_archive::volume_path(&destination, 1).exists());
    assert!(fm_archive::volume_path(&destination, 3).exists());

    let provider = fm_archive::ArchiveFileSystemProvider::new();
    let archive = archive_root(&fm_archive::volume_path(&destination, 1));
    let hidden = provider
        .list(
            &archive,
            Default::default(),
            tokio_util::sync::CancellationToken::new(),
        )
        .await;
    assert!(hidden.is_err(), "names are encrypted");
    provider
        .cache_password(&archive, "hunter2".to_owned())
        .expect("cache password");
    let listed = provider
        .list(
            &archive,
            Default::default(),
            tokio_util::sync::CancellationToken::new(),
        )
        .await
        .expect("list after the password");
    assert_eq!(listed.entries[0].name, "tree");
}
