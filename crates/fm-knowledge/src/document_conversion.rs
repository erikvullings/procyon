//! Provider-neutral document conversion for semantic ingestion (task 0180).
//!
//! This service is the narrow bridge between the VFS and the pure
//! [`fm_semantic_conversion`] engine: it streams bounded bytes from whichever
//! provider owns the location, builds *trusted* metadata that deliberately
//! contains no path, and runs the CPU-bound conversion on a blocking thread
//! with the caller's cancellation token attached.
//!
//! There is no HTTP route and no Tauri command here. Ingestion wiring - what
//! is converted, when, and where the chunks are stored - belongs to task 0182;
//! this task only has to make one document convertible from any provider.

use crate::rejection::{Rejection, reason};
use std::sync::Arc;
use std::time::Duration;

use fm_domain::{EntryId, EntryKind, Location};
use fm_semantic_conversion::{
    Cancellation, CancellationSignal, ConversionBudgets, ConversionContext, ConversionOutcome,
    DocumentConverter, DocumentMetadata, MediaType, SourceContent, is_jsonl_hint,
};
use fm_semantic_docling::converter_with_baseline_fallback;
use fm_vfs::{EntryRef, ProviderCapabilities, ProviderRegistry};
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

use crate::error::KnowledgeError;

/// Adapts the host's cancellation token to the engine's runtime-free signal.
pub struct TokenSignal(pub CancellationToken);

impl CancellationSignal for TokenSignal {
    fn is_cancelled(&self) -> bool {
        self.0.is_cancelled()
    }
}

/// Converts documents read through the [`ProviderRegistry`].
#[derive(Clone)]
pub struct DocumentConversionService {
    providers: ProviderRegistry,
    converter: Arc<dyn DocumentConverter>,
    budgets: ConversionBudgets,
    deadline: Deadline,
}

/// How long one conversion may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Deadline {
    /// The budgets' own timeout, for background work such as indexing.
    Budget,
    /// Grows with the file ([`deadline_for_size`]): a person waits on a document they asked for.
    BySize,
}

/// Deadline for a document someone asked to read: 30 s, plus 1 s per 100 KB of file.
const READ_DEADLINE_BASE: Duration = Duration::from_secs(30);
const READ_DEADLINE_BYTES_PER_SECOND: u64 = 100 * 1024;
const READ_DEADLINE_MAX: Duration = Duration::from_secs(300);

/// The deadline for converting a file of `bytes` that a person waits on.
fn deadline_for_size(bytes: u64) -> Duration {
    READ_DEADLINE_BASE
        .saturating_add(Duration::from_secs(bytes / READ_DEADLINE_BYTES_PER_SECOND))
        .min(READ_DEADLINE_MAX)
}

impl DocumentConversionService {
    /// Creates the service with deterministic Docling PDF extraction,
    /// baseline fallback, and default budgets.
    pub fn new(providers: ProviderRegistry) -> Self {
        Self {
            providers,
            converter: Arc::new(converter_with_baseline_fallback()),
            budgets: ConversionBudgets::default(),
            deadline: Deadline::Budget,
        }
    }

    /// The same service for documents a person asked to read: the deadline grows with the
    /// file's size ([`deadline_for_size`]) instead of the indexing default.
    pub fn for_reading(providers: ProviderRegistry) -> Self {
        Self {
            deadline: Deadline::BySize,
            ..Self::new(providers)
        }
    }

    /// The budgets for converting a file of `bytes`.
    fn budgets_for(&self, bytes: u64) -> ConversionBudgets {
        match self.deadline {
            Deadline::Budget => self.budgets.clone(),
            Deadline::BySize => ConversionBudgets {
                timeout: deadline_for_size(bytes).max(self.budgets.timeout),
                ..self.budgets.clone()
            },
        }
    }

    /// Converts one file into structural units.
    ///
    /// Only [`ProviderCapabilities::READ`] is required, so every provider -
    /// local, SFTP, WebDAV, S3, an archive - works identically. Oversized
    /// content, unsupported media types, encrypted or malformed packages and
    /// cancellation all surface as typed [`ConversionOutcome`]s rather than
    /// errors; an `Err` here means the *request* was wrong or the provider
    /// failed.
    pub async fn convert(
        &self,
        location: Location,
        cancellation: CancellationToken,
    ) -> Result<ConversionOutcome, KnowledgeError> {
        self.convert_inner(location, cancellation, false).await
    }

