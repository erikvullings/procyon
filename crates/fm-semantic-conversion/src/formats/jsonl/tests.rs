use super::*;

use std::io::Cursor;
use std::time::Duration;

use crate::budget::{BudgetTracker, ConversionBudgets, ManualClock};
use crate::cancellation::{Cancellation, CancellationFlag};
use crate::model::{ComponentVersion, ConvertedDocument, FormatKind};

struct Outcome {
    document: ConvertedDocument,
    stats: JsonlStats,
}

fn run(
    source: &[u8],
    window_bytes: usize,
    budgets: &ConversionBudgets,
    cancellation: &Cancellation,
    clock: &ManualClock,
) -> Result<Outcome, JsonlError> {
    run_mapped(source, window_bytes, budgets, cancellation, clock, None)
}

fn run_mapped(
    source: &[u8],
    window_bytes: usize,
    budgets: &ConversionBudgets,
    cancellation: &Cancellation,
    clock: &ManualClock,
    mapping: Option<&JsonlFieldMapping>,
) -> Result<Outcome, JsonlError> {
    let mut tracker = BudgetTracker::new(budgets, cancellation, clock);
    let mut builder = DocumentBuilder::new(
        ComponentVersion::new("baseline", 1),
        FormatKind::Jsonl,
        &mut tracker,
    );
    let mut reader = Cursor::new(source.to_vec());
    let stats = convert(
        &mut builder,
        &mut reader,
        window_bytes,
        JsonlOrigin::START,
        mapping,
    )?;
    Ok(Outcome {
        document: builder.finish(),
        stats,
    })
}

fn convert_with(source: &str, window_bytes: usize) -> Outcome {
    run(
        source.as_bytes(),
        window_bytes,
        &ConversionBudgets::default(),
        &Cancellation::none(),
        &ManualClock::new(),
    )
    .expect("conversion")
}

fn convert_mapped(source: &str, mapping: &JsonlFieldMapping) -> Outcome {
    run_mapped(
        source.as_bytes(),
        WINDOW_BYTES,
        &ConversionBudgets::default(),
        &Cancellation::none(),
        &ManualClock::new(),
        Some(mapping),
    )
    .expect("conversion")
}

fn video_mapping() -> JsonlFieldMapping {
    JsonlFieldMapping {
        title: Some("title".to_owned()),
        body: vec!["text".to_owned()],
        source: Some("channel.title".to_owned()),
        reference: Some("url".to_owned()),
        date: Some("pub_date".to_owned()),
        extra: vec!["viewsCount".to_owned(), "tags".to_owned()],
        facets: Vec::new(),
        keep: Vec::new(),
    }
}

#[test]
fn a_mapping_reads_exactly_the_named_keys_including_nested_ones() {
    let outcome = convert_mapped(
        r#"{"title":"Sermon","text":"Body words.","summary":"IGNORED","channel":{"title":"Radio X"},"url":"https://y.example/1","pub_date":1700000000,"viewsCount":12,"tags":["a","b"],"other":"dropped"}"#,
        &video_mapping(),
    );
    let unit = &outcome.document.units()[0];
    assert_eq!(
        unit.section_path,
        ["Sermon", "Radio X \u{b7} 2023-11-14", "https://y.example/1"]
    );
    assert_eq!(unit.text, "Body words.\n\nviewsCount: 12\ntags: a, b");
    assert!(!unit.text.contains("IGNORED") && !unit.text.contains("dropped"));
    assert_eq!(
        unit.provenance,
        Provenance::JsonlRecord {
            line: 1,
            byte_offset: 0,
            retained: Vec::new()
        }
    );
}

#[test]
fn a_literal_dotted_key_wins_over_nesting_and_missing_keys_are_skipped() {
    let mapping = JsonlFieldMapping {
        body: vec![
            "a.b".to_owned(),
            "missing".to_owned(),
            "n.deep.text".to_owned(),
        ],
        ..JsonlFieldMapping::default()
    };
    let outcome = convert_mapped(
        r#"{"a.b":"literal","a":{"b":"nested"},"n":{"deep":{"text":"deep text"}}}"#,
        &mapping,
    );
    assert_eq!(outcome.document.units()[0].text, "literal\n\ndeep text");
}

#[test]
fn a_record_with_only_unmapped_keys_is_skipped_with_a_typed_warning() {
    let outcome = convert_mapped("{\"other\":\"x\"}\n{\"text\":\"kept\"}\n", &video_mapping());
    assert_eq!(outcome.document.units().len(), 1);
    assert_eq!(outcome.stats.skipped, 1);
}

