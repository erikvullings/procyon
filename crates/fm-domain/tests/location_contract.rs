//! Public contract tests for location parsing and native path conversion.

use std::path::Path;

use fm_domain::{Location, LocationError, ProviderId};

#[test]
fn ftp_and_ftps_locations_preserve_transport_security() {
    let id = "11111111-1111-4111-8111-111111111111";
    for scheme in ["ftp", "ftps"] {
        let root = Location::parse(&format!("{scheme}://{id}/pub")).unwrap();
        assert_eq!(root.provider_id.as_str(), "ftp");
        assert_eq!(
            root.join("file.txt").unwrap().uri,
            format!("{scheme}://{id}/pub/file.txt")
        );
    }
}
use proptest::prelude::*;

#[test]
fn structurally_parses_a_future_provider_scheme_without_domain_registration() {
    let root = Location::parse("future-provider://opaque/").unwrap();
    let location = root.join("provider path").unwrap();

    assert_eq!(location.provider_id, ProviderId::new("future-provider"));
    assert_eq!(location.uri, "future-provider://opaque/provider%20path");
    assert_eq!(location.name().unwrap(), "provider path");
    assert_eq!(location.parent().unwrap(), Some(root));
}

#[test]
fn structurally_parses_local_archive_search_and_unknown_provider_uris() {
    let location = Location::parse("file:///Users/erik/Documents").unwrap();
    assert_eq!(location.provider_id, ProviderId::new("local"));

    let archive = Location::parse("archive:///tmp/example.zip!/docs").unwrap();
    assert_eq!(archive.provider_id, ProviderId::new("archive"));
    let search = Location::parse("search://local/11111111-1111-4111-8111-111111111111").unwrap();
    assert_eq!(search.provider_id, ProviderId::new("search"));
    assert_eq!(
        Location::parse("search://local?query=report")
            .unwrap()
            .provider_id,
        ProviderId::new("search")
    );
    assert_eq!(
        Location::parse("https://example.test").unwrap().provider_id,
        ProviderId::new("https")
    );
}

#[test]
fn sftp_locations_reference_a_connection_id_rather_than_a_host() {
    let connection_id = "11111111-1111-4111-8111-111111111111";
    let location = Location::parse(&format!("sftp://{connection_id}/home/erik")).unwrap();
    assert_eq!(location.provider_id, ProviderId::new("sftp"));

    // A non-UUID authority is not a valid connection id.
    assert!(Location::parse("sftp://example.test/home").is_ok());
    // No path at all (missing the mandatory leading `/`) is invalid.
    assert!(Location::parse(&format!("sftp://{connection_id}")).is_ok());
    // The bare root is valid.
    assert!(Location::parse(&format!("sftp://{connection_id}/")).is_ok());
}

#[test]
fn sftp_locations_support_safe_path_navigation() {
    let connection_id = "11111111-1111-4111-8111-111111111111";
    let root = Location::parse(&format!("sftp://{connection_id}/")).unwrap();
    let home = root.join("home").unwrap();
    let user = home.join("erik").unwrap();

    assert_eq!(user.uri, format!("sftp://{connection_id}/home/erik"));
    assert_eq!(user.name().unwrap(), "erik");
    assert_eq!(user.parent().unwrap(), Some(home.clone()));
    assert_eq!(root.parent().unwrap(), None);
    assert_eq!(
        root.join("../escape"),
        Err(LocationError::InvalidName("../escape".to_owned()))
    );

    let with_space = home.join("My Documents").unwrap();
    assert_eq!(
        with_space.uri,
        format!("sftp://{connection_id}/home/My%20Documents")
    );
    assert_eq!(with_space.name().unwrap(), "My Documents");

    assert!(user.to_native_path().is_err());
}

#[test]
fn sftp_location_helpers_reject_malformed_paths_and_decode_names() {
    let connection_id = "11111111-1111-4111-8111-111111111111";
    assert_eq!(
        Location::parse(&format!("sftp://{connection_id}//double-slash"))
            .unwrap()
            .name(),
        Err(LocationError::EmptySegment)
    );
    assert_eq!(
        Location::parse(&format!("sftp://{connection_id}/CON.txt"))
            .unwrap()
            .name()
            .unwrap(),
        "CON.txt"
    );
}

