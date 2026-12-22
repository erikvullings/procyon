//! Planner validation, archive format inference and transfer strategy selection (task 0108).

use super::*;

/// Capabilities of a remote backend that can rename in place but has no
/// server-side clone (the SFTP/FTP shape).
fn remote(endpoint: &str) -> TransferCapabilities {
    TransferCapabilities {
        endpoint: TransferEndpoint::new(endpoint),
        server_side_copy: false,
        server_side_move: true,
        resumable_upload: false,
        resumable_download: false,
        random_read: false,
        random_write: false,
        tuning: fm_vfs::StreamTuning::DEFAULT,
    }
}

#[test]
fn same_backend_with_a_native_clone_uses_the_server_side_copy() {
    let plan = TransferPlan::select(&native("local"), &native("local"));

    assert_eq!(plan.strategy, TransferStrategy::ServerSideCopy);
    assert_eq!(plan.move_strategy, MoveStrategy::ServerSideMove);
    assert!(plan.same_endpoint);
}

#[test]
fn same_backend_without_a_native_clone_still_streams_but_moves_natively() {
    let plan = TransferPlan::select(&remote("sftp:a"), &remote("sftp:a"));

    assert_eq!(plan.strategy, TransferStrategy::DirectStream);
    assert_eq!(plan.move_strategy, MoveStrategy::ServerSideMove);
    assert!(plan.same_endpoint);
}

#[test]
fn two_connections_of_the_same_provider_type_are_never_one_backend() {
    let plan = TransferPlan::select(&remote("sftp:a"), &remote("sftp:b"));

    assert_eq!(plan.strategy, TransferStrategy::DirectStream);
    assert_eq!(plan.move_strategy, MoveStrategy::CopyThenDelete);
    assert!(!plan.same_endpoint);
}

#[test]
fn a_remote_to_remote_transfer_streams_directly_without_local_staging() {
    for (source, destination) in [
        (remote("sftp:a"), remote("ftp:x")),
        (remote("ftp:x"), remote("sftp:a")),
    ] {
        let plan = TransferPlan::select(&source, &destination);
        assert_eq!(plan.strategy, TransferStrategy::DirectStream);
        assert_eq!(plan.move_strategy, MoveStrategy::CopyThenDelete);
        assert!(!plan.same_endpoint);
    }
}

/// `TransferPlan::destination_resumable_upload` is a direct passthrough
/// of the *destination's* `TransferCapabilities::resumable_upload` -
/// never the source's, and never inferred from anything else (task 0110
/// review: `copy_file` only attempts `file_size` when this is `true`).
#[test]
fn transfer_plan_carries_only_the_destinations_resumable_upload_capability() {
    let mut resumable_destination = remote("sftp:a");
    resumable_destination.resumable_upload = true;
    let mut resumable_source = remote("sftp:b");
    resumable_source.resumable_upload = true;

    let plan = TransferPlan::select(&remote("sftp:b"), &resumable_destination);
    assert!(plan.destination_resumable_upload);

    let plan = TransferPlan::select(&remote("sftp:b"), &remote("sftp:a"));
    assert!(!plan.destination_resumable_upload);

    // A resumable *source* paired with a non-resumable destination must
    // not flip the flag - only the destination side matters.
    let plan = TransferPlan::select(&resumable_source, &remote("sftp:a"));
    assert!(!plan.destination_resumable_upload);
}

