use std::collections::BTreeMap;
use std::sync::Mutex;

use tempfile::tempdir;

use super::*;
use crate::embedding::VectorNormalization;
use crate::semantic_storage::{DistanceMetric, LibraryIndexManifest, QueryFilters};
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

fn pdf_with_images() -> Vec<u8> {
    // Distinct figures: identical pictures are stored once, so each page needs its own.
    pdf_with_figures(true)
}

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
#[allow(dead_code)]
fn damaged_pdf_page() -> String {
    let lines: String = (0..8)
        .map(|line| format!("(T A R G E T W e n e e d t o i n c r e a s e s {line}) Tj T*\n"))
        .collect();
    format!("BT /F1 12 Tf 72 720 Td 14 TL\n{lines}ET\n")
}

#[allow(dead_code)]
fn jsonl_feed(range: std::ops::RangeInclusive<u32>) -> String {
    range
        .map(|index| match index {
            7 => "not json at all\n".to_owned(),
            12 => "\n".to_owned(),
            _ => format!("{{\"title\":\"Story {index}\",\"text\":\"Body {index}\"}}\n"),
        })
        .collect()
}

#[allow(dead_code)]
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

#[allow(dead_code)]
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
fn media_ingestion_publishes_a_vector_with_honest_sampled_video_evidence() {
    let mut fixture = Fixture::new(healthy_resources());
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    fixture.coordinator = Arc::new(IngestionCoordinator::new(
        fixture.catalog.clone(),
        Arc::new(MediaEmbedder {
            identity: fixture.embedder.identity.clone(),
            embed_calls: Arc::clone(&calls),
            cancel_during_embed: false,
        }),
        fixture.index.clone(),
        Arc::new(FixedResources(healthy_resources())),
        Arc::new(Events::default()),
        InteractivePriority::default(),
    ));
    let mut document = fixture.document("video bytes");
    document.media_type = "video/mp4".to_owned();
    document.title = Some("Vacation clip".to_owned());
    let receipt = fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .unwrap();

    assert_eq!(receipt.chunks, 1);
    assert_eq!(receipt.embedded, 1);
    let records = fixture.index.records.lock().unwrap();
    let record = records.values().next().unwrap();
    assert_eq!(record.embedding, vec![0.0, 1.0, 0.0]);
    let evidence = fixture
        .catalog
        .begin_read()
        .unwrap()
        .filter_visible_candidates(
            std::slice::from_ref(&record.record_id),
            &QueryFilters {
                tenant_id: "tenant-a".into(),
                ..QueryFilters::default()
            },
        )
        .unwrap();
    assert!(evidence[0].provenance.contains("sampledTimestampsMs"));
    assert!(evidence[0].provenance.contains("1000"));
    drop(records);

    document.job_id = "job-b".to_owned();
    let repeated = fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .unwrap();
    assert_eq!(repeated.reused, 1);
    assert_eq!(
        repeated.generation, receipt.generation,
        "an unchanged photo or clip is not published again"
    );
    assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 1);
}

#[test]
fn media_inference_cancellation_persists_cancelled_job() {
    let mut fixture = Fixture::new(healthy_resources());
    fixture.coordinator = Arc::new(IngestionCoordinator::new(
        fixture.catalog.clone(),
        Arc::new(MediaEmbedder {
            identity: fixture.embedder.identity.clone(),
            embed_calls: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            cancel_during_embed: true,
        }),
        fixture.index.clone(),
        Arc::new(FixedResources(healthy_resources())),
        Arc::new(Events::default()),
        InteractivePriority::default(),
    ));
    let mut document = fixture.document("video bytes");
    document.media_type = "video/mp4".into();

    assert!(matches!(
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new()),
        Err(IngestionError::Cancelled)
    ));
    assert_eq!(
        fixture.catalog.job("job-a").unwrap().unwrap().stage,
        "cancelled"
    );
    assert!(fixture.index.records.lock().unwrap().is_empty());
}

#[test]
fn preferred_pdf_converter_respects_explicit_partial_page_windows() {
    let fixture = Fixture::new(healthy_resources());
    let bytes = positioned_pdf_pages(&[
        "BT /F1 12 Tf 72 720 Td (First page source.) Tj ET",
        "BT /F1 12 Tf 72 720 Td (Second page source.) Tj ET",
    ]);
    let context = ConversionContext::new()
        .with_pdf_page_window(fm_semantic_conversion::PdfPageWindow::new(2, 2).unwrap());
    let outcome = fixture
        .coordinator
        .converter
        .convert(
            SourceContent::Bytes(&bytes),
            &DocumentMetadata::unknown().with_media_type("application/pdf"),
            &context,
        )
        .expect("convert window");
    let converted = outcome.document().expect("partial PDF");
    assert!(converted.is_partial(), "a page window cannot be published");
    assert!(converted.units().iter().all(|unit| matches!(
        unit.provenance,
        fm_semantic_conversion::Provenance::PdfBlock { page_number: 2, .. }
    )));
    assert!(!converted.units().is_empty());
}

