//! File, media, structured-view, editor, search and disk-usage tests.

use super::service_tests::*;
use super::*;

use std::collections::HashSet;
use std::io::Write;
use std::path::Path;

use fm_events::{SessionId, SubscriptionEvent};
use fm_transport_dto::{LoadEditableFileRequestDto, SaveEditableFileRequestDto};

use fm_platform::PlatformCapabilities;

use crate::media::content_streaming::MAX_RANGE_LENGTH;

#[tokio::test]
async fn media_range_streams_whole_file_open_ended_suffix_and_capped_spans() {
    let (dir, service) = service();
    let target = dir.path().join("song.mp3");
    std::fs::write(&target, b"0123456789").expect("write fixture file");

    let (span, total, bytes) = media_bytes(&service, &target, None, None).await;
    assert_eq!(
        (span, total, bytes.as_slice()),
        (None, 10, &b"0123456789"[..])
    );

    let (span, _, bytes) = media_bytes(&service, &target, Some("bytes=4-6"), None).await;
    assert_eq!(span.map(|s| (s.start, s.end)), Some((4, 6)));
    assert_eq!(bytes, b"456");

    let (_, _, bytes) = media_bytes(&service, &target, Some("bytes=7-"), None).await;
    assert_eq!(bytes, b"789");

    let (_, _, bytes) = media_bytes(&service, &target, Some("bytes=-2"), None).await;
    assert_eq!(bytes, b"89");

    let (span, _, bytes) = media_bytes(&service, &target, Some("bytes=2-"), Some(3)).await;
    assert_eq!(span.map(|s| (s.start, s.end)), Some((2, 4)));
    assert_eq!(bytes, b"234");

    let (span, _, bytes) = media_bytes(&service, &target, None, Some(4)).await;
    assert_eq!(span.map(|s| (s.start, s.end)), Some((0, 3)));
    assert_eq!(bytes, b"0123");
}

#[tokio::test]
async fn media_range_past_the_end_is_unsatisfiable() {
    let (dir, service) = service();
    let target = dir.path().join("song.mp3");
    std::fs::write(&target, b"0123456789").expect("write fixture file");
    let outcome = service
        .open_media_range(crate::media::media_stream::MediaRangeRequest {
            location: location_dto_for(&target).into(),
            range_header: Some("bytes=10-".to_owned()),
            max_response_bytes: None,
        })
        .await
        .expect("request resolves");
    assert!(matches!(
        outcome,
        crate::media::media_stream::MediaOutcome::Unsatisfiable { total_size: 10 }
    ));
}

#[tokio::test]
async fn read_file_range_reads_the_requested_bytes_at_an_offset() {
    let (dir, service) = service();
    let target = dir.path().join("report.txt");
    std::fs::write(&target, b"0123456789").expect("write fixture file");

    let response = service
        .read_file_range(ReadFileRangeRequestDto {
            location: location_dto_for(&target),
            offset: 4,
            length: 3,
        })
        .await
        .expect("range read must succeed");

    assert_eq!(response.data, b"456");
    assert_eq!(response.offset, 4);
    assert_eq!(response.length, 3);
    assert!(!response.eof);
    assert_eq!(response.probably_binary, None);
}

#[tokio::test]
async fn structured_csv_session_returns_quoted_newlines_as_one_logical_row() {
    let (dir, service) = service();
    let target = dir.path().join("quoted.csv");
    std::fs::write(&target, b"name,notes\nAda,\"one\ntwo\"\nGrace,three\n")
        .expect("write CSV fixture");

    let opened = service
        .open_structured_view(fm_transport_dto::OpenStructuredViewRequestDto {
            location: location_dto_for(&target),
            format: fm_transport_dto::StructuredViewFormatDto::Csv,
            delimiter: None,
            header_mode: fm_transport_dto::StructuredHeaderModeDto::FirstRow,
        })
        .await
        .expect("open structured view");

    assert_eq!(opened.headers, ["name", "notes"]);
    assert_eq!(opened.rows[0].cells, ["Ada", "one\ntwo"]);
    assert_eq!(opened.rows[1].cells, ["Grace", "three"]);
    assert!(opened.rows.len() <= 200);
}

#[tokio::test]
async fn structured_excel_opens_multiple_sheets_with_typed_cells_and_cached_formulas() {
    let (dir, service) = service();
    let target = dir.path().join("typed.xlsx");
    write_xlsx_fixture(&target);

    let opened = service
        .open_structured_view(fm_transport_dto::OpenStructuredViewRequestDto {
            location: location_dto_for(&target),
            format: fm_transport_dto::StructuredViewFormatDto::Excel,
            delimiter: None,
            header_mode: fm_transport_dto::StructuredHeaderModeDto::None,
        })
        .await
        .expect("open bounded workbook");

    assert_eq!(opened.kind, fm_transport_dto::StructuredViewKindDto::Table);
    assert_eq!(opened.selected_sheet.as_deref(), Some("Summary"));
    assert_eq!(
        opened
            .sheets
            .iter()
            .map(|sheet| sheet.name.as_str())
            .collect::<Vec<_>>(),
        ["Summary", "Details"]
    );
    assert_eq!(
        opened.rows[0].cells,
        [
            "Label",
            "42",
            "true",
            "#DIV/0!",
            "2026-09-01T18:30:00Z",
            "84"
        ]
    );
    assert_eq!(
        opened.rows[0].cell_details[5].formula.as_deref(),
        Some("B1*2")
    );
    assert_eq!(
        opened.rows[0].cell_details[3].value_type,
        fm_transport_dto::StructuredCellValueTypeDto::Error
    );
    assert_eq!(
        opened.rows[0].cell_details[4].value_type,
        fm_transport_dto::StructuredCellValueTypeDto::DateTime
    );
}

