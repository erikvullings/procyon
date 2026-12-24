use std::collections::BTreeMap;
use std::sync::Mutex;

use tempfile::tempdir;

use super::*;
use crate::embedding::VectorNormalization;
use crate::semantic_storage::{
    DistanceMetric, LibraryIndexManifest, QueryFilters, VectorIndexKind, choose_index_kind,
};
use lopdf::{Document, Object, Stream, dictionary};

struct FakeEmbedder {
    identity: EmbeddingModelIdentity,
    cpu_pdf_image_page_budget: Mutex<Option<u32>>,
    calls: Mutex<usize>,
    media_calls: Mutex<usize>,
    fail_media: AtomicBool,
    cancel_after_first_media: AtomicBool,
    remaining_before_failure: Mutex<Option<usize>>,
}

impl EmbeddingProvider for FakeEmbedder {
    fn identity(&self) -> &EmbeddingModelIdentity {
        &self.identity
    }

    fn cpu_pdf_image_page_budget(&self) -> Option<u32> {
        *self
            .cpu_pdf_image_page_budget
            .lock()
            .expect("CPU page budget")
    }

    fn embed(
        &self,
        inputs: &[String],
        cancellation: &CancellationToken,
    ) -> Result<Vec<Vec<f32>>, EmbeddingError> {
        if cancellation.is_cancelled() {
            return Err(EmbeddingError::Cancelled);
        }
        let mut remaining = self.remaining_before_failure.lock().expect("failure lock");
        if let Some(allowed) = remaining.as_mut() {
            if *allowed < inputs.len() {
                return Err(EmbeddingError::Backend("injected failure".into()));
            }
            *allowed -= inputs.len();
        }
        *self.calls.lock().expect("calls") += inputs.len();
        Ok(inputs.iter().map(|_| vec![1.0, 0.0, 0.0]).collect())
    }

    fn embed_media(
        &self,
        media_type: &str,
        _bytes: &[u8],
        cancellation: &CancellationToken,
    ) -> Result<MediaEmbedding, EmbeddingError> {
        assert!(matches!(media_type, "image/jpeg" | "image/png"));
        let mut calls = self.media_calls.lock().expect("media calls");
        *calls += 1;
        if *calls == 1 && self.cancel_after_first_media.load(Ordering::Acquire) {
            cancellation.cancel();
        }
        if self.fail_media.load(Ordering::Acquire) {
            return Err(EmbeddingError::Backend("injected image failure".into()));
        }
        Ok(MediaEmbedding {
            vector: vec![0.0, 1.0, 0.0],
            sampled_timestamps_ms: vec![],
        })
    }
}

#[derive(Default)]
struct FakeIndex {
    records: Mutex<BTreeMap<String, DerivedRecord>>,
    fail_next: AtomicBool,
}

impl DerivedIndex for FakeIndex {
    fn upsert(&self, records: &[DerivedRecord]) -> Result<(), String> {
        if self.fail_next.swap(false, Ordering::AcqRel) {
            return Err("injected index failure".into());
        }
        self.records.lock().expect("records").extend(
            records
                .iter()
                .cloned()
                .map(|record| (record.record_id.clone(), record)),
        );
        Ok(())
    }

    fn delete(&self, record_ids: &[String]) -> Result<(), String> {
        let mut records = self.records.lock().expect("records");
        for record_id in record_ids {
            records.remove(record_id);
        }
        Ok(())
    }
}

struct FixedResources(ResourceState);

impl ResourceProbe for FixedResources {
    fn state(&self) -> ResourceState {
        self.0
    }
}

#[derive(Default)]
struct Events(Mutex<Vec<IngestionProgress>>);

impl IngestionEventSink for Events {
    fn publish(&self, event: IngestionProgress) {
        self.0.lock().expect("events").push(event);
    }
}

struct Fixture {
    _directory: tempfile::TempDir,
    catalog: SemanticCatalog,
    coordinator: Arc<IngestionCoordinator>,
    embedder: Arc<FakeEmbedder>,
    index: Arc<FakeIndex>,
}

impl Fixture {
    fn new(resources: ResourceState) -> Self {
        Self::with_model(resources, "model-a")
    }

    fn with_model(resources: ResourceState, model_id: &str) -> Self {
        let directory = tempdir().expect("temp directory");
        let catalog =
            SemanticCatalog::open(directory.path().join("catalog.sqlite")).expect("catalog");
        catalog
            .register_library(
                "tenant-a",
                "library-a",
                &LibraryIndexManifest {
                    zvec_schema_version: 1,
                    dimensions: 3,
                    distance_metric: DistanceMetric::Cosine,
                    model_revision: "revision-a".into(),
                    tokenizer: "tokenizer-a".into(),
                    embedding_preprocessing: "unicode-default-case-fold/1".into(),
                    converter_version: "baseline/1".into(),
                    chunker_version: "structural/2".into(),
                    normalization: VectorNormalization::L2,
                },
            )
            .expect("library");
        let embedder = Arc::new(FakeEmbedder {
            identity: EmbeddingModelIdentity {
                model_id: model_id.into(),
                model_revision: "revision-a".into(),
                tokenizer: "tokenizer-a".into(),
                dimensions: 3,
                max_input_tokens: 512,
            },
            cpu_pdf_image_page_budget: Mutex::new(None),
            calls: Mutex::new(0),
            media_calls: Mutex::new(0),
            fail_media: AtomicBool::new(false),
            cancel_after_first_media: AtomicBool::new(false),
            remaining_before_failure: Mutex::new(None),
        });
        let index = Arc::new(FakeIndex::default());
        let coordinator = Arc::new(IngestionCoordinator::new(
            catalog.clone(),
            embedder.clone(),
            index.clone(),
            Arc::new(FixedResources(resources)),
            Arc::new(Events::default()),
            InteractivePriority::default(),
        ));
        Self {
            _directory: directory,
            catalog,
            coordinator,
            embedder,
            index,
        }
    }

    fn document(&self, body: &str) -> IngestionDocument {
        IngestionDocument {
            job_id: "job-a".into(),
            tenant_id: "tenant-a".into(),
            library_id: "library-a".into(),
            document_id: "document-a".into(),
            occurrence_id: "occurrence-a".into(),
            source_id: "source-a".into(),
            title: None,
            root_id: "root-a".into(),
            workspace_id: Some("workspace-a".into()),
            media_type: "text/plain".into(),
            pdf_images_consented: false,
            pdf_image_page_budget: None,
            modified_at_ms: 1_000,
            bytes: body.as_bytes().to_vec(),
            jsonl_window: None,
            jsonl_mapping: None,
            stat_stamp: None,
            #[cfg(feature = "experimental-large-pdf")]
            pdf_text: None,
        }
    }

    fn visible_excerpt(&self) -> String {
        let records = self.index.records.lock().expect("records");
        let candidates = records.keys().cloned().collect::<Vec<_>>();
        let evidence = self
            .catalog
            .begin_read()
            .expect("reader")
            .filter_visible_candidates(
                &candidates,
                &QueryFilters {
                    tenant_id: "tenant-a".into(),
                    ..QueryFilters::default()
                },
            )
            .expect("evidence");
        let record = records.get(&evidence[0].record_id).expect("visible record");
        record.excerpt.clone()
    }
}

fn healthy_resources() -> ResourceState {
    ResourceState {
        available_disk_bytes: u64::MAX,
        on_battery: false,
        battery_percent: None,
        thermal_pressure: false,
    }
}

#[allow(dead_code)]
struct MediaEmbedder {
    identity: EmbeddingModelIdentity,
    embed_calls: Arc<std::sync::atomic::AtomicUsize>,
    cancel_during_embed: bool,
}

impl EmbeddingProvider for MediaEmbedder {
    fn identity(&self) -> &EmbeddingModelIdentity {
        &self.identity
    }