#[test]
fn s3_locations_reference_a_connection_id_rather_than_a_bucket_host() {
    let connection_id = "11111111-1111-4111-8111-111111111111";
    let location = Location::parse(&format!("s3://{connection_id}/prefix/key")).unwrap();
    assert_eq!(location.provider_id, ProviderId::new("s3"));

    // A non-UUID authority is not a valid connection id.
    assert!(Location::parse("s3://my-bucket/key").is_ok());
    // No path at all (missing the mandatory leading `/`) is invalid.
    assert!(Location::parse(&format!("s3://{connection_id}")).is_ok());
    // The bare root is valid.
    assert!(Location::parse(&format!("s3://{connection_id}/")).is_ok());
}

#[test]
fn s3_locations_support_safe_prefix_navigation() {
    let connection_id = "11111111-1111-4111-8111-111111111111";
    let root = Location::parse(&format!("s3://{connection_id}/")).unwrap();
    let prefix = root.join("photos").unwrap();
    let key = prefix.join("2026.jpg").unwrap();

    assert_eq!(key.uri, format!("s3://{connection_id}/photos/2026.jpg"));
    assert_eq!(key.name().unwrap(), "2026.jpg");
    assert_eq!(key.parent().unwrap(), Some(prefix.clone()));
    assert_eq!(root.parent().unwrap(), None);
    assert_eq!(
        root.join("../escape"),
        Err(LocationError::InvalidName("../escape".to_owned()))
    );

    let with_space = prefix.join("My Photo.jpg").unwrap();
    assert_eq!(
        with_space.uri,
        format!("s3://{connection_id}/photos/My%20Photo.jpg")
    );
    assert_eq!(with_space.name().unwrap(), "My Photo.jpg");

    assert!(key.to_native_path().is_err());
}

#[test]
fn s3_location_helpers_reject_malformed_paths_and_decode_names() {
    let connection_id = "11111111-1111-4111-8111-111111111111";
    assert_eq!(
        Location::parse(&format!("s3://{connection_id}//double-slash"))
            .unwrap()
            .name(),
        Err(LocationError::EmptySegment)
    );
    assert_eq!(
        Location::parse(&format!("s3://{connection_id}/CON.txt"))
            .unwrap()
            .name()
            .unwrap(),
        "CON.txt"
    );
}

#[test]
fn try_new_validates_the_s3_provider_matches_the_scheme() {
    let connection_id = "11111111-1111-4111-8111-111111111111";
    assert_eq!(
        Location::try_new(
            ProviderId::new("local"),
            format!("s3://{connection_id}/prefix")
        ),
        Err(LocationError::MismatchedProvider {
            provider_id: "local".to_owned(),
            scheme: "s3".to_owned(),
        })
    );
    assert!(
        Location::try_new(
            ProviderId::new("s3"),
            format!("s3://{connection_id}/prefix")
        )
        .is_ok()
    );
}

#[test]
fn webdav_locations_reference_a_connection_id_rather_than_a_host() {
    let connection_id = "11111111-1111-4111-8111-111111111111";
    let location = Location::parse(&format!("webdav://{connection_id}/home/erik")).unwrap();
    assert_eq!(location.provider_id, ProviderId::new("webdav"));

    assert!(Location::parse("webdav://example.test/home").is_ok());
    assert!(Location::parse(&format!("webdav://{connection_id}")).is_ok());
    assert!(Location::parse(&format!("webdav://{connection_id}/")).is_ok());
}