#[test]
fn mapping_validation_demands_a_title_or_body_and_bounds_keys() {
    assert!(JsonlFieldMapping::default().validate().is_err());
    assert!(video_mapping().validate().is_ok());
    let blank = JsonlFieldMapping {
        body: vec![" ".to_owned()],
        ..JsonlFieldMapping::default()
    };
    assert!(blank.validate().is_err());
    let many = JsonlFieldMapping {
        body: vec!["x".to_owned()],
        extra: (0..JsonlFieldMapping::MAX_KEYS)
            .map(|n| format!("k{n}"))
            .collect(),
        ..JsonlFieldMapping::default()
    };
    assert!(many.validate().is_err());
}

fn lines_of(source: &[u8], window_bytes: usize) -> Vec<(u64, u64, bool, Vec<u8>)> {
    let mut reader = Cursor::new(source.to_vec());
    let mut lines = LineReader::new(&mut reader, window_bytes, 64, JsonlOrigin::START);
    let mut buffer = Vec::new();
    let mut result = Vec::new();
    while let Some(line) = lines.next_line(&mut buffer).expect("read") {
        result.push((line.number, line.offset, line.overlong, buffer.clone()));
    }
    result
}

#[test]
fn a_record_spanning_the_window_edge_is_reassembled_with_absolute_positions() {
    let source = b"alpha\nbravo-charlie\ndelta\n";
    for window in [1, 2, 3, 5, 6, 7, 64] {
        let lines = lines_of(source, window);
        assert_eq!(
            lines,
            vec![
                (1, 0, false, b"alpha".to_vec()),
                (2, 6, false, b"bravo-charlie".to_vec()),
                (3, 20, false, b"delta".to_vec()),
            ],
            "window {window}"
        );
    }
}

#[test]
fn crlf_missing_trailing_newline_and_empty_lines_keep_line_numbers_exact() {
    let source = b"one\r\n\r\ntwo\n\nthree";
    for window in [1, 4, 64] {
        let lines = lines_of(source, window);
        assert_eq!(
            lines,
            vec![
                (1, 0, false, b"one".to_vec()),
                (2, 5, false, Vec::new()),
                (3, 7, false, b"two".to_vec()),
                (4, 11, false, Vec::new()),
                (5, 12, false, b"three".to_vec()),
            ],
            "window {window}"
        );
    }
}

#[test]
fn an_empty_stream_and_a_lone_newline_are_distinguished() {
    assert!(lines_of(b"", 8).is_empty());
    assert_eq!(lines_of(b"\n", 8), vec![(1, 0, false, Vec::new())]);
}

#[test]
fn an_overlong_line_is_drained_without_losing_the_lines_after_it() {
    let mut source = vec![b'x'; 200];
    source.extend_from_slice(b"\nshort\n");
    for window in [3, 64, 1024] {
        let lines = lines_of(&source, window);
        assert_eq!(lines.len(), 2, "window {window}");
        assert_eq!((lines[0].0, lines[0].1, lines[0].2), (1, 0, true));
        assert!(lines[0].3.is_empty());
        assert_eq!(lines[1], (2, 201, false, b"short".to_vec()));
    }
}

#[test]
fn known_fields_become_a_unit_with_metadata_in_the_section_path_only() {
    let outcome = convert_with(
        concat!(
            r#"{"title":"Dam breach","text":"Water rose overnight.","summary":"Flood news","#,
            r#""published":"2025-03-01","channel":"News24"}"#,
            "\n"
        ),
        WINDOW_BYTES,
    );
    let units = outcome.document.units();
    assert_eq!(units.len(), 1);
    assert_eq!(
        units[0].section_path,
        ["Dam breach", "News24 \u{b7} 2025-03-01"]
    );
    assert_eq!(units[0].text, "Flood news\n\nWater rose overnight.");
    assert!(!units[0].text.contains("News24"));
    assert!(!units[0].text.contains("2025"));
    assert_eq!(
        units[0].provenance,
        Provenance::JsonlRecord {
            line: 1,
            byte_offset: 0,
            retained: Vec::new()
        }
    );
}

