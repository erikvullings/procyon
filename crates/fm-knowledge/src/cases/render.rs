//! A case as CSV, JSON Lines or a printable HTML report.

use std::fmt::Write as _;

use fm_transport_dto::{CaseDto, CaseExportFormatDto, CaseItemDto, CaseManifestDto};

use crate::KnowledgeError;

const COLUMNS: [&str; 16] = [
    "source_file",
    "line",
    "byte_offset",
    "reference_url",
    "date",
    "source",
    "concept_uri",
    "concept",
    "confidence",
    "stance",
    "rationale",
    "analyst_decision",
    "title",
    "excerpt",
    "note",
    "tags",
];

fn cells(item: &CaseItemDto) -> [String; 16] {
    let number = |value: Option<u64>| value.map(|value| value.to_string()).unwrap_or_default();
    let text = |value: &Option<String>| value.clone().unwrap_or_default();
    [
        item.source_file.clone(),
        number(item.line),
        number(item.byte_offset),
        text(&item.reference_url),
        text(&item.date),
        text(&item.source),
        text(&item.concept_uri),
        text(&item.concept_label),
        item.confidence
            .map(|value| format!("{value:.3}"))
            .unwrap_or_default(),
        text(&item.stance),
        text(&item.rationale),
        text(&item.decision),
        item.title.clone(),
        item.excerpt.clone(),
        item.note.clone(),
        item.tags.join("; "),
    ]
}

/// The manifest as `name: value` lines.
fn manifest_lines(manifest: &CaseManifestDto) -> Result<Vec<String>, KnowledgeError> {
    let value = serde_json::to_value(manifest).map_err(|_| KnowledgeError::Internal)?;
    let object = value.as_object().ok_or(KnowledgeError::Internal)?;
    Ok(object
        .iter()
        .map(|(name, value)| match value {
            serde_json::Value::String(text) => format!("{name}: {text}"),
            other => format!("{name}: {other}"),
        })
        .collect())
}

/// A field a spreadsheet will not read as a formula.
fn csv_field(value: &str) -> String {
    let safe = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{value}")
    } else {
        value.to_owned()
    };
    if safe.contains([',', ';', '\t', '"', '\n', '\r']) {
        format!("\"{}\"", safe.replace('"', "\"\""))
    } else {
        safe
    }
}

fn csv(case: &CaseDto, manifest: &CaseManifestDto) -> Result<String, KnowledgeError> {
    let mut out = String::new();
    for line in manifest_lines(manifest)? {
        // A newline inside a value would end the comment; quoting keeps a spreadsheet from
        // splitting a value into cells of its own.
        let line = line.replace(['\r', '\n'], " ");
        let _ = write!(out, "{}\r\n", csv_field(&format!("# {line}")));
    }
    let _ = write!(out, "{}\r\n", COLUMNS.join(","));
    for item in &case.items {
        let row = cells(item).map(|cell| csv_field(&cell));
        let _ = write!(out, "{}\r\n", row.join(","));
    }
    Ok(out)
}

fn jsonl(case: &CaseDto, manifest: &CaseManifestDto) -> Result<String, KnowledgeError> {
    let line = |value: serde_json::Value| value.to_string() + "\n";
    let mut out = line(serde_json::json!({ "case": case.name, "manifest": manifest }));
    for item in &case.items {
        out.push_str(&line(
            serde_json::to_value(item).map_err(|_| KnowledgeError::Internal)?,
        ));
    }
    Ok(out)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn html(case: &CaseDto, manifest: &CaseManifestDto) -> Result<String, KnowledgeError> {
    let name = escape(&case.name);
    let mut out = format!(
        "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>{name}</title><style>\
         body{{font-family:sans-serif;max-width:60rem;margin:2rem auto;padding:0 1rem}}\
         article{{border-top:1px solid #999;break-inside:avoid;padding:.5rem 0}}\
         blockquote{{white-space:pre-wrap;margin:.5rem 0}}dt{{float:left;clear:left;width:11rem;font-weight:bold}}\
         dd{{margin-left:12rem;overflow-wrap:anywhere}}pre{{white-space:pre-wrap;overflow-wrap:anywhere}}\
         </style></head><body>\n<h1>{name}</h1>\n"
    );
    for item in &case.items {
        let _ = write!(out, "<article><h2>{}</h2>\n<dl>", escape(&item.title));
        for (column, cell) in COLUMNS.iter().zip(cells(item)) {
            if !cell.is_empty() && !matches!(*column, "title" | "excerpt") {
                let _ = write!(out, "<dt>{column}</dt><dd>{}</dd>", escape(&cell));
            }
        }
        let _ = write!(
            out,
            "</dl>\n<blockquote>{}</blockquote></article>\n",
            escape(&item.excerpt)
        );
    }
    out.push_str("<h2>Manifest</h2>\n<pre>");
    for line in manifest_lines(manifest)? {
        let _ = writeln!(out, "{}", escape(&line));
    }
    out.push_str("</pre>\n<h2>Activity</h2>\n<ul>");
    for entry in &case.log {
        let at = chrono::DateTime::from_timestamp_millis(entry.at_ms)
            .map(|at| at.to_rfc3339())
            .unwrap_or_default();
        let _ = write!(
            out,
            "<li>{at} {} {}</li>",
            escape(&entry.action),
            escape(&entry.detail)
        );
    }
    out.push_str("</ul>\n</body></html>\n");
    Ok(out)
}

/// The export and the file name suggested for it.
///
/// # Errors
/// [`KnowledgeError::Internal`] when the manifest cannot be serialized.
pub fn render(
    format: CaseExportFormatDto,
    case: &CaseDto,
    manifest: &CaseManifestDto,
) -> Result<(String, String), KnowledgeError> {
    let (extension, content) = match format {
        CaseExportFormatDto::Csv => ("csv", csv(case, manifest)?),
        CaseExportFormatDto::Jsonl => ("jsonl", jsonl(case, manifest)?),
        CaseExportFormatDto::Html => ("html", html(case, manifest)?),
    };
    let stem: String = case
        .name
        .chars()
        .map(|character| {
            if character.is_alphanumeric() {
                character
            } else {
                '-'
            }
        })
        .take(60)
        .collect();
    Ok((format!("{stem}.{extension}"), content))
}