    fn embed(
        &self,
        _inputs: &[String],
        _cancellation: &CancellationToken,
    ) -> Result<Vec<Vec<f32>>, EmbeddingError> {
        panic!("media must not be processed as text");
    }

    fn embed_media(
        &self,
        media_type: &str,
        _bytes: &[u8],
        _cancellation: &CancellationToken,
    ) -> Result<MediaEmbedding, EmbeddingError> {
        assert_eq!(media_type, "video/mp4");
        self.embed_calls
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if self.cancel_during_embed {
            return Err(EmbeddingError::Cancelled);
        }
        Ok(MediaEmbedding {
            vector: vec![0.0, 1.0, 0.0],
            sampled_timestamps_ms: vec![0, 1_000],
        })
    }

    fn media_coverage(
        &self,
        media_type: &str,
        _bytes: &[u8],
        _cancellation: &CancellationToken,
    ) -> Result<Vec<u64>, EmbeddingError> {
        assert_eq!(media_type, "video/mp4");
        Ok(vec![0, 1_000])
    }
}

fn positioned_pdf(content: &str) -> Vec<u8> {
    positioned_pdf_pages(&[content])
}

fn positioned_pdf_pages(contents: &[&str]) -> Vec<u8> {
    let mut document = Document::with_version("1.5");
    let pages_id = document.new_object_id();
    let font_id = document.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });
    let resources_id = document.add_object(dictionary! {
        "Font" => dictionary! { "F1" => font_id },
    });
    let page_ids = contents
        .iter()
        .map(|content| {
            let content_id =
                document.add_object(Stream::new(dictionary! {}, content.as_bytes().to_vec()));
            document.add_object(dictionary! {
                "Type" => "Page",
                "Parent" => pages_id,
                "Contents" => content_id,
                "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            })
        })
        .collect::<Vec<_>>();
    document.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => page_ids.into_iter().map(Object::Reference).collect::<Vec<_>>(),
            "Count" => contents.len() as i64,
            "Resources" => resources_id,
        }),
    );
    let catalog_id = document.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    document.trailer.set("Root", catalog_id);
    let mut bytes = Vec::new();
    document.save_to(&mut bytes).expect("save positioned PDF");
    bytes
}

#[allow(dead_code)]
fn pdf_with_images() -> Vec<u8> {
    // Distinct figures: identical pictures are stored once, so each page needs its own.
    pdf_with_figures(true)
}

#[allow(dead_code)]
fn pdf_with_figures(distinct: bool) -> Vec<u8> {
    let bytes = positioned_pdf_pages(&[
        "BT /F1 12 Tf 72 720 Td (First page has text and a figure.) Tj ET",
        "BT /F1 12 Tf 72 720 Td (Second page has a figure too.) Tj ET",
        "",
    ]);
    let mut pdf = Document::load_mem(&bytes).expect("fixture");
    let pages = pdf.get_pages();
    let inherited_resources = pdf
        .get_object(pages[&1])
        .expect("page")
        .as_dict()
        .expect("page dictionary")
        .get(b"Parent")
        .expect("parent")
        .as_reference()
        .expect("parent reference");
    let font = pdf
        .get_object(inherited_resources)
        .expect("pages")
        .as_dict()
        .expect("pages dictionary")
        .get(b"Resources")
        .expect("resources")
        .as_reference()
        .expect("resources reference");
    for page in pages.values() {
        let resources = pdf.get_object(font).expect("resources").clone();
        let resources_id = pdf.add_object(resources);
        pdf.get_object_mut(*page)
            .expect("page")
            .as_dict_mut()
            .expect("page dictionary")
            .set("Resources", resources_id);
    }
    let jpeg = vec![
        0xff, 0xd8, 0xff, 0xc0, 0, 17, 8, 0, 1, 0, 2, 3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0, 0xff,
        0xd9,
    ];
    for page in [1, 2] {
        let mut bytes = jpeg.clone();
        if distinct && page == 2 {
            bytes.splice(
                bytes.len() - 2..bytes.len() - 2,
                [0xff, 0xfe, 0, 4, b'A', b'B'],
            );
        }
        let image = pdf.add_object(Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Image", "Width" => 2,
                "Height" => 1, "ColorSpace" => "DeviceRGB",
                "BitsPerComponent" => 8, "Filter" => "DCTDecode",
            },
            bytes,
        ));
        pdf.add_xobject(pages[&page], b"Figure", image)
            .expect("figure");
        let content_id = pdf.get_page_contents(pages[&page])[0];
        let content = pdf
            .get_object_mut(content_id)
            .expect("page content")
            .as_stream_mut()
            .expect("content stream");
        let mut drawing = content.get_plain_content().expect("page content bytes");
        drawing.extend_from_slice(b"q /Figure Do Q\n");
        content.set_plain_content(drawing);
    }
    let unsupported = pdf.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 2,
            "Height" => 1, "ColorSpace" => "DeviceRGB",
            "BitsPerComponent" => 8, "Filter" => "FlateDecode",
        },
        vec![0; 6],
    ));
    pdf.add_xobject(pages[&3], b"Scan", unsupported)
        .expect("scan");
    let content_id = pdf.get_page_contents(pages[&3])[0];
    let content = pdf
        .get_object_mut(content_id)
        .expect("page content")
        .as_stream_mut()
        .expect("content stream");
    let mut drawing = content.get_plain_content().expect("page content bytes");
    drawing.extend_from_slice(b"q /Scan Do Q\n");
    content.set_plain_content(drawing);
    let mut result = Vec::new();
    pdf.save_to(&mut result).expect("save mixed PDF");
    result
}

#[allow(dead_code)]
fn pdf_over_former_image_cap() -> Vec<u8> {
    let pages = vec!["q /Figure Do Q\nBT /F1 12 Tf 72 720 Td (Page text) Tj ET"; 33];
    let bytes = positioned_pdf_pages(&pages);
    let mut pdf = Document::load_mem(&bytes).expect("load PDF");
    let image = pdf.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 2,
            "Height" => 1, "ColorSpace" => "DeviceRGB",
            "BitsPerComponent" => 8, "Filter" => "DCTDecode",
        },
        vec![
            0xff, 0xd8, 0xff, 0xc0, 0, 17, 8, 0, 1, 0, 2, 3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0,
            0xff, 0xd9,
        ],
    ));
    let resources_id = pdf.get_page_resources(pdf.get_pages()[&1]).unwrap().1[0];
    pdf.get_dictionary_mut(resources_id)
        .expect("inherited resources")
        .set("XObject", dictionary! { "Figure" => image });
    let mut result = Vec::new();
    pdf.save_to(&mut result).expect("save oversized image PDF");
    result
}

/// Page content whose text extracts as single-letter words, one line per
/// repetition so every line stays on the page.
fn damaged_pdf_page() -> String {
    let lines: String = (0..8)
        .map(|line| format!("(T A R G E T W e n e e d t o i n c r e a s e s {line}) Tj T*\n"))
        .collect();
    format!("BT /F1 12 Tf 72 720 Td 14 TL\n{lines}ET\n")
}

fn jsonl_feed(range: std::ops::RangeInclusive<u32>) -> String {
    range
        .map(|index| match index {
            7 => "not json at all\n".to_owned(),
            12 => "\n".to_owned(),
            _ => format!("{{\"title\":\"Story {index}\",\"text\":\"Body {index}\"}}\n"),
        })
        .collect()
}

