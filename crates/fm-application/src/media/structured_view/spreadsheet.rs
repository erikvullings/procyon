//! Spreadsheet workbooks (task 0100): bounded load, ZIP preflight and the worksheet reader.

use super::*;

/// Spreadsheet budgets bound both parser input and retained application state.
pub(crate) const WORKBOOK_SOURCE_BYTES: u64 = 16 * 1024 * 1024;
pub(super) const WORKBOOK_EXPANDED_BYTES: u64 = 64 * 1024 * 1024;
pub(super) const WORKBOOK_ENTRY_LIMIT: usize = 4_096;
pub(super) const WORKBOOK_SHEET_LIMIT: usize = 64;
pub(super) const WORKBOOK_ROWS_PER_SHEET: u64 = 100_000;
pub(super) const WORKBOOK_COLUMNS_PER_SHEET: u32 = 2_048;
pub(super) const WORKBOOK_DENSE_CELL_LIMIT: u64 = 500_000;
pub(super) const WORKBOOK_NON_EMPTY_CELL_LIMIT: usize = 400_000;
pub(super) const WORKBOOK_STRING_BYTES: usize = 64 * 1024;
pub(super) const WORKBOOK_IMAGE_BYTES: u64 = 8 * 1024 * 1024;
pub(super) const WORKBOOK_TOTAL_IMAGE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug)]
pub(super) struct SpreadsheetSheet {
    pub(super) metadata: StructuredSheetDto,
    pub(super) rows: BTreeMap<u64, StructuredRowDto>,
}

#[derive(Debug)]
pub(super) struct SpreadsheetWorkbook {
    pub(super) sheets: Vec<SpreadsheetSheet>,
    pub(super) selected: usize,
}

pub(super) struct SpreadsheetSource;

#[async_trait]
impl StructuredSource for SpreadsheetSource {
    async fn open(
        &self,
        context: &SourceContext<'_>,
        _request: &OpenStructuredViewRequestDto,
    ) -> Result<OpenedView, ApplicationError> {
        let loaded = load_spreadsheet(
            context.provider,
            context.entry,
            context.random_access,
            context.source_bytes,
            context.cancellation.child_token(),
        )
        .await;
        Ok(match loaded {
            Ok(workbook) => {
                let selected = &workbook.sheets[workbook.selected];
                let row_count = selected.metadata.row_count;
                let headers = spreadsheet_headers(selected.metadata.column_count);
                let rows = spreadsheet_page(selected, 0, INITIAL_ROWS as u16);
                let selected_sheet = Some(selected.metadata.name.clone());
                let sheets = workbook
                    .sheets
                    .iter()
                    .map(|sheet| sheet.metadata.clone())
                    .collect();
                OpenedView {
                    kind: StructuredViewKindDto::Table,
                    warning: None,
                    delimiter: None,
                    has_header: false,
                    headers,
                    rows,
                    sheets,
                    selected_sheet,
                    workbook: Some(workbook),
                    progress: Progress {
                        complete: true,
                        total_rows: Some(row_count),
                        ..Progress::started(context.source_bytes, row_count)
                    },
                }
            }
            Err(limit) => {
                let warning = ViewerWarning::new(
                    viewer_codes::SPREADSHEET_FALLBACK,
                    format!("{limit} Open it in an external spreadsheet application."),
                )
                .with_detail(limit);
                OpenedView {
                    kind: StructuredViewKindDto::ExternalFallback,
                    warning: Some(warning.clone()),
                    delimiter: None,
                    has_header: false,
                    headers: Vec::new(),
                    rows: Vec::new(),
                    sheets: Vec::new(),
                    selected_sheet: None,
                    workbook: None,
                    progress: Progress {
                        complete: true,
                        warning: Some(warning),
                        ..Progress::started(0, 0)
                    },
                }
            }
        })
    }

    async fn read_rows(
        &self,
        session: &Session,
        start: u64,
        count: u16,
    ) -> Result<Vec<StructuredRowDto>, ApplicationError> {
        let workbook = session.workbook.as_ref().ok_or_else(|| {
            ApplicationError::from(Rejection::new(
                reason::NO_TABLE_ROWS,
                "this session does not expose table rows",
            ))
        })?;
        let workbook = workbook.read().await;
        Ok(spreadsheet_page(
            &workbook.sheets[workbook.selected],
            start,
            count,
        ))
    }