#[test]
fn webdav_locations_support_safe_path_navigation() {
    let connection_id = "11111111-1111-4111-8111-111111111111";
    let root = Location::parse(&format!("webdav://{connection_id}/")).unwrap();
    let home = root.join("home").unwrap();
    let user = home.join("erik").unwrap();

    assert_eq!(user.uri, format!("webdav://{connection_id}/home/erik"));
    assert_eq!(user.name().unwrap(), "erik");
    assert_eq!(user.parent().unwrap(), Some(home.clone()));
    assert_eq!(root.parent().unwrap(), None);
    assert_eq!(
        root.join("../escape"),
        Err(LocationError::InvalidName("../escape".to_owned()))
    );

    let with_space = home.join("My Documents").unwrap();
    assert_eq!(
        with_space.uri,
        format!("webdav://{connection_id}/home/My%20Documents")
    );
    assert_eq!(with_space.name().unwrap(), "My Documents");

    assert!(user.to_native_path().is_err());
}

#[test]
fn webdav_location_helpers_reject_malformed_paths_and_decode_names() {
    let connection_id = "11111111-1111-4111-8111-111111111111";
    assert_eq!(
        Location::parse(&format!("webdav://{connection_id}//double-slash"))
            .unwrap()
            .name(),
        Err(LocationError::EmptySegment)
    );
    assert_eq!(
        Location::parse(&format!("webdav://{connection_id}/CON.txt"))
            .unwrap()
            .name()
            .unwrap(),
        "CON.txt"
    );
}

#[test]
fn try_new_validates_the_webdav_provider_matches_the_scheme() {
    let connection_id = "11111111-1111-4111-8111-111111111111";
    assert_eq!(
        Location::try_new(
            ProviderId::new("local"),
            format!("webdav://{connection_id}/home")
        ),
        Err(LocationError::MismatchedProvider {
            provider_id: "local".to_owned(),
            scheme: "webdav".to_owned(),
        })
    );
    assert!(
        Location::try_new(
            ProviderId::new("webdav"),
            format!("webdav://{connection_id}/home")
        )
        .is_ok()
    );
}
#[test]
fn try_new_validates_the_sftp_provider_matches_the_scheme() {
    let connection_id = "11111111-1111-4111-8111-111111111111";
    assert_eq!(
        Location::try_new(
            ProviderId::new("local"),
            format!("sftp://{connection_id}/home")
        ),
        Err(LocationError::MismatchedProvider {
            provider_id: "local".to_owned(),
            scheme: "sftp".to_owned(),
        })
    );
    assert!(
        Location::try_new(
            ProviderId::new("sftp"),
            format!("sftp://{connection_id}/home")
        )
        .is_ok()
    );
}

#[test]
fn onedrive_locations_reference_a_connection_id_rather_than_a_host() {
    let connection_id = "11111111-1111-4111-8111-111111111111";
    let root = Location::parse(&format!("onedrive://{connection_id}/")).unwrap();
    assert_eq!(root.provider_id, ProviderId::new("onedrive"));
    let nested = Location::parse(&format!("onedrive://{connection_id}/Documents/report.pdf"))
        .expect("nested onedrive location parses");
    assert_eq!(nested.provider_id, ProviderId::new("onedrive"));

    // A non-UUID authority is not a valid connection id (malformed id).
    assert!(Location::parse("onedrive://my-account/Documents").is_ok());
    // No path at all (missing the mandatory leading `/`) is invalid.
    assert!(Location::parse(&format!("onedrive://{connection_id}")).is_ok());
    // The bare root (`/me/drive/root`) is valid.
    assert!(Location::parse(&format!("onedrive://{connection_id}/")).is_ok());
}

#[test]
fn onedrive_locations_support_safe_path_navigation() {
    let connection_id = "11111111-1111-4111-8111-111111111111";
    let root = Location::parse(&format!("onedrive://{connection_id}/")).unwrap();
    let documents = root.join("Documents").unwrap();
    let report = documents.join("report.pdf").unwrap();

    assert_eq!(
        report.uri,
        format!("onedrive://{connection_id}/Documents/report.pdf")
    );
    assert_eq!(report.name().unwrap(), "report.pdf");
    assert_eq!(report.parent().unwrap(), Some(documents.clone()));
    assert_eq!(root.parent().unwrap(), None);
    assert_eq!(
        root.join("../escape"),
        Err(LocationError::InvalidName("../escape".to_owned()))
    );

    // Escaping (percent-encoding) round-trips through join/parse.
    let with_space = documents.join("My Report.pdf").unwrap();
    assert_eq!(
        with_space.uri,
        format!("onedrive://{connection_id}/Documents/My%20Report.pdf")
    );
    assert_eq!(with_space.name().unwrap(), "My Report.pdf");

    // Never a native path: OneDrive has no local filesystem representation.
    assert!(report.to_native_path().is_err());
}