    /// Converts one file and retains bounded optional visual evidence.
    pub async fn convert_with_visual_evidence(
        &self,
        location: Location,
        cancellation: CancellationToken,
    ) -> Result<ConversionOutcome, KnowledgeError> {
        self.convert_inner(location, cancellation, true).await
    }

    async fn convert_inner(
        &self,
        location: Location,
        cancellation: CancellationToken,
        visual_evidence: bool,
    ) -> Result<ConversionOutcome, KnowledgeError> {
        let provider = self
            .providers
            .resolve(&location)
            .map_err(KnowledgeError::from)?;
        provider
            .capabilities_for(&location)
            .map_err(KnowledgeError::from)?
            .require(ProviderCapabilities::READ)
            .map_err(KnowledgeError::from)?;
        let entry = EntryRef {
            id: EntryId::new(),
            location: location.clone(),
        };
        let summary = provider
            .inspect(&entry, cancellation.child_token())
            .await
            .map_err(KnowledgeError::from)?;
        if summary.kind != EntryKind::File {
            return Err(KnowledgeError::from(Rejection::new(
                reason::NOT_REGULAR_FILE,
                "semantic conversion requires a regular file",
            )));
        }
        let metadata = trusted_metadata(&summary, summary.size.unwrap_or(0));
        if is_jsonl_hint(
            summary.mime_type.as_deref().map(MediaType::parse).as_ref(),
            metadata.extension(),
        ) {
            return self
                .convert_streamed(&provider, &entry, metadata, cancellation)
                .await;
        }
        let max_source_bytes = self.budgets.max_source_bytes;
        if summary.size.is_some_and(|size| size > max_source_bytes) {
            return Ok(ConversionOutcome::OverBudget {
                budget: fm_semantic_conversion::BudgetKind::SourceBytes,
                limit: max_source_bytes,
            });
        }

        let reader = provider
            .open_read(&entry, cancellation.child_token())
            .await
            .map_err(KnowledgeError::from)?;
        let mut bytes = Vec::new();
        reader
            .take(max_source_bytes.saturating_add(1))
            .read_to_end(&mut bytes)
            .await
            .map_err(read_stream_error)?;
        if bytes.len() as u64 > max_source_bytes {
            return Ok(ConversionOutcome::OverBudget {
                budget: fm_semantic_conversion::BudgetKind::SourceBytes,
                limit: max_source_bytes,
            });
        }

        let metadata = trusted_metadata(&summary, bytes.len() as u64);
        let context = ConversionContext::new()
            .with_budgets(self.budgets_for(bytes.len() as u64))
            .with_visual_evidence(visual_evidence)
            .with_cancellation(Cancellation::new(Arc::new(TokenSignal(
                cancellation.clone(),
            ))));
        let converter = Arc::clone(&self.converter);
        let outcome = tokio::task::spawn_blocking(move || {
            converter.convert(SourceContent::Bytes(&bytes), &metadata, &context)
        })
        .await
        .map_err(|_| KnowledgeError::Internal)?
        .map_err(|error| KnowledgeError::InvalidRequest(error.to_string()))?;
        Ok(outcome)
    }

    /// Converts a file the engine reads as a stream, so no source-size limit
    /// applies: the provider stream is bridged to the engine's synchronous
    /// reader and consumed in bounded whole-line windows, while the output
    /// budgets, deadline and cancellation still bound the work.
    async fn convert_streamed(
        &self,
        provider: &Arc<dyn fm_vfs::FileSystemProvider>,
        entry: &EntryRef,
        metadata: DocumentMetadata,
        cancellation: CancellationToken,
    ) -> Result<ConversionOutcome, KnowledgeError> {
        let reader = provider
            .open_read(entry, cancellation.child_token())
            .await
            .map_err(KnowledgeError::from)?;
        let mut bridge = tokio_util::io::SyncIoBridge::new(reader);
        let context = ConversionContext::new()
            .with_budgets(self.budgets_for(metadata.byte_length().unwrap_or(0)))
            .with_cancellation(Cancellation::new(Arc::new(TokenSignal(
                cancellation.clone(),
            ))));
        let converter = Arc::clone(&self.converter);
        tokio::task::spawn_blocking(move || {
            converter.convert(SourceContent::Reader(&mut bridge), &metadata, &context)
        })
        .await
        .map_err(|_| KnowledgeError::Internal)?
        .map_err(|error| KnowledgeError::InvalidRequest(error.to_string()))
    }
}

