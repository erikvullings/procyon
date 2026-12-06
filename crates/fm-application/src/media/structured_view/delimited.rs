//! CSV/TSV and other delimited text (task 0100): dialect detection, record parsing and indexing.

use super::*;

pub(super) struct DelimitedSource;

#[async_trait]
impl StructuredSource for DelimitedSource {
    async fn open(
        &self,
        context: &SourceContext<'_>,
        request: &OpenStructuredViewRequestDto,
    ) -> Result<OpenedView, ApplicationError> {
        let sample = read_source_range(
            context.provider,
            context.entry,
            context.random_access,
            0,
            context.source_bytes.min(SAMPLE_BYTES),
            context.cancellation.clone(),
        )
        .await?;
        let delimiter = match &request.delimiter {
            Some(value) => parse_delimiter(value)?,
            None if request.format == StructuredViewFormatDto::Tsv => b'\t',
            None => detect_delimiter(&sample),
        };
        let (headers, rows, has_header) =
            parse_initial_delimited_rows(&sample, delimiter, request.header_mode).await?;
        let progress = Progress::started(
            u64::try_from(sample.len()).unwrap_or(u64::MAX),
            u64::try_from(rows.len()).unwrap_or(u64::MAX),
        );
        Ok(OpenedView {
            kind: StructuredViewKindDto::Table,
            warning: None,
            delimiter: Some(delimiter),
            has_header,
            headers,
            rows,
            sheets: Vec::new(),
            selected_sheet: None,
            workbook: None,
            progress,
        })
    }

    async fn index(&self, session: Arc<Session>, generation: u64) -> Result<(), ApplicationError> {
        index_delimited(session, generation).await
    }

    async fn read_rows(
        &self,
        session: &Session,
        start: u64,
        count: u16,
    ) -> Result<Vec<StructuredRowDto>, ApplicationError> {
        read_delimited_rows(session, start, count).await
    }

