//! Provider-neutral, read-only structured-data viewer sessions (task 0100).
//!
//! Sessions keep only a bounded sample, sparse record/lexer checkpoints and a
//! small hot-row cache. They never retain the source text or one offset per
//! logical record.

use crate::media::viewer_warning::{ViewerWarning, codes as viewer_codes};
use crate::rejection::{Rejection, reason};
use async_trait::async_trait;
use std::collections::{BTreeMap, VecDeque};
use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use calamine::{Data, Reader, open_workbook_auto_from_rs};
use csv_async::AsyncReaderBuilder;
use fm_domain::{EntryId, EntryKind, Location};
use fm_transport_dto::{
    OpenStructuredViewRequestDto, OpenStructuredViewResponseDto,
    ReadStructuredJsonWindowRequestDto, ReadStructuredJsonWindowResponseDto,
    ReadStructuredRowsRequestDto, ReadStructuredRowsResponseDto, SearchStructuredRowsRequestDto,
    SearchStructuredRowsResponseDto, StructuredCellDto, StructuredCellValueTypeDto,
    StructuredHeaderModeDto, StructuredRowDto, StructuredSheetDto, StructuredViewFormatDto,
    StructuredViewKindDto, StructuredViewSessionRequestDto, StructuredViewStatusDto,
    UpdateStructuredViewRequestDto,
};
use fm_vfs::{
    EntryRef, FileSystemProvider, ProviderCapabilities, ProviderReadStream, ProviderRegistry,
};
use futures::StreamExt;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::sync::{Mutex, RwLock};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::error::ApplicationError;
use crate::files::file_editor::read_stream_error;
use crate::media::viewer_session::{
    SessionSlot, SourceBinding, ViewerSession, ViewerSessions, source_revision,
};

mod delimited;
mod json;
mod spreadsheet;

#[cfg(test)]
use delimited::*;
use json::*;
#[cfg(test)]
pub(crate) use spreadsheet::WORKBOOK_SOURCE_BYTES;
use spreadsheet::*;

/// Open structured views allowed at once; matches the SQLite viewer.
const MAX_SESSIONS: usize = 16;
const SAMPLE_BYTES: u64 = 64 * 1024;
const INITIAL_ROWS: usize = 200;
const MAX_ROWS_PER_REQUEST: u16 = 500;
const SPARSE_ROW_STRIDE: u64 = 1_024;
const JSON_CHECKPOINT_STRIDE: u64 = 1024 * 1024;
const HOT_PAGE_LIMIT: usize = 4;
#[derive(Debug, Clone, Copy)]
struct CsvCheckpoint {
    row: u64,
    byte: u64,
}

#[derive(Debug, Default)]
struct Progress {
    indexed_bytes: u64,
    indexed_rows: u64,
    total_rows: Option<u64>,
    complete: bool,
    warning: Option<ViewerWarning>,
    checkpoints: Vec<CsvCheckpoint>,
    json_checkpoints: Vec<JsonCheckpoint>,
}

impl Progress {
    /// Progress of an index that has only seen `indexed_bytes` of the sample so far.
    fn started(indexed_bytes: u64, indexed_rows: u64) -> Self {
        Self {
            indexed_bytes,
            indexed_rows,
            checkpoints: vec![CsvCheckpoint { row: 0, byte: 0 }],
            json_checkpoints: vec![JsonCheckpoint {
                byte: 0,
                state: JsonLexerState::default(),
            }],
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone)]
struct HotPage {
    start: u64,
    rows: Vec<StructuredRowDto>,
}

/// What a source needs to read the file at open time.
struct SourceContext<'a> {
    provider: &'a Arc<dyn FileSystemProvider>,
    entry: &'a EntryRef,
    random_access: bool,
    source_bytes: u64,
    cancellation: &'a CancellationToken,
}

/// What a source learned about the file when it was opened.
struct OpenedView {
    kind: StructuredViewKindDto,
    warning: Option<ViewerWarning>,
    delimiter: Option<u8>,
    has_header: bool,
    headers: Vec<String>,
    rows: Vec<StructuredRowDto>,
    sheets: Vec<StructuredSheetDto>,
    selected_sheet: Option<String>,
    workbook: Option<SpreadsheetWorkbook>,
    progress: Progress,
}