#[tokio::test]
async fn structured_excel_switches_sheets_and_pages_sparse_rows_without_dense_session_state() {
    let (dir, service) = service();
    let target = dir.path().join("sparse.xlsx");
    write_xlsx_fixture(&target);
    let opened = service
        .open_structured_view(fm_transport_dto::OpenStructuredViewRequestDto {
            location: location_dto_for(&target),
            format: fm_transport_dto::StructuredViewFormatDto::Excel,
            delimiter: None,
            header_mode: fm_transport_dto::StructuredHeaderModeDto::None,
        })
        .await
        .expect("open bounded workbook");

    let selected = service
        .update_structured_view(fm_transport_dto::UpdateStructuredViewRequestDto {
            session_id: opened.session_id,
            delimiter: None,
            header_mode: None,
            selected_sheet: Some("Details".to_owned()),
        })
        .await
        .expect("select worksheet");
    assert_eq!(selected.selected_sheet.as_deref(), Some("Details"));
    assert_eq!(selected.total_rows, Some(3));
    assert_eq!(selected.rows[0].cells, ["Other sheet"]);
    assert!(selected.rows[1].cells.is_empty());
    assert_eq!(selected.rows[2].cells, ["Sparse row"]);

    let page = service
        .read_structured_rows(fm_transport_dto::ReadStructuredRowsRequestDto {
            session_id: opened.session_id,
            start_row: 1,
            count: 2,
        })
        .await
        .expect("read sparse page");
    assert_eq!(page.rows.len(), 2);
    assert!(page.rows[0].cells.is_empty());
    assert_eq!(page.rows[1].cells, ["Sparse row"]);
}

#[tokio::test]
async fn structured_excel_falls_back_with_the_specific_source_or_parse_limit() {
    let (dir, service) = service();
    let oversized = dir.path().join("oversized.xls");
    let file = std::fs::File::create(&oversized).expect("create oversized workbook");
    file.set_len(crate::media::structured_view::WORKBOOK_SOURCE_BYTES + 1)
        .expect("size oversized workbook");
    let source_fallback = service
        .open_structured_view(fm_transport_dto::OpenStructuredViewRequestDto {
            location: location_dto_for(&oversized),
            format: fm_transport_dto::StructuredViewFormatDto::Excel,
            delimiter: None,
            header_mode: fm_transport_dto::StructuredHeaderModeDto::None,
        })
        .await
        .expect("open oversized workbook as fallback");
    assert_eq!(
        source_fallback.kind,
        fm_transport_dto::StructuredViewKindDto::ExternalFallback
    );
    assert!(
        source_fallback
            .warning
            .as_deref()
            .is_some_and(|warning| warning.contains("source") && warning.contains("limit"))
    );

    let corrupt = dir.path().join("corrupt.xlsb");
    std::fs::write(&corrupt, b"not a workbook").expect("write corrupt workbook");
    let parse_fallback = service
        .open_structured_view(fm_transport_dto::OpenStructuredViewRequestDto {
            location: location_dto_for(&corrupt),
            format: fm_transport_dto::StructuredViewFormatDto::Excel,
            delimiter: None,
            header_mode: fm_transport_dto::StructuredHeaderModeDto::None,
        })
        .await
        .expect("open corrupt workbook as fallback");
    assert!(
        parse_fallback
            .warning
            .as_deref()
            .is_some_and(|warning| warning.contains("corrupt or unsupported"))
    );
}

#[tokio::test]
async fn structured_excel_revision_change_invalidates_sheet_access_and_close_releases_state() {
    let (dir, service) = service();
    let target = dir.path().join("revision.xlsx");
    write_xlsx_fixture(&target);
    let opened = service
        .open_structured_view(fm_transport_dto::OpenStructuredViewRequestDto {
            location: location_dto_for(&target),
            format: fm_transport_dto::StructuredViewFormatDto::Excel,
            delimiter: None,
            header_mode: fm_transport_dto::StructuredHeaderModeDto::None,
        })
        .await
        .expect("open bounded workbook");
    std::fs::OpenOptions::new()
        .append(true)
        .open(&target)
        .expect("open workbook for revision change")
        .write_all(b"changed")
        .expect("change workbook revision");

    assert!(matches!(
        service
            .update_structured_view(fm_transport_dto::UpdateStructuredViewRequestDto {
                session_id: opened.session_id,
                delimiter: None,
                header_mode: None,
                selected_sheet: Some("Details".to_owned()),
            })
            .await,
        Err(ApplicationError::FileRevisionConflict { .. })
    ));
    service
        .close_structured_view(fm_transport_dto::StructuredViewSessionRequestDto {
            session_id: opened.session_id,
        })
        .await
        .expect("close invalidated workbook");
    assert!(matches!(
        service
            .read_structured_rows(fm_transport_dto::ReadStructuredRowsRequestDto {
                session_id: opened.session_id,
                start_row: 0,
                count: 1,
            })
            .await,
        Err(ApplicationError::NotFound)
    ));
}