    async fn update(
        &self,
        session: &Arc<Session>,
        request: UpdateStructuredViewRequestDto,
    ) -> Result<OpenStructuredViewResponseDto, ApplicationError> {
        let delimiter = match request.delimiter {
            Some(value) => Some(parse_delimiter(&value)?),
            None => *session.delimiter.read().await,
        };
        let header_mode = request
            .header_mode
            .unwrap_or(*session.header_mode.read().await);
        let sample = read_source_range(
            session.source.provider(),
            session.source.entry(),
            session.random_access,
            0,
            session.source_bytes.min(SAMPLE_BYTES),
            session.source.cancellation().child_token(),
        )
        .await?;
        let (headers, rows, has_header) = parse_initial_delimited_rows(
            &sample,
            delimiter.expect("CSV session delimiter"),
            header_mode,
        )
        .await?;
        *session.delimiter.write().await = delimiter;
        *session.header_mode.write().await = header_mode;
        *session.has_header.write().await = has_header;
        *session.headers.write().await = headers.clone();
        *session.sample_rows.write().await = rows.clone();
        session.hot_pages.lock().await.clear();
        let generation = session
            .configuration_generation
            .fetch_add(1, Ordering::AcqRel)
            .saturating_add(1);
        {
            let mut progress = session.progress.write().await;
            *progress = Progress {
                indexed_bytes: u64::try_from(sample.len()).unwrap_or(u64::MAX),
                indexed_rows: u64::try_from(rows.len()).unwrap_or(u64::MAX),
                checkpoints: vec![CsvCheckpoint { row: 0, byte: 0 }],
                ..Progress::default()
            };
        }
        spawn_indexer(Arc::clone(session), generation);
        let progress = session.progress.read().await;
        Ok(OpenStructuredViewResponseDto {
            session_id: request.session_id,
            kind: session.kind,
            source_revision: session.source.revision().to_owned(),
            source_bytes: session.source_bytes,
            random_access: session.random_access,
            delimiter: delimiter.map(|value| char::from(value).to_string()),
            header_mode,
            headers,
            rows,
            sheets: Vec::new(),
            selected_sheet: None,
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
}

pub(super) fn parse_delimiter(value: &str) -> Result<u8, ApplicationError> {
    let bytes = value.as_bytes();
    if bytes.len() != 1 || !matches!(bytes[0], b',' | b';' | b'\t' | b'|') {
        return Err(ApplicationError::from(Rejection::new(
            reason::DELIMITER_INVALID,
            "delimiter must be one of comma, semicolon, tab, or pipe",
        )));
    }
    Ok(bytes[0])
}

pub(super) fn detect_delimiter(sample: &[u8]) -> u8 {
    let sample = sample.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(sample);
    let mut scores = [(b',', 0_u32), (b';', 0), (b'\t', 0), (b'|', 0)];
    let mut quoted = false;
    let mut records = 0_u8;
    let mut index = 0;
    while index < sample.len() && records < 20 {
        match sample[index] {
            b'"' if quoted && sample.get(index + 1) == Some(&b'"') => index += 1,
            b'"' => quoted = !quoted,
            b'\n' if !quoted => records += 1,
            byte if !quoted => {
                if let Some((_, score)) =
                    scores.iter_mut().find(|(candidate, _)| *candidate == byte)
                {
                    *score += 1;
                }
            }
            _ => {}
        }
        index += 1;
    }
    scores
        .into_iter()
        .max_by_key(|(_, score)| *score)
        .map(|(delimiter, _)| delimiter)
        .unwrap_or(b',')
}

pub(super) async fn parse_initial_delimited_rows(
    sample: &[u8],
    delimiter: u8,
    header_mode: StructuredHeaderModeDto,
) -> Result<(Vec<String>, Vec<StructuredRowDto>, bool), ApplicationError> {
    let sample = sample.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(sample);
    let reader: ProviderReadStream = Box::pin(Cursor::new(sample.to_vec()));
    let records = parse_delimited_records(reader, delimiter, INITIAL_ROWS + 1).await?;
    let use_header = match header_mode {
        StructuredHeaderModeDto::FirstRow => true,
        StructuredHeaderModeDto::None => false,
        StructuredHeaderModeDto::Auto => records.first().is_some_and(|row| looks_like_header(row)),
    };
    let headers = use_header
        .then(|| records.first().cloned())
        .flatten()
        .unwrap_or_default();
    let start = usize::from(use_header);
    let rows = records
        .into_iter()
        .skip(start)
        .take(INITIAL_ROWS)
        .enumerate()
        .map(|(index, cells)| StructuredRowDto {
            index: index as u64,
            cells,
            cell_details: Vec::new(),
        })
        .collect();
    Ok((headers, rows, use_header))
}

pub(super) fn looks_like_header(row: &[String]) -> bool {
    !row.is_empty()
        && row.iter().all(|cell| !cell.trim().is_empty())
        && row.iter().any(|cell| cell.chars().any(char::is_alphabetic))
        && row.iter().all(|cell| cell.parse::<f64>().is_err())
}

pub(super) async fn parse_delimited_records(
    reader: ProviderReadStream,
    delimiter: u8,
    limit: usize,
) -> Result<Vec<Vec<String>>, ApplicationError> {
    let mut parser = AsyncReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .create_reader(reader);
    let mut stream = parser.records();
    let mut rows = Vec::with_capacity(limit.min(INITIAL_ROWS + 1));
    while rows.len() < limit {
        let Some(record) = stream.next().await else {
            break;
        };
        let record = record.map_err(|_| {
            ApplicationError::from(Rejection::new(
                reason::DELIMITED_MALFORMED,
                "the delimited file contains invalid UTF-8 or malformed quoting",
            ))
        })?;
        rows.push(record.iter().map(ToOwned::to_owned).collect());
    }
    Ok(rows)
}

pub(super) async fn index_delimited(
    session: Arc<Session>,
    generation: u64,
) -> Result<(), ApplicationError> {
    let reader = session
        .source
        .provider()
        .open_read(
            session.source.entry(),
            session.source.cancellation().child_token(),
        )
        .await
        .map_err(ApplicationError::from)?;
    let delimiter = session.delimiter.read().await.expect("CSV delimiter");
    let header_rows = u64::from(*session.has_header.read().await);
    let mut parser = AsyncReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .create_reader(reader);
    let mut records = parser.byte_records();
    let mut physical_row = 0_u64;
    while let Some(record) = records.next().await {
        if session.source.cancellation().is_cancelled()
            || session.configuration_generation.load(Ordering::Acquire) != generation
        {
            return Err(ApplicationError::OperationCancelled);
        }
        let record = record.map_err(|_| {
            ApplicationError::from(Rejection::new(
                reason::CSV_MALFORMED_RECORD,
                "CSV indexing stopped at a malformed record",
            ))
        })?;
        let data_row = physical_row.saturating_sub(header_rows);
        let byte = record.position().map_or(0, csv_async::Position::byte);
        let mut progress = session.progress.write().await;
        progress.indexed_bytes = byte;
        progress.indexed_rows = physical_row.saturating_add(1).saturating_sub(header_rows);
        if physical_row >= header_rows && data_row.is_multiple_of(SPARSE_ROW_STRIDE) {
            progress.checkpoints.push(CsvCheckpoint {
                row: data_row,
                byte,
            });
        }
        drop(progress);
        physical_row = physical_row.saturating_add(1);
    }
    let mut progress = session.progress.write().await;
    progress.indexed_bytes = session.source_bytes;
    progress.indexed_rows = physical_row.saturating_sub(header_rows);
    progress.total_rows = Some(progress.indexed_rows);
    progress.complete = true;
    Ok(())
}

pub(super) async fn read_delimited_rows(
    session: &Session,
    start: u64,
    count: u16,
) -> Result<Vec<StructuredRowDto>, ApplicationError> {
    require_random_access(session.random_access, "row")?;
    let checkpoint = {
        let progress = session.progress.read().await;
        progress
            .checkpoints
            .iter()
            .rev()
            .find(|checkpoint| checkpoint.row <= start)
            .copied()
            .unwrap_or(CsvCheckpoint { row: 0, byte: 0 })
    };
    let mut reader = session
        .source
        .provider()
        .read_range(
            session.source.entry(),
            checkpoint.byte,
            None,
            session.source.cancellation().child_token(),
        )
        .await
        .map_err(ApplicationError::from)?;
    if checkpoint.byte == 0 {
        let mut bom = [0_u8; 3];
        let read = reader.read(&mut bom).await.map_err(read_stream_error)?;
        if read != 3 || bom != [0xef, 0xbb, 0xbf] {
            reader = session
                .source
                .provider()
                .read_range(
                    session.source.entry(),
                    0,
                    None,
                    session.source.cancellation().child_token(),
                )
                .await
                .map_err(ApplicationError::from)?;
        }
    }
    let delimiter = session.delimiter.read().await.expect("CSV delimiter");
    let skip_header = checkpoint.row == 0
        && checkpoint.byte == 0
        && *session.header_mode.read().await != StructuredHeaderModeDto::None;
    let records = parse_delimited_records(
        reader,
        delimiter,
        (start - checkpoint.row) as usize + usize::from(count) + usize::from(skip_header),
    )
    .await?;
    let skip = (start - checkpoint.row) as usize + usize::from(skip_header);
    Ok(records
        .into_iter()
        .skip(skip)
        .take(usize::from(count))
        .enumerate()
        .map(|(offset, cells)| StructuredRowDto {
            index: start + offset as u64,
            cells,
            cell_details: Vec::new(),
        })
        .collect())
}