#[test]
fn consented_gemma_pdf_images_publish_with_text_and_disclose_unsupported_pages() {
    let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
    let mut document = fixture.document("");
    document.media_type = "application/pdf".into();
    document.bytes = pdf_with_images();
    fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("text only");
    assert_eq!(*fixture.embedder.media_calls.lock().unwrap(), 0);
    document.job_id = "job-images".into();
    document.pdf_images_consented = true;
    fixture
        .catalog
        .register_job(
            &document.job_id,
            &document.tenant_id,
            &document.library_id,
            &document.document_id,
        )
        .expect("register scoped job");
    let receipt = fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("images");
    assert_eq!(receipt.chunks, 4, "text and PDF image records");
    assert_eq!(
        *fixture.embedder.media_calls.lock().unwrap(),
        2,
        "each distinct image is embedded once"
    );
    let records = fixture.index.records.lock().unwrap();
    let evidence = fixture
        .catalog
        .begin_read()
        .unwrap()
        .filter_visible_candidates(
            &records.keys().cloned().collect::<Vec<_>>(),
            &QueryFilters {
                tenant_id: "tenant-a".into(),
                ..QueryFilters::default()
            },
        )
        .unwrap();
    let images = evidence
        .iter()
        .filter(|entry| entry.record_kind == "pdf_image")
        .collect::<Vec<_>>();
    assert_eq!(images.len(), 2);
    assert!(
        images
            .iter()
            .any(|entry| entry.provenance.contains("\"page_number\":1")
                && entry.provenance.contains("\"image_index\":1"))
    );
    assert!(
        images
            .iter()
            .any(|entry| entry.provenance.contains("\"page_number\":2")
                && entry.provenance.contains("\"image_index\":1"))
    );
    assert!(
        images
            .iter()
            .all(|entry| entry.provenance.contains("pdfImage"))
    );
    let detail = fixture
        .catalog
        .job("job-images")
        .unwrap()
        .unwrap()
        .detail
        .unwrap();
    assert!(detail.contains("1 page with missing visual evidence"));
    assert!(detail.contains("1 image/XObject omission"));
    assert!(detail.contains("page 3"));
    let status = PipelineIngestionBackend::new(fixture.coordinator.clone())
        .job("tenant-a", "library-a", "job-images")
        .unwrap()
        .unwrap();
    assert_eq!(status.state, IngestionState::Completed);
    assert_eq!(status.coverage_detail.as_deref(), Some(detail.as_str()));
    assert!(status.error.is_none());
}

#[test]
fn failed_pdf_image_embedding_preserves_the_previous_complete_generation() {
    let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
    let mut document = fixture.document("");
    document.media_type = "application/pdf".into();
    document.bytes = pdf_with_images();
    fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("baseline");
    document.job_id = "job-images".into();
    document.pdf_images_consented = true;
    fixture.embedder.fail_media.store(true, Ordering::Release);
    assert!(matches!(
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new()),
        Err(IngestionError::PipelineFailed(_))
    ));
    assert!(fixture.visible_excerpt().contains("First page"));
    assert!(fixture.catalog.job("job-images").unwrap().unwrap().stage == "failed");
}

#[test]
fn interrupted_pdf_image_embedding_reuses_first_page_without_partial_publication() {
    let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
    let mut document = fixture.document("");
    document.media_type = "application/pdf".into();
    document.bytes = pdf_with_figures(true);
    let baseline = fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("initial image-off PDF");
    document.pdf_images_consented = true;
    document.job_id = "job-page-retry".into();
    fixture
        .embedder
        .cancel_after_first_media
        .store(true, Ordering::Release);
    assert!(matches!(
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new()),
        Err(IngestionError::Cancelled)
    ));
    assert!(fixture.visible_excerpt().contains("First page"));
    assert_eq!(
        fixture
            .catalog
            .job(&document.job_id)
            .unwrap()
            .unwrap()
            .attempts,
        0
    );
    let interrupted = fixture.catalog.job(&document.job_id).unwrap().unwrap();
    assert_eq!(
        interrupted.completed,
        baseline.chunks as u64 + 1,
        "first image checkpointed"
    );
    assert_eq!(interrupted.total, 0, "visual total remains unknown");
    fixture
        .embedder
        .cancel_after_first_media
        .store(false, Ordering::Release);
    fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("resume two-page PDF");
    assert_eq!(*fixture.embedder.media_calls.lock().unwrap(), 2);
    let candidates = fixture
        .index
        .records
        .lock()
        .unwrap()
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    let evidence = fixture
        .catalog
        .begin_read()
        .unwrap()
        .filter_visible_candidates(
            &candidates,
            &QueryFilters {
                tenant_id: "tenant-a".into(),
                ..QueryFilters::default()
            },
        )
        .unwrap();
    assert_eq!(
        evidence
            .iter()
            .filter(|record| record.record_kind == "pdf_image")
            .count(),
        2
    );
    assert!(evidence.iter().all(|record| record.generation == 2));
}