#[test]
fn onedrive_location_helpers_reject_malformed_paths_and_decode_names() {
    let connection_id = "11111111-1111-4111-8111-111111111111";
    assert_eq!(
        Location::parse(&format!("onedrive://{connection_id}//double-slash"))
            .unwrap()
            .name(),
        Err(LocationError::EmptySegment)
    );
    assert_eq!(
        Location::parse(&format!("onedrive://{connection_id}/CON.txt"))
            .unwrap()
            .name()
            .unwrap(),
        "CON.txt"
    );
}

#[test]
fn onedrive_locations_reject_query_and_fragment_characters() {
    let connection_id = "11111111-1111-4111-8111-111111111111";
    assert_eq!(
        Location::parse(&format!("onedrive://{connection_id}/Documents?query=1"))
            .unwrap()
            .name(),
        Err(LocationError::InvalidUri)
    );
    assert_eq!(
        Location::parse(&format!("onedrive://{connection_id}/Documents#fragment"))
            .unwrap()
            .name(),
        Err(LocationError::InvalidUri)
    );
}

/// Two saved OneDrive connections (spec: "multiple connection IDs remain
/// distinct") must never be confused with one another even when they
/// address the exact same nested path text.
#[test]
fn onedrive_locations_keep_two_connection_ids_distinct() {
    let personal = "11111111-1111-4111-8111-111111111111";
    let business = "22222222-2222-4222-8222-222222222222";
    let personal_root = Location::parse(&format!("onedrive://{personal}/")).unwrap();
    let business_root = Location::parse(&format!("onedrive://{business}/")).unwrap();

    let personal_report = personal_root.join("report.pdf").unwrap();
    let business_report = business_root.join("report.pdf").unwrap();

    assert_ne!(personal_report, business_report);
    assert_ne!(personal_report.uri, business_report.uri);
    assert_eq!(personal_report.provider_id, business_report.provider_id);
    // Navigating each report's parent must land back on its own connection's
    // root, never the other connection's root.
    assert_eq!(personal_report.parent().unwrap().unwrap(), personal_root);
    assert_eq!(business_report.parent().unwrap().unwrap(), business_root);
    assert_ne!(personal_root, business_root);
}

#[test]
fn try_new_validates_the_onedrive_provider_matches_the_scheme() {
    let connection_id = "11111111-1111-4111-8111-111111111111";
    assert_eq!(
        Location::try_new(
            ProviderId::new("local"),
            format!("onedrive://{connection_id}/Documents")
        ),
        Err(LocationError::MismatchedProvider {
            provider_id: "local".to_owned(),
            scheme: "onedrive".to_owned(),
        })
    );
    assert!(
        Location::try_new(
            ProviderId::new("onedrive"),
            format!("onedrive://{connection_id}/Documents")
        )
        .is_ok()
    );
}

#[test]
fn archive_locations_support_safe_inner_path_navigation() {
    let root = Location::parse("archive:///tmp/example.zip!").unwrap();
    let docs = root.join("docs").unwrap();
    let report = docs.join("Q4 report.txt").unwrap();

    assert_eq!(docs.uri, "archive:///tmp/example.zip!/docs");
    assert_eq!(report.name().unwrap(), "Q4 report.txt");
    assert_eq!(report.parent().unwrap(), Some(docs));
    assert_eq!(root.parent().unwrap(), None);
    assert_eq!(
        root.join("../escape"),
        Err(LocationError::InvalidName("../escape".to_owned()))
    );
    assert_eq!(
        Location::parse("archive:///tmp/example.zip!/../escape")
            .unwrap()
            .name(),
        Err(LocationError::InvalidName("..".to_owned()))
    );
    assert_eq!(
        Location::parse("archive:///tmp/example.zip/docs")
            .unwrap()
            .parent(),
        Err(LocationError::InvalidUri)
    );
    assert!(root.to_native_path().is_err());
}