#[test]
fn only_the_title_and_body_are_embedded_while_channel_date_and_url_stay_display_metadata() {
    let outcome = convert_mapped(
        r#"{"title":"Dam breach","text":"Water rose overnight.","pub_date":1700000000,"channel":{"title":"News24"},"url":"https://example.org/v?x=1"}"#,
        &video_mapping(),
    );
    let chunks = crate::chunk::Chunker::new(crate::chunk::ChunkerOptions::default())
        .expect("default options")
        .chunk(&outcome.document);
    assert_eq!(chunks.len(), 1);
    assert_eq!(
        chunks[0].section_path,
        [
            "Dam breach",
            "News24 \u{b7} 2023-11-14",
            "https://example.org/v?x=1"
        ]
    );
    assert_eq!(
        chunks[0].embedding_input,
        "Dam breach\n\nWater rose overnight."
    );
}

#[test]
fn legacy_standard_role_overlaps_keep_searchable_body_and_extra_text() {
    let mapping = JsonlFieldMapping {
        title: Some("title".to_owned()),
        body: vec!["text".to_owned()],
        source: Some("text".to_owned()),
        reference: Some("text".to_owned()),
        date: Some("text".to_owned()),
        extra: vec!["text".to_owned()],
        ..JsonlFieldMapping::default()
    };
    let outcome = convert_mapped(r#"{"title":"Title","text":"2023-11-14"}"#, &mapping);
    let unit = &outcome.document.units()[0];
    assert_eq!(unit.text, "2023-11-14\n\ntext: 2023-11-14");
    for key in ["published_at", "source", "reference"] {
        assert!(
            unit.facets.iter().any(|(facet, _)| facet == key),
            "missing standard facet {key}"
        );
    }
}

#[test]
fn mapped_records_store_typed_facets_and_report_each_invalid_key() {
    let mut mapping = video_mapping();
    mapping.extra.clear();
    mapping.keep = vec!["viewsCount".to_owned(), "tags".to_owned()];
    mapping.facets = vec![
        ("viewsCount".to_owned(), crate::model::FacetType::Number),
        ("tags".to_owned(), crate::model::FacetType::Category),
    ];
    let source = concat!(
        r#"{"title":"First","text":"Body one.","pub_date":"Tue, 14 Nov 2023 22:13:20 +0000","channel":{"title":"  News   24 "},"url":"https://example.test/1","viewsCount":1200,"tags":" Sports   News "}"#,
        "\n",
        r#"{"title":"Second","text":"Body two.","pub_date":"not-a-date","channel":{"title":"News 24"},"url":"record-2","viewsCount":"many","tags":{"bad":true}}"#,
        "\n"
    );
    let outcome = convert_mapped(source, &mapping);
    let units = outcome.document.units();
    assert_eq!(units.len(), 2);
    assert_eq!(
        units[0].facets,
        vec![
            (
                "published_at".to_owned(),
                crate::FacetValue::Date {
                    unix_ms: 1_700_000_000_000,
                    raw: "Tue, 14 Nov 2023 22:13:20 +0000".to_owned(),
                }
            ),
            (
                "source".to_owned(),
                crate::FacetValue::Category("news 24".to_owned())
            ),
            (
                "reference".to_owned(),
                crate::FacetValue::Text("https://example.test/1".to_owned())
            ),
            ("viewsCount".to_owned(), crate::FacetValue::Number(1200.0)),
            (
                "tags".to_owned(),
                crate::FacetValue::Category("sports news".to_owned())
            ),
        ]
    );
    assert!(!units[0].text.contains("news 24"));
    assert!(!units[0].text.contains("sports news"));
    assert!(!units[0].text.contains("1200"));
    assert!(!units[0].text.contains("Sports"));
    assert!(
        outcome
            .document
            .warnings()
            .contains(&ConversionWarning::InvalidFacetValue {
                key: "published_at".to_owned(),
                count: 1,
            })
    );
    assert!(
        outcome
            .document
            .warnings()
            .contains(&ConversionWarning::InvalidFacetValue {
                key: "viewsCount".to_owned(),
                count: 1,
            })
    );
    assert!(
        outcome
            .document
            .warnings()
            .contains(&ConversionWarning::InvalidFacetValue {
                key: "tags".to_owned(),
                count: 1,
            })
    );
    let chunks = crate::chunk::Chunker::new(crate::chunk::ChunkerOptions::default())
        .expect("default options")
        .chunk(&outcome.document);
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].facets, units[0].facets);
    assert_eq!(chunks[1].facets, units[1].facets);
    assert!(!chunks[0].embedding_input.contains("news 24"));
    assert!(!chunks[0].embedding_input.contains("sports news"));
}