#[test]
fn queued_job_reports_persisted_image_progress_to_its_scope() {
    let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
    fixture
        .catalog
        .register_job("job-image-progress", "tenant-a", "library-a", "document-a")
        .unwrap();
    fixture
        .catalog
        .upsert_job_progress("job-image-progress", "embedding", 1, None, 2, 0)
        .unwrap();
    let backend = PipelineIngestionBackend::new(fixture.coordinator.clone());
    let job = backend
        .job("tenant-a", "library-a", "job-image-progress")
        .unwrap()
        .unwrap();
    assert_eq!(job.state, IngestionState::Running);
    assert_eq!((job.completed, job.total), (2, 0));
    assert!(
        backend
            .job("tenant-b", "library-a", "job-image-progress")
            .unwrap()
            .is_none()
    );
}

#[test]
fn failed_mixed_pdf_publication_keeps_old_generation_until_retry() {
    let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
    let mut document = fixture.document("");
    document.media_type = "application/pdf".into();
    document.bytes = pdf_with_images();
    fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("previous text generation");
    document.pdf_images_consented = true;
    document.job_id = "job-vision".into();
    fixture.index.fail_next.store(true, Ordering::Release);
    assert!(matches!(
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new()),
        Err(IngestionError::PipelineFailed(_))
    ));
    let candidates = fixture
        .index
        .records
        .lock()
        .unwrap()
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    let evidence = fixture
        .catalog
        .begin_read()
        .unwrap()
        .filter_visible_candidates(
            &candidates,
            &QueryFilters {
                tenant_id: "tenant-a".into(),
                ..QueryFilters::default()
            },
        )
        .unwrap();
    assert!(
        evidence
            .iter()
            .all(|record| record.generation == 1 && record.record_kind == "chunk")
    );
    fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("retry");
    let candidates = fixture
        .index
        .records
        .lock()
        .unwrap()
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    let evidence = fixture
        .catalog
        .begin_read()
        .unwrap()
        .filter_visible_candidates(
            &candidates,
            &QueryFilters {
                tenant_id: "tenant-a".into(),
                ..QueryFilters::default()
            },
        )
        .unwrap();
    assert_eq!(
        evidence
            .iter()
            .filter(|record| record.record_kind == "pdf_image")
            .count(),
        2
    );
    assert!(evidence.iter().all(|record| record.generation == 2));
}

#[test]
fn image_only_pdf_is_indexed_only_for_consented_gemma_and_unsupported_page_is_explicit() {
    let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
    let mut document = fixture.document("");
    document.media_type = "application/pdf".into();
    let mut pdf = Document::load_mem(&pdf_with_images()).unwrap();
    for page in [1, 2] {
        let page_id = pdf.get_pages()[&page];
        let drawing_id = pdf.add_object(Stream::new(dictionary! {}, b"q /Figure Do Q\n".to_vec()));
        pdf.get_object_mut(page_id)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .set("Contents", drawing_id);
    }

    pdf.get_object_mut(pdf.get_page_contents(pdf.get_pages()[&3])[0])
        .unwrap()
        .as_stream_mut()
        .unwrap()
        .content
        .clear();
    let mut bytes = vec![];
    pdf.save_to(&mut bytes).unwrap();
    document.bytes = bytes;
    assert!(matches!(
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new()),
        Err(IngestionError::Excluded(_))
    ));
    document.job_id = "job-vision".into();
    document.pdf_images_consented = true;
    let receipt = fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("JPEG-only evidence");
    assert_eq!(receipt.chunks, 2);
    let detail = fixture
        .catalog
        .job("job-vision")
        .unwrap()
        .unwrap()
        .detail
        .unwrap();
    assert!(
        detail.contains("page 3") && detail.contains("rendering is unsupported"),
        "{detail}"
    );
}