fn ingest_jsonl_windows(
    fixture: &Fixture,
    source: &str,
    generation_tag: &str,
    max_lines: u32,
) -> u32 {
    let mut windower = fm_semantic_conversion::JsonlWindower::new(1_000_000, max_lines);
    let mut windows = windower.push(source.as_bytes());
    windows.extend(windower.finish());
    let count = u32::try_from(windows.len()).expect("window count");
    for window in windows {
        let mut document = fixture.document("");
        document.document_id = format!("document-{generation_tag}-w{}", window.index);
        document.job_id = format!("job-{generation_tag}-w{}", window.index);
        document.occurrence_id = JsonlWindowSet::occurrence_id("occurrence-a", window.index);
        document.media_type = "application/x-ndjson".into();
        document.bytes = window.bytes;
        document.jsonl_window = Some(JsonlWindowSet {
            set_id: "occurrence-a".into(),
            index: window.index,
            count,
            line: window.line,
            byte_offset: window.byte_offset,
            mapping: None,
        });
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .expect("window ingestion");
    }
    count
}

fn visible_jsonl_lines(fixture: &Fixture) -> Vec<(u64, u64)> {
    let records = fixture.index.records.lock().expect("records");
    let candidates = records.keys().cloned().collect::<Vec<_>>();
    let mut lines = fixture
        .catalog
        .begin_read()
        .expect("reader")
        .filter_visible_candidates(
            &candidates,
            &QueryFilters {
                tenant_id: "tenant-a".into(),
                ..QueryFilters::default()
            },
        )
        .expect("evidence")
        .into_iter()
        .map(|evidence| {
            let provenance: serde_json::Value =
                serde_json::from_str(&evidence.provenance).expect("provenance json");
            let record = &provenance["value"];
            assert_eq!(record["kind"], "jsonlRecord", "{provenance}");
            assert_eq!(evidence.source_id, "source-a");
            (
                record["line"].as_u64().expect("line"),
                record["byte_offset"].as_u64().expect("offset"),
            )
        })
        .collect::<Vec<_>>();
    lines.sort_unstable();
    lines
}

#[test]
fn pdf_quality_gate_rejects_character_spaced_extraction_without_hiding_ordinary_text() {
    let damaged = "T A R G E T W e n e e d t o i n c r e a s e s a l e s ".repeat(8);
    assert!(is_corrupted_pdf_text(&damaged));
    assert!(!is_corrupted_pdf_text(
        &"The target is to increase sales by designing a better product. ".repeat(20)
    ));
    assert!(!is_corrupted_pdf_text("T A R G E T is a short heading."));
    assert!(!is_corrupted_pdf_text(
        &"技術革新の原理と手法を説明します。".repeat(20)
    ));
}

#[test]
fn unreadable_pdf_does_not_publish_vectors() {
    let fixture = Fixture::new(healthy_resources());
    let mut document = fixture.document("");
    document.media_type = "application/pdf".into();
    document.bytes = positioned_pdf(
        "BT /F1 12 Tf 72 720 Td (Readable methods for inventive problem solving.) Tj ET\n",
    );
    fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("initial readable PDF");
    assert!(!fixture.index.records.lock().unwrap().is_empty());

    document.bytes = positioned_pdf(&damaged_pdf_page());

    let outcome = fixture
        .coordinator
        .ingest(&document, &CancellationToken::new());

    assert!(matches!(
        outcome,
        Err(IngestionError::PipelineFailed(ref detail)) if detail.contains("unreadable PDF")
    ));
    assert!(fixture.visible_excerpt().contains("Readable methods"));
}

#[test]
fn corrupted_pdf_page_fails_entire_generation_without_partial_publication() {
    let fixture = Fixture::new(healthy_resources());
    let mut document = fixture.document("");
    document.media_type = "application/pdf".into();
    let damaged_page = damaged_pdf_page();
    let readable_page =
        "BT /F1 12 Tf 72 720 Td (Inventive patterns solve technical contradictions.) Tj ET\n";
    document.bytes = positioned_pdf_pages(&[&damaged_page, readable_page]);

    let result = fixture
        .coordinator
        .ingest(&document, &CancellationToken::new());

    let records = fixture.index.records.lock().unwrap();
    assert!(
        matches!(result, Err(IngestionError::PipelineFailed(ref detail)) if detail.contains("unreadable PDF"))
    );
    assert!(
        records.is_empty(),
        "no subset of PDF pages may be published"
    );
    assert!(
        fixture
            .catalog
            .job(&document.job_id)
            .unwrap()
            .unwrap()
            .detail
            .unwrap()
            .contains("unreadable PDF")
    );
}

#[test]
fn ocr_required_pdf_is_skipped_with_actionable_status() {
    let fixture = Fixture::new(healthy_resources());
    let mut document = fixture.document("");
    document.media_type = "application/pdf".into();
    document.bytes = positioned_pdf("");
    fixture
        .catalog
        .register_job(
            &document.job_id,
            &document.tenant_id,
            &document.library_id,
            &document.document_id,
        )
        .expect("register job");

    let result = fixture
        .coordinator
        .ingest(&document, &CancellationToken::new());

    assert!(
        matches!(result, Err(IngestionError::Excluded(ref detail)) if detail.contains("OCRmyPDF"))
    );
    let backend = PipelineIngestionBackend::new(Arc::clone(&fixture.coordinator));
    let status = backend
        .job("tenant-a", "library-a", "job-a")
        .expect("job status")
        .expect("persisted job");
    assert_eq!(status.phase, "skipped");
    assert!(
        status
            .error
            .as_deref()
            .is_some_and(|detail| detail.contains("Homebrew") && detail.contains("WSL"))
    );
}

#[test]
fn ocr_required_update_preserves_previous_complete_generation() {
    let fixture = Fixture::new(healthy_resources());
    let document = fixture.document("previously searchable evidence");
    fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("initial ingestion");
    assert!(!fixture.index.records.lock().expect("records").is_empty());

    let mut scanned = document;
    scanned.media_type = "application/pdf".into();
    scanned.bytes = positioned_pdf("");
    assert!(matches!(
        fixture
            .coordinator
            .ingest(&scanned, &CancellationToken::new()),
        Err(IngestionError::PipelineFailed(_))
    ));

    assert_eq!(fixture.visible_excerpt(), "previously searchable evidence");
}

#[test]
fn changed_document_keeps_old_generation_visible_until_publication() {
    let fixture = Fixture::new(healthy_resources());
    fixture
        .coordinator
        .ingest(
            &fixture.document("first version"),
            &CancellationToken::new(),
        )
        .expect("initial ingestion");
    fixture.index.fail_next.store(true, Ordering::Release);

    let result = fixture.coordinator.ingest(
        &fixture.document("second version"),
        &CancellationToken::new(),
    );

    assert!(matches!(result, Err(IngestionError::PipelineFailed(_))));
    assert_eq!(fixture.visible_excerpt(), "first version");
    fixture
        .coordinator
        .ingest(
            &fixture.document("second version"),
            &CancellationToken::new(),
        )
        .expect("resume");
    assert_eq!(fixture.visible_excerpt(), "second version");
}

#[test]
fn json_lines_are_converted_without_blobs_and_a_changed_file_replaces_the_generation() {
    let fixture = Fixture::new(healthy_resources());
    let blob = "QUJD".repeat(300);
    let mut first = fixture.document(&format!(
        "{{\"title\":\"Dam breach\",\"text\":\"Water rose overnight.\",\"image\":\"{blob}\"}}\n"
    ));
    first.media_type = "application/x-ndjson".into();
    fixture
        .coordinator
        .ingest(&first, &CancellationToken::new())
        .expect("initial ingestion");
    let excerpt = fixture.visible_excerpt();
    assert!(excerpt.contains("Water rose overnight."), "{excerpt}");
    assert!(!excerpt.contains("QUJD"));

    let mut second = fixture.document("{\"text\":\"Harvest report\"}\nnot json\n");
    second.media_type = "application/x-ndjson".into();
    fixture
        .coordinator
        .ingest(&second, &CancellationToken::new())
        .expect("changed ingestion");
    assert_eq!(fixture.visible_excerpt(), "Harvest report");
}