#[tokio::test]
async fn structured_csv_supports_bom_dialect_and_header_overrides_without_reopen() {
    let (dir, service) = service();
    let target = dir.path().join("dialect.csv");
    std::fs::write(&target, b"\xef\xbb\xbfname;city\nAda;London\n").expect("write CSV fixture");
    let opened = service
        .open_structured_view(fm_transport_dto::OpenStructuredViewRequestDto {
            location: location_dto_for(&target),
            format: fm_transport_dto::StructuredViewFormatDto::Csv,
            delimiter: Some(",".to_owned()),
            header_mode: fm_transport_dto::StructuredHeaderModeDto::FirstRow,
        })
        .await
        .expect("open with deliberately wrong delimiter");
    assert_eq!(opened.headers, ["name;city"]);

    let corrected = service
        .update_structured_view(fm_transport_dto::UpdateStructuredViewRequestDto {
            session_id: opened.session_id,
            delimiter: Some(";".to_owned()),
            header_mode: Some(fm_transport_dto::StructuredHeaderModeDto::None),
            selected_sheet: None,
        })
        .await
        .expect("correct options in the same session");
    assert!(corrected.headers.is_empty());
    assert_eq!(corrected.rows[0].cells, ["name", "city"]);
    assert_eq!(corrected.rows[1].cells, ["Ada", "London"]);
}

#[tokio::test]
async fn structured_json_window_is_bounded_and_valid_when_offset_splits_utf8_and_string_state() {
    let (dir, service) = service();
    let target = dir.path().join("minified.json");
    let bytes = r#"{"prefix":"aaaaaaaaaaaaaaaa","city":"Zürich","ok":true}"#.as_bytes();
    std::fs::write(&target, bytes).expect("write JSON fixture");
    let opened = service
        .open_structured_view(fm_transport_dto::OpenStructuredViewRequestDto {
            location: location_dto_for(&target),
            format: fm_transport_dto::StructuredViewFormatDto::Json,
            delimiter: None,
            header_mode: fm_transport_dto::StructuredHeaderModeDto::None,
        })
        .await
        .expect("open JSON");
    let split = bytes
        .windows("ü".len())
        .position(|candidate| candidate == "ü".as_bytes())
        .expect("multibyte fixture") as u64
        + 1;
    let window = service
        .read_structured_json_window(fm_transport_dto::ReadStructuredJsonWindowRequestDto {
            session_id: opened.session_id,
            offset: split,
            length: 24,
        })
        .await
        .expect("read aligned JSON window");
    assert!(window.data.len() <= 24);
    assert!(std::str::from_utf8(&window.data).is_ok());
    assert!(
        window
            .tokens
            .iter()
            .any(|token| token.kind == fm_transport_dto::JsonTokenKindDto::String)
    );
}

#[tokio::test]
async fn structured_session_invalidates_on_revision_change_and_close_cleans_it_up() {
    let (dir, service) = service();
    let target = dir.path().join("revision.csv");
    std::fs::write(&target, b"a,b\n1,2\n").expect("write CSV fixture");
    let opened = service
        .open_structured_view(fm_transport_dto::OpenStructuredViewRequestDto {
            location: location_dto_for(&target),
            format: fm_transport_dto::StructuredViewFormatDto::Csv,
            delimiter: None,
            header_mode: fm_transport_dto::StructuredHeaderModeDto::FirstRow,
        })
        .await
        .expect("open CSV");
    std::fs::write(&target, b"a,b\n9,8\nchanged\n").expect("change source");
    assert!(matches!(
        service
            .structured_view_status(fm_transport_dto::StructuredViewSessionRequestDto {
                session_id: opened.session_id,
            })
            .await,
        Err(ApplicationError::FileRevisionConflict { .. })
    ));
    service
        .close_structured_view(fm_transport_dto::StructuredViewSessionRequestDto {
            session_id: opened.session_id,
        })
        .await
        .expect("close invalidated session");
    assert!(matches!(
        service
            .structured_view_status(fm_transport_dto::StructuredViewSessionRequestDto {
                session_id: opened.session_id,
            })
            .await,
        Err(ApplicationError::NotFound)
    ));
}

#[tokio::test]
async fn generated_large_csv_never_returns_an_unbounded_initial_row_set() {
    let (dir, service) = service();
    let target = dir.path().join("large.csv");
    let mut fixture = String::from("id,value\n");
    for index in 0..100_000 {
        use std::fmt::Write as _;
        writeln!(&mut fixture, "{index},value-{index}").expect("append fixture row");
    }
    std::fs::write(&target, fixture).expect("write generated CSV fixture");
    let opened = service
        .open_structured_view(fm_transport_dto::OpenStructuredViewRequestDto {
            location: location_dto_for(&target),
            format: fm_transport_dto::StructuredViewFormatDto::Csv,
            delimiter: None,
            header_mode: fm_transport_dto::StructuredHeaderModeDto::FirstRow,
        })
        .await
        .expect("open large CSV");
    assert_eq!(opened.rows.len(), 200);
    assert!(opened.total_rows.is_none());
    assert!(!opened.indexing_complete);
    service
        .close_structured_view(fm_transport_dto::StructuredViewSessionRequestDto {
            session_id: opened.session_id,
        })
        .await
        .expect("cancel and release session");
}

#[tokio::test]
async fn read_file_range_reports_eof_and_sniffs_binary_only_at_offset_zero() {
    let (dir, service) = service();
    let target = dir.path().join("short.bin");
    std::fs::write(&target, [b'a', b'b', 0, b'c']).expect("write fixture file");

    let first_chunk = service
        .read_file_range(ReadFileRangeRequestDto {
            location: location_dto_for(&target),
            offset: 0,
            length: 1000,
        })
        .await
        .expect("range read must succeed");
    assert_eq!(first_chunk.data, [b'a', b'b', 0, b'c']);
    assert!(first_chunk.eof);
    assert_eq!(first_chunk.probably_binary, Some(true));

    let later_chunk = service
        .read_file_range(ReadFileRangeRequestDto {
            location: location_dto_for(&target),
            offset: 2,
            length: 2,
        })
        .await
        .expect("range read must succeed");
    assert_eq!(later_chunk.probably_binary, None);
}