#[test]
fn consented_flate_pdf_scan_is_indexed_with_page_provenance() {
    let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
    let mut document = fixture.document("");
    document.media_type = "application/pdf".into();
    document.pdf_images_consented = true;
    let mut pdf = Document::load_mem(&pdf_with_images()).expect("load PDF");
    let page_id = pdf.get_pages()[&3];
    let image_id = {
        let (direct, inherited) = pdf.get_page_resources(page_id).expect("page resources");
        let resources = if let Some(direct) = direct {
            direct
        } else {
            pdf.get_dictionary(*inherited.first().expect("inherited resources"))
                .expect("resource dictionary")
        };
        pdf.get_dict_in_dict(resources, b"XObject")
            .expect("XObjects")
            .get(b"Scan")
            .expect("scan")
            .as_reference()
            .expect("image reference")
    };
    let image = pdf
        .get_object_mut(image_id)
        .expect("scan")
        .as_stream_mut()
        .expect("image stream");
    image.dict.remove(b"Filter");
    image.dict.set("Height", 1_000);
    image.set_plain_content([255, 0, 0, 0, 255, 0].repeat(1_000));
    image.compress().expect("compress scan");
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes).expect("save PDF");
    document.bytes = bytes;

    let receipt = fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("consented scan");
    assert_eq!(receipt.chunks, 5);
    let record_ids = fixture
        .index
        .records
        .lock()
        .expect("index")
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    let evidence = fixture
        .catalog
        .begin_read()
        .expect("read catalog")
        .filter_visible_candidates(
            &record_ids,
            &QueryFilters {
                tenant_id: "tenant-a".into(),
                ..QueryFilters::default()
            },
        )
        .expect("visible evidence");
    assert!(evidence.iter().any(|record| {
        record.record_kind == "pdf_image"
            && record.media_type == "application/pdf"
            && record.provenance.contains("\"page_number\":3")
            && record.provenance.contains("\"image_index\":1")
    }));
    assert!(
        fixture
            .catalog
            .job(&document.job_id)
            .unwrap()
            .unwrap()
            .detail
            .is_none()
    );

    let e5 = Fixture::new(healthy_resources());
    let mut text_only = e5.document("");
    text_only.media_type = "application/pdf".into();
    text_only.bytes = document.bytes;
    e5.coordinator
        .ingest(&text_only, &CancellationToken::new())
        .expect("default E5 PDF text");
    assert!(
        e5.index
            .records
            .lock()
            .expect("E5 index")
            .values()
            .all(|record| record.excerpt != "PDF page 3, image 1")
    );
}

#[test]
fn e5_cannot_index_consented_pdf_images() {
    let fixture = Fixture::new(healthy_resources());
    let mut document = fixture.document("");
    document.media_type = "application/pdf".into();
    document.pdf_images_consented = true;
    document.bytes = pdf_with_images();
    assert!(matches!(
        fixture.coordinator.ingest(&document, &CancellationToken::new()),
        Err(IngestionError::PipelineFailed(detail)) if detail.contains("Gemma")
    ));
    assert!(fixture.index.records.lock().unwrap().is_empty());
}

#[test]
fn pdf_with_more_images_than_the_former_cap_publishes_text_and_images() {
    let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
    let mut document = fixture.document("");
    document.media_type = "application/pdf".into();
    document.pdf_images_consented = true;
    document.bytes = positioned_pdf_pages(&[
        "BT /F1 12 Tf 72 720 Td (Readable original methods for inventive problem solving.) Tj ET",
    ]);
    fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("original complete PDF");

    document.job_id = "job-former-image-cap".into();
    document.bytes = pdf_over_former_image_cap();
    fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("a PDF with more images than the former cap publishes its text and images");
    let retained_ids = fixture
        .index
        .records
        .lock()
        .expect("index")
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    assert!(!retained_ids.is_empty());
}

#[cfg(feature = "experimental-large-pdf")]
#[test]
fn isolated_pdf_text_publishes_atomically_and_rejects_partial_replacement() {
    let fixture = Fixture::new(healthy_resources());
    let mut document = fixture.document("");
    document.media_type = "application/pdf".into();
    let bytes = positioned_pdf_pages(&[
        "BT /F1 12 Tf 72 720 Td (Synthetic complete page for isolated conversion.) Tj ET",
    ]);
    let outcome = fm_semantic_conversion::BaselineConverter::new()
        .convert(
            SourceContent::Bytes(&bytes),
            &DocumentMetadata::unknown().with_media_type("application/pdf"),
            &ConversionContext::new(),
        )
        .expect("convert small synthetic PDF");
    let converted = outcome.document().expect("complete PDF").clone();
    document.pdf_text = Some(PdfTextSource {
        content_hash: sha256_hex(&bytes),
        converted: converted.clone(),
        visual_stage: None,
    });
    fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("index isolated PDF text");
    let original_ids = fixture
        .index
        .records
        .lock()
        .expect("index")
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    assert!(!original_ids.is_empty());

    document.job_id = "job-partial-isolated-pdf".into();
    document.pdf_text.as_mut().unwrap().converted = fm_semantic_conversion::ConvertedDocument::new(
        converted.converter(),
        FormatKind::Pdf,
        converted.units().to_vec(),
        converted.warnings().to_vec(),
        vec![fm_semantic_conversion::Omission::ItemsDropped {
            item: "page",
            converted: 1,
            total: 2,
        }],
    );
    assert!(matches!(
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new()),
        Err(IngestionError::PipelineFailed(_))
    ));
    assert_eq!(
        fixture
            .index
            .records
            .lock()
            .expect("index")
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
        original_ids
    );
}