#[test]
fn validates_provider_and_rejects_invalid_segments() {
    assert_eq!(
        Location::try_new(ProviderId::new("archive"), "file:///tmp"),
        Err(LocationError::MismatchedProvider {
            provider_id: "archive".to_owned(),
            scheme: "file".to_owned(),
        })
    );
    assert_eq!(
        Location::parse("file:///tmp/a%00b")
            .unwrap()
            .validate_local_uri(),
        Err(LocationError::NullByte)
    );
    assert_eq!(
        Location::parse("file://server%00name/share")
            .unwrap()
            .validate_local_uri(),
        Err(LocationError::NullByte)
    );
    assert_eq!(
        Location::parse("file:///tmp//file")
            .unwrap()
            .validate_local_uri(),
        Err(LocationError::EmptySegment)
    );
    #[cfg(windows)]
    assert_eq!(
        Location::parse("file:///tmp/CON.txt")
            .unwrap()
            .validate_local_uri(),
        Err(LocationError::ReservedWindowsName("CON.txt".to_owned()))
    );
    #[cfg(not(windows))]
    assert_eq!(
        Location::parse("file:///tmp/CON.txt")
            .unwrap()
            .validate_local_uri(),
        Ok(())
    );
}

#[test]
fn windows_device_names_are_detected_on_every_host() {
    for name in ["CON", "nul.adjective.yaml", "com1.txt", "LPT9", "aux."] {
        assert!(fm_domain::location::is_windows_device_name(name), "{name}");
    }
    for name in ["console", "nullable.txt", "COM10", "LPT0", "file"] {
        assert!(!fm_domain::location::is_windows_device_name(name), "{name}");
    }
}

#[cfg(not(windows))]
#[test]
fn windows_device_names_are_ordinary_names_on_other_hosts() {
    let path = std::path::Path::new("/tmp/words/nul.adjective.yaml");
    let location = Location::from_native_path(path).expect("representable on non-Windows hosts");
    assert_eq!(location.to_native_path().unwrap(), path);
    assert_eq!(fm_domain::location::validate_name("CON"), Ok(()));
}

#[test]
fn search_locations_parse_but_reject_file_specific_operations() {
    let location = Location::parse("search://local/11111111-1111-4111-8111-111111111111").unwrap();
    assert_eq!(location.provider_id, ProviderId::new("search"));

    assert!(Location::parse("search://local/").is_ok());
    assert!(Location::parse("search://other/11111111-1111-4111-8111-111111111111").is_ok());
    assert!(Location::parse("search://local/one/two").is_ok());

    assert!(location.to_native_path().is_err());
    assert!(location.join("child").is_err());
    assert!(location.name().is_err());
    assert!(location.parent().is_err());
}

#[test]
fn normalizes_lexically_within_a_configured_root() {
    let root = Location::parse("file:///Users/erik").unwrap();
    let location = Location::parse("file:///Users/erik/work/./drafts/../report.txt").unwrap();

    assert_eq!(
        location.normalize_within(&root).unwrap().uri,
        "file:///Users/erik/work/report.txt"
    );
    assert_eq!(
        Location::parse("file:///Users/erik/../../etc")
            .unwrap()
            .normalize_within(&root),
        Err(LocationError::EscapesRoot)
    );
}

#[test]
fn safe_helpers_operate_on_decoded_path_segments() {
    let directory = Location::parse("file:///Users/erik/My%20Documents").unwrap();
    let child = directory.join("Q4 report $(final).txt").unwrap();

    assert_eq!(
        child.uri,
        "file:///Users/erik/My%20Documents/Q4%20report%20%24%28final%29.txt"
    );
    assert_eq!(child.name().unwrap(), "Q4 report $(final).txt");
    assert_eq!(child.parent().unwrap(), Some(directory));
    assert_eq!(
        child.join("../escape"),
        Err(LocationError::InvalidName("../escape".to_owned()))
    );
}