#[tokio::test]
async fn read_file_range_rejects_a_zero_or_oversized_length() {
    let (dir, service) = service();
    let target = dir.path().join("report.txt");
    std::fs::write(&target, b"contents").expect("write fixture file");

    assert!(matches!(
        service
            .read_file_range(ReadFileRangeRequestDto {
                location: location_dto_for(&target),
                offset: 0,
                length: 0,
            })
            .await,
        Err(ApplicationError::InvalidRequest(_) | ApplicationError::Rejected(_))
    ));
    assert!(matches!(
        service
            .read_file_range(ReadFileRangeRequestDto {
                location: location_dto_for(&target),
                offset: 0,
                length: MAX_RANGE_LENGTH + 1,
            })
            .await,
        Err(ApplicationError::InvalidRequest(_) | ApplicationError::Rejected(_))
    ));
}

#[tokio::test]
async fn editable_file_save_uses_revision_and_preserves_external_changes() {
    let (dir, service) = service();
    let target = dir.path().join("note.json");
    std::fs::write(&target, b"{\"value\":1}").expect("write fixture file");
    let location = location_dto_for(&target);
    let loaded = service
        .load_editable_file(LoadEditableFileRequestDto {
            location: location.clone(),
            encoding: None,
        })
        .await
        .expect("editable load must succeed");
    assert_eq!(loaded.content, "{\"value\":1}");

    std::fs::write(&target, b"external").expect("simulate external edit");
    let result = service
        .save_editable_file(SaveEditableFileRequestDto {
            location,
            destination: None,
            content: "editor".to_owned(),
            expected_revision: loaded.revision,
            overwrite_conflict: false,
            encoding: None,
            line_ending: None,
            byte_order_mark: false,
        })
        .await;
    assert!(matches!(
        result,
        Err(ApplicationError::FileRevisionConflict { .. })
    ));
    assert_eq!(
        std::fs::read_to_string(&target).expect("read target"),
        "external"
    );
}

#[tokio::test]
async fn editable_file_explicit_overwrite_is_reported_and_audited() {
    let (dir, service) = service();
    let target = dir.path().join("note.txt");
    std::fs::write(&target, b"one").expect("write fixture file");
    let location = location_dto_for(&target);
    let loaded = service
        .load_editable_file(LoadEditableFileRequestDto {
            location: location.clone(),
            encoding: None,
        })
        .await
        .expect("load");
    std::fs::write(&target, b"two").expect("external edit");
    let saved = service
        .save_editable_file(SaveEditableFileRequestDto {
            location,
            destination: None,
            content: "three".to_owned(),
            expected_revision: loaded.revision,
            overwrite_conflict: true,
            encoding: None,
            line_ending: None,
            byte_order_mark: false,
        })
        .await
        .expect("explicit overwrite");
    assert!(saved.overwrote_conflict);
    assert_eq!(
        std::fs::read_to_string(&target).expect("read target"),
        "three"
    );
    let audit =
        std::fs::read_to_string(dir.path().join("settings/audit.jsonl")).expect("audit log");
    assert!(audit.contains("note.txt"));
}

#[tokio::test]
async fn editable_file_load_rejects_binary_and_oversized_files() {
    let (dir, service) = service();
    let binary = dir.path().join("binary.txt");
    std::fs::write(&binary, [1, 0, 2]).expect("write binary fixture");
    assert!(
        service
            .load_editable_file(LoadEditableFileRequestDto {
                location: location_dto_for(&binary),
                encoding: None,
            })
            .await
            .is_err()
    );
    let large = dir.path().join("large.txt");
    std::fs::File::create(&large)
        .expect("create large fixture")
        .set_len(u64::from(fm_settings::DEFAULT_EDITOR_MAX_FILE_MB) * 1024 * 1024 + 1)
        .expect("size fixture");
    assert!(matches!(
        service
            .load_editable_file(LoadEditableFileRequestDto {
                location: location_dto_for(&large),
                encoding: None,
            })
            .await,
        Err(ApplicationError::InvalidRequest(_) | ApplicationError::Rejected(_))
    ));
}

#[tokio::test]
async fn editable_file_save_as_creates_a_sibling_without_changing_the_source() {
    let (dir, service) = service();
    let source = dir.path().join("source.txt");
    let destination = dir.path().join("copy.txt");
    std::fs::write(&source, b"source").expect("write fixture");
    let location = location_dto_for(&source);
    let loaded = service
        .load_editable_file(LoadEditableFileRequestDto {
            location: location.clone(),
            encoding: None,
        })
        .await
        .expect("load");
    service
        .save_editable_file(SaveEditableFileRequestDto {
            location,
            destination: Some(location_dto_for(&destination)),
            content: "copy".to_owned(),
            expected_revision: loaded.revision,
            overwrite_conflict: false,
            encoding: None,
            line_ending: None,
            byte_order_mark: false,
        })
        .await
        .expect("save as");
    assert_eq!(std::fs::read_to_string(source).expect("source"), "source");
    assert_eq!(
        std::fs::read_to_string(destination).expect("destination"),
        "copy"
    );
}