#[cfg(feature = "experimental-large-pdf")]
#[test]
fn isolated_pdf_images_publish_distinct_page_images_without_partial_replacement() {
    let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
    let mut document = fixture.document("");
    document.media_type = "application/pdf".into();
    document.pdf_images_consented = true;
    let hash = sha256_hex(b"synthetic staged source");
    let data = vec![0xff, 0xd8, 0xff, 0xd9];
    let image = fm_semantic_conversion::VisualAttachment {
        id: blake3::hash(&data).to_hex().to_string(),
        media_type: fm_semantic_conversion::MediaType::parse("image/jpeg"),
        data,
        width: 2,
        height: 1,
        provenance: fm_semantic_conversion::VisualProvenance::PdfImage {
            page_number: 1,
            image_index: 0,
        },
        caption: None,
    };
    let second_data = vec![0xff, 0xd8, 0xff, 0xe0, 0xff, 0xd9];
    let second_image = fm_semantic_conversion::VisualAttachment {
        id: blake3::hash(&second_data).to_hex().to_string(),
        media_type: fm_semantic_conversion::MediaType::parse("image/jpeg"),
        data: second_data,
        width: 2,
        height: 1,
        provenance: fm_semantic_conversion::VisualProvenance::PdfImage {
            page_number: 1,
            image_index: 1,
        },
        caption: None,
    };
    let stage = crate::pdf_text_child::staged_visual_fixture(&hash, &[vec![image, second_image]])
        .expect("validated anonymous stage");
    document.pdf_text = Some(PdfTextSource {
        content_hash: hash,
        converted: fm_semantic_conversion::ConvertedDocument::new(
            fm_semantic_conversion::BASELINE_CONVERTER_VERSION,
            FormatKind::Pdf,
            Vec::new(),
            Vec::new(),
            Vec::new(),
        ),
        visual_stage: Some(Arc::new(Mutex::new(stage))),
    });
    fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("publish both scanned PDF images");
    let original = fixture
        .index
        .records
        .lock()
        .expect("index")
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(original.len(), 2);
    let evidence = fixture
        .catalog
        .begin_read()
        .expect("catalog")
        .filter_visible_candidates(
            &original,
            &QueryFilters {
                tenant_id: "tenant-a".into(),
                ..QueryFilters::default()
            },
        )
        .expect("visible evidence");
    assert!(
        evidence
            .iter()
            .all(|record| record.record_kind == "pdf_image")
    );
    assert!(
        evidence
            .iter()
            .any(|record| record.provenance.contains("\"image_index\":1"))
    );
    assert!(
        evidence
            .iter()
            .any(|record| record.provenance.contains("\"image_index\":2"))
    );
    assert!(
        evidence
            .iter()
            .all(|record| record.provenance.contains("\"page_number\":1"))
    );

    document.job_id = "failed-scanned-replacement".into();
    fixture.index.fail_next.store(true, Ordering::Release);
    assert!(
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .is_err()
    );
    document.job_id = "missing-stage-replacement".into();
    document.pdf_text.as_mut().expect("source").visual_stage = None;
    assert!(
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .is_err()
    );
    assert_eq!(
        fixture
            .index
            .records
            .lock()
            .expect("index")
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
        original
    );
}

#[cfg(feature = "experimental-pdf-render")]
#[test]
fn rendered_pdf_page_is_published_as_rendered_not_embedded_evidence() {
    let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
    let mut document = fixture.document("");
    document.media_type = "application/pdf".into();
    document.pdf_images_consented = true;
    let hash = sha256_hex(b"synthetic rendered source");
    let data = vec![0xff, 0xd8, 0xff, 0xd9];
    let image = fm_semantic_conversion::VisualAttachment {
        id: blake3::hash(&data).to_hex().to_string(),
        media_type: fm_semantic_conversion::MediaType::parse("image/jpeg"),
        data,
        width: 2,
        height: 1,
        provenance: fm_semantic_conversion::VisualProvenance::PdfPageRender { page_number: 1 },
        caption: None,
    };
    let stage = crate::pdf_text_child::staged_visual_fixture(&hash, &[vec![image]])
        .expect("complete rendered page stage");
    document.pdf_text = Some(PdfTextSource {
        content_hash: hash,
        converted: fm_semantic_conversion::ConvertedDocument::new(
            fm_semantic_conversion::BASELINE_CONVERTER_VERSION,
            FormatKind::Pdf,
            Vec::new(),
            Vec::new(),
            Vec::new(),
        ),
        visual_stage: Some(Arc::new(Mutex::new(stage))),
    });
    let receipt = fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("index consented rendered page");
    assert_eq!(receipt.chunks, 1);
    assert_eq!(*fixture.embedder.media_calls.lock().unwrap(), 1);
    let records = fixture.index.records.lock().unwrap();
    let evidence = fixture
        .catalog
        .begin_read()
        .unwrap()
        .filter_visible_candidates(
            &records.keys().cloned().collect::<Vec<_>>(),
            &QueryFilters {
                tenant_id: "tenant-a".into(),
                ..QueryFilters::default()
            },
        )
        .unwrap();
    assert_eq!(evidence.len(), 1);
    assert_eq!(evidence[0].record_kind, "pdf_image");
    assert!(
        evidence[0]
            .provenance
            .contains("\"kind\":\"pdfPageRender\"")
    );
    assert!(!evidence[0].provenance.contains("\"kind\":\"pdfImage\""));
}