    async fn update(
        &self,
        session: &Arc<Session>,
        request: UpdateStructuredViewRequestDto,
    ) -> Result<OpenStructuredViewResponseDto, ApplicationError> {
        let selected_sheet = request.selected_sheet.ok_or_else(|| {
            ApplicationError::from(Rejection::new(
                reason::SHEET_REQUIRED,
                "a worksheet name is required for workbook sessions",
            ))
        })?;
        let (headers, rows, sheets, row_count) = {
            let workbook_lock = session.workbook.as_ref().ok_or_else(|| {
                ApplicationError::from(Rejection::new(
                    reason::WORKBOOK_FALLBACK,
                    "this workbook was opened as an external fallback",
                ))
            })?;
            let mut workbook = workbook_lock.write().await;
            let selected = workbook
                .sheets
                .iter()
                .position(|sheet| sheet.metadata.name == selected_sheet)
                .ok_or_else(|| {
                    ApplicationError::from(
                        Rejection::new(
                            reason::SHEET_NOT_FOUND,
                            format!("worksheet '{selected_sheet}' does not exist"),
                        )
                        .with("name", &selected_sheet),
                    )
                })?;
            workbook.selected = selected;
            let sheet = &workbook.sheets[selected];
            (
                spreadsheet_headers(sheet.metadata.column_count),
                spreadsheet_page(sheet, 0, INITIAL_ROWS as u16),
                workbook
                    .sheets
                    .iter()
                    .map(|item| item.metadata.clone())
                    .collect::<Vec<_>>(),
                sheet.metadata.row_count,
            )
        };
        *session.headers.write().await = headers.clone();
        *session.sample_rows.write().await = rows.clone();
        session.hot_pages.lock().await.clear();
        {
            let mut progress = session.progress.write().await;
            progress.indexed_bytes = session.source_bytes;
            progress.indexed_rows = row_count;
            progress.total_rows = Some(row_count);
            progress.complete = true;
        }
        return Ok(OpenStructuredViewResponseDto {
            session_id: request.session_id,
            kind: StructuredViewKindDto::Table,
            source_revision: session.source.revision().to_owned(),
            source_bytes: session.source_bytes,
            random_access: session.random_access,
            delimiter: None,
            header_mode: StructuredHeaderModeDto::None,
            headers,
            rows,
            sheets,
            selected_sheet: Some(selected_sheet),
            indexed_bytes: session.source_bytes,
            indexed_rows: row_count,
            total_rows: Some(row_count),
            indexing_complete: true,
            warning: None,
            warning_code: None,
            warning_detail: None,
        });
    }
}

pub(super) async fn load_spreadsheet(
    provider: &Arc<dyn FileSystemProvider>,
    entry: &EntryRef,
    random_access: bool,
    source_bytes: u64,
    cancellation: CancellationToken,
) -> Result<SpreadsheetWorkbook, String> {
    ensure_at_most(source_bytes, WORKBOOK_SOURCE_BYTES, "Workbook source bytes")?;
    if cancellation.is_cancelled() {
        return Err("Workbook parsing was cancelled.".to_owned());
    }
    let bytes = read_source_range(
        provider,
        entry,
        random_access,
        0,
        source_bytes,
        cancellation.clone(),
    )
    .await
    .map_err(|error| format!("The workbook source could not be read: {error}."))?;
    let parsed = tokio::task::spawn_blocking(move || parse_spreadsheet(bytes))
        .await
        .map_err(|error| format!("The workbook parser could not complete: {error}."))??;
    if cancellation.is_cancelled() {
        return Err("Workbook parsing was cancelled.".to_owned());
    }
    Ok(parsed)
}