/// One structured format's reader: how it opens, indexes in the background and reads rows.
///
/// Implementations are stateless; whatever they learn is kept in the [`Session`]. The format is
/// chosen once, by [`source_for`].
#[async_trait]
trait StructuredSource: Send + Sync {
    /// Reads the sample (or workbook) and describes the initial view.
    async fn open(
        &self,
        context: &SourceContext<'_>,
        request: &OpenStructuredViewRequestDto,
    ) -> Result<OpenedView, ApplicationError>;

    /// Indexes the file in the background; formats without an index have nothing to do.
    async fn index(
        &self,
        _session: Arc<Session>,
        _generation: u64,
    ) -> Result<(), ApplicationError> {
        Ok(())
    }

    /// Reads `count` rows from `start`, past the sample and hot pages.
    async fn read_rows(
        &self,
        session: &Session,
        start: u64,
        count: u16,
    ) -> Result<Vec<StructuredRowDto>, ApplicationError>;

    /// Applies delimiter, header or worksheet options; only some formats have any.
    async fn update(
        &self,
        _session: &Arc<Session>,
        _request: UpdateStructuredViewRequestDto,
    ) -> Result<OpenStructuredViewResponseDto, ApplicationError> {
        Err(ApplicationError::from(Rejection::new(
            reason::DELIMITER_OPTIONS_ONLY,
            "delimiter and header options apply only to CSV/TSV sessions",
        )))
    }
}

/// The one place that maps a requested format to its reader.
fn source_for(format: StructuredViewFormatDto) -> &'static dyn StructuredSource {
    match format {
        StructuredViewFormatDto::Csv | StructuredViewFormatDto::Tsv => &delimited::DelimitedSource,
        StructuredViewFormatDto::Ndjson => &json::NdjsonSource,
        StructuredViewFormatDto::Json => &json::JsonSource,
        StructuredViewFormatDto::Excel => &spreadsheet::SpreadsheetSource,
    }
}

struct Session {
    source: SourceBinding,
    source_bytes: u64,
    reader: &'static dyn StructuredSource,
    kind: StructuredViewKindDto,
    random_access: bool,
    delimiter: RwLock<Option<u8>>,
    header_mode: RwLock<StructuredHeaderModeDto>,
    has_header: RwLock<bool>,
    headers: RwLock<Vec<String>>,
    sample_rows: RwLock<Vec<StructuredRowDto>>,
    workbook: Option<RwLock<SpreadsheetWorkbook>>,
    progress: RwLock<Progress>,
    hot_pages: Mutex<VecDeque<HotPage>>,
    configuration_generation: AtomicU64,
    _slot: SessionSlot,
}

impl ViewerSession for Session {
    fn cancel(&self) {
        self.source.cancellation().cancel();
    }
}

/// Shared session owner used by both HTTP and Tauri adapters.
#[derive(Clone)]
pub(crate) struct StructuredViewService {
    providers: ProviderRegistry,
    sessions: ViewerSessions<Session>,
}

impl StructuredViewService {
    pub(crate) fn new(providers: ProviderRegistry) -> Self {
        Self {
            providers,
            sessions: ViewerSessions::new(MAX_SESSIONS, "structured views"),
        }
    }