#[cfg(feature = "experimental-large-pdf")]
#[test]
fn cpu_page_budget_limits_pdf_images_without_dropping_pdf_text() {
    let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
    let mut document = fixture.document("");
    document.media_type = "application/pdf".into();
    document.pdf_images_consented = true;
    *fixture
        .embedder
        .cpu_pdf_image_page_budget
        .lock()
        .expect("CPU page budget") = Some(4);

    let page_contents = (1..=6)
        .map(|page| {
            format!("BT /F1 12 Tf 72 720 Td (Synthetic text remains indexed on page {page}.) Tj ET")
        })
        .collect::<Vec<_>>();
    let page_contents = page_contents.iter().map(String::as_str).collect::<Vec<_>>();
    let source = positioned_pdf_pages(&page_contents);
    let converted = match fm_semantic_conversion::BaselineConverter::new()
        .convert(
            SourceContent::Bytes(&source),
            &DocumentMetadata::unknown().with_media_type("application/pdf"),
            &ConversionContext::new(),
        )
        .expect("convert PDF text")
    {
        ConversionOutcome::Converted(converted) => converted,
        outcome => panic!("unexpected conversion outcome: {outcome:?}"),
    };
    let hash = sha256_hex(&source);
    let pages = (1..=6)
        .map(|page| {
            let data = vec![0xff, 0xd8, 0xff, page as u8, 0xd9];
            vec![fm_semantic_conversion::VisualAttachment {
                id: blake3::hash(&data).to_hex().to_string(),
                media_type: fm_semantic_conversion::MediaType::parse("image/jpeg"),
                data,
                width: 2,
                height: 1,
                provenance: fm_semantic_conversion::VisualProvenance::PdfImage {
                    page_number: page,
                    image_index: 0,
                },
                caption: None,
            }]
        })
        .collect::<Vec<_>>();
    let stage = crate::pdf_text_child::staged_visual_fixture(&hash, &pages)
        .expect("validated anonymous stage");
    document.pdf_text = Some(PdfTextSource {
        content_hash: hash,
        converted,
        visual_stage: Some(Arc::new(Mutex::new(stage))),
    });

    fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("publish text and bounded page images");
    assert_eq!(
        *fixture.embedder.media_calls.lock().expect("media calls"),
        4
    );
    let records = fixture.index.records.lock().expect("index");
    assert_eq!(
        records
            .values()
            .filter(|record| record.content.is_empty())
            .count(),
        4
    );
    assert!(
        records
            .values()
            .any(|record| record.content.contains("page 6"))
    );
    drop(records);
    let job = fixture
        .catalog
        .job("job-a")
        .expect("read job")
        .expect("completed job");
    assert!(
        job.detail
            .as_deref()
            .is_some_and(|detail| detail.contains("images on 2 page(s) after the first 4"))
    );
    let record_ids = fixture
        .index
        .records
        .lock()
        .expect("index")
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    let evidence = fixture
        .catalog
        .begin_read()
        .expect("reader")
        .filter_visible_candidates(
            &record_ids,
            &QueryFilters {
                tenant_id: "tenant-a".into(),
                ..QueryFilters::default()
            },
        )
        .expect("visible PDF evidence");
    assert!(
        evidence
            .iter()
            .all(|item| item.pdf_image_skipped_pages == Some(2))
    );
}

#[cfg(feature = "experimental-large-pdf")]
#[test]
#[ignore = "requires generated 188.9 MB synthetic PDF and experimental worker binary"]
fn large_synthetic_pdf_is_embedded_with_visible_first_and_last_page_citations() {
    let path = std::env::var_os("PROCYON_SYNTHETIC_PDF")
        .map(std::path::PathBuf::from)
        .expect("set PROCYON_SYNTHETIC_PDF to the generated text fixture");
    assert_eq!(path.file_name().unwrap(), "synthetic-354-page-text.pdf");
    let executable = std::env::var_os("PROCYON_PDF_CHILD_EXE")
        .map(std::path::PathBuf::from)
        .expect("set PROCYON_PDF_CHILD_EXE to the experimental worker binary");
    let source = std::fs::File::open(&path).expect("synthetic fixture");
    assert_eq!(source.metadata().unwrap().len(), 188_870_838);
    let mut spool = tempfile::tempfile().expect("anonymous spool");
    std::io::copy(&mut std::io::BufReader::new(source), &mut spool).expect("stream fixture");
    let digest = "b1e36f4b3e4664d00e09475372f9e90858aaef0adfab3762aaa0ea98cc4d2285";
    let converted = crate::pdf_text_child::convert_spool(
        &executable,
        &spool,
        digest,
        &CancellationToken::new(),
    )
    .expect("isolated conversion");
    let fixture = Fixture::new(healthy_resources());
    let mut document = fixture.document("");
    document.media_type = "application/pdf".into();
    document.pdf_text = Some(PdfTextSource {
        content_hash: digest.into(),
        converted,
        visual_stage: None,
    });
    fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("atomic 354-page generation");
    let record_ids = fixture
        .index
        .records
        .lock()
        .expect("index")
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    let evidence = fixture
        .catalog
        .begin_read()
        .expect("catalog")
        .filter_visible_candidates(
            &record_ids,
            &QueryFilters {
                tenant_id: "tenant-a".into(),
                ..QueryFilters::default()
            },
        )
        .expect("visible evidence");
    assert_eq!(evidence.len(), 354);
    for page in [1, 354] {
        assert!(evidence.iter().any(|record| {
            record
                .provenance
                .contains(&format!("\"page_number\":{page}"))
                && record
                    .content
                    .contains(&format!("Synthetic page {page} of 354:"))
        }));
    }
}