#[tokio::test]
async fn search_in_file_finds_substring_matches_across_lines() {
    let (dir, service) = service();
    let target = dir.path().join("log.txt");
    std::fs::write(
        &target,
        b"first line\nsecond ERROR line\nthird error line\n",
    )
    .expect("write fixture file");

    let response = service
        .search_in_file(SearchInFileRequestDto {
            location: location_dto_for(&target),
            query: "error".to_owned(),
            regex: false,
            case_sensitive: false,
            whole_word: false,
            encoding: None,
        })
        .await
        .expect("search must succeed");

    assert_eq!(response.matches.len(), 2);
    assert_eq!(response.matches[0].line_number, 2);
    assert_eq!(response.matches[1].line_number, 3);
    assert!(!response.truncated);
}

#[tokio::test]
async fn search_in_file_whole_word_excludes_matches_inside_a_larger_word() {
    let (dir, service) = service();
    let target = dir.path().join("log.txt");
    std::fs::write(&target, b"cat concatenate cats\n").expect("write fixture file");

    let response = service
        .search_in_file(SearchInFileRequestDto {
            location: location_dto_for(&target),
            query: "cat".to_owned(),
            regex: false,
            case_sensitive: false,
            whole_word: true,
            encoding: None,
        })
        .await
        .expect("search must succeed");

    assert_eq!(response.matches.len(), 1);
    assert_eq!(response.matches[0].offset, 0);
}

#[tokio::test]
async fn search_in_file_rejects_an_invalid_regex() {
    let (dir, service) = service();
    let target = dir.path().join("log.txt");
    std::fs::write(&target, b"contents").expect("write fixture file");

    assert!(matches!(
        service
            .search_in_file(SearchInFileRequestDto {
                location: location_dto_for(&target),
                query: "(unclosed".to_owned(),
                regex: true,
                case_sensitive: false,
                whole_word: false,
                encoding: None,
            })
            .await,
        Err(ApplicationError::InvalidRequest(_) | ApplicationError::Rejected(_))
    ));
}

#[tokio::test]
async fn calculate_folder_size_sums_nested_files_recursively() {
    let (dir, service) = service();
    // A dedicated subdirectory, isolated from whatever `service()` itself writes into the
    // temp dir's root (e.g. its settings file), so the walk only ever sees this test's fixtures.
    let root = dir.path().join("root");
    std::fs::create_dir(&root).expect("create root dir");
    std::fs::write(root.join("top.txt"), [0_u8; 10]).expect("write top-level fixture");
    let nested = root.join("nested");
    std::fs::create_dir(&nested).expect("create nested dir");
    std::fs::write(nested.join("a.txt"), [0_u8; 20]).expect("write nested fixture a");
    std::fs::write(nested.join("b.txt"), [0_u8; 5]).expect("write nested fixture b");
    let deeper = nested.join("deeper");
    std::fs::create_dir(&deeper).expect("create deeper dir");
    std::fs::write(deeper.join("c.txt"), [0_u8; 7]).expect("write deeper fixture c");

    let response = service
        .calculate_folder_size(fm_transport_dto::CalculateFolderSizeRequestDto {
            location: location_dto_for(&root),
        })
        .await
        .expect("calculate_folder_size must succeed");

    assert_eq!(response.total_bytes, 10 + 20 + 5 + 7);
    assert_eq!(response.file_count, 4);
    // A plain local folder is entirely on this device.
    assert_eq!(response.on_device_bytes, response.total_bytes);
}

#[tokio::test]
async fn calculate_folder_size_reports_not_found_for_a_missing_directory() {
    let (dir, service) = service();
    let missing = dir.path().join("does-not-exist");

    let result = service
        .calculate_folder_size(fm_transport_dto::CalculateFolderSizeRequestDto {
            location: location_dto_for(&missing),
        })
        .await;

    assert!(result.is_err());
}

#[tokio::test]
async fn archive_summary_counts_nested_zip_tar_and_seven_zip_entries() {
    let (dir, service) = service();
    let contents = [
        ("top.txt", b"top".as_slice()),
        ("docs/a.txt", b"alpha"),
        ("docs/nested/b.txt", b"bravo!"),
    ];

    let zip_path = dir.path().join("summary.zip");
    let zip_file = std::fs::File::create(&zip_path).expect("create zip fixture");
    let mut zip_writer = zip::ZipWriter::new(zip_file);
    for (name, bytes) in contents {
        zip_writer
            .start_file(
                name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated),
            )
            .expect("start zip entry");
        zip_writer.write_all(bytes).expect("write zip entry");
    }
    zip_writer.finish().expect("finish zip fixture");

    let tar_path = dir.path().join("summary.tar");
    let tar_file = std::fs::File::create(&tar_path).expect("create tar fixture");
    let mut tar_writer = tar::Builder::new(tar_file);
    for (name, bytes) in contents {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        tar_writer
            .append_data(&mut header, name, bytes)
            .expect("write tar entry");
    }
    tar_writer.finish().expect("finish tar fixture");

    let seven_path = dir.path().join("summary.7z");
    let mut seven_writer =
        sevenz_rust2::ArchiveWriter::create(&seven_path).expect("create 7z fixture");
    for (name, bytes) in contents {
        seven_writer
            .push_archive_entry(sevenz_rust2::ArchiveEntry::new_file(name), Some(bytes))
            .expect("write 7z entry");
    }
    seven_writer.finish().expect("finish 7z fixture");

    for (path, format, compressed_size_known) in [
        (&zip_path, "zip", true),
        (&tar_path, "tar", false),
        (&seven_path, "7z", true),
    ] {
        let summary = service
            .archive_summary(ArchiveSummaryRequestDto {
                location: location_dto_for(path),
            })
            .await
            .expect("archive summary must succeed");
        assert_eq!(summary.format, format);
        assert_eq!(summary.file_count, 3);
        assert_eq!(summary.directory_count, 2);
        assert_eq!(summary.uncompressed_size, 14);
        assert_eq!(summary.compressed_size.is_some(), compressed_size_known);
    }
}