    pub(crate) async fn open(
        &self,
        request: OpenStructuredViewRequestDto,
    ) -> Result<OpenStructuredViewResponseDto, ApplicationError> {
        let slot = self.sessions.reserve()?;
        let location: Location = request.location.clone().into();
        let provider = self
            .providers
            .resolve(&location)
            .map_err(ApplicationError::from)?;
        let capabilities = provider
            .capabilities_for(&location)
            .map_err(ApplicationError::from)?;
        capabilities
            .require(ProviderCapabilities::READ)
            .map_err(ApplicationError::from)?;
        let entry = EntryRef {
            id: EntryId::new(),
            location: location.clone(),
        };
        let cancellation = CancellationToken::new();
        let summary = provider
            .inspect(&entry, cancellation.clone())
            .await
            .map_err(ApplicationError::from)?;
        if summary.kind != EntryKind::File {
            return Err(ApplicationError::from(Rejection::new(
                reason::NOT_REGULAR_FILE,
                "structured viewer sessions require a regular file",
            )));
        }
        let source_bytes = provider
            .file_size(&entry, cancellation.clone())
            .await
            .map_err(ApplicationError::from)?;
        let revision = source_revision(&summary, source_bytes);
        let random_access = capabilities.contains(ProviderCapabilities::RANDOM_ACCESS);
        let reader = source_for(request.format);
        let opened = reader
            .open(
                &SourceContext {
                    provider: &provider,
                    entry: &entry,
                    random_access,
                    source_bytes,
                    cancellation: &cancellation,
                },
                &request,
            )
            .await?;
        let OpenedView {
            kind,
            warning: format_warning,
            delimiter,
            has_header,
            headers,
            rows,
            sheets,
            selected_sheet,
            workbook,
            progress,
        } = opened;
        let session_id = Uuid::new_v4();
        let session = Arc::new(Session {
            source: SourceBinding::new(provider, entry, revision.clone(), cancellation),
            source_bytes,
            reader,
            kind,
            random_access,
            delimiter: RwLock::new(delimiter),
            header_mode: RwLock::new(request.header_mode),
            has_header: RwLock::new(has_header),
            headers: RwLock::new(headers.clone()),
            sample_rows: RwLock::new(rows.clone()),
            workbook: workbook.map(RwLock::new),
            progress: RwLock::new(progress),
            hot_pages: Mutex::new(VecDeque::new()),
            configuration_generation: AtomicU64::new(0),
            _slot: slot,
        });
        self.sessions.insert(session_id, Arc::clone(&session)).await;
        if !session.progress.read().await.complete {
            spawn_indexer(Arc::clone(&session), 0);
        }
        let open_warning = format_warning.or_else(|| {
            (!random_access).then(|| {
                ViewerWarning::new(
                    viewer_codes::SEQUENTIAL_ONLY,
                    "This provider is sequential-only; initial rows and forward indexing remain available, but arbitrary jumps are disabled. Open the file externally when random access is required.",
                )
            })
        });
        let progress = session.progress.read().await;
        Ok(OpenStructuredViewResponseDto {
            session_id,
            kind,
            source_revision: revision,
            source_bytes,
            random_access,
            delimiter: delimiter.map(|value| char::from(value).to_string()),
            header_mode: request.header_mode,
            headers,
            rows,
            sheets,
            selected_sheet,
            indexed_bytes: progress.indexed_bytes,
            indexed_rows: progress.indexed_rows,
            total_rows: progress.total_rows,
            indexing_complete: progress.complete,
            warning: open_warning.as_ref().map(|warning| warning.text.clone()),
            warning_code: open_warning.as_ref().map(|warning| warning.code.to_owned()),
            warning_detail: open_warning.and_then(|warning| warning.detail),
        })
    }

    pub(crate) async fn status(
        &self,
        request: StructuredViewSessionRequestDto,
    ) -> Result<StructuredViewStatusDto, ApplicationError> {
        let session = self.session(request.session_id).await?;
        session.source.validate().await?;
        let progress = session.progress.read().await;
        Ok(StructuredViewStatusDto {
            indexed_bytes: progress.indexed_bytes,
            indexed_rows: progress.indexed_rows,
            total_rows: progress.total_rows,
            indexing_complete: progress.complete,
            warning: progress
                .warning
                .as_ref()
                .map(|warning| warning.text.clone()),
            warning_code: progress
                .warning
                .as_ref()
                .map(|warning| warning.code.to_owned()),
            warning_detail: progress
                .warning
                .as_ref()
                .and_then(|warning| warning.detail.clone()),
        })
    }

    pub(crate) async fn close(
        &self,
        request: StructuredViewSessionRequestDto,
    ) -> Result<(), ApplicationError> {
        self.sessions.close(request.session_id).await?;
        Ok(())
    }

    pub(crate) async fn update(
        &self,
        request: UpdateStructuredViewRequestDto,
    ) -> Result<OpenStructuredViewResponseDto, ApplicationError> {
        let session = self.session(request.session_id).await?;
        session.source.validate().await?;
        session.reader.update(&session, request).await
    }