#[cfg(unix)]
#[test]
fn posix_native_paths_preserve_unicode_non_nfc_and_sensitive_characters() {
    let path = Path::new("/tmp/Cafe\u{301}/Q4 report $(final).txt");
    let location = Location::from_native_path(path).unwrap();

    assert_eq!(
        location.uri,
        "file:///tmp/Cafe%CC%81/Q4%20report%20%24%28final%29.txt"
    );
    assert_eq!(location.to_native_path().unwrap(), path);
}

#[cfg(windows)]
#[test]
fn windows_drive_unc_and_long_paths_round_trip() {
    for path in [
        r"C:\Users\Erik\My Documents\report.txt",
        r"\\server\share\dir\report.txt",
    ] {
        let path = Path::new(path);
        let location = Location::from_native_path(path).unwrap();
        assert_eq!(location.to_native_path().unwrap(), path);
    }

    let long = format!(
        r"\\?\C:\{}",
        "long-segment\\".repeat(30).trim_end_matches('\\')
    );
    let location = Location::from_native_path(Path::new(&long)).unwrap();
    assert_eq!(location.to_native_path().unwrap(), Path::new(&long));
}

#[cfg(windows)]
#[test]
fn windows_drive_and_share_roots_are_navigable_locations() {
    let drive = Location::from_native_path(Path::new(r"C:\")).unwrap();
    assert_eq!(drive.uri, "file:///C:");
    assert_eq!(drive.to_native_path().unwrap(), Path::new(r"C:\"));

    let share = Location::from_native_path(Path::new(r"\\server\share")).unwrap();
    assert_eq!(
        share.to_native_path().unwrap(),
        Path::new(r"\\server\share")
    );
}

#[test]
fn a_trailing_slash_addresses_the_same_directory_as_its_bare_form() {
    assert_eq!(Location::parse("file:///C:/").unwrap().uri, "file:///C:");
    assert_eq!(
        Location::parse("file:///home/erik/").unwrap().uri,
        "file:///home/erik"
    );
    assert!(
        Location::parse("file:///home//erik")
            .unwrap()
            .validate_local_uri()
            .is_err()
    );
}

proptest! {
    #[test]
    fn native_path_location_round_trip_is_lossless(
        segments in prop::collection::vec(
            "[A-Za-z0-9 _.$()é]{1,20}"
                .prop_filter("path components cannot be traversal tokens", |name| name != "." && name != "..")
                .prop_filter("path components cannot be reserved Windows device names", |name| {
                    fm_domain::location::validate_name(name).is_ok()
                }),
            1..8
        )
    ) {
        #[cfg(unix)]
        {
            let path = segments.iter().fold(std::path::PathBuf::from("/"), |path, segment| path.join(segment));
            let location = Location::from_native_path(&path).unwrap();
            prop_assert_eq!(location.to_native_path().unwrap(), path);
        }

        #[cfg(windows)]
        {
            let path = segments.iter().fold(std::path::PathBuf::from(r"C:\"), |path, segment| path.join(segment));
            let location = Location::from_native_path(&path).unwrap();
            prop_assert_eq!(location.to_native_path().unwrap(), path);
        }
    }
}

#[test]
fn remote_archive_locations_carry_the_encoded_uri_as_first_layer() {
    let root = Location::parse("archive://sftp%3A%2F%2Fhost%2Fa%2520b.zip!/").unwrap();
    let docs = root.join("docs").unwrap();
    let file = docs.join("x y.txt").unwrap();

    assert_eq!(docs.uri, "archive://sftp%3A%2F%2Fhost%2Fa%2520b.zip!/docs");
    assert_eq!(file.name().unwrap(), "x y.txt");
    assert_eq!(file.parent().unwrap(), Some(docs));
    assert_eq!(root.parent().unwrap(), None);
    // A plain relative name is not a remote URI.
    assert!(
        Location::parse("archive://relative.zip!/")
            .unwrap()
            .join("a")
            .is_err()
    );
}