#[test]
fn opaque_and_oversized_facet_values_are_counted_not_stored() {
    let mut mapping = video_mapping();
    mapping.extra.clear();
    mapping.facets = vec![("viewsCount".to_owned(), crate::model::FacetType::Number)];
    let source = format!(
        "{{\"title\":\"T\",\"text\":\"Body\",\"url\":\"data:image/png;base64,AAAA\",\"viewsCount\":\"{}\"}}\n",
        "word ".repeat(200)
    );
    let outcome = convert_mapped(&source, &mapping);
    let unit = &outcome.document.units()[0];
    assert!(!unit.facets.iter().any(|(key, _)| key == "reference"));
    assert!(!unit.facets.iter().any(|(key, _)| key == "viewsCount"));
    assert!(
        outcome
            .document
            .warnings()
            .contains(&ConversionWarning::InvalidFacetValue {
                key: "reference".to_owned(),
                count: 1,
            })
    );
    assert!(
        outcome
            .document
            .warnings()
            .contains(&ConversionWarning::InvalidFacetValue {
                key: "viewsCount".to_owned(),
                count: 1,
            })
    );
}

#[test]
fn every_array_element_is_validated_before_a_facet_is_stored() {
    let blob = "QUJD".repeat(200);
    let mapping = JsonlFieldMapping {
        title: Some("title".to_owned()),
        body: vec!["text".to_owned()],
        facets: [
            ("mixed", crate::model::FacetType::Category),
            ("nested", crate::model::FacetType::Category),
            ("non_scalar", crate::model::FacetType::Category),
            ("blob", crate::model::FacetType::Category),
            ("oversized", crate::model::FacetType::Category),
        ]
        .into_iter()
        .map(|(key, kind)| (key.to_owned(), kind))
        .collect(),
        ..JsonlFieldMapping::default()
    };
    let records = [
        serde_json::json!({"title":"mixed","text":"body","mixed":["News",{"bad":true}]}),
        serde_json::json!({"title":"nested","text":"body","nested":["News",["Sports"]]}),
        serde_json::json!({"title":"null","text":"body","non_scalar":["News",null]}),
        serde_json::json!({"title":"blob","text":"body","blob":["News",format!("  {blob}  ")]}),
        serde_json::json!({"title":"large","text":"body","oversized":["News","word ".repeat(200)]}),
    ]
    .into_iter()
    .map(|record| record.to_string())
    .collect::<Vec<_>>()
    .join("\n");
    let outcome = convert_mapped(&records, &mapping);
    assert_eq!(outcome.document.units().len(), 5);
    for key in ["mixed", "nested", "non_scalar", "blob", "oversized"] {
        assert!(
            outcome
                .document
                .warnings()
                .contains(&ConversionWarning::InvalidFacetValue {
                    key: key.to_owned(),
                    count: 1,
                }),
            "missing invalid count for {key}: {:?}",
            outcome.document.warnings()
        );
        assert!(
            outcome
                .document
                .units()
                .iter()
                .all(|unit| unit.facets.iter().all(|(facet, _)| facet != key)),
            "invalid array produced a stored facet for {key}"
        );
    }
}

#[test]
fn every_invalid_array_element_contributes_to_the_facet_diagnostic() {
    let mapping = JsonlFieldMapping {
        title: Some("title".to_owned()),
        body: vec!["text".to_owned()],
        facets: vec![("tags".to_owned(), crate::model::FacetType::Category)],
        ..JsonlFieldMapping::default()
    };
    let outcome = convert_mapped(
        r#"{"title":"T","text":"Body","tags":["News",null,{"bad":true}]}"#,
        &mapping,
    );
    assert!(
        outcome
            .document
            .warnings()
            .contains(&ConversionWarning::InvalidFacetValue {
                key: "tags".to_owned(),
                count: 2,
            })
    );
    assert!(outcome.document.units()[0].facets.is_empty());
}

#[test]
fn date_and_number_arrays_report_actual_invalid_element_counts() {
    for (kind, value, expected) in [
        (
            crate::model::FacetType::Date,
            serde_json::json!(["2023-11-14", "2023-11-15"]),
            2_u64,
        ),
        (
            crate::model::FacetType::Date,
            serde_json::json!(["2023-11-14", "not-a-date"]),
            1_u64,
        ),
        (
            crate::model::FacetType::Number,
            serde_json::json!([1, 2]),
            2_u64,
        ),
        (
            crate::model::FacetType::Number,
            serde_json::json!([1, "not-a-number"]),
            1_u64,
        ),
    ] {
        let mapping = JsonlFieldMapping {
            body: vec!["text".to_owned()],
            facets: vec![("value".to_owned(), kind)],
            ..JsonlFieldMapping::default()
        };
        let source = serde_json::json!({"text":"Body","value":value}).to_string();
        let outcome = convert_mapped(&source, &mapping);
        assert!(
            outcome
                .document
                .warnings()
                .contains(&ConversionWarning::InvalidFacetValue {
                    key: "value".to_owned(),
                    count: expected,
                }),
            "wrong diagnostic for {kind:?}: {:?}",
            outcome.document.warnings()
        );
    }
}