    pub(crate) async fn read_rows(
        &self,
        request: ReadStructuredRowsRequestDto,
    ) -> Result<ReadStructuredRowsResponseDto, ApplicationError> {
        if request.count == 0 || request.count > MAX_ROWS_PER_REQUEST {
            return Err(ApplicationError::from(
                Rejection::new(
                    reason::ROW_COUNT_RANGE,
                    format!("row count must be between 1 and {MAX_ROWS_PER_REQUEST}"),
                )
                .with("max", MAX_ROWS_PER_REQUEST),
            ));
        }
        let session = self.session(request.session_id).await?;
        session.source.validate().await?;
        if session.kind != StructuredViewKindDto::Table {
            return Err(ApplicationError::from(Rejection::new(
                reason::NO_TABLE_ROWS,
                "this session does not expose table rows",
            )));
        }
        let rows = if let Some(rows) = cached_rows(&session, request.start_row, request.count).await
        {
            rows
        } else {
            session
                .reader
                .read_rows(&session, request.start_row, request.count)
                .await?
        };
        remember_page(&session, request.start_row, rows.clone()).await;
        let progress = session.progress.read().await;
        Ok(ReadStructuredRowsResponseDto {
            rows,
            indexed_rows: progress.indexed_rows,
            total_rows: progress.total_rows,
            indexing_complete: progress.complete,
        })
    }

    pub(crate) async fn read_json_window(
        &self,
        request: ReadStructuredJsonWindowRequestDto,
    ) -> Result<ReadStructuredJsonWindowResponseDto, ApplicationError> {
        let session = self.session(request.session_id).await?;
        session.source.validate().await?;
        if session.kind != StructuredViewKindDto::JsonText {
            return Err(ApplicationError::from(Rejection::new(
                reason::NO_JSON_TEXT,
                "this session does not expose JSON text",
            )));
        }
        json::read_window(&session, request).await
    }

    pub(crate) async fn search_rows(
        &self,
        request: SearchStructuredRowsRequestDto,
    ) -> Result<SearchStructuredRowsResponseDto, ApplicationError> {
        if request.query.is_empty() || request.limit == 0 || request.limit > 200 {
            return Err(ApplicationError::from(Rejection::new(
                reason::SEARCH_QUERY_INVALID,
                "search query must be non-empty and limit must be between 1 and 200",
            )));
        }
        let session = self.session(request.session_id).await?;
        session.source.validate().await?;
        let progress = session.progress.read().await;
        let search_end = progress.indexed_rows;
        let complete = progress.complete;
        drop(progress);
        let mut cursor = request.cursor;
        let query = request.query.to_lowercase();
        let mut matches = Vec::new();
        while cursor < search_end && matches.len() < usize::from(request.limit) {
            if session.source.cancellation().is_cancelled() {
                return Err(ApplicationError::OperationCancelled);
            }
            let page = self
                .read_rows(ReadStructuredRowsRequestDto {
                    session_id: request.session_id,
                    start_row: cursor,
                    count: 200,
                })
                .await?;
            if page.rows.is_empty() {
                break;
            }
            for row in &page.rows {
                cursor = row.index.saturating_add(1);
                if row
                    .cells
                    .iter()
                    .any(|cell| cell.to_lowercase().contains(&query))
                {
                    matches.push(row.clone());
                    if matches.len() == usize::from(request.limit) {
                        break;
                    }
                }
            }
        }
        Ok(SearchStructuredRowsResponseDto {
            matches,
            next_cursor: (cursor < search_end || !complete).then_some(cursor),
            indexing_complete: complete,
        })
    }

    async fn session(&self, id: Uuid) -> Result<Arc<Session>, ApplicationError> {
        self.sessions.get(id).await
    }
}

