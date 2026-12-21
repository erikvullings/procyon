//! Google Drive provider groundwork (task 0509).
//!
//! The provider itself (Drive API v3 listing, resumable upload, `changes` watching, shared
//! drives) is not written yet. Two Drive-specific rules that do not need the network exist:
//!
//! - [`disambiguate`]: Drive allows many files with one name in a folder, a file system does
//!   not. Duplicates get a stable ` (2)`, ` (3)` suffix ordered by creation time; locations use
//!   the file id, so the suffix is display-only.
//! - [`export_format`]: Google Docs, Sheets and Slides have no bytes of their own; they are
//!   exported on read, as Office files or PDF.

/// One file as a folder listing returns it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DriveName {
    /// The file id (the stable identity).
    pub id: String,
    /// The name Drive reports.
    pub name: String,
    /// Creation time (RFC 3339 sorts as text), the tie-break for duplicates.
    pub created: String,
}

/// The name each file of one folder is shown under, in the order of `files`.
///
/// The earliest-created file of a name keeps it; later ones become `name (2)`, `name (3)`, ...
/// with the number before the extension (`report (2).pdf`). A number is skipped when a real file
/// already uses that name.
#[must_use]
pub fn disambiguate(files: &[DriveName]) -> Vec<String> {
    use std::collections::{HashMap, HashSet};
    let real_names: HashSet<&str> = files.iter().map(|file| file.name.as_str()).collect();
    let mut by_name: HashMap<&str, Vec<usize>> = HashMap::new();
    for (index, file) in files.iter().enumerate() {
        by_name.entry(file.name.as_str()).or_default().push(index);
    }
    let mut shown: Vec<String> = files.iter().map(|file| file.name.clone()).collect();
    let mut taken: HashSet<String> = real_names.iter().map(|name| (*name).to_owned()).collect();
    for indices in by_name.values_mut() {
        if indices.len() < 2 {
            continue;
        }
        indices.sort_by(|&left, &right| {
            (&files[left].created, &files[left].id).cmp(&(&files[right].created, &files[right].id))
        });
        let mut counter = 2_u32;
        for &index in indices.iter().skip(1) {
            let candidate = loop {
                let candidate = numbered(&files[index].name, counter);
                counter += 1;
                if !taken.contains(&candidate) {
                    break candidate;
                }
            };
            taken.insert(candidate.clone());
            shown[index] = candidate;
        }
    }
    shown
}

/// `report.pdf` and 2 give `report (2).pdf`; a leading dot is not an extension.
fn numbered(name: &str, number: u32) -> String {
    match name.rfind('.') {
        Some(dot) if dot > 0 => format!("{} ({number}){}", &name[..dot], &name[dot..]),
        _ => format!("{name} ({number})"),
    }
}

/// What a Google-native document is exported as.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExportPreference {
    /// docx, xlsx, pptx.
    Office,
    /// PDF for everything.
    Pdf,
}

/// The format a Google-native file is exported to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExportFormat {
    /// File extension without the dot.
    pub extension: &'static str,
    /// MIME type to request from `files.export`.
    pub mime_type: &'static str,
}

const PDF: ExportFormat = ExportFormat {
    extension: "pdf",
    mime_type: "application/pdf",
};

/// The export format for a Drive MIME type, or `None` when the file has real bytes (download it)
/// or is a type that cannot be exported (folders, shortcuts, forms, maps).
#[must_use]
pub fn export_format(mime_type: &str, preference: ExportPreference) -> Option<ExportFormat> {
    let office = |extension, mime_type| match preference {
        ExportPreference::Office => ExportFormat {
            extension,
            mime_type,
        },
        ExportPreference::Pdf => PDF,
    };
    Some(match mime_type {
        "application/vnd.google-apps.document" => office(
            "docx",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        ),
        "application/vnd.google-apps.spreadsheet" => office(
            "xlsx",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        ),
        "application/vnd.google-apps.presentation" => office(
            "pptx",
            "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        ),
        "application/vnd.google-apps.drawing" => PDF,
        _ => return None,
    })
}

/// The name an exported file is shown under: the Drive name plus the export extension (unless it
/// already ends with it).
#[must_use]
pub fn exported_name(name: &str, format: ExportFormat) -> String {
    let suffix = format!(".{}", format.extension);
    if name.to_ascii_lowercase().ends_with(&suffix) {
        name.to_owned()
    } else {
        format!("{name}{suffix}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(id: &str, name: &str, created: &str) -> DriveName {
        DriveName {
            id: id.to_owned(),
            name: name.to_owned(),
            created: created.to_owned(),
        }
    }

    #[test]
    fn duplicates_are_numbered_by_creation_time_before_the_extension() {
        let shown = disambiguate(&[
            file("c", "report.pdf", "2026-03-01T00:00:00Z"),
            file("a", "report.pdf", "2026-01-01T00:00:00Z"),
            file("b", "report.pdf", "2026-02-01T00:00:00Z"),
            file("d", "notes", "2026-01-01T00:00:00Z"),
        ]);
        assert_eq!(
            shown,
            ["report (3).pdf", "report.pdf", "report (2).pdf", "notes"]
        );
    }

    #[test]
    fn a_number_a_real_file_already_uses_is_skipped() {
        let shown = disambiguate(&[
            file("a", "x.txt", "1"),
            file("b", "x.txt", "2"),
            file("c", "x (2).txt", "3"),
        ]);
        assert_eq!(shown, ["x.txt", "x (3).txt", "x (2).txt"]);
    }

    #[test]
    fn the_suffix_follows_the_file_id_order_not_the_listing_order() {
        let first = [file("a", "n", "1"), file("b", "n", "1")];
        let second = [file("b", "n", "1"), file("a", "n", "1")];
        assert_eq!(disambiguate(&first), ["n", "n (2)"]);
        assert_eq!(disambiguate(&second), ["n (2)", "n"]);
    }

    #[test]
    fn dotfiles_get_the_number_at_the_end() {
        assert_eq!(numbered(".bashrc", 2), ".bashrc (2)");
        assert_eq!(numbered("a.tar.gz", 2), "a.tar (2).gz");
    }

    #[test]
    fn google_documents_export_as_office_files_or_pdf() {
        let doc = export_format(
            "application/vnd.google-apps.document",
            ExportPreference::Office,
        )
        .expect("doc");
        assert_eq!(doc.extension, "docx");
        let pdf = export_format(
            "application/vnd.google-apps.spreadsheet",
            ExportPreference::Pdf,
        )
        .expect("sheet");
        assert_eq!(pdf.extension, "pdf");
        assert_eq!(
            export_format(
                "application/vnd.google-apps.presentation",
                ExportPreference::Office
            )
            .map(|format| format.extension),
            Some("pptx")
        );
        assert!(export_format("application/pdf", ExportPreference::Office).is_none());
        assert!(
            export_format(
                "application/vnd.google-apps.folder",
                ExportPreference::Office
            )
            .is_none()
        );
    }

    #[test]
    fn an_exported_name_gets_its_extension_once() {
        let docx = export_format(
            "application/vnd.google-apps.document",
            ExportPreference::Office,
        )
        .expect("doc");
        assert_eq!(exported_name("Plan", docx), "Plan.docx");
        assert_eq!(exported_name("Plan.DOCX", docx), "Plan.DOCX");
    }
}