#[test]
fn split_jsonl_chunks_inherit_facets_and_the_record_line() {
    let mut mapping = video_mapping();
    mapping.extra.clear();
    mapping.keep = vec!["viewsCount".to_owned()];
    mapping.facets = vec![("viewsCount".to_owned(), crate::model::FacetType::Number)];
    let source = format!(
        "{{\"title\":\"Long\",\"text\":\"{}\",\"pub_date\":1700000000,\"channel\":\"News\",\"url\":\"id-1\",\"viewsCount\":42}}\n",
        "word ".repeat(100)
    );
    let outcome = convert_mapped(&source, &mapping);
    let unit = &outcome.document.units()[0];
    let chunks = crate::chunk::Chunker::new(crate::chunk::ChunkerOptions {
        target_tokens: 20,
        max_tokens: 40,
        overlap_tokens: 2,
        ..crate::chunk::ChunkerOptions::default()
    })
    .expect("small chunker options")
    .chunk(&outcome.document);
    assert!(chunks.len() > 1);
    assert!(
        chunks
            .iter()
            .all(|chunk| chunk.facets == unit.facets && chunk.record_line() == Some(1))
    );
    assert!(chunks.iter().all(|chunk| {
        !chunk.embedding_input.contains("News") && !chunk.embedding_input.contains("42")
    }));
}

#[test]
fn a_record_without_a_title_embeds_only_its_body() {
    let outcome = convert_mapped(
        r#"{"text":"Just words.","channel":{"title":"News24"},"url":"https://example.org/v"}"#,
        &video_mapping(),
    );
    let chunks = crate::chunk::Chunker::new(crate::chunk::ChunkerOptions::default())
        .expect("default options")
        .chunk(&outcome.document);
    assert_eq!(chunks[0].embedding_input, "Just words.");
    assert_eq!(chunks[0].section_path, ["News24", "https://example.org/v"]);
}

#[test]
fn field_names_match_case_and_separator_insensitively_and_epochs_become_dates() {
    let outcome = convert_with(
        r#"{"Channel_Name":"Radio","Published-At":1700000000,"BODY":"hello"}"#,
        WINDOW_BYTES,
    );
    let unit = &outcome.document.units()[0];
    assert_eq!(unit.section_path, ["Radio \u{b7} 2023-11-14"]);
    assert_eq!(unit.text, "hello");
    assert_eq!(epoch_date(1_700_000_000_000), Some("2023-11-14".to_owned()));
    assert_eq!(epoch_date(0), Some("1970-01-01".to_owned()));
    assert_eq!(epoch_date(-86_400), Some("1969-12-31".to_owned()));
}

#[test]
fn epoch_threshold_is_consistent_at_exactly_one_hundred_billion() {
    assert_eq!(
        crate::facets::parse_date("100000000000"),
        Some(100_000_000_000_000)
    );
    assert_eq!(epoch_date(100_000_000_000), Some("5138-11-16".to_owned()));
    assert_eq!(
        crate::facets::parse_date("100000000001"),
        Some(100_000_000_001)
    );
    assert_eq!(epoch_date(100_000_000_001), Some("1973-03-03".to_owned()));
}