#[test]
fn json_lines_windows_publish_absolute_line_provenance_and_prune_a_shorter_version() {
    let fixture = Fixture::new(healthy_resources());
    let source = jsonl_feed(1..=25);
    let mut offsets = std::collections::BTreeMap::new();
    let mut offset = 0_u64;
    for (index, line) in source.split_inclusive('\n').enumerate() {
        offsets.insert(index as u64 + 1, offset);
        offset += line.len() as u64;
    }

    let windows = ingest_jsonl_windows(&fixture, &source, "v1", 10);
    assert_eq!(windows, 3);
    let expected = (1..=25_u64)
        .filter(|line| *line != 7 && *line != 12)
        .map(|line| (line, offsets[&line]))
        .collect::<Vec<_>>();
    assert_eq!(visible_jsonl_lines(&fixture), expected);

    // A shorter edit: window 0 now holds 4 records; windows 1 and 2 must
    // disappear rather than keep serving records the file no longer has.
    let shorter = jsonl_feed(1..=4);
    assert_eq!(ingest_jsonl_windows(&fixture, &shorter, "v2", 10), 1);
    let after = visible_jsonl_lines(&fixture);
    assert_eq!(
        after,
        (1..=4_u64)
            .map(|line| (line, offsets[&line]))
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_json_lines_window_without_records_replaces_its_earlier_records() {
    let fixture = Fixture::new(healthy_resources());
    ingest_jsonl_windows(&fixture, &jsonl_feed(1..=3), "v1", 100);
    assert_eq!(visible_jsonl_lines(&fixture).len(), 3);
    ingest_jsonl_windows(&fixture, "garbage\n\n", "v2", 100);
    assert!(visible_jsonl_lines(&fixture).is_empty());
}

#[test]
fn invalid_jsonl_window_mappings_fail_without_replacing_prior_generation() {
    let fixture = Fixture::new(healthy_resources());
    let valid_mapping = fm_semantic_conversion::JsonlFieldMapping {
        body: vec!["text".into()],
        ..fm_semantic_conversion::JsonlFieldMapping::default()
    };
    let mut original = fixture.document("");
    original.media_type = "application/x-ndjson".into();
    original.bytes = b"{\"text\":\"prior searchable evidence\"}\n".to_vec();
    original.jsonl_window = Some(JsonlWindowSet {
        set_id: "occurrence-a".into(),
        index: 0,
        count: 1,
        line: 1,
        byte_offset: 0,
        mapping: Some(valid_mapping.clone()),
    });
    let published = fixture
        .coordinator
        .ingest(&original, &CancellationToken::new())
        .expect("initial mapped ingestion");
    assert_eq!(visible_jsonl_lines(&fixture), vec![(1, 0)]);

    let invalid_mappings = [fm_semantic_conversion::JsonlFieldMapping {
        body: vec!["text".into()],
        facets: vec![("text".into(), fm_semantic_conversion::FacetType::Text)],
        ..fm_semantic_conversion::JsonlFieldMapping::default()
    }];
    for (index, mapping) in invalid_mappings.into_iter().enumerate() {
        let mut invalid = original.clone();
        invalid.job_id = format!("job-invalid-mapping-{index}");
        invalid.bytes = b"not json\n".to_vec();
        invalid.jsonl_mapping = Some(valid_mapping.clone());
        invalid.jsonl_window.as_mut().expect("window").mapping = Some(mapping);
        let result = fixture
            .coordinator
            .ingest(&invalid, &CancellationToken::new());
        assert!(
            matches!(
                result,
                Err(IngestionError::PipelineFailed(ref detail))
                    if detail.contains("invalid JSON Lines mapping")
            ),
            "invalid mapping must fail, got {result:?}"
        );
        assert_eq!(
            visible_jsonl_lines(&fixture),
            vec![(1, 0)],
            "an invalid mapping must not publish an empty generation"
        );
        assert_eq!(
            fixture
                .catalog
                .next_generation("tenant-a", "library-a", "document-a")
                .expect("next generation"),
            published.generation + 1
        );
    }
}

#[test]
fn window_mapping_is_authoritative_for_direct_ingestion_and_signature() {
    let fixture = Fixture::new(healthy_resources());
    let window_mapping = fm_semantic_conversion::JsonlFieldMapping {
        body: vec!["windowText".into()],
        ..fm_semantic_conversion::JsonlFieldMapping::default()
    };
    let whole_mapping = fm_semantic_conversion::JsonlFieldMapping {
        body: vec!["wholeText".into()],
        ..fm_semantic_conversion::JsonlFieldMapping::default()
    };
    let mut document = fixture.document("");
    document.media_type = "application/x-ndjson".into();
    document.bytes = b"{\"windowText\":\"window body\",\"wholeText\":\"whole body\"}\n".to_vec();
    document.jsonl_window = Some(JsonlWindowSet {
        set_id: "occurrence-a".into(),
        index: 0,
        count: 1,
        line: 1,
        byte_offset: 0,
        mapping: Some(window_mapping),
    });
    document.jsonl_mapping = Some(whole_mapping);

    let receipt = fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("window mapping must win");
    assert_eq!(receipt.chunks, 1);
    let records = fixture.index.records.lock().expect("records");
    assert_eq!(records.len(), 1);
    let content = &records.values().next().expect("record").content;
    assert!(content.contains("window body"));
    assert!(!content.contains("whole body"));
    drop(records);

    let signature = fixture
        .coordinator
        .ingest_signature(&document, "content-hash");
    let mut changed_whole = document.clone();
    changed_whole.jsonl_mapping = Some(fm_semantic_conversion::JsonlFieldMapping {
        body: vec!["differentWholeText".into()],
        ..fm_semantic_conversion::JsonlFieldMapping::default()
    });
    assert_eq!(
        signature,
        fixture
            .coordinator
            .ingest_signature(&changed_whole, "content-hash")
    );
    let mut changed_window = document;
    changed_window
        .jsonl_window
        .as_mut()
        .expect("window")
        .mapping = Some(fm_semantic_conversion::JsonlFieldMapping {
        body: vec!["differentWindowText".into()],
        ..fm_semantic_conversion::JsonlFieldMapping::default()
    });
    assert_ne!(
        signature,
        fixture
            .coordinator
            .ingest_signature(&changed_window, "content-hash")
    );
}

#[test]
fn inconsistent_json_lines_window_metadata_is_rejected_at_the_queue() {
    let metadata = |pairs: &[(&str, &str)]| {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let good = metadata(&[
        ("jsonl_set", "occ"),
        ("jsonl_window", "1"),
        ("jsonl_windows", "3"),
        ("jsonl_line", "10"),
        ("jsonl_byte_offset", "99"),
    ]);
    let parsed = parse_jsonl_window(&good, "application/x-ndjson", "occ#w1")
        .expect("valid")
        .expect("window");
    assert_eq!(
        (parsed.index, parsed.count, parsed.line, parsed.byte_offset),
        (1, 3, 10, 99)
    );
    assert!(parse_jsonl_window(&good, "text/plain", "occ#w1").is_err());
    assert!(parse_jsonl_window(&good, "application/x-ndjson", "occ#w2").is_err());
    let beyond = metadata(&[
        ("jsonl_set", "occ"),
        ("jsonl_window", "3"),
        ("jsonl_windows", "3"),
        ("jsonl_line", "10"),
        ("jsonl_byte_offset", "99"),
    ]);
    assert!(parse_jsonl_window(&beyond, "application/x-ndjson", "occ#w3").is_err());
    assert_eq!(
        parse_jsonl_window(&metadata(&[]), "text/plain", "occ").expect("none"),
        None
    );
    let mut mapped = good.clone();
    mapped.insert(
        "jsonl_mapping".to_owned(),
        r#"{"title":"title","body":["text"],"keep":["viewsCount"]}"#.to_owned(),
    );
    let parsed = parse_jsonl_window(&mapped, "application/x-ndjson", "occ#w1")
        .expect("valid")
        .expect("window");
    let mapping = parsed.mapping.expect("mapping");
    assert_eq!(mapping.body, vec!["text".to_owned()]);
    assert_eq!(mapping.keep, vec!["viewsCount".to_owned()]);
    for bad in [r#"{"body":[]}"#, r#"{"nope":1}"#, "not json"] {
        mapped.insert("jsonl_mapping".to_owned(), bad.to_owned());
        assert!(
            parse_jsonl_window(&mapped, "application/x-ndjson", "occ#w1").is_err(),
            "{bad}"
        );
    }
}

#[test]
fn whole_file_jsonl_mapping_metadata_is_validated() {
    let mapping = fm_semantic_conversion::JsonlFieldMapping {
        body: vec!["text".into()],
        facets: vec![("views".into(), fm_semantic_conversion::FacetType::Number)],
        ..fm_semantic_conversion::JsonlFieldMapping::default()
    };
    let mut metadata = BTreeMap::from([(
        "jsonl_mapping".to_owned(),
        serde_json::to_string(&mapping).unwrap(),
    )]);
    assert_eq!(parse_jsonl_mapping(&metadata).unwrap(), Some(mapping));
    metadata.insert(
        "jsonl_mapping".into(),
        serde_json::to_string(&fm_semantic_conversion::JsonlFieldMapping {
            body: vec!["text".into()],
            facets: vec![("text".into(), fm_semantic_conversion::FacetType::Text)],
            ..fm_semantic_conversion::JsonlFieldMapping::default()
        })
        .unwrap(),
    );
    assert!(parse_jsonl_mapping(&metadata).is_err());
    assert!(parse_jsonl_mapping(&BTreeMap::new()).unwrap().is_none());
}

#[test]
fn unreadable_pdf_page_does_not_replace_prior_complete_generation() {
    let fixture = Fixture::new(healthy_resources());
    let original = fixture.document("prior complete evidence");
    fixture
        .coordinator
        .ingest(&original, &CancellationToken::new())
        .expect("initial ingestion");

    let mut updated = original;
    updated.media_type = "application/pdf".into();
    let bytes = positioned_pdf_pages(&[
        "BT /F1 12 Tf 72 720 Td (first page) Tj ET",
        "BT /F1 12 Tf 72 720 Td (second page) Tj ET",
    ]);
    let mut pdf = Document::load_mem(&bytes).expect("PDF fixture");
    let page_id = pdf.get_pages()[&1];
    let content_id = pdf.get_page_contents(page_id)[0];
    let stream = pdf
        .get_object_mut(content_id)
        .expect("content")
        .as_stream_mut()
        .expect("stream");
    stream.content = vec![b' '; 17 * 1024 * 1024];
    stream.compress().expect("compress oversized page");
    updated.bytes.clear();
    pdf.save_to(&mut updated.bytes).expect("save update");

    assert!(matches!(
        fixture
            .coordinator
            .ingest(&updated, &CancellationToken::new()),
        Err(IngestionError::PipelineFailed(_))
    ));
    assert_eq!(fixture.visible_excerpt(), "prior complete evidence");
    assert_eq!(
        fixture.catalog.job(&updated.job_id).unwrap().unwrap().stage,
        "failed"
    );
}

#[test]
fn text_budget_on_later_pdf_page_preserves_previous_complete_generation() {
    let mut fixture = Fixture::new(healthy_resources());
    let mut original = fixture.document("");
    original.media_type = "application/pdf".into();
    original.bytes = positioned_pdf(
        "BT /F1 12 Tf 72 720 Td (Readable methods for inventive problem solving.) Tj ET",
    );
    fixture
        .coordinator
        .ingest(&original, &CancellationToken::new())
        .expect("initial ingestion");

    let budgets = ConversionBudgets {
        max_output_chars: 32,
        ..ConversionBudgets::default()
    };
    Arc::get_mut(&mut fixture.coordinator)
        .expect("exclusive coordinator")
        .conversion_budgets = budgets;
    let mut updated = original;
    updated.media_type = "application/pdf".into();
    updated.bytes = positioned_pdf_pages(&[
        "BT /F1 12 Tf 72 720 Td (First page of updated evidence.) Tj ET",
        "BT /F1 12 Tf 72 720 Td (Second page must also be indexed.) Tj ET",
    ]);

    assert!(matches!(
        fixture
            .coordinator
            .ingest(&updated, &CancellationToken::new()),
        Err(IngestionError::PipelineFailed(ref detail))
            if detail.contains("PDF") && detail.contains("budget")
    ));
    assert!(fixture.visible_excerpt().contains("Readable methods"));
    assert_eq!(
        fixture.catalog.job(&updated.job_id).unwrap().unwrap().stage,
        "failed"
    );
}

#[test]
fn invalid_jsonl_facets_are_reported_without_blocking_unchanged_reuse() {
    let fixture = Fixture::new(healthy_resources());
    let mapping = fm_semantic_conversion::JsonlFieldMapping {
        title: Some("title".into()),
        body: vec!["text".into()],
        date: Some("published".into()),
        keep: vec!["views".into()],
        facets: vec![("views".into(), fm_semantic_conversion::FacetType::Number)],
        ..fm_semantic_conversion::JsonlFieldMapping::default()
    };
    let mut document = fixture.document("");
    document.media_type = "application/x-ndjson".into();
    document.bytes = concat!(
        "{\"title\":\"One\",\"text\":\"Body one\",\"published\":\"2023-11-14\",\"views\":12}\n",
        "{\"title\":\"Two\",\"text\":\"Body two\",\"published\":\"not-a-date\",\"views\":\"many\"}\n"
    )
    .as_bytes()
    .to_vec();
    document.jsonl_window = Some(JsonlWindowSet {
        set_id: "occurrence-a".into(),
        index: 0,
        count: 1,
        line: 1,
        byte_offset: 0,
        mapping: Some(mapping),
    });
    fixture
        .catalog
        .register_job("job-a", "tenant-a", "library-a", "document-a")
        .unwrap();
    let first = fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("first mapped ingestion");
    let detail = fixture
        .catalog
        .job(&document.job_id)
        .unwrap()
        .unwrap()
        .detail
        .unwrap();
    assert!(detail.contains("published_at"), "{detail}");
    assert!(detail.contains("views"), "{detail}");
    assert!(detail.contains('1'), "{detail}");
    let status = PipelineIngestionBackend::new(fixture.coordinator.clone())
        .job("tenant-a", "library-a", &document.job_id)
        .unwrap()
        .unwrap();
    assert_eq!(
        status.invalid_facet_counts,
        vec![("published_at".to_owned(), 1), ("views".to_owned(), 1)]
    );

    let mut again = document.clone();
    again.job_id = "job-again".into();
    fixture
        .catalog
        .register_job("job-again", "tenant-a", "library-a", "document-a")
        .unwrap();
    let repeated = fixture
        .coordinator
        .ingest(&again, &CancellationToken::new())
        .expect("unchanged mapped ingestion");
    assert_eq!(repeated.generation, first.generation);
    let repeated_status = PipelineIngestionBackend::new(fixture.coordinator.clone())
        .job("tenant-a", "library-a", "job-again")
        .unwrap()
        .unwrap();
    assert_eq!(
        repeated_status.invalid_facet_counts,
        vec![("published_at".to_owned(), 1), ("views".to_owned(), 1)]
    );

    let mut changed = again.clone();
    changed.job_id = "job-changed-facets".into();
    changed
        .jsonl_window
        .as_mut()
        .unwrap()
        .mapping
        .as_mut()
        .unwrap()
        .facets
        .push(("tags".into(), fm_semantic_conversion::FacetType::Category));
    let changed = fixture
        .coordinator
        .ingest(&changed, &CancellationToken::new())
        .expect("changed facet mapping");
    assert!(changed.generation > first.generation);
}

#[test]
fn whole_file_jsonl_mapping_is_applied_and_signed() {
    let fixture = Fixture::new(healthy_resources());
    let mapping = fm_semantic_conversion::JsonlFieldMapping {
        title: Some("title".into()),
        body: vec!["text".into()],
        date: Some("published".into()),
        keep: vec!["views".into()],
        facets: vec![("views".into(), fm_semantic_conversion::FacetType::Number)],
        ..fm_semantic_conversion::JsonlFieldMapping::default()
    };
    let mut document = fixture.document("");
    document.media_type = "application/x-ndjson".into();
    document.bytes = concat!(
        "{\"title\":\"One\",\"text\":\"Body one\",\"published\":\"bad\",\"views\":\"many\"}\n",
        "{\"title\":\"Two\",\"text\":\"Body two\",\"published\":\"2023-11-14\",\"views\":12}\n"
    )
    .as_bytes()
    .to_vec();
    document.jsonl_mapping = Some(mapping);
    document.job_id = "job-whole".into();
    fixture
        .catalog
        .register_job("job-whole", "tenant-a", "library-a", "document-a")
        .unwrap();
    let first = fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("whole-file mapped ingestion");
    let status = PipelineIngestionBackend::new(fixture.coordinator.clone())
        .job("tenant-a", "library-a", "job-whole")
        .unwrap()
        .unwrap();
    assert_eq!(
        status.invalid_facet_counts,
        vec![("published_at".to_owned(), 1), ("views".to_owned(), 1)],
        "{status:?}"
    );

    let mut changed = document;
    changed.job_id = "job-whole-changed".into();
    changed
        .jsonl_mapping
        .as_mut()
        .unwrap()
        .facets
        .push(("tags".into(), fm_semantic_conversion::FacetType::Category));
    fixture
        .catalog
        .register_job("job-whole-changed", "tenant-a", "library-a", "document-a")
        .unwrap();
    let changed = fixture
        .coordinator
        .ingest(&changed, &CancellationToken::new())
        .expect("changed whole-file mapping");
    assert!(changed.generation > first.generation);
}

#[test]
fn different_window_occurrences_do_not_copy_facet_counts() {
    let fixture = Fixture::new(healthy_resources());
    let mapping = fm_semantic_conversion::JsonlFieldMapping {
        title: Some("title".into()),
        body: vec!["text".into()],
        date: Some("published".into()),
        keep: vec!["views".into()],
        facets: vec![("views".into(), fm_semantic_conversion::FacetType::Number)],
        ..fm_semantic_conversion::JsonlFieldMapping::default()
    };
    let bytes = concat!(
        "{\"title\":\"One\",\"text\":\"Body one\",\"published\":\"bad\",\"views\":\"many\"}\n",
        "{\"title\":\"Two\",\"text\":\"Body two\",\"published\":\"2023-11-14\",\"views\":12}\n"
    )
    .as_bytes()
    .to_vec();
    let document = |job_id: &str, index: u32| {
        let mut document = fixture.document("");
        document.job_id = job_id.into();
        document.occurrence_id = JsonlWindowSet::occurrence_id("occurrence-a", index);
        document.media_type = "application/x-ndjson".into();
        document.bytes = bytes.clone();
        document.jsonl_window = Some(JsonlWindowSet {
            set_id: "occurrence-a".into(),
            index,
            count: 2,
            line: u64::from(index) + 1,
            byte_offset: 0,
            mapping: Some(mapping.clone()),
        });
        fixture
            .catalog
            .register_job(job_id, "tenant-a", "library-a", "document-a")
            .unwrap();
        document
    };

    let first_document = document("job-a", 0);
    let first = fixture
        .coordinator
        .ingest(&first_document, &CancellationToken::new())
        .expect("first window");
    assert_eq!(
        fixture.catalog.job_facet_errors("job-a").unwrap(),
        vec![("published_at".to_owned(), 1), ("views".to_owned(), 1)]
    );

    // The content and mapping are identical, but this is a different window
    // occurrence and therefore a different ingest signature/generation.
    let second_document = document("job-b", 1);
    let second = fixture
        .coordinator
        .ingest(&second_document, &CancellationToken::new())
        .expect("second window");
    assert_ne!(second.generation, first.generation);

    // Poison the other occurrence and add a same-generation row under a
    // different signature. Neither may be used by the unchanged retry.
    let connection = fixture.catalog.connection().unwrap();
    let first_generation = i64::try_from(first.generation).unwrap();
    let second_generation = i64::try_from(second.generation).unwrap();
    connection
        .execute(
            "UPDATE generation_facet_errors SET count = 99 WHERE generation = ?1",
            [first_generation],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO generation_facet_errors (
                tenant_id, library_id, document_id, generation, ingest_signature, key, count
             )
             SELECT tenant_id, library_id, document_id, generation, 'wrong-signature', key, 99
             FROM generation_facet_errors WHERE generation = ?1",
            [second_generation],
        )
        .unwrap();
    drop(connection);

    let mut retry_document = second_document;
    retry_document.job_id = "job-b-retry".into();
    fixture
        .catalog
        .register_job("job-b-retry", "tenant-a", "library-a", "document-a")
        .unwrap();
    let reused = fixture
        .coordinator
        .ingest(&retry_document, &CancellationToken::new())
        .expect("unchanged second window");
    assert_eq!(reused.generation, second.generation);
    assert_eq!(
        fixture.catalog.job_facet_errors("job-b-retry").unwrap(),
        vec![("published_at".to_owned(), 1), ("views".to_owned(), 1)],
        "diagnostics must come from the exact reused generation/signature"
    );
}

#[test]
fn unchanged_reuse_copies_diagnostics_from_the_reused_generation() {
    let fixture = Fixture::new(healthy_resources());
    let mut document = fixture.document("");
    document.media_type = "application/x-ndjson".into();
    document.bytes = b"{\"text\":\"Body\",\"views\":\"many\"}\n".to_vec();
    document.jsonl_mapping = Some(fm_semantic_conversion::JsonlFieldMapping {
        body: vec!["text".into()],
        facets: vec![("views".into(), fm_semantic_conversion::FacetType::Number)],
        ..fm_semantic_conversion::JsonlFieldMapping::default()
    });
    let first = fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("first generation");
    assert_eq!(
        fixture.catalog.job_facet_errors("job-a").unwrap(),
        vec![("views".to_owned(), 1)]
    );

    // Simulate another completed job finishing later with different diagnostics.
    // It is not the job that produced the generation being reused.
    fixture
        .catalog
        .register_job("job-unrelated", "tenant-a", "library-a", "document-a")
        .unwrap();
    fixture
        .catalog
        .upsert_job("job-unrelated", "complete", 1, None)
        .unwrap();
    fixture
        .catalog
        .replace_job_facet_errors("job-unrelated", &BTreeMap::from([("views".to_owned(), 99)]))
        .unwrap();

    let mut again = document;
    again.job_id = "job-again".into();
    fixture
        .catalog
        .register_job("job-again", "tenant-a", "library-a", "document-a")
        .unwrap();
    let reused = fixture
        .coordinator
        .ingest(&again, &CancellationToken::new())
        .expect("unchanged retry");
    assert_eq!(reused.generation, first.generation);
    assert_eq!(
        fixture.catalog.job_facet_errors("job-again").unwrap(),
        vec![("views".to_owned(), 1)],
        "diagnostics must come from the reused generation, not completion order"
    );
}

#[test]
fn content_addressed_document_edit_can_change_document_with_the_same_occurrence() {
    let fixture = Fixture::new(healthy_resources());
    fixture
        .coordinator
        .ingest(&fixture.document("before edit"), &CancellationToken::new())
        .expect("original document");

    let mut edited = fixture.document("after edit");
    edited.job_id = "job-content-edit".into();
    edited.document_id = "document-b".into();
    let receipt = fixture
        .coordinator
        .ingest(&edited, &CancellationToken::new())
        .expect("content-addressed document edit with the same occurrence");

    assert_eq!(receipt.chunks, 1);
    assert_eq!(fixture.visible_excerpt(), "after edit");
}

#[test]
fn unchanged_document_is_not_ingested_again() {
    let fixture = Fixture::new(healthy_resources());
    let first = fixture.document("stable evidence");
    let published = fixture
        .coordinator
        .ingest(&first, &CancellationToken::new())
        .expect("first");
    let tenant = &first.tenant_id;

    let mut again = fixture.document("stable evidence");
    again.job_id = "job-again".into();
    let repeated = fixture
        .coordinator
        .ingest(&again, &CancellationToken::new())
        .expect("repeat");
    assert_eq!(repeated.generation, published.generation);
    assert_eq!(repeated.embedded, 0);
    assert_eq!(repeated.chunks, published.chunks);
    assert_eq!(
        fixture
            .catalog
            .next_generation(tenant, &first.library_id, &first.document_id)
            .expect("next"),
        published.generation + 1,
        "no new generation was staged for identical input"
    );

    // A changed title, or other changed input, is ingested for real.
    let mut retitled = fixture.document("stable evidence");
    retitled.job_id = "job-retitled".into();
    retitled.title = Some("A new title".into());
    let changed = fixture
        .coordinator
        .ingest(&retitled, &CancellationToken::new())
        .expect("retitled");
    assert!(changed.generation > published.generation);
}

#[test]
fn a_matching_stamp_lets_the_host_skip_reading_an_unchanged_file() {
    let fixture = Fixture::new(healthy_resources());
    let mut first = fixture.document("stable evidence");
    first.stat_stamp = Some("15:1000".into());
    assert!(
        !fixture.coordinator.unchanged_by_stat(&first).unwrap(),
        "nothing is published yet"
    );
    fixture
        .coordinator
        .ingest(&first, &CancellationToken::new())
        .expect("first");
    assert!(fixture.coordinator.unchanged_by_stat(&first).unwrap());

    let mut resized = fixture.document("stable evidence");
    resized.stat_stamp = Some("16:1000".into());
    assert!(!fixture.coordinator.unchanged_by_stat(&resized).unwrap());
    let mut unstamped = fixture.document("stable evidence");
    unstamped.stat_stamp = None;
    assert!(!fixture.coordinator.unchanged_by_stat(&unstamped).unwrap());

    // A touched file has a new stamp but the same bytes: ingesting it recognises the content
    // and remembers the new stamp, so the next scan can skip it.
    let mut touched = fixture.document("stable evidence");
    touched.job_id = "job-touched".into();
    touched.stat_stamp = Some("15:2000".into());
    assert!(!fixture.coordinator.unchanged_by_stat(&touched).unwrap());
    let receipt = fixture
        .coordinator
        .ingest(&touched, &CancellationToken::new())
        .expect("touched");
    assert_eq!(receipt.embedded, 0);
    assert!(fixture.coordinator.unchanged_by_stat(&touched).unwrap());

    // Other changed input (a new title) is not unchanged even with the same stamp.
    let mut retitled = fixture.document("stable evidence");
    retitled.stat_stamp = Some("15:2000".into());
    retitled.title = Some("Another title".into());
    assert!(!fixture.coordinator.unchanged_by_stat(&retitled).unwrap());
}

#[test]
fn identical_chunk_reuses_cached_vector_after_a_move() {
    let fixture = Fixture::new(healthy_resources());
    let first = fixture.document("same content");
    fixture
        .coordinator
        .ingest(&first, &CancellationToken::new())
        .expect("first");
    let mut moved = fixture.document("same content");
    moved.job_id = "job-b".into();
    moved.document_id = "document-b".into();
    moved.occurrence_id = "occurrence-b".into();
    moved.source_id = "source-moved".into();
    let receipt = fixture
        .coordinator
        .ingest(&moved, &CancellationToken::new())
        .expect("moved");

    assert_eq!(receipt.embedded, 0);
    assert_eq!(receipt.reused, receipt.chunks);
    assert_eq!(*fixture.embedder.calls.lock().expect("calls"), 1);
}

#[test]
fn localized_edit_reuses_unchanged_chunk_vectors() {
    let fixture = Fixture::new(healthy_resources());
    let stable = "stable ".repeat(500);
    let changed = "before ".repeat(500);
    let first = format!("# Stable\n\n{stable}\n\n# Changed\n\n{changed}");
    let first_receipt = fixture
        .coordinator
        .ingest(&fixture.document(&first), &CancellationToken::new())
        .expect("first");
    assert!(first_receipt.chunks > 1);

    let second = format!(
        "# Stable\n\n{stable}\n\n# Changed\n\n{}",
        "after ".repeat(500)
    );
    let mut document = fixture.document(&second);
    document.job_id = "job-local-edit".into();
    let receipt = fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("localized edit");

    assert!(receipt.reused > 0);
    assert!(receipt.embedded > 0);
    assert!(receipt.embedded < receipt.chunks);
}

#[test]
fn interrupted_embedding_reuses_durable_batch_checkpoints() {
    let fixture = Fixture::new(healthy_resources());
    let document = fixture.document(&"semantic evidence ".repeat(10_000));
    *fixture
        .embedder
        .remaining_before_failure
        .lock()
        .expect("failure lock") = Some(EMBEDDING_CHECKPOINT_INPUTS);

    assert!(matches!(
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new()),
        Err(IngestionError::PipelineFailed(_))
    ));
    assert_eq!(
        *fixture.embedder.calls.lock().expect("calls"),
        EMBEDDING_CHECKPOINT_INPUTS
    );

    *fixture
        .embedder
        .remaining_before_failure
        .lock()
        .expect("failure lock") = None;
    let receipt = fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("resumed ingestion");

    assert!(receipt.chunks > EMBEDDING_CHECKPOINT_INPUTS);
    assert!(receipt.reused >= EMBEDDING_CHECKPOINT_INPUTS);
    assert_eq!(
        *fixture.embedder.calls.lock().expect("calls"),
        EMBEDDING_CHECKPOINT_INPUTS + receipt.embedded
    );
}

#[test]
fn repeated_cancellation_does_not_exhaust_a_document_retry_budget() {
    let fixture = Fixture::new(healthy_resources());
    let document = fixture.document("A complete synthetic document");
    for _ in 0..4 {
        let cancellation = CancellationToken::new();
        cancellation.cancel();
        assert!(matches!(
            fixture.coordinator.ingest(&document, &cancellation),
            Err(IngestionError::Cancelled)
        ));
        assert_eq!(
            fixture
                .catalog
                .job(&document.job_id)
                .unwrap()
                .unwrap()
                .attempts,
            0,
            "a cancelled attempt must not consume the failure budget"
        );
    }
    let receipt = fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("cancelled work remains resumable");
    assert!(receipt.chunks > 0);
    assert_eq!(
        fixture
            .catalog
            .job(&document.job_id)
            .unwrap()
            .unwrap()
            .attempts,
        1
    );
}

#[test]
fn cancelling_between_failures_does_not_reset_the_failure_limit() {
    let fixture = Fixture::new(healthy_resources());
    let document = fixture.document("Synthetic document");
    *fixture
        .embedder
        .remaining_before_failure
        .lock()
        .expect("failure lock") = Some(0);

    for failures in 1..=3 {
        assert!(matches!(
            fixture
                .coordinator
                .ingest(&document, &CancellationToken::new()),
            Err(IngestionError::PipelineFailed(_))
        ));
        assert_eq!(
            fixture
                .catalog
                .job(&document.job_id)
                .unwrap()
                .unwrap()
                .attempts,
            failures
        );
        if failures < 3 {
            let cancellation = CancellationToken::new();
            cancellation.cancel();
            assert!(matches!(
                fixture.coordinator.ingest(&document, &cancellation),
                Err(IngestionError::Cancelled)
            ));
            assert_eq!(
                fixture
                    .catalog
                    .job(&document.job_id)
                    .unwrap()
                    .unwrap()
                    .attempts,
                failures
            );
        }
    }
    assert!(matches!(
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new()),
        Err(IngestionError::RetryExhausted)
    ));
}

#[test]
fn repeated_resource_pause_keeps_a_document_resumable() {
    let fixture = Fixture::new(healthy_resources());
    let document = fixture.document("Synthetic document");
    fixture.coordinator.pause();
    for _ in 0..4 {
        assert!(matches!(
            fixture
                .coordinator
                .ingest(&document, &CancellationToken::new()),
            Err(IngestionError::Paused(_))
        ));
        assert_eq!(
            fixture
                .catalog
                .job(&document.job_id)
                .unwrap()
                .unwrap()
                .attempts,
            0
        );
    }
    fixture.coordinator.resume();
    fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("resumed work succeeds");
}

#[test]
fn low_disk_and_interactive_queries_pause_before_source_processing() {
    let low_disk = Fixture::new(ResourceState {
        available_disk_bytes: 1,
        ..healthy_resources()
    });
    assert!(matches!(
        low_disk.coordinator.ingest(
            &low_disk.document("content"),
            &CancellationToken::new()
        ),
        Err(IngestionError::Paused(reason)) if reason.contains("disk")
    ));

    let fixture = Fixture::new(healthy_resources());
    let guard = fixture.coordinator.priority.begin_query();
    assert!(matches!(
        fixture.coordinator.ingest(
            &fixture.document("content"),
            &CancellationToken::new()
        ),
        Err(IngestionError::Paused(reason)) if reason.contains("query")
    ));
    drop(guard);

    for resources in [
        ResourceState {
            on_battery: true,
            battery_percent: Some(10),
            ..healthy_resources()
        },
        ResourceState {
            thermal_pressure: true,
            ..healthy_resources()
        },
    ] {
        let constrained = Fixture::new(resources);
        assert!(matches!(
            constrained
                .coordinator
                .ingest(&constrained.document("content"), &CancellationToken::new()),
            Err(IngestionError::Paused(_))
        ));
    }
}

#[test]
fn cancelled_job_is_durable_and_emits_no_content() {
    let fixture = Fixture::new(healthy_resources());
    let cancellation = CancellationToken::new();
    cancellation.cancel();
    assert!(matches!(
        fixture
            .coordinator
            .ingest(&fixture.document("secret content"), &cancellation),
        Err(IngestionError::Cancelled)
    ));
    assert_eq!(
        fixture
            .catalog
            .job("job-a")
            .expect("job")
            .expect("persisted")
            .stage,
        "cancelled"
    );
}

#[test]
fn index_selection_remains_measurement_driven() {
    assert_eq!(choose_index_kind(100, 100), VectorIndexKind::Flat);
    assert_eq!(choose_index_kind(101, 100), VectorIndexKind::Hnsw);
}

#[test]
fn failed_jobs_have_bounded_retries_and_explicit_skip() {
    let fixture = Fixture::new(healthy_resources());
    let document = fixture.document("content");
    fixture.index.fail_next.store(true, Ordering::Release);
    assert!(matches!(
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new()),
        Err(IngestionError::PipelineFailed(_))
    ));
    fixture.index.fail_next.store(true, Ordering::Release);
    assert!(matches!(
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new()),
        Err(IngestionError::PipelineFailed(_))
    ));
    fixture.index.fail_next.store(true, Ordering::Release);
    assert!(matches!(
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new()),
        Err(IngestionError::PipelineFailed(_))
    ));
    assert!(matches!(
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new()),
        Err(IngestionError::RetryExhausted)
    ));

    fixture.coordinator.skip("job-a").expect("skip failed job");
    let job = fixture
        .catalog
        .job("job-a")
        .expect("job read")
        .expect("persisted job");
    assert_eq!(job.stage, "skipped");
    assert_eq!(job.attempts, 3);
    assert!(matches!(
        fixture.coordinator.skip("job-a"),
        Err(IngestionError::JobNotSkippable { .. })
    ));
}