#[cfg(feature = "experimental-large-pdf")]
#[test]
#[ignore = "requires generated 174.2 MB synthetic scan and experimental worker binary"]
fn large_synthetic_scan_publishes_all_page_image_evidence_atomically() {
    let path = std::env::var_os("PROCYON_SYNTHETIC_SCAN_PDF")
        .map(std::path::PathBuf::from)
        .expect("set PROCYON_SYNTHETIC_SCAN_PDF to the generated scan fixture");
    assert_eq!(path.file_name().unwrap(), "synthetic-354-page-scan.pdf");
    let executable = std::env::var_os("PROCYON_PDF_CHILD_EXE")
        .map(std::path::PathBuf::from)
        .expect("set PROCYON_PDF_CHILD_EXE to the experimental worker binary");
    let source = std::fs::File::open(&path).expect("synthetic fixture");
    assert_eq!(source.metadata().unwrap().len(), 174_224_803);
    let mut spool = tempfile::tempfile().expect("anonymous source spool");
    std::io::copy(&mut std::io::BufReader::new(source), &mut spool).expect("stream fixture");
    let digest = "d85243b5afaeb10f44e9f73f87424c656c53147d706e4a4643e2268c3bcb2e3e";
    let stage = crate::pdf_text_child::stage_spool_visual_pages(
        &executable,
        &spool,
        digest,
        &CancellationToken::new(),
    )
    .expect("complete page stage");
    assert_eq!(stage.page_count(), 354);
    let converted = crate::pdf_text_child::convert_spool_with_visual_stage(
        &executable,
        &spool,
        digest,
        &stage,
        &CancellationToken::new(),
    )
    .expect("verified image-only PDF");
    assert!(converted.units().is_empty());

    let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
    let mut document = fixture.document("");
    document.media_type = "application/pdf".into();
    document.pdf_images_consented = true;
    document.pdf_text = Some(PdfTextSource {
        content_hash: digest.into(),
        converted,
        visual_stage: Some(Arc::new(Mutex::new(stage))),
    });
    fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("publish scan pages in one generation");
    let ids = fixture
        .index
        .records
        .lock()
        .expect("index")
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(ids.len(), 354);
    let visible = fixture
        .catalog
        .begin_read()
        .expect("catalog")
        .filter_visible_candidates(
            &ids,
            &QueryFilters {
                tenant_id: "tenant-a".into(),
                ..QueryFilters::default()
            },
        )
        .expect("visible PDF images");
    assert_eq!(visible.len(), 354);
    let pages = visible
        .iter()
        .map(|record| {
            assert_eq!(record.record_kind, "pdf_image");
            let provenance: serde_json::Value =
                serde_json::from_str(&record.provenance).expect("page provenance");
            provenance["value"]["page_number"]
                .as_u64()
                .expect("page citation")
        })
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(pages, (1..=354).collect());
}