#[tokio::test]
async fn disk_usage_scan_builds_a_hierarchy_and_deduplicates_hardlinks() {
    let (dir, service) = service();
    let root = dir.path().join("usage");
    let nested = root.join("nested");
    std::fs::create_dir_all(&nested).expect("create fixture directories");
    let original = root.join("shared.bin");
    std::fs::write(&original, [7_u8; 13]).expect("write fixture file");
    std::fs::hard_link(&original, nested.join("shared-too.bin")).expect("create hardlink");
    std::fs::write(nested.join("unique.txt"), [3_u8; 5]).expect("write unique fixture");

    let response = service
        .scan_disk_usage(fm_transport_dto::ScanDiskUsageRequestDto {
            workspace_id: Uuid::new_v4(),
            scan_id: Uuid::new_v4(),
            location: location_dto_for(&root),
            expand_root: false,
        })
        .await
        .expect("disk-usage scan must succeed");

    assert_eq!(
        response.root.kind,
        fm_transport_dto::DiskUsageNodeKindDto::Directory
    );
    fn file_total(node: &fm_transport_dto::DiskUsageNodeDto) -> u64 {
        if node.kind == fm_transport_dto::DiskUsageNodeKindDto::Directory {
            node.children.iter().map(file_total).sum()
        } else {
            node.logical_bytes
        }
    }
    fn child_totals_fit(node: &fm_transport_dto::DiskUsageNodeDto) -> bool {
        let logical_children = node
            .children
            .iter()
            .map(|child| child.logical_bytes)
            .sum::<u64>();
        let physical_children = node
            .children
            .iter()
            .map(|child| child.physical_bytes)
            .sum::<u64>();
        logical_children <= node.logical_bytes
            && physical_children <= node.physical_bytes
            && node.children.iter().all(child_totals_fit)
    }

    assert_eq!(file_total(&response.root), 18);
    assert!(response.root.logical_bytes >= 18);
    assert!(child_totals_fit(&response.root));
    assert_eq!(response.root.children.len(), 2);
    assert!(
        response
            .root
            .children
            .iter()
            .any(|child| child.name == "nested" && !child.children.is_empty())
    );
}

#[tokio::test]
async fn disk_usage_scan_keeps_sizes_beyond_the_display_depth_cap() {
    let (dir, service) = service();
    let root = dir.path().join("deep-usage");
    let mut left = root.join("left");
    let mut right = root.join("right");
    for level in 0..14 {
        left = left.join(format!("level-{level}"));
        right = right.join(format!("level-{level}"));
        std::fs::create_dir_all(&left).expect("create left fixture directory");
        std::fs::create_dir_all(&right).expect("create right fixture directory");
    }
    let original = root.join("shallow.bin");
    std::fs::write(&original, [9_u8; 17]).expect("write shallow fixture");
    std::fs::hard_link(&original, left.join("deep.bin")).expect("create first deep hardlink");
    std::fs::hard_link(&original, right.join("deep-too.bin")).expect("create second deep hardlink");
    fn deduplicated_logical_size(
        path: &Path,
        seen_files: &mut HashSet<fm_checksum::FileIdentity>,
    ) -> u64 {
        let metadata = std::fs::symlink_metadata(path).expect("fixture metadata");
        if metadata.is_dir() {
            metadata.len()
                + std::fs::read_dir(path)
                    .expect("read fixture directory")
                    .map(|entry| {
                        deduplicated_logical_size(&entry.expect("fixture entry").path(), seen_files)
                    })
                    .sum::<u64>()
        } else if fm_checksum::FileIdentity::of_path(path)
            .is_some_and(|identity| !seen_files.insert(identity))
        {
            0
        } else {
            metadata.len()
        }
    }
    let expected_logical =
        deduplicated_logical_size(&root, &mut HashSet::<fm_checksum::FileIdentity>::new());

    let response = service
        .scan_disk_usage(fm_transport_dto::ScanDiskUsageRequestDto {
            workspace_id: Uuid::new_v4(),
            scan_id: Uuid::new_v4(),
            location: location_dto_for(&root),
            expand_root: false,
        })
        .await
        .expect("deep disk-usage scan must succeed");

    assert_eq!(response.root.logical_bytes, expected_logical);
    fn child_totals_fit(node: &fm_transport_dto::DiskUsageNodeDto) -> bool {
        node.children
            .iter()
            .map(|child| child.logical_bytes)
            .sum::<u64>()
            <= node.logical_bytes
            && node
                .children
                .iter()
                .map(|child| child.physical_bytes)
                .sum::<u64>()
                <= node.physical_bytes
            && node.children.iter().all(child_totals_fit)
    }
    assert!(child_totals_fit(&response.root));
}

#[tokio::test]
async fn disk_usage_scan_bounds_wide_directory_responses() {
    let (dir, service) = service();
    let root = dir.path().join("wide-usage");
    std::fs::create_dir(&root).expect("create fixture directory");
    for index in 0..2055 {
        std::fs::write(root.join(format!("file-{index:04}.bin")), [1_u8])
            .expect("write fixture file");
    }

    let response = service
        .scan_disk_usage(fm_transport_dto::ScanDiskUsageRequestDto {
            workspace_id: Uuid::new_v4(),
            scan_id: Uuid::new_v4(),
            location: location_dto_for(&root),
            expand_root: false,
        })
        .await
        .expect("wide disk-usage scan must succeed");

    assert_eq!(response.root.children.len(), 2048);
    assert!(
        response
            .root
            .children
            .iter()
            .any(|child| child.name == "Small files (8)")
    );
    assert_eq!(
        response
            .root
            .children
            .iter()
            .map(|child| child.logical_bytes)
            .sum::<u64>(),
        2055
    );
}