#[test]
fn deleting_an_occurrence_removes_authoritative_and_derived_records() {
    let fixture = Fixture::new(healthy_resources());
    fixture
        .coordinator
        .ingest(
            &fixture.document("deleted content"),
            &CancellationToken::new(),
        )
        .expect("ingestion");

    fixture
        .coordinator
        .delete_occurrence("delete-job", "occurrence-a")
        .expect("deletion");

    assert!(fixture.index.records.lock().expect("records").is_empty());
    assert_eq!(
        fixture
            .catalog
            .job("delete-job")
            .expect("job")
            .expect("persisted")
            .stage,
        "complete"
    );
}

#[test]
fn protocol_backend_queues_durable_scoped_jobs() {
    let fixture = Fixture::new(healthy_resources());
    let backend = PipelineIngestionBackend::new(Arc::clone(&fixture.coordinator));
    let job_id = backend
        .enqueue(
            WorkerIngestionInput {
                job_id: "protocol-job".into(),
                tenant_id: "tenant-a".into(),
                library_id: "library-a".into(),
                document_id: "protocol-document".into(),
                media_type: "text/plain".into(),
                pdf_images_consented: false,
                metadata: [
                    ("occurrence_id".into(), "protocol-occurrence".into()),
                    ("source_id".into(), "opaque-source".into()),
                    ("root_id".into(), "root-a".into()),
                ]
                .into_iter()
                .collect(),
                content: b"protocol content".to_vec(),
                #[cfg(feature = "experimental-large-pdf")]
                pdf_text: None,
            },
            CancellationToken::new(),
        )
        .expect("queue");
    assert_eq!(job_id, "protocol-job");

    let mut completed = None;
    for _ in 0..1_000 {
        let job = backend
            .job("tenant-a", "library-a", &job_id)
            .expect("job read")
            .expect("scoped job");
        if job.state == IngestionState::Completed {
            completed = Some(job);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(completed.expect("job completion").phase, "complete");
    assert!(
        backend
            .job("tenant-b", "library-a", &job_id)
            .expect("cross-tenant read")
            .is_none()
    );
}

#[test]
fn every_interrupted_stage_replays_to_one_complete_generation() {
    for stage in [
        IngestionStage::Discovered,
        IngestionStage::Hashing,
        IngestionStage::Converting,
        IngestionStage::Chunking,
        IngestionStage::Embedding,
        IngestionStage::Staging,
        IngestionStage::Publishing,
        IngestionStage::Deleting,
        IngestionStage::Paused,
        IngestionStage::Cancelled,
        IngestionStage::Failed,
    ] {
        let fixture = Fixture::new(healthy_resources());
        fixture
            .catalog
            .upsert_job("job-a", stage.as_str(), 0, Some("interrupted"))
            .expect("interrupted stage");

        let receipt = fixture
            .coordinator
            .ingest(&fixture.document("replayed"), &CancellationToken::new())
            .expect("replay");

        assert_eq!(receipt.generation, 1, "stage {}", stage.as_str());
        assert_eq!(
            fixture
                .catalog
                .job("job-a")
                .expect("job")
                .expect("persisted")
                .stage,
            "complete"
        );
    }
}
