//! JSON text and NDJSON (task 0100): lexer checkpoints, line indexing and window reads.

use super::*;

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct JsonLexerState {
    pub(super) in_string: bool,
    pub(super) escaped: bool,
    pub(super) depth: u32,
    pub(super) line: u64,
}

impl JsonLexerState {
    pub(super) fn advance(&mut self, byte: u8) {
        if !self.in_string {
            match byte {
                b'"' => self.in_string = true,
                b'{' | b'[' => self.depth = self.depth.saturating_add(1),
                b'}' | b']' => self.depth = self.depth.saturating_sub(1),
                b'\n' => self.line = self.line.saturating_add(1),
                _ => {}
            }
            return;
        }
        if self.escaped {
            self.escaped = false;
        } else if byte == b'\\' {
            self.escaped = true;
        } else if byte == b'"' {
            self.in_string = false;
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct JsonCheckpoint {
    pub(super) byte: u64,
    pub(super) state: JsonLexerState,
}

pub(super) struct NdjsonSource;
pub(super) struct JsonSource;

#[async_trait]
impl StructuredSource for NdjsonSource {
    async fn open(
        &self,
        context: &SourceContext<'_>,
        _request: &OpenStructuredViewRequestDto,
    ) -> Result<OpenedView, ApplicationError> {
        let sample = read_sample(context).await?;
        let (headers, rows) = parse_initial_ndjson_rows(&sample);
        let progress = Progress::started(
            u64::try_from(sample.len()).unwrap_or(u64::MAX),
            u64::try_from(rows.len()).unwrap_or(u64::MAX),
        );
        Ok(OpenedView {
            kind: StructuredViewKindDto::Table,
            warning: None,
            delimiter: None,
            has_header: true,
            headers,
            rows,
            sheets: Vec::new(),
            selected_sheet: None,
            workbook: None,
            progress,
        })
    }

    async fn index(&self, session: Arc<Session>, _generation: u64) -> Result<(), ApplicationError> {
        index_lines_or_bytes(session, true).await
    }

    async fn read_rows(
        &self,
        session: &Session,
        start: u64,
        count: u16,
    ) -> Result<Vec<StructuredRowDto>, ApplicationError> {
        require_random_access(session.random_access, "row")?;
        read_ndjson_rows(session, start, count).await
    }
}

#[async_trait]
impl StructuredSource for JsonSource {
    async fn open(
        &self,
        context: &SourceContext<'_>,
        _request: &OpenStructuredViewRequestDto,
    ) -> Result<OpenedView, ApplicationError> {
        let sample = read_sample(context).await?;
        Ok(OpenedView {
            kind: StructuredViewKindDto::JsonText,
            warning: None,
            delimiter: None,
            has_header: false,
            headers: Vec::new(),
            rows: Vec::new(),
            sheets: Vec::new(),
            selected_sheet: None,
            workbook: None,
            progress: Progress::started(u64::try_from(sample.len()).unwrap_or(u64::MAX), 0),
        })
    }

    async fn index(&self, session: Arc<Session>, _generation: u64) -> Result<(), ApplicationError> {
        index_json(session).await
    }

    async fn read_rows(
        &self,
        _session: &Session,
        _start: u64,
        _count: u16,
    ) -> Result<Vec<StructuredRowDto>, ApplicationError> {
        Err(ApplicationError::from(Rejection::new(
            reason::NO_TABLE_ROWS,
            "this session does not expose table rows",
        )))
    }
}

pub(super) async fn read_sample(context: &SourceContext<'_>) -> Result<Vec<u8>, ApplicationError> {
    read_source_range(
        context.provider,
        context.entry,
        context.random_access,
        0,
        context.source_bytes.min(SAMPLE_BYTES),
        context.cancellation.clone(),
    )
    .await
}

/// Reads one window of the JSON text, with lexer tokens, from the nearest checkpoint.
pub(super) async fn read_window(
    session: &Session,
    request: ReadStructuredJsonWindowRequestDto,
) -> Result<ReadStructuredJsonWindowResponseDto, ApplicationError> {
    if request.length == 0 || u64::from(request.length) > SAMPLE_BYTES {
        return Err(ApplicationError::from(
            Rejection::new(
                reason::JSON_WINDOW_RANGE,
                format!("JSON window length must be between 1 and {SAMPLE_BYTES} bytes"),
            )
            .with("maxBytes", SAMPLE_BYTES),
        ));
    }
    if request.offset > 0 {
        require_random_access(session.random_access, "JSON window")?;
    }
    let (checkpoint, indexed_bytes, indexing_complete) = {
        let progress = session.progress.read().await;
        (
            progress
                .json_checkpoints
                .iter()
                .rev()
                .find(|checkpoint| checkpoint.byte <= request.offset)
                .copied()
                .unwrap_or(JsonCheckpoint {
                    byte: 0,
                    state: JsonLexerState::default(),
                }),
            progress.indexed_bytes,
            progress.complete,
        )
    };
    if request.offset > indexed_bytes && !indexing_complete {
        return Err(ApplicationError::from(Rejection::new(
            reason::JSON_WINDOW_NOT_INDEXED,
            "the requested JSON window has not been indexed yet",
        )));
    }
    let prefix = request.offset.saturating_sub(checkpoint.byte);
    let read_length = prefix
        .saturating_add(u64::from(request.length))
        .saturating_add(4);
    let scanned = read_source_range(
        session.source.provider(),
        session.source.entry(),
        session.random_access,
        checkpoint.byte,
        read_length,
        session.source.cancellation().child_token(),
    )
    .await?;
    let mut visible_start = usize::try_from(prefix)
        .unwrap_or(usize::MAX)
        .min(scanned.len());
    while scanned
        .get(visible_start)
        .is_some_and(|byte| byte & 0b1100_0000 == 0b1000_0000)
    {
        visible_start += 1;
    }
    let mut visible_end = visible_start
        .saturating_add(request.length as usize)
        .min(scanned.len());
    while visible_end > visible_start
        && visible_end < scanned.len()
        && scanned
            .get(visible_end)
            .is_some_and(|byte| byte & 0b1100_0000 == 0b1000_0000)
    {
        visible_end = visible_end.saturating_sub(1);
    }
    let mut state = checkpoint.state;
    for byte in &scanned[..visible_start] {
        state.advance(*byte);
    }
    let data = scanned[visible_start..visible_end].to_vec();
    let tokens = json_lexer::lex_with_state(&data, state);
    let offset = checkpoint.byte.saturating_add(visible_start as u64);
    Ok(ReadStructuredJsonWindowResponseDto {
        eof: offset.saturating_add(data.len() as u64) >= session.source_bytes,
        data,
        offset,
        tokens,
    })
}

pub(super) fn parse_initial_ndjson_rows(sample: &[u8]) -> (Vec<String>, Vec<StructuredRowDto>) {
    let rows = String::from_utf8_lossy(sample)
        .lines()
        .take(INITIAL_ROWS)
        .enumerate()
        .map(|(index, value)| StructuredRowDto {
            index: index as u64,
            cells: vec![value.to_owned()],
            cell_details: Vec::new(),
        })
        .collect();
    (vec!["JSON object".to_owned()], rows)
}

pub(super) async fn index_json(session: Arc<Session>) -> Result<(), ApplicationError> {
    let mut reader = session
        .source
        .provider()
        .open_read(
            session.source.entry(),
            session.source.cancellation().child_token(),
        )
        .await
        .map_err(ApplicationError::from)?;
    let mut buffer = vec![0_u8; 64 * 1024];
    let mut bytes = 0_u64;
    let mut state = JsonLexerState::default();
    loop {
        if session.source.cancellation().is_cancelled() {
            return Err(ApplicationError::OperationCancelled);
        }
        let read = reader.read(&mut buffer).await.map_err(read_stream_error)?;
        if read == 0 {
            break;
        }
        let mut checkpoints = Vec::new();
        for (index, byte) in buffer[..read].iter().copied().enumerate() {
            let absolute = bytes.saturating_add(index as u64);
            if absolute > 0 && absolute.is_multiple_of(JSON_CHECKPOINT_STRIDE) {
                checkpoints.push(JsonCheckpoint {
                    byte: absolute,
                    state,
                });
            }
            state.advance(byte);
        }
        bytes = bytes.saturating_add(read as u64);
        let mut progress = session.progress.write().await;
        progress.indexed_bytes = bytes;
        progress.json_checkpoints.extend(checkpoints);
    }
    let mut progress = session.progress.write().await;
    progress.indexed_bytes = session.source_bytes;
    progress.complete = true;
    Ok(())
}

pub(super) async fn index_lines_or_bytes(
    session: Arc<Session>,
    count_lines: bool,
) -> Result<(), ApplicationError> {
    let mut reader = session
        .source
        .provider()
        .open_read(
            session.source.entry(),
            session.source.cancellation().child_token(),
        )
        .await
        .map_err(ApplicationError::from)?;
    let mut buffer = vec![0_u8; 64 * 1024];
    let mut bytes = 0_u64;
    let mut rows = 0_u64;
    loop {
        if session.source.cancellation().is_cancelled() {
            return Err(ApplicationError::OperationCancelled);
        }
        let read = reader.read(&mut buffer).await.map_err(read_stream_error)?;
        if read == 0 {
            break;
        }
        if count_lines {
            let chunk_start = bytes;
            let mut checkpoints = Vec::new();
            for (index, byte) in buffer[..read].iter().enumerate() {
                if *byte == b'\n' {
                    rows = rows.saturating_add(1);
                    if rows.is_multiple_of(SPARSE_ROW_STRIDE) {
                        checkpoints.push(CsvCheckpoint {
                            row: rows,
                            byte: chunk_start.saturating_add(index as u64).saturating_add(1),
                        });
                    }
                }
            }
            if !checkpoints.is_empty() {
                session
                    .progress
                    .write()
                    .await
                    .checkpoints
                    .extend(checkpoints);
            }
        }
        bytes = bytes.saturating_add(read as u64);
        let mut progress = session.progress.write().await;
        progress.indexed_bytes = bytes;
        progress.indexed_rows = rows;
    }
    let mut progress = session.progress.write().await;
    progress.indexed_bytes = session.source_bytes;
    progress.indexed_rows = rows;
    progress.total_rows = count_lines.then_some(rows);
    progress.complete = true;
    Ok(())
}

pub(super) async fn read_ndjson_rows(
    session: &Session,
    start: u64,
    count: u16,
) -> Result<Vec<StructuredRowDto>, ApplicationError> {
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
    let reader = session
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
    let mut lines = BufReader::new(reader).lines();
    let mut current = checkpoint.row;
    let mut rows = Vec::with_capacity(usize::from(count));
    while let Some(line) = lines.next_line().await.map_err(read_stream_error)? {
        if current >= start && rows.len() < usize::from(count) {
            rows.push(StructuredRowDto {
                index: current,
                cells: vec![line],
                cell_details: Vec::new(),
            });
        }
        current = current.saturating_add(1);
        if rows.len() == usize::from(count) {
            break;
        }
    }
    Ok(rows)
}

pub(crate) mod json_lexer {
    use super::JsonLexerState;
    use fm_transport_dto::{JsonTokenKindDto, JsonTokenSpanDto};

    #[cfg(test)]
    pub(crate) fn lex(data: &[u8]) -> Vec<JsonTokenSpanDto> {
        lex_with_state(data, JsonLexerState::default())
    }

    pub(super) fn lex_with_state(data: &[u8], mut state: JsonLexerState) -> Vec<JsonTokenSpanDto> {
        let mut tokens = Vec::new();
        let mut index = 0;
        if state.in_string {
            while index < data.len() && state.in_string {
                state.advance(data[index]);
                index += 1;
            }
            tokens.push(JsonTokenSpanDto {
                kind: JsonTokenKindDto::String,
                start: 0,
                length: index as u32,
            });
        }
        while index < data.len() {
            let start = index;
            let kind = match data[index] {
                b' ' | b'\t' | b'\r' | b'\n' => {
                    index += 1;
                    continue;
                }
                b'{' | b'}' | b'[' | b']' | b':' | b',' => {
                    index += 1;
                    JsonTokenKindDto::Punctuation
                }
                b'"' => {
                    index += 1;
                    let mut escaped = false;
                    while index < data.len() {
                        let byte = data[index];
                        index += 1;
                        if escaped {
                            escaped = false;
                        } else if byte == b'\\' {
                            escaped = true;
                        } else if byte == b'"' {
                            break;
                        }
                    }
                    let mut lookahead = index;
                    while data.get(lookahead).is_some_and(u8::is_ascii_whitespace) {
                        lookahead += 1;
                    }
                    if data.get(lookahead) == Some(&b':') {
                        JsonTokenKindDto::Property
                    } else {
                        JsonTokenKindDto::String
                    }
                }
                b'-' | b'0'..=b'9' => {
                    index += 1;
                    while data.get(index).is_some_and(|byte| {
                        matches!(byte, b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-')
                    }) {
                        index += 1;
                    }
                    JsonTokenKindDto::Number
                }
                _ if data[start..].starts_with(b"true") || data[start..].starts_with(b"false") => {
                    index += if data[start..].starts_with(b"true") {
                        4
                    } else {
                        5
                    };
                    JsonTokenKindDto::Boolean
                }
                _ if data[start..].starts_with(b"null") => {
                    index += 4;
                    JsonTokenKindDto::Null
                }
                _ => {
                    index += 1;
                    JsonTokenKindDto::Invalid
                }
            };
            tokens.push(JsonTokenSpanDto {
                kind,
                start: start as u32,
                length: (index - start) as u32,
            });
        }
        tokens
    }
}