#[test]
fn a_title_only_record_stays_searchable() {
    let outcome = convert_with(r#"{"title":"Only a headline","channel":"A"}"#, WINDOW_BYTES);
    let unit = &outcome.document.units()[0];
    assert_eq!(unit.text, "Only a headline");
    assert_eq!(unit.section_path, ["A"]);
}

#[test]
fn base64_and_data_uri_values_are_omitted_and_counted() {
    let blob = "QUJD".repeat(200);
    let source = format!(
        "{{\"text\":\"caption\",\"image\":\"{blob}\",\"thumb\":\"data:image/png;base64,AAAA\"}}\n\
         {{\"text\":\"{blob}\",\"title\":\"Blob text\"}}\n\
         {{\"kind\":\"photo\",\"image\":\"{blob}\"}}\n"
    );
    let outcome = convert_with(&source, WINDOW_BYTES);
    let units = outcome.document.units();
    assert_eq!(units.len(), 3);
    assert_eq!(units[0].text, "caption");
    assert!(units.iter().all(|unit| !unit.text.contains("QUJD")));
    assert_eq!(units[1].text, "Blob text");
    assert_eq!(units[2].text, "kind: photo");
    assert!(outcome.document.warnings().iter().any(|warning| matches!(
        warning,
        ConversionWarning::UnsupportedFeature { detail } if detail.starts_with("2 opaque")
    )));
}

#[test]
fn long_prose_is_not_mistaken_for_a_blob() {
    let prose = "the quick brown fox ".repeat(40);
    assert!(!is_opaque_blob(&prose));
    assert!(is_opaque_blob(&"abcd".repeat(100)));
    assert!(!is_opaque_blob("short"));
    assert!(is_opaque_blob("data:image/png;base64,AAAA"));
}

#[test]
fn records_without_known_fields_keep_short_strings_and_drop_repeated_constants() {
    let outcome = convert_with(
        concat!(
            r#"{"kind":"event","note":"first happening","count":3}"#,
            "\n",
            r#"{"kind":"event","note":"second happening"}"#,
            "\n",
            r#"{"kind":"audit","note":"second happening"}"#,
            "\n"
        ),
        WINDOW_BYTES,
    );
    let texts = outcome
        .document
        .units()
        .iter()
        .map(|unit| unit.text.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        texts,
        [
            "kind: event\nnote: first happening",
            "note: second happening",
            "kind: audit",
        ]
    );
}

#[test]
fn long_unknown_values_are_not_indexed_as_fallback_fields() {
    let long = "word ".repeat(100);
    let source = format!("{{\"note\":\"{long}\",\"tag\":\"kept\"}}");
    let outcome = convert_with(&source, WINDOW_BYTES);
    assert_eq!(outcome.document.units()[0].text, "tag: kept");
}

#[test]
fn malformed_lines_are_skipped_with_typed_warnings_and_exact_line_numbers() {
    let mut source = Vec::new();
    source.extend_from_slice(b"{\"text\":\"first\"}\n");
    source.extend_from_slice(b"not json\n");
    source.extend_from_slice(b"[1,2]\n");
    source.extend_from_slice(b"{\"text\":\"\xff\xfe\"}\n");
    source.extend_from_slice(b"{\"nothing\":1}\n");
    source.extend_from_slice(b"\n");
    source.extend_from_slice(b"{\"text\":\"last\"}\n");
    let outcome = run(
        &source,
        5,
        &ConversionBudgets::default(),
        &Cancellation::none(),
        &ManualClock::new(),
    )
    .expect("conversion");
    let units = outcome.document.units();
    assert_eq!(units.len(), 2);
    assert_eq!(
        units[1].provenance,
        Provenance::JsonlRecord {
            line: 7,
            byte_offset: source.len() as u64 - 16,
            retained: Vec::new()
        }
    );
    let skipped = outcome
        .document
        .warnings()
        .iter()
        .filter_map(|warning| match warning {
            ConversionWarning::SkippedRecord { line, reason } => Some((*line, *reason)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        skipped,
        [
            (2, SkippedRecordReason::InvalidJson),
            (3, SkippedRecordReason::NotAnObject),
            (4, SkippedRecordReason::InvalidUtf8),
            (5, SkippedRecordReason::NoTextFields),
        ]
    );
    assert!(
        outcome
            .document
            .warnings()
            .contains(&ConversionWarning::SkippedRecords { count: 4 })
    );
    assert_eq!(outcome.stats.skipped, 4);
    assert_eq!(outcome.stats.first_skipped_line, Some(2));
    assert_eq!(outcome.stats.records, 2);
}

#[test]
fn itemized_skips_are_bounded_but_the_total_is_exact() {
    let source = "bad\n".repeat(MAX_ITEMIZED_SKIPS + 10);
    let outcome = convert_with(&source, WINDOW_BYTES);
    let itemized = outcome
        .document
        .warnings()
        .iter()
        .filter(|warning| matches!(warning, ConversionWarning::SkippedRecord { .. }))
        .count();
    assert_eq!(itemized, MAX_ITEMIZED_SKIPS);
    assert!(
        outcome
            .document
            .warnings()
            .contains(&ConversionWarning::SkippedRecords {
                count: (MAX_ITEMIZED_SKIPS + 10) as u64
            })
    );
}

#[test]
fn interleaved_unsorted_records_keep_file_order_and_independent_positions() {
    // Dates are deliberately out of order and the metadata varies by
    // record; every unit must still sit at its own line and offset.
    let records = [
        r#"{"title":"C","published":"2025-12-31","text":"c body","channel":"X"}"#,
        r#"{"text":"no metadata"}"#,
        "garbage",
        r#"{"title":"A","published":"2020-01-01","summary":"a summary","channel":"Y"}"#,
        r#"{"kind":"fallback"}"#,
        r#"{"title":"B","published":"2023-06-15","text":"b body"}"#,
    ];
    let source = records.join("\n") + "\n";
    let mut expected_offset = 0_u64;
    let mut offsets = Vec::new();
    for record in &records {
        offsets.push(expected_offset);
        expected_offset += record.len() as u64 + 1;
    }
    for window in [3, 17, WINDOW_BYTES] {
        let outcome = convert_with(&source, window);
        let found = outcome
            .document
            .units()
            .iter()
            .map(|unit| match &unit.provenance {
                Provenance::JsonlRecord {
                    line, byte_offset, ..
                } => (*line, *byte_offset),
                other => panic!("unexpected provenance {other:?}"),
            })
            .collect::<Vec<_>>();
        assert_eq!(
            found,
            [
                (1, offsets[0]),
                (2, offsets[1]),
                (4, offsets[3]),
                (5, offsets[4]),
                (6, offsets[5]),
            ],
            "window {window}"
        );
        let units = outcome.document.units();
        assert_eq!(units[0].section_path, ["C", "X \u{b7} 2025-12-31"]);
        assert_eq!(units[2].section_path, ["A", "Y \u{b7} 2020-01-01"]);
        assert_eq!(units[3].text, "kind: fallback");
        assert_eq!(units[4].section_path, ["B", "2023-06-15"]);
    }
}

#[test]
fn a_leading_byte_order_mark_is_ignored_but_counted_in_offsets() {
    let mut source = b"\xEF\xBB\xBF{\"text\":\"first\"}\n".to_vec();
    source.extend_from_slice(b"{\"text\":\"second\"}\n");
    let outcome = run(
        &source,
        WINDOW_BYTES,
        &ConversionBudgets::default(),
        &Cancellation::none(),
        &ManualClock::new(),
    )
    .expect("conversion");
    let units = outcome.document.units();
    assert_eq!(units.len(), 2);
    assert_eq!(
        units[1].provenance,
        Provenance::JsonlRecord {
            line: 2,
            byte_offset: 3 + 16 + 1,
            retained: Vec::new()
        }
    );
}

#[test]
fn binary_content_is_refused() {
    let result = run(
        b"{\"text\":\"a\0b\"}\n",
        WINDOW_BYTES,
        &ConversionBudgets::default(),
        &Cancellation::none(),
        &ManualClock::new(),
    );
    assert!(matches!(result, Err(JsonlError::Binary)));
}

#[test]
fn the_unit_budget_stops_reading_and_keeps_earlier_records() {
    let source = (1..=50)
        .map(|index| format!("{{\"text\":\"record {index}\"}}\n"))
        .collect::<String>();
    let budgets = ConversionBudgets {
        max_units: 5,
        ..ConversionBudgets::default()
    };
    let outcome = run(
        source.as_bytes(),
        WINDOW_BYTES,
        &budgets,
        &Cancellation::none(),
        &ManualClock::new(),
    )
    .expect("conversion");
    assert_eq!(outcome.document.units().len(), 5);
    assert!(outcome.document.is_partial());
    assert!(
        outcome
            .document
            .omissions()
            .contains(&Omission::UnitLimit { limit: 5 })
    );
    // Reading stopped early rather than consuming all 50 lines.
    assert!(outcome.stats.bytes_read < source.len() as u64);
}

#[test]
fn the_output_budget_truncates_with_a_typed_omission() {
    let source = (1..=20)
        .map(|index| format!("{{\"text\":\"{}\"}}\n", "x".repeat(40 + index)))
        .collect::<String>();
    let budgets = ConversionBudgets {
        max_output_chars: 120,
        ..ConversionBudgets::default()
    };
    let outcome = run(
        source.as_bytes(),
        WINDOW_BYTES,
        &budgets,
        &Cancellation::none(),
        &ManualClock::new(),
    )
    .expect("conversion");
    assert!(outcome.document.is_partial());
    assert!(
        outcome
            .document
            .omissions()
            .contains(&Omission::OutputCharLimit { limit: 120 })
    );
    assert!(!outcome.document.units().is_empty());
}

#[test]
fn a_deadline_keeps_the_records_converted_before_it() {
    let budgets = ConversionBudgets {
        timeout: Duration::from_millis(10),
        ..ConversionBudgets::default()
    };
    let clock = ManualClock::new();
    let cancellation = Cancellation::none();
    let mut tracker = BudgetTracker::new(&budgets, &cancellation, &clock);
    let mut builder = DocumentBuilder::new(
        ComponentVersion::new("baseline", 1),
        FormatKind::Jsonl,
        &mut tracker,
    );
    // A reader that advances the clock past the deadline once the first
    // window has been served.
    struct SlowReader<'c> {
        data: Cursor<Vec<u8>>,
        clock: &'c ManualClock,
    }
    impl Read for SlowReader<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let read = self.data.read(buffer)?;
            self.clock.advance(Duration::from_millis(11));
            Ok(read)
        }
    }
    let mut reader = SlowReader {
        data: Cursor::new(b"{\"text\":\"a\"}\n{\"text\":\"b\"}\n{\"text\":\"c\"}\n".to_vec()),
        clock: &clock,
    };
    convert(&mut builder, &mut reader, 13, JsonlOrigin::START, None).expect("conversion");
    let document = builder.finish();
    assert!(document.is_partial());
    assert!(document.omissions().iter().any(
        |omission| matches!(omission, Omission::UnreadablePart { detail } if detail.contains("deadline"))
    ));
    assert!(document.units().len() < 3);
}