/// A single scenario mixing every backend this workspace supports, rather
/// than one isolated pair per test: the selection must depend only on the
/// relationship between the two sides, never on the order in which pairs
/// are evaluated or on which provider type happens to be on the left.
#[test]
fn every_direction_pair_across_five_backends_resolves_consistently() {
    let backends = [
        ("local", native("local")),
        ("sftp:a", remote("sftp:a")),
        ("sftp:b", remote("sftp:b")),
        ("ftp:x", remote("ftp:x")),
        ("ftps:x", remote("ftps:x")),
    ];

    let mut server_side_copies = Vec::new();
    let mut server_side_moves = Vec::new();
    for (source_name, source) in &backends {
        for (destination_name, destination) in &backends {
            let plan = TransferPlan::select(source, destination);
            let pair = format!("{source_name} -> {destination_name}");

            // Symmetry: reversing the pair must never change whether the
            // two sides are considered one backend.
            let reversed = TransferPlan::select(destination, source);
            assert_eq!(
                plan.same_endpoint, reversed.same_endpoint,
                "endpoint identity must be symmetric for {pair}"
            );
            assert_eq!(
                plan.same_endpoint,
                source_name == destination_name,
                "only identical backends may share an endpoint ({pair})"
            );
            // None of these five backends advertise resumable uploads
            // today (task 0108's own known-limitations note), so the
            // destination's flag must pass through as `false`
            // everywhere in this matrix - the `true` case has its own
            // dedicated test.
            assert!(
                !plan.destination_resumable_upload,
                "no backend in this matrix advertises resumable_upload ({pair})"
            );
            // A fast path is never chosen across two different backends.
            if !plan.same_endpoint {
                assert_eq!(plan.strategy, TransferStrategy::DirectStream, "{pair}");
                assert_eq!(plan.move_strategy, MoveStrategy::CopyThenDelete, "{pair}");
            }
            if plan.strategy == TransferStrategy::ServerSideCopy {
                server_side_copies.push(pair.clone());
            }
            if plan.move_strategy == MoveStrategy::ServerSideMove {
                server_side_moves.push(pair);
            }
        }
    }

    // Exactly one pair in the matrix can clone server-side (local -> local,
    // the only backend advertising `server_side_copy`)...
    assert_eq!(server_side_copies, vec!["local -> local".to_owned()]);
    // ...while every same-backend pair can move server-side.
    assert_eq!(
        server_side_moves,
        vec![
            "local -> local".to_owned(),
            "sftp:a -> sftp:a".to_owned(),
            "sftp:b -> sftp:b".to_owned(),
            "ftp:x -> ftp:x".to_owned(),
            "ftps:x -> ftps:x".to_owned(),
        ]
    );
}

#[test]
fn a_backend_that_cannot_move_natively_falls_back_to_copy_then_delete() {
    let mut immobile = native("archive:/tmp/a.zip");
    immobile.server_side_move = false;

    let plan = TransferPlan::select(&immobile, &immobile);

    assert!(plan.same_endpoint);
    assert_eq!(plan.strategy, TransferStrategy::ServerSideCopy);
    assert_eq!(plan.move_strategy, MoveStrategy::CopyThenDelete);
}

#[test]
fn a_destination_that_cannot_clone_forces_streaming_even_on_one_backend() {
    let source = native("local");
    let mut destination = native("local");
    destination.server_side_copy = false;

    let plan = TransferPlan::select(&source, &destination);

    assert!(plan.same_endpoint);
    assert_eq!(plan.strategy, TransferStrategy::DirectStream);
}

#[test]
fn archive_zip_format_inferred_from_extension() {
    assert_eq!(
        ArchiveCreationFormat::from_request(Path::new("/tmp/archive.zip"), None).ok(),
        Some(ArchiveCreationFormat(fm_archive::ArchiveKind::Zip)),
    );
}

#[test]
fn archive_7z_format_inferred_from_extension() {
    assert_eq!(
        ArchiveCreationFormat::from_request(Path::new("/tmp/archive.7z"), None).ok(),
        Some(ArchiveCreationFormat(fm_archive::ArchiveKind::SevenZip)),
    );
}

#[test]
fn archive_format_mismatch_is_rejected() {
    let result = ArchiveCreationFormat::from_request(
        Path::new("/tmp/archive.zip"),
        Some(ArchiveFormatDto::SevenZip),
    );
    assert!(result.is_err());
}

#[test]
fn archive_unknown_extension_is_rejected() {
    let result = ArchiveCreationFormat::from_request(Path::new("/tmp/archive.rar"), None);
    assert!(result.is_err());
}