pub(crate) async fn read_source_range(
    provider: &Arc<dyn FileSystemProvider>,
    entry: &EntryRef,
    random_access: bool,
    offset: u64,
    length: u64,
    cancellation: CancellationToken,
) -> Result<Vec<u8>, ApplicationError> {
    let reader = if random_access {
        provider
            .read_range(entry, offset, Some(length), cancellation.clone())
            .await
            .map_err(ApplicationError::from)?
    } else {
        let mut reader = provider
            .open_read(entry, cancellation.clone())
            .await
            .map_err(ApplicationError::from)?;
        let mut remaining = offset;
        let mut discard = [0_u8; 64 * 1024];
        while remaining > 0 {
            let amount = remaining.min(discard.len() as u64) as usize;
            let read = reader
                .read(&mut discard[..amount])
                .await
                .map_err(read_stream_error)?;
            if read == 0 {
                break;
            }
            remaining -= read as u64;
        }
        reader
    };
    let mut data = Vec::with_capacity(length.min(SAMPLE_BYTES) as usize);
    reader
        .take(length)
        .read_to_end(&mut data)
        .await
        .map_err(read_stream_error)?;
    Ok(data)
}

fn spawn_indexer(session: Arc<Session>, generation: u64) {
    tokio::spawn(async move {
        let result = session.reader.index(Arc::clone(&session), generation).await;
        if let Err(error) = result {
            let mut progress = session.progress.write().await;
            if !session.source.cancellation().is_cancelled()
                && session.configuration_generation.load(Ordering::Acquire) == generation
            {
                progress.warning = Some(
                    ViewerWarning::new(viewer_codes::INDEXING_FAILED, error.to_string())
                        .with_detail(error.to_string()),
                );
            }
        }
    });
}

async fn cached_rows(session: &Session, start: u64, count: u16) -> Option<Vec<StructuredRowDto>> {
    let sample = session.sample_rows.read().await;
    let end = start.saturating_add(u64::from(count));
    if end <= sample.len() as u64 {
        return Some(sample[start as usize..end as usize].to_vec());
    }
    drop(sample);
    session
        .hot_pages
        .lock()
        .await
        .iter()
        .find(|page| start >= page.start && end <= page.start + page.rows.len() as u64)
        .map(|page| {
            let relative = (start - page.start) as usize;
            page.rows[relative..relative + usize::from(count)].to_vec()
        })
}

async fn remember_page(session: &Session, start: u64, rows: Vec<StructuredRowDto>) {
    let mut pages = session.hot_pages.lock().await;
    pages.retain(|page| page.start != start);
    pages.push_front(HotPage { start, rows });
    pages.truncate(HOT_PAGE_LIMIT);
}