#[test]
fn cancellation_stops_conversion() {
    let flag = CancellationFlag::new();
    flag.cancel();
    let result = run(
        b"{\"text\":\"a\"}\n",
        WINDOW_BYTES,
        &ConversionBudgets::default(),
        &flag.handle(),
        &ManualClock::new(),
    );
    assert!(matches!(result, Err(JsonlError::Stopped(Stop::Cancelled))));
}

#[test]
fn blob_detection_does_not_split_a_multibyte_character() {
    // The fifth byte of "🙏 hi" falls inside the emoji; slicing there used to panic.
    assert!(!is_opaque_blob("🙏🙏 thank you"));
    assert!(is_opaque_blob("DATA:image/png;base64,AAAA"));
}

#[test]
fn kept_keys_travel_in_the_provenance_and_never_enter_the_indexed_text() {
    let source = r#"{"title":"T","text":"Body text.","channel":{"name":"Chan"},"viewsCount":1200,"tags":["a","b"],"nested":{"x":1},"secret":"data:image/png;base64,AAAA"}
"#;
    let mut mapping = video_mapping();
    mapping.extra.clear();
    mapping.keep = [
        "channel.name",
        "viewsCount",
        "tags",
        "nested",
        "secret",
        "absent",
    ]
    .map(str::to_owned)
    .to_vec();
    let outcome = convert_mapped(source, &mapping);
    let unit = &outcome.document.units()[0];
    assert_eq!(unit.text, "Body text.");
    assert!(!unit.section_path.iter().any(|part| part.contains("1200")));
    let Provenance::JsonlRecord { retained, .. } = &unit.provenance else {
        panic!("unexpected provenance");
    };
    let pairs = retained
        .iter()
        .map(|field| (field.key.as_str(), field.value.as_str()))
        .collect::<Vec<_>>();
    // Scalars and lists of scalars are kept, in mapping order; nested objects, opaque blobs
    // and missing keys are left out.
    assert_eq!(
        pairs,
        [
            ("channel.name", "Chan"),
            ("viewsCount", "1200"),
            ("tags", "a, b")
        ]
    );
}

#[test]
fn retained_values_are_bounded_per_value_and_in_total() {
    let long = "x".repeat(5_000);
    let line = format!(
        r#"{{"title":"T","text":"Body","a":"{long}","b":"{long}","c":"{long}","d":"{long}","e":"{long}","f":"{long}","g":"{long}","h":"{long}"}}"#
    );
    let mut mapping = video_mapping();
    mapping.extra.clear();
    mapping.keep = ["a", "b", "c", "d", "e", "f", "g", "h"]
        .map(str::to_owned)
        .to_vec();
    let outcome = convert_mapped(&line, &mapping);
    let Provenance::JsonlRecord { retained, .. } = &outcome.document.units()[0].provenance else {
        panic!("unexpected provenance");
    };
    assert!(
        retained
            .iter()
            .all(|field| field.value.chars().count() <= 300)
    );
    assert!(retained.len() < 8, "the total is capped");
}