pub(super) fn parse_spreadsheet(bytes: Vec<u8>) -> Result<SpreadsheetWorkbook, String> {
    if bytes.starts_with(b"PK\x03\x04") {
        preflight_zip_workbook(&bytes)?;
    }
    let mut workbook = open_workbook_auto_from_rs(Cursor::new(bytes))
        .map_err(|error| format!("The workbook is corrupt or unsupported: {error}."))?;
    let sheet_names = workbook.sheet_names();
    if sheet_names.is_empty() {
        return Err("The workbook contains no worksheets.".to_owned());
    }
    ensure_at_most(
        sheet_names.len() as u64,
        WORKBOOK_SHEET_LIMIT as u64,
        "Workbook sheet count",
    )?;
    if let Some(pictures) = workbook.pictures() {
        let mut total = 0_u64;
        for (_, image) in pictures {
            let size = image.len() as u64;
            ensure_at_most(size, WORKBOOK_IMAGE_BYTES, "Workbook image bytes")?;
            total = total.saturating_add(size);
        }
        ensure_at_most(
            total,
            WORKBOOK_TOTAL_IMAGE_BYTES,
            "Workbook total image bytes",
        )?;
    }

    let mut sheets = Vec::with_capacity(sheet_names.len());
    let mut non_empty_cells = 0_usize;
    let mut retained_bytes = 0_u64;
    for name in sheet_names {
        let values = workbook
            .worksheet_range(&name)
            .map_err(|error| format!("Worksheet '{name}' could not be parsed: {error}."))?;
        let formulas = workbook.worksheet_formula(&name).map_err(|error| {
            format!("Worksheet '{name}' formulas could not be parsed: {error}.")
        })?;
        let value_start = values.start();
        let value_end = values.end();
        let formula_start = formulas.start();
        let formula_end = formulas.end();
        let end_row = value_end
            .map(|position| position.0)
            .into_iter()
            .chain(formula_end.map(|position| position.0))
            .max();
        let end_column = value_end
            .map(|position| position.1)
            .into_iter()
            .chain(formula_end.map(|position| position.1))
            .max();
        let row_count = end_row.map_or(0, |row| u64::from(row) + 1);
        let column_count = end_column.map_or(0, |column| column.saturating_add(1));
        enforce_sheet_dimensions(&name, row_count, column_count)?;

        let mut rows = BTreeMap::<u64, StructuredRowDto>::new();
        let starts = [value_start, formula_start]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        let start_row = starts.iter().map(|position| position.0).min().unwrap_or(0);
        let start_column = starts.iter().map(|position| position.1).min().unwrap_or(0);
        for row in start_row..u32::try_from(row_count).unwrap_or(u32::MAX) {
            let mut cells = Vec::new();
            let mut cell_details = Vec::new();
            for column in start_column..column_count {
                let value = values.get_value((row, column)).unwrap_or(&Data::Empty);
                let formula = formulas
                    .get_value((row, column))
                    .filter(|formula| !formula.is_empty());
                if value == &Data::Empty && formula.is_none() {
                    continue;
                }
                non_empty_cells = non_empty_cells.saturating_add(1);
                ensure_at_most(
                    non_empty_cells as u64,
                    WORKBOOK_NON_EMPTY_CELL_LIMIT as u64,
                    "Workbook non-empty cell count",
                )?;
                let display = value.to_string();
                ensure_at_most(
                    display.len() as u64,
                    WORKBOOK_STRING_BYTES as u64,
                    &format!("Cell string bytes in worksheet '{name}'"),
                )?;
                if let Some(formula) = formula {
                    ensure_at_most(
                        formula.len() as u64,
                        WORKBOOK_STRING_BYTES as u64,
                        &format!("Formula string bytes in worksheet '{name}'"),
                    )?;
                }
                retained_bytes = retained_bytes
                    .saturating_add(display.len() as u64)
                    .saturating_add(formula.map_or(0, |formula| formula.len() as u64));
                ensure_at_most(
                    retained_bytes,
                    WORKBOOK_EXPANDED_BYTES,
                    "Parsed workbook string bytes",
                )?;
                let needed = column as usize + 1;
                if cells.len() < needed {
                    cells.resize(needed, String::new());
                }
                cells[column as usize] = display.clone();
                cell_details.push(StructuredCellDto {
                    column,
                    display,
                    value_type: spreadsheet_value_type(value),
                    formula: formula.cloned(),
                });
            }
            if !cell_details.is_empty() {
                rows.insert(
                    u64::from(row),
                    StructuredRowDto {
                        index: u64::from(row),
                        cells,
                        cell_details,
                    },
                );
            }
        }
        sheets.push(SpreadsheetSheet {
            metadata: StructuredSheetDto {
                name,
                row_count,
                column_count,
            },
            rows,
        });
    }
    Ok(SpreadsheetWorkbook {
        sheets,
        selected: 0,
    })
}

pub(super) fn spreadsheet_value_type(value: &Data) -> StructuredCellValueTypeDto {
    match value {
        Data::Int(_) | Data::Float(_) => StructuredCellValueTypeDto::Number,
        Data::String(_) | Data::Empty => StructuredCellValueTypeDto::Text,
        Data::Bool(_) => StructuredCellValueTypeDto::Boolean,
        Data::DateTime(_) | Data::DateTimeIso(_) => StructuredCellValueTypeDto::DateTime,
        Data::DurationIso(_) => StructuredCellValueTypeDto::Duration,
        Data::Error(_) => StructuredCellValueTypeDto::Error,
    }
}

pub(super) fn spreadsheet_headers(column_count: u32) -> Vec<String> {
    (0..column_count).map(excel_column_name).collect()
}

pub(super) fn excel_column_name(mut column: u32) -> String {
    let mut name = String::new();
    loop {
        name.insert(0, char::from(b'A' + (column % 26) as u8));
        if column < 26 {
            return name;
        }
        column = column / 26 - 1;
    }
}

pub(super) fn spreadsheet_page(
    sheet: &SpreadsheetSheet,
    start: u64,
    count: u16,
) -> Vec<StructuredRowDto> {
    let end = start
        .saturating_add(u64::from(count))
        .min(sheet.metadata.row_count);
    (start..end)
        .map(|index| {
            sheet.rows.get(&index).cloned().unwrap_or(StructuredRowDto {
                index,
                cells: Vec::new(),
                cell_details: Vec::new(),
            })
        })
        .collect()
}