fn require_random_access(random_access: bool, target: &str) -> Result<(), ApplicationError> {
    if random_access {
        Ok(())
    } else {
        let code = if target == "row" {
            reason::SEQUENTIAL_ONLY_ROWS
        } else {
            reason::SEQUENTIAL_ONLY_JSON
        };
        Err(ApplicationError::from(Rejection::new(
            code,
            format!(
                "arbitrary {target} jumps are unavailable on this sequential-only provider; open the file externally for random access"
            ),
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn generated_dense_xlsx(rows: u32, columns: u32) -> Vec<u8> {
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let static_entries = [
            (
                "[Content_Types].xml",
                r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#,
            ),
            (
                "_rels/.rels",
                r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
            ),
            (
                "xl/workbook.xml",
                r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Dense" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
            ),
        ];
        for (name, data) in static_entries {
            archive.start_file(name, options).expect("start XLSX entry");
            archive
                .write_all(data.as_bytes())
                .expect("write XLSX entry");
        }
        archive
            .start_file("xl/worksheets/sheet1.xml", options)
            .expect("start worksheet");
        write!(
            archive,
            r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:{}{}"/><sheetData>"#,
            excel_column_name(columns - 1),
            rows
        )
        .expect("write worksheet header");
        for row in 1..=rows {
            write!(archive, r#"<row r="{row}">"#).expect("write row");
            for column in 0..columns {
                write!(
                    archive,
                    r#"<c r="{}{row}"><v>{}</v></c>"#,
                    excel_column_name(column),
                    u64::from(row) * u64::from(columns) + u64::from(column)
                )
                .expect("write cell");
            }
            archive.write_all(b"</row>").expect("finish row");
        }
        archive
            .write_all(b"</sheetData></worksheet>")
            .expect("finish worksheet");
        archive
            .finish()
            .expect("finish generated workbook")
            .into_inner()
    }

    #[test]
    fn detects_supported_dialects_outside_quoted_fields() {
        assert_eq!(detect_delimiter(b"a;b\n\"x,y\";z\n"), b';');
        assert_eq!(detect_delimiter(b"a\tb\n1\t2\n"), b'\t');
        assert_eq!(detect_delimiter(b"a|b\n1|2\n"), b'|');
    }

    #[test]
    fn json_lexer_keeps_multibyte_content_inside_one_string_span() {
        let input = br#"{"city":"Z\u00fcrich","ok":true}"#;
        let tokens = json_lexer::lex(input);
        assert!(
            tokens
                .iter()
                .any(|token| token.kind == fm_transport_dto::JsonTokenKindDto::Property)
        );
        assert!(
            tokens
                .iter()
                .any(|token| token.kind == fm_transport_dto::JsonTokenKindDto::Boolean)
        );
    }

    #[test]
    fn sequential_providers_report_an_explicit_jump_limitation() {
        assert!(require_random_access(true, "row").is_ok());
        let error = require_random_access(false, "row").expect_err("jump must be rejected");
        assert!(error.to_string().contains("sequential-only provider"));
    }

    #[test]
    fn spreadsheet_dimension_budgets_accept_boundaries_and_reject_the_next_value() {
        assert!(
            enforce_sheet_dimensions(
                "Boundary",
                WORKBOOK_ROWS_PER_SHEET,
                (WORKBOOK_DENSE_CELL_LIMIT / WORKBOOK_ROWS_PER_SHEET) as u32,
            )
            .is_ok()
        );
        assert!(
            enforce_sheet_dimensions("Rows", WORKBOOK_ROWS_PER_SHEET + 1, 1)
                .expect_err("row boundary must be enforced")
                .contains("row limit")
        );
        assert!(
            enforce_sheet_dimensions("Columns", 1, WORKBOOK_COLUMNS_PER_SHEET + 1)
                .expect_err("column boundary must be enforced")
                .contains("column limit")
        );
        assert!(
            enforce_sheet_dimensions(
                "Cells",
                WORKBOOK_DENSE_CELL_LIMIT / u64::from(WORKBOOK_COLUMNS_PER_SHEET) + 1,
                WORKBOOK_COLUMNS_PER_SHEET,
            )
            .expect_err("cell boundary must be enforced")
            .contains("materialization limit")
        );
    }

    #[test]
    fn spreadsheet_scalar_budgets_accept_each_boundary_and_reject_the_next_value() {
        let budgets = [
            ("source bytes", WORKBOOK_SOURCE_BYTES),
            ("expanded bytes", WORKBOOK_EXPANDED_BYTES),
            ("archive entries", WORKBOOK_ENTRY_LIMIT as u64),
            ("sheet count", WORKBOOK_SHEET_LIMIT as u64),
            ("non-empty cells", WORKBOOK_NON_EMPTY_CELL_LIMIT as u64),
            ("string bytes", WORKBOOK_STRING_BYTES as u64),
            ("image bytes", WORKBOOK_IMAGE_BYTES),
            ("total image bytes", WORKBOOK_TOTAL_IMAGE_BYTES),
        ];
        for (name, limit) in budgets {
            assert!(ensure_at_most(limit, limit, name).is_ok(), "{name}");
            assert!(
                ensure_at_most(limit + 1, limit, name)
                    .expect_err("next value must exceed the budget")
                    .contains(name),
                "{name}"
            );
        }
    }

    #[test]
    fn xlsx_preflight_rejects_adversarial_declared_dimensions() {
        assert_eq!(
            worksheet_declared_dimensions(r#"<worksheet><dimension ref="A1:B9"/></worksheet>"#)
                .expect("valid dimension"),
            Some((9, 2))
        );
        let inflated = format!(
            r#"<worksheet><dimension ref="A1:A{}"/></worksheet>"#,
            WORKBOOK_ROWS_PER_SHEET + 1
        );
        let (rows, columns) = worksheet_declared_dimensions(&inflated)
            .expect("valid but inflated dimension")
            .expect("dimension present");
        assert!(enforce_sheet_dimensions("sheet.xml", rows, columns).is_err());
    }

    #[test]
    #[ignore = "explicit peak-RSS probe for task 0172 spreadsheet budgets"]
    fn generated_dense_workbook_peak_memory_probe() {
        let bytes = generated_dense_xlsx(20_000, 20);
        assert!(bytes.len() as u64 <= WORKBOOK_SOURCE_BYTES);
        let workbook = parse_spreadsheet(bytes).expect("generated workbook fits every budget");
        assert_eq!(workbook.sheets[0].metadata.row_count, 20_000);
        assert_eq!(workbook.sheets[0].metadata.column_count, 20);
        assert_eq!(workbook.sheets[0].rows.len(), 20_000);
    }

    #[tokio::test]
    async fn csv_parser_accepts_flexible_rows_and_rejects_invalid_utf8() {
        let (_, rows, _) = parse_initial_delimited_rows(
            b"a,b\n1\n2,3,4\n",
            b',',
            StructuredHeaderModeDto::FirstRow,
        )
        .await
        .expect("flexible records are valid CSV");
        assert_eq!(rows[0].cells, ["1"]);
        assert_eq!(rows[1].cells, ["2", "3", "4"]);

        let malformed =
            parse_initial_delimited_rows(b"a,b\n1,\xff\n", b',', StructuredHeaderModeDto::FirstRow)
                .await;
        assert!(matches!(
            malformed,
            Err(ApplicationError::InvalidRequest(_) | ApplicationError::Rejected(_))
        ));
    }

    #[tokio::test]
    async fn refuses_opens_beyond_the_session_cap_until_one_is_closed() {
        let directory = tempfile::tempdir().expect("create temp directory");
        let path = directory.path().join("rows.csv");
        std::fs::write(&path, "a,b\n1,2\n").expect("write fixture");
        let mut providers = ProviderRegistry::new();
        providers.register(Arc::new(fm_vfs_local::LocalFileSystemProvider::new()));
        let service = StructuredViewService::new(providers);
        let request = || OpenStructuredViewRequestDto {
            location: Location::from_native_path(&path)
                .expect("fixture path must be a location")
                .into(),
            format: StructuredViewFormatDto::Csv,
            delimiter: None,
            header_mode: StructuredHeaderModeDto::Auto,
        };

        let mut opened = Vec::new();
        for _ in 0..MAX_SESSIONS {
            opened.push(service.open(request()).await.expect("open under the cap"));
        }
        assert!(service.open(request()).await.is_err());

        service
            .close(StructuredViewSessionRequestDto {
                session_id: opened[0].session_id,
            })
            .await
            .expect("close");
        // The closed session's slot frees once its background indexer lets go of it.
        let mut reopened = false;
        for _ in 0..100 {
            if service.open(request()).await.is_ok() {
                reopened = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(reopened, "a slot is free after close");
    }

    fn service_with_file(
        name: &str,
        contents: &str,
    ) -> (tempfile::TempDir, StructuredViewService, Location) {
        let directory = tempfile::tempdir().expect("create temp directory");
        let path = directory.path().join(name);
        std::fs::write(&path, contents).expect("write fixture");
        let mut providers = ProviderRegistry::new();
        providers.register(Arc::new(fm_vfs_local::LocalFileSystemProvider::new()));
        let location = Location::from_native_path(&path).expect("fixture path is a location");
        (directory, StructuredViewService::new(providers), location)
    }

    async fn open_view(
        service: &StructuredViewService,
        location: &Location,
        format: StructuredViewFormatDto,
    ) -> OpenStructuredViewResponseDto {
        service
            .open(OpenStructuredViewRequestDto {
                location: location.clone().into(),
                format,
                delimiter: None,
                header_mode: StructuredHeaderModeDto::Auto,
            })
            .await
            .expect("open structured view")
    }

    async fn wait_until_indexed(service: &StructuredViewService, session_id: Uuid) {
        for _ in 0..200 {
            let status = service
                .status(StructuredViewSessionRequestDto { session_id })
                .await
                .expect("status");
            if status.indexing_complete {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("indexing did not finish");
    }

    async fn rows(
        service: &StructuredViewService,
        session_id: Uuid,
        start_row: u64,
        count: u16,
    ) -> Vec<StructuredRowDto> {
        service
            .read_rows(ReadStructuredRowsRequestDto {
                session_id,
                start_row,
                count,
            })
            .await
            .expect("read rows")
            .rows
    }

    fn numbered_lines(count: u32, make: impl Fn(u32) -> String) -> String {
        (0..count).map(|n| make(n) + "\n").collect()
    }

    #[tokio::test]
    async fn delimited_files_open_index_and_serve_rows_past_the_sample() {
        let contents = format!(
            "name,value\n{}",
            numbered_lines(500, |n| format!("row{n},{n}"))
        );
        let (_dir, service, location) = service_with_file("rows.csv", &contents);
        let opened = open_view(&service, &location, StructuredViewFormatDto::Csv).await;
        assert_eq!(opened.kind, StructuredViewKindDto::Table);
        assert_eq!(opened.headers, ["name", "value"]);
        assert_eq!(opened.delimiter.as_deref(), Some(","));
        wait_until_indexed(&service, opened.session_id).await;

        let page = rows(&service, opened.session_id, 300, 2).await;
        assert_eq!(page[0].cells, ["row300", "300"]);
        assert_eq!(page[1].index, 301);
    }

    #[tokio::test]
    async fn tab_separated_files_default_to_a_tab_delimiter() {
        let (_dir, service, location) = service_with_file("rows.tsv", "a\tb\n1\t2\n");
        let opened = open_view(&service, &location, StructuredViewFormatDto::Tsv).await;
        assert_eq!(opened.delimiter.as_deref(), Some("\t"));
        assert_eq!(opened.rows[0].cells, ["1", "2"]);
    }

    #[tokio::test]
    async fn ndjson_files_open_as_one_cell_rows_and_count_lines() {
        let contents = numbered_lines(400, |n| format!(r#"{{"n":{n}}}"#));
        let (_dir, service, location) = service_with_file("rows.ndjson", &contents);
        let opened = open_view(&service, &location, StructuredViewFormatDto::Ndjson).await;
        assert_eq!(opened.headers, ["JSON object"]);
        wait_until_indexed(&service, opened.session_id).await;

        let page = rows(&service, opened.session_id, 399, 1).await;
        assert_eq!(page[0].cells, [r#"{"n":399}"#]);
        let status = service
            .status(StructuredViewSessionRequestDto {
                session_id: opened.session_id,
            })
            .await
            .expect("status");
        assert_eq!(status.total_rows, Some(400));
    }

    #[tokio::test]
    async fn json_text_serves_windows_but_not_rows() {
        let (_dir, service, location) = service_with_file("doc.json", r#"{"a":[1,2,3]}"#);
        let opened = open_view(&service, &location, StructuredViewFormatDto::Json).await;
        assert_eq!(opened.kind, StructuredViewKindDto::JsonText);
        wait_until_indexed(&service, opened.session_id).await;

        let window = service
            .read_json_window(ReadStructuredJsonWindowRequestDto {
                session_id: opened.session_id,
                offset: 0,
                length: 64,
            })
            .await
            .expect("read window");
        assert_eq!(window.data, br#"{"a":[1,2,3]}"#);
        assert!(window.eof);
        let denied = service
            .read_rows(ReadStructuredRowsRequestDto {
                session_id: opened.session_id,
                start_row: 0,
                count: 1,
            })
            .await;
        assert!(denied.is_err());
    }

    #[tokio::test]
    async fn only_delimited_views_accept_delimiter_updates() {
        let (_dir, service, location) = service_with_file("rows.ndjson", "{}\n");
        let opened = open_view(&service, &location, StructuredViewFormatDto::Ndjson).await;
        let rejected = service
            .update(UpdateStructuredViewRequestDto {
                session_id: opened.session_id,
                delimiter: Some(";".to_owned()),
                header_mode: None,
                selected_sheet: None,
            })
            .await;
        assert!(rejected.is_err());
    }

    #[test]
    fn initial_ndjson_rows_come_straight_from_the_sample_bytes() {
        let (headers, rows) = parse_initial_ndjson_rows(b"{\"a\":1}\n{\"a\":2}\n");
        assert_eq!(headers, ["JSON object"]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].cells, [r#"{"a":2}"#]);
    }
}