#[cfg(feature = "experimental-pdf-render")]
#[test]
#[ignore = "requires generated 175.5 MB RLE scan and isolated worker with verified PDFium"]
fn large_non_reusable_scan_publishes_rendered_page_evidence_atomically() {
    let path = std::env::var_os("PROCYON_SYNTHETIC_RLE_SCAN_PDF")
        .map(std::path::PathBuf::from)
        .expect("generated RLE fixture");
    assert_eq!(path.file_name().unwrap(), "synthetic-354-page-rle-scan.pdf");
    let target = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .canonicalize()
        .expect("workspace target");
    assert!(
        path.canonicalize()
            .expect("synthetic fixture")
            .starts_with(target)
    );
    let executable = std::env::var_os("PROCYON_PDF_CHILD_EXE")
        .map(std::path::PathBuf::from)
        .expect("isolated renderer worker executable");
    let source = std::fs::File::open(&path).expect("synthetic fixture");
    assert_eq!(source.metadata().unwrap().len(), 175_530_108);
    let digest = "f2e8e12f962f43b5e384dbb8a2648c8ce88213a9895bd11bb5e6fc7b350d3964";
    let stage = crate::pdf_text_child::stage_spool_visual_pages(
        &executable,
        &source,
        digest,
        &CancellationToken::new(),
    )
    .expect("complete 354-page rendered stage");
    assert_eq!(stage.page_count(), 354);
    let converted = crate::pdf_text_child::convert_spool_with_visual_stage(
        &executable,
        &source,
        digest,
        &stage,
        &CancellationToken::new(),
    )
    .expect("complete image-only scan");
    assert!(converted.units().is_empty());
    let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
    let mut document = fixture.document("");
    document.media_type = "application/pdf".into();
    document.pdf_images_consented = true;
    document.pdf_text = Some(PdfTextSource {
        content_hash: digest.into(),
        converted,
        visual_stage: Some(Arc::new(Mutex::new(stage))),
    });
    fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("publish complete rendered generation");
    let complete_job = fixture.catalog.job(&document.job_id).unwrap().unwrap();
    assert_eq!((complete_job.completed, complete_job.total), (354, 354));
    let ids = fixture
        .index
        .records
        .lock()
        .unwrap()
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(ids.len(), 354);
    let visible = fixture
        .catalog
        .begin_read()
        .unwrap()
        .filter_visible_candidates(
            &ids,
            &QueryFilters {
                tenant_id: "tenant-a".into(),
                ..QueryFilters::default()
            },
        )
        .unwrap();
    assert_eq!(visible.len(), 354);
    let pages = visible
        .iter()
        .map(|record| {
            assert_eq!(record.record_kind, "pdf_image");
            let provenance: serde_json::Value = serde_json::from_str(&record.provenance).unwrap();
            assert_eq!(provenance["value"]["kind"], "pdfPageRender");
            provenance["value"]["page_number"].as_u64().unwrap()
        })
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(pages, (1..=354).collect());

    document.job_id = "failed-rendered-replacement".into();
    fixture.index.fail_next.store(true, Ordering::Release);
    assert!(
        fixture
            .coordinator
            .ingest(&document, &CancellationToken::new())
            .is_err()
    );
    assert_eq!(
        fixture
            .index
            .records
            .lock()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
        ids
    );
}

#[test]
fn unsupported_image_only_pdf_does_not_claim_searchable_coverage() {
    let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
    let mut document = fixture.document("");
    document.media_type = "application/pdf".into();
    document.pdf_images_consented = true;
    document.bytes = pdf_with_images();
    let mut pdf = Document::load_mem(&document.bytes).unwrap();
    for page in [1, 2] {
        let page_id = pdf.get_pages()[&page];
        pdf.get_object_mut(page_id)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .remove(b"Contents");
        let resource_id = pdf
            .get_object(page_id)
            .unwrap()
            .as_dict()
            .unwrap()
            .get(b"Resources")
            .unwrap()
            .as_reference()
            .unwrap();
        pdf.get_object_mut(resource_id)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .remove(b"XObject");
    }
    let mut bytes = vec![];
    pdf.save_to(&mut bytes).unwrap();
    document.bytes = bytes;
    let result = fixture
        .coordinator
        .ingest(&document, &CancellationToken::new());
    assert!(matches!(result, Err(IngestionError::Excluded(detail))
        if detail.contains("3 pages omitted") && detail.contains("page rendering is unsupported")));
    assert!(fixture.index.records.lock().unwrap().is_empty());
}

#[test]
fn inline_pdf_image_reports_missing_visual_evidence_without_hiding_text() {
    let fixture = Fixture::with_model(healthy_resources(), "google-embeddinggemma-2");
    let mut document = fixture.document("");
    document.media_type = "application/pdf".into();
    document.pdf_images_consented = true;
    document.bytes = positioned_pdf(
        "BT /F1 12 Tf 72 720 Td (Synthetic page text remains searchable alongside an unsupported inline image and this paragraph provides enough meaningful words for indexing.) Tj ET\n\
         q BI /W 2 /H 1 /CS /RGB /BPC 8 ID abcdef EI Q",
    );
    fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("index text with an explicit visual omission");
    assert!(!fixture.index.records.lock().unwrap().is_empty());
    assert_eq!(*fixture.embedder.media_calls.lock().unwrap(), 0);
    let detail = fixture
        .catalog
        .job(&document.job_id)
        .unwrap()
        .unwrap()
        .detail
        .expect("coverage detail");
    assert!(detail.contains("1 page with missing visual evidence"));
    assert!(detail.contains("inline image"));
    assert!(!detail.contains("without searchable evidence"));
}

#[test]
fn default_ingestion_uses_geometry_aware_docling_pdf_order() {
    let fixture = Fixture::new(healthy_resources());
    let mut document = fixture.document("");
    document.media_type = "application/pdf".into();
    document.bytes = positioned_pdf(
        "BT /F1 12 Tf\n\
         1 0 0 1 330 720 Tm (Right column starts after the left column.) Tj\n\
         1 0 0 1 72 720 Tm (Left column starts first in reading order.) Tj\n\
         1 0 0 1 330 690 Tm (Right column continues after left finishes.) Tj\n\
         1 0 0 1 72 690 Tm (Left column continues before the right column.) Tj\n\
         ET\n",
    );

    fixture
        .coordinator
        .ingest(&document, &CancellationToken::new())
        .expect("ingest positioned PDF");

    let excerpt = fixture.visible_excerpt();
    assert!(
        excerpt.find("Left column starts").expect("left column")
            < excerpt.find("Right column starts").expect("right column")
    );
}
