//! PDF tools (task 0537).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// What a `editPdf` operation does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PdfActionDto {
    /// Join the sources, in order, into one PDF.
    Merge,
    /// Cut each source into several PDFs.
    Split,
    /// Keep only the selected pages.
    Extract,
    /// Drop the selected pages.
    Delete,
    /// Turn the selected pages.
    Rotate,
    /// One page per selected picture.
    ImagesToPdf,
    /// Shrink embedded pictures.
    Compress,
}

/// Page size for pictures turned into pages.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PdfPageSizeDto {
    /// The picture's own size.
    #[default]
    Fit,
    /// ISO A4.
    A4,
    /// US Letter.
    Letter,
}

/// How much to shrink embedded pictures.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PdfCompressionDto {
    /// Smallest, for reading on screen.
    Screen,
    /// A balance, for sending by email.
    #[default]
    Email,
    /// Good enough to print.
    Print,
}

/// The options of an `editPdf` operation. Results are new files.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PdfEditDto {
    /// What to do.
    pub action: PdfActionDto,
    /// Page selection such as `1-3, 5, 8-`, for split, extract, delete and rotate.
    #[serde(default)]
    pub pages: String,
    /// Split into parts of this many pages instead of by `pages`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every: Option<u32>,
    /// Clockwise rotation: 90, 180 or 270.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub degrees: Option<u16>,
    /// For `imagesToPdf`.
    #[serde(default)]
    pub page_size: PdfPageSizeDto,
    /// For `compress`.
    #[serde(default)]
    pub compression: PdfCompressionDto,
    /// Opens protected sources.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    /// Write the result without the source's protection.
    #[serde(default)]
    pub remove_protection: bool,
    /// Name of the result of `merge` and `imagesToPdf`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl std::fmt::Debug for PdfEditDto {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PdfEditDto")
            .field("action", &self.action)
            .field("pages", &self.pages)
            .field("every", &self.every)
            .field("degrees", &self.degrees)
            .field("page_size", &self.page_size)
            .field("compression", &self.compression)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("remove_protection", &self.remove_protection)
            .field("name", &self.name)
            .finish()
    }
}