#[test]
fn archive_tar_formats_are_inferred_longest_suffix_first() {
    use fm_archive::{ArchiveKind, TarCodec};
    for (name, kind) in [
        ("a.tar", ArchiveKind::Tar(TarCodec::None)),
        ("a.tar.gz", ArchiveKind::Tar(TarCodec::Gzip)),
        ("A.TGZ", ArchiveKind::Tar(TarCodec::Gzip)),
        ("a.tar.xz", ArchiveKind::Tar(TarCodec::Xz)),
        ("a.tar.zst", ArchiveKind::Tar(TarCodec::Zstd)),
    ] {
        assert_eq!(
            ArchiveCreationFormat::from_request(Path::new(name), None).ok(),
            Some(ArchiveCreationFormat(kind)),
            "{name}"
        );
    }
}

#[test]
fn archive_options_reject_what_the_format_cannot_do() {
    use fm_archive::{ArchiveKind, TarCodec};
    use fm_transport_dto::ArchiveCreateOptionsDto;
    let secret = ArchiveCreateOptionsDto {
        password: Some("pw".into()),
        ..ArchiveCreateOptionsDto::default()
    };
    let tar = ArchiveCreationFormat(ArchiveKind::Tar(TarCodec::Gzip));
    let zip = ArchiveCreationFormat(ArchiveKind::Zip);
    let seven = ArchiveCreationFormat(ArchiveKind::SevenZip);
    assert!(
        tar.options(None, Some(&secret)).is_err(),
        "tar cannot be encrypted"
    );
    assert!(zip.options(Some(10), None).is_err(), "level out of range");
    let names = ArchiveCreateOptionsDto {
        encrypt_names: true,
        ..secret.clone()
    };
    assert!(
        zip.options(None, Some(&names)).is_err(),
        "ZIP names stay visible"
    );
    assert!(seven.options(None, Some(&names)).is_ok());
    let no_password = ArchiveCreateOptionsDto {
        encrypt_names: true,
        ..ArchiveCreateOptionsDto::default()
    };
    assert!(seven.options(None, Some(&no_password)).is_err());
    let tiny = ArchiveCreateOptionsDto {
        split_megabytes: Some(0),
        ..ArchiveCreateOptionsDto::default()
    };
    assert!(zip.options(None, Some(&tiny)).is_err());
    let volumes = ArchiveCreateOptionsDto {
        split_megabytes: Some(100),
        store_compressed: true,
        ..ArchiveCreateOptionsDto::default()
    };
    let options = zip.options(Some(3), Some(&volumes)).expect("valid options");
    assert_eq!(options.split_bytes, Some(100 * 1024 * 1024));
    assert!(options.store_compressed);
    assert_eq!(options.level, Some(3));
    assert!(
        !format!("{:?}", zip.options(None, Some(&secret)).expect("options")).contains("pw"),
        "the password never reaches a debug print"
    );
}

#[test]
fn empty_sources_rejected_for_each_operation() {
    let (planner, _) = make_planner();
    let request = empty_request();
    for kind in [
        OperationKindDto::Copy,
        OperationKindDto::Move,
        OperationKindDto::Duplicate,
        OperationKindDto::Delete,
        OperationKindDto::Trash,
        OperationKindDto::CreateArchive,
    ] {
        let mut req = request.clone();
        req.operation_type = kind;
        let result = planner.plan(kind, &req);
        assert!(result.is_err(), "{:?} should reject empty sources", kind);
    }
}

#[test]
fn search_returns_error() {
    let (planner, _) = make_planner();
    let request = empty_request();
    let result = planner.plan(OperationKindDto::Search, &request);
    match result {
        Err(e) => assert!(e.to_string().contains("start_search")),
        Ok(_) => panic!("expected error"),
    }
}

#[test]
fn trash_platform_capability_rejected() {
    let (planner, _) = make_planner();
    let mut request = empty_request();
    request.sources = vec![fm_transport_dto::LocationDto {
        provider_id: "file".into(),
        uri: "file:///some/file".into(),
    }];
    let result = planner.plan(OperationKindDto::Trash, &request);
    match result {
        Err(e) => assert!(e.to_string().contains("TRASH")),
        Ok(_) => panic!("expected error"),
    }
}