/// Builds the metadata handed to the converter.
///
/// Only the media type, extension and byte length are passed on. The file name
/// and path stay behind deliberately: they must not be able to reach embedding
/// input, so that moving or renaming a file never invalidates its vectors.
fn trusted_metadata(summary: &fm_domain::EntrySummary, byte_length: u64) -> DocumentMetadata {
    let mut metadata = DocumentMetadata::unknown().with_byte_length(byte_length);
    if let Some(media_type) = summary.mime_type.as_deref() {
        metadata = metadata.with_media_type(media_type);
    }
    let extension = summary
        .extension
        .clone()
        .or_else(|| extension_of(&summary.name));
    if let Some(extension) = extension {
        metadata = metadata.with_extension(&extension);
    }
    metadata
}

fn extension_of(name: &str) -> Option<String> {
    let (stem, extension) = name.rsplit_once('.')?;
    (!stem.is_empty() && !extension.is_empty()).then(|| extension.to_owned())
}

fn read_stream_error(error: std::io::Error) -> KnowledgeError {
    KnowledgeError::from(fm_vfs::VfsError::Io {
        message: error.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};
    use std::sync::Arc;

    use async_trait::async_trait;
    use fm_domain::{EntryKind, EntrySummary, Location, ProviderId};
    use fm_vfs::{
        FileSystemProvider, ListOptions, ProviderReadStream, ProviderWriteStream, RemoveOptions,
        VfsError, WriteOptions,
    };
    use fm_vfs_local::LocalFileSystemProvider;
    use lopdf::{Document, Object, Stream, dictionary};

    use super::*;

    /// A read-only, in-memory provider: it proves conversion depends on
    /// nothing but `open_read` plus `inspect`, so any provider can feed it.
    struct MemoryProvider {
        contents: Vec<u8>,
        name: String,
    }

    #[async_trait]
    impl FileSystemProvider for MemoryProvider {
        fn id(&self) -> ProviderId {
            ProviderId::new("memory-conversion-test-double")
        }

        fn schemes(&self) -> &'static [&'static str] {
            &["memory"]
        }

        fn capabilities(&self) -> ProviderCapabilities {
            ProviderCapabilities::READ
        }

        async fn list(
            &self,
            _location: &Location,
            _options: ListOptions,
            _cancellation: CancellationToken,
        ) -> Result<fm_vfs::DirectoryPage, VfsError> {
            unreachable!("conversion never lists")
        }

        async fn metadata(
            &self,
            _entry: &EntryRef,
            _cancellation: CancellationToken,
        ) -> Result<fm_domain::EntryMetadata, VfsError> {
            unreachable!("conversion never reads extended metadata")
        }

        async fn inspect(
            &self,
            entry: &EntryRef,
            _cancellation: CancellationToken,
        ) -> Result<EntrySummary, VfsError> {
            Ok(EntrySummary {
                id: entry.id,
                location: entry.location.clone(),
                name: self.name.clone(),
                kind: EntryKind::File,
                size: Some(self.contents.len() as u64),
                modified_at: None,
                created_at: None,
                hidden: false,
                read_only: true,
                extension: None,
                mime_type: None,
                icon_key: None,
                metadata_revision: 0,
                git_status: None,
                availability: None,
                cloud_provider: None,
            })
        }

        async fn create_directory(
            &self,
            _location: &Location,
            _name: &str,
            _cancellation: CancellationToken,
        ) -> Result<EntryRef, VfsError> {
            unreachable!("read-only double")
        }

        async fn rename(
            &self,
            _source: &EntryRef,
            _destination: &Location,
            _cancellation: CancellationToken,
        ) -> Result<EntryRef, VfsError> {
            unreachable!("read-only double")
        }

        async fn remove(
            &self,
            _entry: &EntryRef,
            _options: RemoveOptions,
            _cancellation: CancellationToken,
        ) -> Result<(), VfsError> {
            unreachable!("read-only double")
        }

        async fn open_read(
            &self,
            _entry: &EntryRef,
            _cancellation: CancellationToken,
        ) -> Result<ProviderReadStream, VfsError> {
            Ok(Box::pin(std::io::Cursor::new(self.contents.clone())))
        }

        async fn open_write(
            &self,
            _destination: &Location,
            _options: WriteOptions,
            _cancellation: CancellationToken,
        ) -> Result<ProviderWriteStream, VfsError> {
            unreachable!("read-only double")
        }

        async fn watch(
            &self,
            _location: &Location,
            _cancellation: CancellationToken,
        ) -> Result<fm_vfs::ProviderChangeStream, VfsError> {
            unreachable!("conversion never watches")
        }
    }

    fn memory_service(contents: &[u8], name: &str) -> DocumentConversionService {
        let mut providers = ProviderRegistry::new();
        providers.register(Arc::new(MemoryProvider {
            contents: contents.to_vec(),
            name: name.to_owned(),
        }));
        DocumentConversionService::new(providers)
    }

    fn local_service() -> DocumentConversionService {
        let mut providers = ProviderRegistry::new();
        providers.register(Arc::new(LocalFileSystemProvider::new()));
        DocumentConversionService::new(providers)
    }

    fn positioned_pdf(content: &str) -> Vec<u8> {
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
        let content_id =
            document.add_object(Stream::new(dictionary! {}, content.as_bytes().to_vec()));
        let page_id = document.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "Contents" => content_id,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        });
        document.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![Object::Reference(page_id)],
                "Count" => 1,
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

    fn epub_with_image() -> Vec<u8> {
        let mut image = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(2, 1)
            .write_to(&mut image, image::ImageFormat::Png)
            .expect("encode EPUB image");
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        archive
            .start_file(
                "mimetype",
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .expect("start mimetype");
        archive
            .write_all(b"application/epub+zip")
            .expect("write mimetype");
        for (name, content) in [
            (
                "META-INF/container.xml",
                br#"<?xml version="1.0"?>
<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="EPUB/content.opf" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>"#.as_slice(),
            ),
            (
                "EPUB/content.opf",
                br#"<?xml version="1.0"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <manifest>
    <item id="chapter" href="chapter.xhtml" media-type="application/xhtml+xml"/>
    <item id="cover" href="cover.png" media-type="image/png"/>
  </manifest>
  <spine><itemref idref="chapter"/></spine>
</package>"#.as_slice(),
            ),
            (
                "EPUB/chapter.xhtml",
                br#"<html><body><h1>EPUB chapter</h1><p>Provider-neutral book text.</p><img src="cover.png"/></body></html>"#.as_slice(),
            ),
            ("EPUB/cover.png", image.get_ref().as_slice()),
        ] {
            archive
                .start_file(name, zip::write::SimpleFileOptions::default())
                .expect("start EPUB part");
            archive
                .write_all(content)
                .expect("write EPUB part");
        }
        archive.finish().expect("finish EPUB").into_inner()
    }

    #[tokio::test]
    async fn converts_bytes_streamed_from_any_provider() {
        let service = memory_service(b"# Title\n\nBody paragraph.\n", "notes.md");
        let outcome = service
            .convert(
                Location::new(
                    ProviderId::new("memory-conversion-test-double"),
                    "memory://notes.md",
                ),
                CancellationToken::new(),
            )
            .await
            .expect("conversion");
        let document = outcome.document().expect("converted");
        assert_eq!(
            document.format(),
            fm_semantic_conversion::FormatKind::Markdown
        );
        assert_eq!(document.units()[0].text, "Title");
    }

    #[tokio::test]
    async fn converts_epub_spine_text_from_any_provider_without_indexing_images() {
        let service = memory_service(&epub_with_image(), "book.epub");
        let outcome = service
            .convert(
                Location::new(
                    ProviderId::new("memory-conversion-test-double"),
                    "memory://book.epub",
                ),
                CancellationToken::new(),
            )
            .await
            .expect("conversion");
        let document = outcome.document().expect("converted");
        assert_eq!(document.format(), fm_semantic_conversion::FormatKind::Epub);
        let text = document
            .units()
            .iter()
            .map(|unit| unit.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("EPUB chapter"));
        assert!(text.contains("Provider-neutral book text."));
        assert!(document.visuals().is_empty());
    }

    #[tokio::test]
    async fn visual_conversion_retains_manifest_declared_epub_images() {
        let service = memory_service(&epub_with_image(), "book.epub");
        let outcome = service
            .convert_with_visual_evidence(
                Location::new(
                    ProviderId::new("memory-conversion-test-double"),
                    "memory://book.epub",
                ),
                CancellationToken::new(),
            )
            .await
            .expect("conversion");
        let document = outcome.document().expect("converted");

        assert_eq!(document.visuals().len(), 1);
        assert_eq!(document.visuals()[0].media_type.as_str(), "image/png");
    }

    #[tokio::test]
    async fn default_conversion_uses_geometry_aware_docling_pdf_order() {
        let bytes = positioned_pdf(
            "BT /F1 12 Tf\n\
             1 0 0 1 330 720 Tm (Right column starts after the left column.) Tj\n\
             1 0 0 1 72 720 Tm (Left column starts first in reading order.) Tj\n\
             1 0 0 1 330 690 Tm (Right column continues after left finishes.) Tj\n\
             1 0 0 1 72 690 Tm (Left column continues before the right column.) Tj\n\
             ET\n",
        );
        let service = memory_service(&bytes, "columns.pdf");

        let outcome = service
            .convert(
                Location::new(
                    ProviderId::new("memory-conversion-test-double"),
                    "memory://columns.pdf",
                ),
                CancellationToken::new(),
            )
            .await
            .expect("conversion");

        let text = outcome
            .document()
            .expect("converted")
            .units()
            .iter()
            .map(|unit| unit.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            text.find("Left column starts").expect("left column")
                < text.find("Right column starts").expect("right column")
        );
    }

    #[tokio::test]
    async fn converts_a_local_file_identically() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("notes.md");
        let mut file = std::fs::File::create(&path).expect("create");
        file.write_all(b"# Title\n\nBody paragraph.\n")
            .expect("write");
        drop(file);
        let location = Location::from_native_path(&path).expect("location");
        let outcome = local_service()
            .convert(location, CancellationToken::new())
            .await
            .expect("conversion");
        let document = outcome.document().expect("converted");
        assert_eq!(
            document.format(),
            fm_semantic_conversion::FormatKind::Markdown
        );
        assert_eq!(document.units()[0].text, "Title");
    }

    #[tokio::test]
    async fn a_directory_is_rejected_as_an_invalid_request() {
        let directory = tempfile::tempdir().expect("temp dir");
        let location = Location::from_native_path(directory.path()).expect("location");
        let error = local_service()
            .convert(location, CancellationToken::new())
            .await
            .expect_err("directories are not documents");
        assert!(matches!(
            error,
            KnowledgeError::InvalidRequest(_) | KnowledgeError::Rejected(_)
        ));
    }

    #[test]
    fn a_document_someone_reads_gets_a_deadline_that_grows_with_its_size() {
        assert_eq!(deadline_for_size(0), Duration::from_secs(30));
        // The 6.7 MB, 422-page PDF that took 32 s in a debug build.
        assert_eq!(deadline_for_size(6_725_655), Duration::from_secs(30 + 65));
        assert_eq!(deadline_for_size(u64::MAX), Duration::from_secs(300));

        let indexing = DocumentConversionService::new(ProviderRegistry::new());
        let reading = DocumentConversionService::for_reading(ProviderRegistry::new());
        let size = 10 * 1024 * 1024;
        assert_eq!(indexing.budgets_for(size), ConversionBudgets::default());
        let budgets = reading.budgets_for(size);
        assert_eq!(budgets.timeout, Duration::from_secs(30 + 102));
        // Only the deadline changes.
        assert_eq!(
            ConversionBudgets {
                timeout: ConversionBudgets::default().timeout,
                ..budgets
            },
            ConversionBudgets::default()
        );
    }

    #[tokio::test]
    async fn oversized_sources_report_an_over_budget_outcome() {
        let mut service = memory_service(&vec![b'a'; 4096], "big.txt");
        service.budgets = ConversionBudgets {
            max_source_bytes: 16,
            ..ConversionBudgets::default()
        };
        let outcome = service
            .convert(
                Location::new(
                    ProviderId::new("memory-conversion-test-double"),
                    "memory://big.txt",
                ),
                CancellationToken::new(),
            )
            .await
            .expect("conversion");
        assert!(matches!(
            outcome,
            ConversionOutcome::OverBudget {
                budget: fm_semantic_conversion::BudgetKind::SourceBytes,
                limit: 16
            }
        ));
    }

    fn jsonl_feed(records: usize) -> Vec<u8> {
        (1..=records)
            .map(|index| {
                format!(
                    "{{\"title\":\"Story {index}\",\"text\":\"Body of story {index}.\",\"channel\":\"News\"}}\n"
                )
            })
            .collect::<String>()
            .into_bytes()
    }

    fn low_budget() -> ConversionBudgets {
        ConversionBudgets {
            max_source_bytes: 256,
            ..ConversionBudgets::default()
        }
    }

    #[tokio::test]
    async fn json_lines_larger_than_the_source_budget_stream_through_the_provider() {
        let bytes = jsonl_feed(500);
        assert!(bytes.len() as u64 > low_budget().max_source_bytes * 100);
        let mut service = memory_service(&bytes, "feed.jsonl");
        service.budgets = low_budget();
        let outcome = service
            .convert(
                Location::new(
                    ProviderId::new("memory-conversion-test-double"),
                    "memory://feed.jsonl",
                ),
                CancellationToken::new(),
            )
            .await
            .expect("conversion");
        let document = outcome.document().expect("converted");
        assert_eq!(document.format(), fm_semantic_conversion::FormatKind::Jsonl);
        assert_eq!(document.units().len(), 500);
        assert!(!document.is_partial());
        assert_eq!(
            document.units()[499].provenance,
            fm_semantic_conversion::Provenance::JsonlRecord {
                line: 500,
                byte_offset: jsonl_feed(499).len() as u64,
                retained: Vec::new()
            }
        );
    }

    #[tokio::test]
    async fn a_local_json_lines_file_larger_than_the_budget_converts_with_output_budgets_applied() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("export.ndjson");
        std::fs::write(&path, jsonl_feed(300)).expect("write");
        let mut service = local_service();
        service.budgets = ConversionBudgets {
            max_units: 40,
            ..low_budget()
        };
        let outcome = service
            .convert(
                Location::from_native_path(&path).expect("location"),
                CancellationToken::new(),
            )
            .await
            .expect("conversion");
        let document = outcome.document().expect("converted");
        assert_eq!(document.units().len(), 40);
        assert!(document.is_partial());
    }

    #[tokio::test]
    async fn streamed_json_lines_conversion_honours_cancellation() {
        let mut service = memory_service(&jsonl_feed(10), "feed.jsonl");
        service.budgets = low_budget();
        let cancellation = CancellationToken::new();
        cancellation.cancel();
        let outcome = service
            .convert(
                Location::new(
                    ProviderId::new("memory-conversion-test-double"),
                    "memory://feed.jsonl",
                ),
                cancellation,
            )
            .await
            .expect("conversion");
        assert_eq!(outcome, ConversionOutcome::Cancelled);
    }

    #[tokio::test]
    async fn cancellation_is_propagated_into_the_blocking_conversion() {
        let service = memory_service(b"some text to convert", "notes.txt");
        let cancellation = CancellationToken::new();
        cancellation.cancel();
        let outcome = service
            .convert(
                Location::new(
                    ProviderId::new("memory-conversion-test-double"),
                    "memory://notes.txt",
                ),
                cancellation,
            )
            .await
            .expect("conversion");
        assert_eq!(outcome, ConversionOutcome::Cancelled);
    }

    #[test]
    fn trusted_metadata_carries_no_path_or_file_name() {
        let summary = EntrySummary {
            id: EntryId::new(),
            location: Location::new(ProviderId::new("local"), "file:///secret/report.docx"),
            name: "report.docx".to_owned(),
            kind: EntryKind::File,
            size: Some(10),
            modified_at: None,
            created_at: None,
            hidden: false,
            read_only: false,
            extension: None,
            mime_type: None,
            icon_key: None,
            metadata_revision: 0,
            git_status: None,
            availability: None,
            cloud_provider: None,
        };
        let metadata = trusted_metadata(&summary, 10);
        assert_eq!(metadata.extension(), Some("docx"));
        assert_eq!(metadata.byte_length(), Some(10));
        let rendered = format!("{metadata:?}");
        assert!(!rendered.contains("report"));
        assert!(!rendered.contains("secret"));
    }
}