#[tokio::test]
async fn disk_usage_scan_streams_workspace_scoped_ordered_snapshots() {
    let dir = tempfile::tempdir().expect("must create a temp dir");
    let events = EventBus::default();
    let service = FileManagerService::from_config(
        ServiceConfig::new(
            RuntimeKindDto::BrowserServer,
            dir.path(),
            dir.path().join("settings"),
        )
        .events(events.clone()),
    );
    let root = dir.path().join("progressive-usage");
    std::fs::create_dir(&root).expect("create fixture directory");
    for name in ["charlie.bin", "alpha.bin", "bravo.bin"] {
        std::fs::write(root.join(name), [1_u8; 8]).expect("write fixture file");
    }
    let workspace_id = Uuid::new_v4();
    let scan_id = Uuid::new_v4();
    let mut subscription = events.subscribe(
        SessionId::new("disk-usage-test"),
        [workspace_id.into()],
        None,
    );

    let response = service
        .scan_disk_usage(fm_transport_dto::ScanDiskUsageRequestDto {
            workspace_id,
            scan_id,
            location: location_dto_for(&root),
            expand_root: false,
        })
        .await
        .expect("disk-usage scan must succeed");

    let mut snapshots = Vec::new();
    let mut saw_finalizing = false;
    let mut latest_progress_names = Vec::new();
    loop {
        let SubscriptionEvent::Event(envelope) = subscription
            .recv()
            .await
            .expect("disk-usage progress event")
        else {
            panic!("expected an event envelope");
        };
        assert_eq!(envelope.workspace_id, Some(workspace_id.into()));
        let (event_scan_id, root, is_complete) = match envelope.payload {
            BackendEventPayload::DiskUsageProgress {
                scan_id,
                tree,
                is_complete,
                ..
            } => (
                scan_id,
                crate::files::disk_usage::node_from_event_tree(tree),
                is_complete,
            ),
            BackendEventPayload::DiskUsageFinalizing {
                scan_id: finalizing_scan_id,
                scanned_entries,
            } => {
                assert_eq!(finalizing_scan_id, scan_id);
                assert_eq!(scanned_entries, 3);
                assert_eq!(
                    latest_progress_names,
                    ["alpha.bin", "bravo.bin", "charlie.bin"]
                );
                saw_finalizing = true;
                continue;
            }
            _ => continue,
        };
        assert_eq!(event_scan_id, scan_id);
        latest_progress_names = root
            .children
            .iter()
            .map(|child| child.name.clone())
            .collect();
        snapshots.push((root, is_complete));
        if is_complete {
            break;
        }
    }

    assert_eq!(snapshots[0].0.children.len(), 1);
    assert!(!snapshots[0].1);
    assert!(saw_finalizing);
    assert!(snapshots.last().expect("final snapshot").1);
    let final_names = snapshots
        .last()
        .expect("final snapshot")
        .0
        .children
        .iter()
        .map(|child| child.name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(final_names, ["alpha.bin", "bravo.bin", "charlie.bin"]);
    assert_eq!(snapshots.last().expect("final snapshot").0, response.root);
}

#[tokio::test]
async fn disk_usage_scan_collapses_heavy_directories_and_can_expand_its_root() {
    let (dir, service) = service();
    let root = dir.path().join(".git");
    let nested = root.join("node_modules");
    std::fs::create_dir_all(&nested).expect("create fixture directories");
    std::fs::write(root.join("config"), [2_u8; 7]).expect("write root fixture");
    std::fs::write(nested.join("package.bin"), [3_u8; 11]).expect("write nested fixture");

    let collapsed = service
        .scan_disk_usage(fm_transport_dto::ScanDiskUsageRequestDto {
            workspace_id: Uuid::new_v4(),
            scan_id: Uuid::new_v4(),
            location: location_dto_for(&root),
            expand_root: false,
        })
        .await
        .expect("collapsed disk-usage scan must succeed");
    assert!(collapsed.root.collapsed);
    assert!(collapsed.root.children.is_empty());
    assert!(collapsed.root.logical_bytes >= 18);

    let expanded = service
        .scan_disk_usage(fm_transport_dto::ScanDiskUsageRequestDto {
            workspace_id: Uuid::new_v4(),
            scan_id: Uuid::new_v4(),
            location: location_dto_for(&root),
            expand_root: true,
        })
        .await
        .expect("expanded disk-usage scan must succeed");
    assert!(!expanded.root.collapsed);
    let nested = expanded
        .root
        .children
        .iter()
        .find(|child| child.name == "node_modules")
        .expect("nested heavy directory");
    assert!(nested.collapsed);
    assert!(nested.children.is_empty());
    assert!(nested.logical_bytes >= 11);
    assert_eq!(expanded.root.logical_bytes, collapsed.root.logical_bytes);
    assert_eq!(expanded.root.physical_bytes, collapsed.root.physical_bytes);
}

#[tokio::test]
async fn empty_disk_usage_scan_emits_only_its_final_snapshot() {
    let dir = tempfile::tempdir().expect("must create a temp dir");
    let events = EventBus::default();
    let service = FileManagerService::from_config(
        ServiceConfig::new(
            RuntimeKindDto::BrowserServer,
            dir.path(),
            dir.path().join("settings"),
        )
        .events(events.clone()),
    );
    let root = dir.path().join("empty-usage");
    std::fs::create_dir(&root).expect("create empty fixture directory");
    let workspace_id = Uuid::new_v4();
    let scan_id = Uuid::new_v4();
    let mut subscription = events.subscribe(
        SessionId::new("empty-disk-usage-test"),
        [workspace_id.into()],
        None,
    );

    service
        .scan_disk_usage(fm_transport_dto::ScanDiskUsageRequestDto {
            workspace_id,
            scan_id,
            location: location_dto_for(&root),
            expand_root: false,
        })
        .await
        .expect("empty disk-usage scan must succeed");

    let SubscriptionEvent::Event(envelope) =
        subscription.recv().await.expect("final disk-usage event")
    else {
        panic!("expected an event envelope");
    };
    assert!(matches!(
        envelope.payload,
        BackendEventPayload::DiskUsageProgress {
            scan_id: event_scan_id,
            is_complete: true,
            ..
        } if event_scan_id == scan_id
    ));
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(25), subscription.recv())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn list_directory_attaches_volume_capacity_when_the_platform_adapter_supports_it() {
    let dir = tempfile::tempdir().expect("must create a temp dir");
    let service = FileManagerService::from_config(
        ServiceConfig::new(
            RuntimeKindDto::BrowserServer,
            dir.path(),
            dir.path().join("settings"),
        )
        .events(EventBus::default())
        .platform(Arc::new(VolumeCapacityPlatformAdapter {
            capabilities: PlatformCapabilities::VOLUME_CAPACITY,
        })),
    );
    let location = Location::from_native_path(dir.path()).expect("native path location");

    let snapshot = service
        .list_directory(list_directory_request(location))
        .await
        .expect("list directory");

    let capacity = snapshot
        .volume_capacity
        .expect("volume capacity must be attached");
    assert_eq!(capacity.total_bytes, 1_000_000_000_000);
    assert_eq!(capacity.available_bytes, 616_040_000_000);
}

#[tokio::test]
async fn list_directory_omits_volume_capacity_when_the_adapter_lacks_the_capability() {
    let dir = tempfile::tempdir().expect("must create a temp dir");
    let service = FileManagerService::from_config(
        ServiceConfig::new(
            RuntimeKindDto::BrowserServer,
            dir.path(),
            dir.path().join("settings"),
        )
        .events(EventBus::default())
        .platform(Arc::new(VolumeCapacityPlatformAdapter {
            capabilities: PlatformCapabilities::empty(),
        })),
    );
    let location = Location::from_native_path(dir.path()).expect("native path location");

    let snapshot = service
        .list_directory(list_directory_request(location))
        .await
        .expect("list directory");

    assert!(snapshot.volume_capacity.is_none());
}

#[tokio::test]
async fn list_directory_omits_volume_capacity_for_a_non_local_location() {
    let dir = tempfile::tempdir().expect("must create a temp dir");
    let service = FileManagerService::from_config(
        ServiceConfig::new(
            RuntimeKindDto::BrowserServer,
            dir.path(),
            dir.path().join("settings"),
        )
        .events(EventBus::default())
        .platform(Arc::new(VolumeCapacityPlatformAdapter {
            capabilities: PlatformCapabilities::VOLUME_CAPACITY,
        })),
    );
    // A search location has no backing native path, so capacity lookup must
    // degrade gracefully rather than erroring the whole listing.
    let location = Location::new(
        fm_domain::ProviderId::new("search"),
        "search://local/example-search",
    );

    let capacity = volume_capacity(&service.platform, &location).await;

    assert!(capacity.is_none());
}

#[tokio::test]
async fn list_directory_children_returns_only_directories() {
    let dir = tempfile::tempdir().expect("must create a temp dir");
    let content_root = dir.path().join("content");
    std::fs::create_dir(&content_root).expect("create content root");
    std::fs::create_dir(content_root.join("child")).expect("create child dir");
    std::fs::write(content_root.join("file.txt"), b"contents").expect("create file");
    let service = FileManagerService::new(
        RuntimeKindDto::BrowserServer,
        dir.path().join("workspaces"),
        dir.path().join("settings"),
    );
    let location = Location::from_native_path(&content_root).expect("native path location");

    let children = service
        .list_directory_children(fm_transport_dto::ListDirectoryChildrenRequest {
            location: location.into(),
            show_hidden: false,
        })
        .await
        .expect("list directory children");

    assert_eq!(children.len(), 1);
    assert_eq!(children[0].name, "child");
}

#[tokio::test]
async fn editable_file_load_applies_the_folders_editorconfig() {
    let (dir, service) = service();
    std::fs::write(
        dir.path().join(".editorconfig"),
        "root = true\n[*.py]\nindent_style = space\nindent_size = 2\ncharset = utf-8-bom\n",
    )
    .expect("write configuration");
    let target = dir.path().join("main.py");
    std::fs::write(&target, b"pass\n").expect("write fixture");

    let loaded = service
        .load_editable_file(LoadEditableFileRequestDto {
            location: location_dto_for(&target),
            encoding: None,
        })
        .await
        .expect("load");

    let config = loaded.editor_config.expect("configuration");
    assert_eq!(config.indent_size, Some(2));
    assert_eq!(
        config.indent_style,
        Some(fm_transport_dto::IndentStyleDto::Space)
    );
    assert!(
        loaded.byte_order_mark,
        "the declared charset is kept on save"
    );
}