pub(super) fn enforce_sheet_dimensions(name: &str, rows: u64, columns: u32) -> Result<(), String> {
    if rows > WORKBOOK_ROWS_PER_SHEET {
        return Err(format!(
            "Worksheet '{name}' has {rows} rows, exceeding the {WORKBOOK_ROWS_PER_SHEET}-row limit."
        ));
    }
    if columns > WORKBOOK_COLUMNS_PER_SHEET {
        return Err(format!(
            "Worksheet '{name}' has {columns} columns, exceeding the {WORKBOOK_COLUMNS_PER_SHEET}-column limit."
        ));
    }
    let dense_cells = rows.saturating_mul(u64::from(columns));
    if dense_cells > WORKBOOK_DENSE_CELL_LIMIT {
        return Err(format!(
            "Worksheet '{name}' spans {dense_cells} cells, exceeding the {WORKBOOK_DENSE_CELL_LIMIT}-cell materialization limit."
        ));
    }
    Ok(())
}

pub(super) fn ensure_at_most(actual: u64, limit: u64, subject: &str) -> Result<(), String> {
    if actual <= limit {
        Ok(())
    } else {
        Err(format!("{subject} {actual} exceeds the {limit} limit."))
    }
}

pub(super) fn preflight_zip_workbook(bytes: &[u8]) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|error| format!("The workbook ZIP package is corrupt: {error}."))?;
    ensure_at_most(
        archive.len() as u64,
        WORKBOOK_ENTRY_LIMIT as u64,
        "Workbook archive entry count",
    )?;
    let mut expanded = 0_u64;
    let mut image_total = 0_u64;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("Workbook archive entry {index} is corrupt: {error}."))?;
        let size = entry.size();
        expanded = expanded.saturating_add(size);
        ensure_at_most(expanded, WORKBOOK_EXPANDED_BYTES, "Workbook expanded bytes")?;
        let name = String::from_utf8_lossy(entry.name_raw()).into_owned();
        if name.starts_with("xl/media/") {
            ensure_at_most(
                size,
                WORKBOOK_IMAGE_BYTES,
                &format!("Workbook image '{name}' bytes"),
            )?;
            image_total = image_total.saturating_add(size);
            ensure_at_most(
                image_total,
                WORKBOOK_TOTAL_IMAGE_BYTES,
                "Workbook total image bytes",
            )?;
        }
        if name.starts_with("xl/worksheets/") && name.ends_with(".xml") {
            let mut xml = String::new();
            std::io::Read::read_to_string(&mut entry, &mut xml)
                .map_err(|error| format!("Worksheet XML '{name}' is invalid UTF-8: {error}."))?;
            if let Some((rows, columns)) = worksheet_declared_dimensions(&xml)? {
                enforce_sheet_dimensions(&name, rows, columns)?;
            }
        }
    }
    Ok(())
}

pub(super) fn worksheet_declared_dimensions(xml: &str) -> Result<Option<(u64, u32)>, String> {
    let Some(dimension) = xml.find("<dimension") else {
        return Ok(None);
    };
    let tail = &xml[dimension..];
    let Some(reference) = tail.find("ref=\"") else {
        return Ok(None);
    };
    let value = &tail[reference + 5..];
    let end = value
        .find('"')
        .ok_or_else(|| "Worksheet dimension reference is malformed.".to_owned())?;
    let last = value[..end].rsplit(':').next().unwrap_or_default();
    parse_excel_cell_reference(last).map(Some)
}

pub(super) fn parse_excel_cell_reference(reference: &str) -> Result<(u64, u32), String> {
    let split = reference
        .find(|character: char| character.is_ascii_digit())
        .ok_or_else(|| format!("Worksheet dimension '{reference}' is malformed."))?;
    let (letters, digits) = reference.split_at(split);
    if letters.is_empty()
        || digits.is_empty()
        || !letters
            .chars()
            .all(|character| character.is_ascii_alphabetic())
        || !digits.chars().all(|character| character.is_ascii_digit())
    {
        return Err(format!("Worksheet dimension '{reference}' is malformed."));
    }
    let mut column = 0_u32;
    for letter in letters.bytes() {
        column = column
            .checked_mul(26)
            .and_then(|value| value.checked_add(u32::from(letter.to_ascii_uppercase() - b'A' + 1)))
            .ok_or_else(|| format!("Worksheet dimension '{reference}' is too large."))?;
    }
    let row = digits
        .parse::<u64>()
        .map_err(|_| format!("Worksheet dimension '{reference}' is malformed."))?;
    Ok((row, column))
}
