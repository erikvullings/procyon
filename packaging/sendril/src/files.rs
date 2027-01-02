//! Looking at files: `list_dir`, `read_file`, `grep` and `glob` over the workspace, on the local
//! disk. Every path goes through [`Workspace`]; secret-looking names are neither listed, read nor
//! searched.

use std::fs;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use async_trait::async_trait;
use globset::GlobBuilder;
use ignore::WalkBuilder;
use sendril_agent::paths::{is_credential_folder, is_secret_name};
use sendril_agent::pdf::{MAX_PDF_BYTES, pdf_text, render_pdf_page};
use sendril_agent::{
    FileTools, ImageDescriber, ImagePart, MAX_IMAGE_BYTES, ToolOutput, described_image,
    image_media_type, redact_secrets,
};

use tokio_util::sync::CancellationToken;

use crate::workspace::{Workspace, WorkspacePath};

/// Most bytes of a file one `read_file` returns.
pub const MAX_READ_BYTES: usize = 48 * 1024;
/// Most entries a listing shows.
const MAX_LISTED: usize = 500;
/// Most matching lines a search shows.
const MAX_MATCHES: usize = 200;
/// Most paths a glob shows.
const MAX_FOUND: usize = 200;
/// Largest file a search reads.
const MAX_SEARCHED_BYTES: u64 = 2 * 1024 * 1024;
/// Most files named as too large to search.
const MAX_SKIPPED_NAMED: usize = 20;
/// Longest matching line shown, in characters.
const MAX_LINE_CHARS: usize = 300;
/// How much of a file is looked at to decide that it is binary.
const SNIFF_BYTES: usize = 8 * 1024;

/// What `read_file` does with an image.
#[derive(Clone, Default)]
pub enum Images {
    /// The model cannot look at images: it is told the file is one.
    #[default]
    Unseen,
    /// The model sees: the image goes with the result.
    Attached,
    /// The model sees but its tool results are text: it is asked about the image on the side.
    Described(Arc<dyn ImageDescriber>),
}

/// The file tools over a [`Workspace`].
#[derive(Clone)]
pub struct LocalFiles {
    workspace: Workspace,
    images: Images,
}

impl LocalFiles {
    /// Tools over `workspace`.
    pub fn new(workspace: Workspace) -> Self {
        Self {
            workspace,
            images: Images::Unseen,
        }
    }

    /// The same tools, treating images as `images` says.
    pub fn with_images(mut self, images: Images) -> Self {
        self.images = images;
        self
    }
}

/// Whether a walk should skip an entry: version-control metadata, credential folders, secrets.
fn skipped(name: &str, is_dir: bool) -> bool {
    if is_dir {
        name == ".git" || is_credential_folder(name)
    } else {
        is_secret_name(name)
    }
}

/// A walk below `base` that honours ignore files, follows no links and skips what [`skipped`]
/// names. Hidden files are included: dotfiles are often what the task is about.
pub(crate) fn walker(base: &Path) -> ignore::Walk {
    WalkBuilder::new(base)
        .hidden(false)
        .follow_links(false)
        .require_git(false)
        .filter_entry(|entry| {
            let is_dir = entry.file_type().is_some_and(|kind| kind.is_dir());
            !skipped(&entry.file_name().to_string_lossy(), is_dir)
        })
        .build()
}

/// Runs a walk over many files on a blocking thread. It is told when nobody waits for it any more,
/// so that a stopped turn leaves no walk behind.
async fn walking(
    work: impl FnOnce(&CancellationToken) -> ToolOutput + Send + 'static,
) -> ToolOutput {
    let left = CancellationToken::new();
    let _leaving = left.clone().drop_guard();
    blocking(move || work(&left)).await
}

/// The files of `workspace` written since `start`, a path each, at most `limit` and how many more.
pub(crate) fn written_since(
    workspace: &Workspace,
    start: SystemTime,
    limit: usize,
) -> (Vec<String>, usize) {
    let mut written: Vec<String> = walker(workspace.root())
        .flatten()
        .filter(|entry| entry.file_type().is_some_and(|kind| kind.is_file()))
        .filter(|entry| {
            let modified = entry.metadata().ok().and_then(|data| data.modified().ok());
            modified.is_some_and(|modified| modified >= start)
        })
        .filter_map(|entry| workspace.relative_of(entry.path()))
        .collect();
    written.sort();
    let more = written.len().saturating_sub(limit);
    written.truncate(limit);
    (written, more)
}

/// Whether the file at `path` begins as a text does.
fn starts_as_text(path: &Path) -> bool {
    let mut head = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(SNIFF_BYTES as u64).read_to_end(&mut head))
        .is_ok_and(|_| is_text(&head))
}

/// Whether `bytes` look like text: no NUL byte.
fn is_text(bytes: &[u8]) -> bool {
    !bytes.contains(&0)
}

/// The longest prefix of `bytes` that is whole UTF-8 characters, as text; invalid bytes in the
/// middle are replaced, and so are those at the end when nothing follows (`last`).
fn text_prefix(bytes: &[u8], last: bool) -> (String, usize) {
    match std::str::from_utf8(bytes) {
        Ok(text) => (text.to_owned(), bytes.len()),
        Err(error) if error.error_len().is_none() && !last => {
            let valid = error.valid_up_to();
            (String::from_utf8_lossy(&bytes[..valid]).into_owned(), valid)
        }
        Err(_) => (String::from_utf8_lossy(bytes).into_owned(), bytes.len()),
    }
}

fn refusal(step: &str, error: impl std::fmt::Display) -> ToolOutput {
    ToolOutput::error(step, error)
}

impl LocalFiles {
    /// An image file as a result.
    async fn image(&self, path: &str, media_type: &str) -> ToolOutput {
        let target = match self.resolve("Read a file", path) {
            Ok(target) => target,
            Err(output) => return output,
        };
        let name = target.display();
        let step = format!("Read {name}");
        if matches!(self.images, Images::Unseen) {
            return ToolOutput::new(
                step,
                format!(
                    "{name} is an image ({media_type}). The model in use cannot look at images, \
                     so only its name and type are known."
                ),
            );
        }
        let mut data = Vec::new();
        let read = fs::File::open(target.absolute())
            .and_then(|file| file.take(MAX_IMAGE_BYTES as u64 + 1).read_to_end(&mut data));
        if let Err(error) = read {
            return refusal(&step, format!("{name} cannot be read: {error}"));
        }
        if data.len() > MAX_IMAGE_BYTES {
            return refusal(
                &step,
                format!("{name} is larger than {} KiB.", MAX_IMAGE_BYTES / 1024),
            );
        }
        let note = format!("{name} is an image ({media_type}), attached to this result.");
        self.shown(step, name, note, media_type, data).await
    }

    /// The picture `data` as a result: attached with `note`, or described.
    async fn shown(
        &self,
        step: String,
        name: &str,
        note: String,
        media_type: &str,
        data: Vec<u8>,
    ) -> ToolOutput {
        match &self.images {
            Images::Described(describer) => {
                let image = ImagePart {
                    media_type: media_type.to_owned(),
                    data,
                };
                described_image(describer.as_ref(), name, &image).await
            }
            _ => ToolOutput::new(step, note).with_image(media_type, data),
        }
    }

    /// The text of a PDF, from byte `offset` of that text.
    fn pdf(&self, path: &str, offset: usize) -> ToolOutput {
        let target = match self.resolve("Read a file", path) {
            Ok(target) => target,
            Err(output) => return output,
        };
        let name = target.display();
        let step = format!("Read {name}");
        let extracted = pdf_data(target.absolute())
            .and_then(|data| pdf_text(data).map_err(|error| error.to_string()));
        let extracted = match extracted {
            Ok(extracted) => extracted,
            Err(error) => return refusal(&step, format!("{name}: {error}.")),
        };
        if extracted.text.is_empty() {
            return ToolOutput::new(
                step,
                format!(
                    "{name} has {} pages and no text in them, as a scan has. Pass `page` to see \
                     one as a picture.",
                    extracted.pages
                ),
            );
        }
        let rest = extracted.text.as_bytes().get(offset..).unwrap_or_default();
        let length = extracted.text.len() as u64;
        let part = &rest[..rest.len().min(MAX_READ_BYTES)];
        let (text, used) = text_prefix(part, part.len() == rest.len());
        let next = offset + used;
        let mut text = redact_secrets(&text);
        if (next as u64) < length {
            text.push_str(&format!(
                "\n[Cut short: {length} bytes of text in all; read_file {name} with offset {next} \
                 shows the rest.]"
            ));
        }
        ToolOutput::new(step, text)
    }

    /// Page `page` of a PDF as a picture.
    async fn page(&self, path: &str, page: u32) -> ToolOutput {
        let target = match self.resolve("Read a file", path) {
            Ok(target) => target,
            Err(output) => return output,
        };
        let name = target.display().to_string();
        let step = format!("Read page {page} of {name}");
        if matches!(self.images, Images::Unseen) {
            return refusal(
                &step,
                "the model in use cannot look at images, so a page cannot be shown to it.",
            );
        }
        let absolute = target.absolute().to_path_buf();
        let rendered = blocking_result(move || {
            render_pdf_page(pdf_data(&absolute)?, page).map_err(|error| error.to_string())
        })
        .await;
        match rendered {
            Ok(shown) => {
                let note = format!(
                    "Page {page} of {} of {name}, attached to this result as a picture.",
                    shown.pages
                );
                self.shown(step, &name, note, "image/png", shown.png).await
            }
            Err(error) => refusal(&step, format!("{name}: {error}.")),
        }
    }

    fn resolve(&self, step: &str, path: &str) -> Result<WorkspacePath, ToolOutput> {
        self.workspace
            .existing(path)
            .map_err(|error| refusal(step, error))
    }

    fn list(&self, path: &str) -> ToolOutput {
        const STEP: &str = "Listed a folder";
        let target = match self.resolve(STEP, path) {
            Ok(target) => target,
            Err(output) => return output,
        };
        let entries = match fs::read_dir(target.absolute()) {
            Ok(entries) => entries,
            Err(error) => {
                return refusal(
                    STEP,
                    format!("{} cannot be listed: {error}", target.display()),
                );
            }
        };
        let mut rows: Vec<(bool, String, u64)> = entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                // A link is shown as what it leads to, when that is still inside.
                let metadata = fs::metadata(entry.path()).ok()?;
                let is_dir = metadata.is_dir();
                (!skipped(&name, is_dir)).then_some((is_dir, name, metadata.len()))
            })
            .collect();
        rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let total = rows.len();
        let mut text = format!("{} ({total} entries)\n", target.display());
        for (is_dir, name, size) in rows.iter().take(MAX_LISTED) {
            if *is_dir {
                text.push_str(&format!("{name}/\n"));
            } else {
                text.push_str(&format!("{name}  ({size} bytes)\n"));
            }
        }
        if total > MAX_LISTED {
            text.push_str(&format!("… {} more not shown.\n", total - MAX_LISTED));
        }
        ToolOutput::new(format!("Listed {}", target.display()), text)
    }

    fn read(&self, path: &str, offset: usize) -> ToolOutput {
        const STEP: &str = "Read a file";
        let target = match self.resolve(STEP, path) {
            Ok(target) => target,
            Err(output) => return output,
        };
        let step = format!("Read {}", target.display());
        let read = || -> std::io::Result<(Vec<u8>, u64)> {
            let mut file = fs::File::open(target.absolute())?;
            let length = file.metadata()?.len();
            file.seek(SeekFrom::Start(offset as u64))?;
            let mut buffer = Vec::new();
            file.take(MAX_READ_BYTES as u64).read_to_end(&mut buffer)?;
            Ok((buffer, length))
        };
        if target.absolute().is_dir() {
            return refusal(
                &step,
                format!("{} is a folder; use list_dir.", target.display()),
            );
        }
        let (bytes, length) = match read() {
            Ok(read) => read,
            Err(error) => {
                return refusal(
                    &step,
                    format!("{} cannot be read: {error}", target.display()),
                );
            }
        };
        if !is_text(&bytes[..bytes.len().min(SNIFF_BYTES)]) {
            return refusal(
                &step,
                format!("{} is a binary file ({length} bytes).", target.display()),
            );
        }
        let last = (offset + bytes.len()) as u64 >= length;
        let (text, used) = text_prefix(&bytes, last);
        let next = offset + used;
        let mut text = redact_secrets(&text);
        if (next as u64) < length {
            text.push_str(&format!(
                "\n[Cut short: {length} bytes in all; read_file {} with offset {next} shows the \
                 rest.]",
                target.display()
            ));
        }
        ToolOutput::new(step, text)
    }

    fn search(&self, pattern: &str, path: Option<&str>, left: &CancellationToken) -> ToolOutput {
        const STEP: &str = "Searched files";
        let base = match self.resolve(STEP, path.unwrap_or(".")) {
            Ok(base) => base,
            Err(output) => return output,
        };
        // Smart case: a pattern without capitals ignores case.
        let fold = !pattern.chars().any(char::is_uppercase);
        let needle = if fold {
            pattern.to_lowercase()
        } else {
            pattern.to_owned()
        };
        let mut found = Vec::new();
        let mut cut = false;
        let mut too_large = Vec::new();
        'files: for entry in walker(base.absolute()).flatten() {
            if left.is_cancelled() {
                return refusal(STEP, "the search was stopped.");
            }
            if !entry.file_type().is_some_and(|kind| kind.is_file()) {
                continue;
            }
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            let shown = || {
                self.workspace
                    .relative_of(entry.path())
                    .or_else(|| {
                        entry
                            .path()
                            .strip_prefix(base.absolute())
                            .ok()
                            .map(|rest| join(base.relative(), rest))
                    })
                    .unwrap_or_default()
            };
            if metadata.len() > MAX_SEARCHED_BYTES {
                if starts_as_text(entry.path()) {
                    too_large.push(shown());
                }
                continue;
            }
            let Ok(bytes) = fs::read(entry.path()) else {
                continue;
            };
            if !is_text(&bytes[..bytes.len().min(SNIFF_BYTES)]) {
                continue;
            }
            let text = String::from_utf8_lossy(&bytes);
            let shown = shown();
            for (index, line) in text.lines().enumerate() {
                let hit = if fold {
                    line.to_lowercase().contains(&needle)
                } else {
                    line.contains(&needle)
                };
                if hit {
                    if found.len() == MAX_MATCHES {
                        cut = true;
                        break 'files;
                    }
                    let line: String = line.trim().chars().take(MAX_LINE_CHARS).collect();
                    found.push(format!("{shown}:{}: {}", index + 1, redact_secrets(&line)));
                }
            }
        }
        let step = format!("Searched for {pattern:?}");
        let mut text = if found.is_empty() {
            format!("No lines contain {pattern:?}.")
        } else {
            found.join("\n")
        };
        if cut {
            text.push_str(&format!(
                "\n… only the first {MAX_MATCHES} matches are shown."
            ));
        }
        if !too_large.is_empty() {
            let more = too_large.len().saturating_sub(MAX_SKIPPED_NAMED);
            too_large.truncate(MAX_SKIPPED_NAMED);
            text.push_str(&format!(
                "\n[Not searched, because larger than {} MiB: {}",
                MAX_SEARCHED_BYTES / (1024 * 1024),
                too_large.join(", ")
            ));
            if more > 0 {
                text.push_str(&format!(" and {more} more"));
            }
            text.push(']');
        }
        ToolOutput::new(step, text)
    }

    fn find(&self, pattern: &str, path: Option<&str>, left: &CancellationToken) -> ToolOutput {
        const STEP: &str = "Found files";
        let base = match self.resolve(STEP, path.unwrap_or(".")) {
            Ok(base) => base,
            Err(output) => return output,
        };
        // A pattern without a slash matches at any depth, as in an ignore file.
        let pattern = pattern.trim().trim_start_matches("./");
        let anchored = if pattern.contains('/') {
            pattern.to_owned()
        } else {
            format!("**/{pattern}")
        };
        let matcher = match GlobBuilder::new(&anchored).literal_separator(true).build() {
            Ok(glob) => glob.compile_matcher(),
            Err(error) => return refusal(STEP, format!("the glob is not valid: {error}")),
        };
        let mut hits: Vec<(SystemTime, String)> = Vec::new();
        for entry in walker(base.absolute()).flatten() {
            if left.is_cancelled() {
                return refusal(STEP, "the search was stopped.");
            }
            if !entry.file_type().is_some_and(|kind| kind.is_file()) {
                continue;
            }
            let Ok(rest) = entry.path().strip_prefix(base.absolute()) else {
                continue;
            };
            let inside = rest
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            if matcher.is_match(&inside) {
                let modified = entry
                    .metadata()
                    .ok()
                    .and_then(|metadata| metadata.modified().ok())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                hits.push((modified, join(base.relative(), rest)));
            }
        }
        hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let step = format!("Found files matching {pattern}");
        if hits.is_empty() {
            return ToolOutput::new(step, format!("No file matches {pattern}."));
        }
        let total = hits.len();
        let mut text: String = hits
            .iter()
            .take(MAX_FOUND)
            .map(|(_, path)| path.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        if total > MAX_FOUND {
            text.push_str(&format!("\n… {} more not shown.", total - MAX_FOUND));
        }
        ToolOutput::new(step, text)
    }
}

/// `rest` below the folder `base` (`/`-separated, empty base is the workspace).
fn join(base: &str, rest: &Path) -> String {
    let rest = rest
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/");
    match (base.is_empty(), rest.is_empty()) {
        (true, _) => rest,
        (false, true) => base.to_owned(),
        (false, false) => format!("{base}/{rest}"),
    }
}

#[async_trait]
impl FileTools for LocalFiles {
    async fn list_dir(&self, path: &str) -> ToolOutput {
        let (files, path) = (self.clone(), path.to_owned());
        blocking(move || files.list(&path)).await
    }

    async fn read_file(&self, path: &str, offset: usize) -> ToolOutput {
        if offset == 0
            && let Some(media_type) = image_media_type(path)
        {
            return self.image(path, media_type).await;
        }
        if is_pdf(path) {
            let (files, path) = (self.clone(), path.to_owned());
            return blocking(move || files.pdf(&path, offset)).await;
        }
        let (files, path) = (self.clone(), path.to_owned());
        blocking(move || files.read(&path, offset)).await
    }

    async fn read_page(&self, path: &str, page: u32) -> ToolOutput {
        self.page(path, page).await
    }

    async fn grep(&self, pattern: &str, path: Option<&str>) -> ToolOutput {
        let (files, pattern, path) = (self.clone(), pattern.to_owned(), path.map(str::to_owned));
        walking(move |left| files.search(&pattern, path.as_deref(), left)).await
    }

    async fn glob(&self, pattern: &str, path: Option<&str>) -> ToolOutput {
        let (files, pattern, path) = (self.clone(), pattern.to_owned(), path.map(str::to_owned));
        walking(move |left| files.find(&pattern, path.as_deref(), left)).await
    }

    async fn footprint_path(&self, path: &str) -> Result<String, String> {
        match self.workspace.existing(path) {
            Ok(path) => Ok(path.relative().to_owned()),
            // A file about to be created has no real path yet: the lexical check decides.
            Err(crate::workspace::PathError::Missing(_)) => {
                sendril_agent::normalize_footprint_path(path)
            }
            Err(error) => Err(error.to_string()),
        }
    }
}

fn is_pdf(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
}

/// The bytes of a PDF, one more than the limit at most, so that too large shows.
fn pdf_data(path: &Path) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX_PDF_BYTES as u64 + 1).read_to_end(&mut data))
        .map_err(|error| error.to_string())?;
    Ok(data)
}

async fn blocking_result<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|error| Err(format!("the tool failed: {error}")))
}

/// Runs disk work on a blocking thread.
async fn blocking(work: impl FnOnce() -> ToolOutput + Send + 'static) -> ToolOutput {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|error| ToolOutput::error("File tool", format!("the tool failed: {error}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools() -> (tempfile::TempDir, LocalFiles) {
        let folder = tempfile::tempdir().expect("tempdir");
        let root = folder.path();
        fs::create_dir_all(root.join("src/deep")).expect("folders");
        fs::write(
            root.join("src/main.rs"),
            "fn main() {\n    println!(\"Hello\");\n}\n",
        )
        .expect("file");
        fs::write(root.join("src/deep/lib.rs"), "pub fn hello() {}\n").expect("file");
        fs::write(root.join("README.md"), "# Title\nhello world\n").expect("file");
        fs::write(root.join(".env"), "TOKEN=abc\nhello=1\n").expect("file");
        fs::write(root.join("blob.bin"), [0u8, 1, 2, 3]).expect("file");
        let workspace = Workspace::open(root).expect("workspace");
        (folder, LocalFiles::new(workspace))
    }

    struct Says;

    #[async_trait]
    impl ImageDescriber for Says {
        async fn describe(&self, _: &str, _: &str, _: &ImagePart) -> Result<String, String> {
            Ok("A square.".to_owned())
        }
    }

    #[tokio::test]
    async fn an_image_is_attached_described_or_only_named() {
        let (folder, tools) = tools();
        fs::write(folder.path().join("a.PNG"), [137, 80, 78, 71]).expect("image");
        let unseen = tools.read_file("a.PNG", 0).await;
        assert!(unseen.images.is_empty() && unseen.text.contains("cannot look"));
        let seeing = tools.clone().with_images(Images::Attached);
        assert_eq!(seeing.read_file("a.PNG", 0).await.images.len(), 1);
        let described = tools.with_images(Images::Described(Arc::new(Says)));
        let output = described.read_file("a.PNG", 0).await;
        assert!(output.images.is_empty() && output.text.ends_with("A square."));
    }

    #[tokio::test]
    async fn a_pdf_page_is_shown_as_a_picture_to_a_model_that_looks() {
        const PDF: &[u8] = b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Count 1/Kids[3 0 R]>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n";
        let (folder, tools) = tools();
        fs::write(folder.path().join("a.pdf"), PDF).expect("pdf");
        assert!(
            tools
                .read_page("a.pdf", 1)
                .await
                .text
                .contains("cannot look")
        );
        let seeing = tools.with_images(Images::Attached);
        let shown = seeing.read_page("a.pdf", 1).await;
        assert!(shown.text.starts_with("Page 1 of 1"), "{}", shown.text);
        assert_eq!(shown.images[0].media_type, "image/png");
        let missing = seeing.read_page("a.pdf", 2).await;
        assert!(missing.images.is_empty() && missing.text.contains("no page 2"));
    }

    #[tokio::test]
    async fn a_listing_shows_folders_first_and_hides_secrets() {
        let (_folder, tools) = tools();
        let output = tools.list_dir(".").await;
        assert!(output.text.starts_with("."), "{}", output.text);
        let folders = output.text.find("src/").expect("folder listed");
        let files = output.text.find("README.md").expect("file listed");
        assert!(folders < files);
        assert!(!output.text.contains(".env"), "{}", output.text);
    }

    #[tokio::test]
    async fn reading_refuses_secrets_binaries_folders_and_escapes() {
        let (_folder, tools) = tools();
        for path in [".env", "blob.bin", "src", "../x", "missing.txt"] {
            let output = tools.read_file(path, 0).await;
            assert!(
                output.text.starts_with("Error: "),
                "{path}: {}",
                output.text
            );
        }
        let ok = tools.read_file("src/main.rs", 0).await;
        assert!(ok.text.contains("println!"), "{}", ok.text);
    }

    #[tokio::test]
    async fn a_long_file_is_paged_by_offset() {
        let (folder, tools) = tools();
        let line = "0123456789abcdef\n";
        let text = line.repeat(MAX_READ_BYTES / line.len() * 2);
        fs::write(folder.path().join("long.txt"), &text).expect("file");
        let first = tools.read_file("long.txt", 0).await;
        assert!(first.text.contains("Cut short"), "tail of the page");
        let marker = "with offset ";
        let at = first.text.find(marker).expect("offset named") + marker.len();
        let next: usize = first.text[at..]
            .split(' ')
            .next()
            .expect("number")
            .parse()
            .expect("offset");
        assert_eq!(
            next, MAX_READ_BYTES,
            "the page ends where the next one starts"
        );
        let second = tools.read_file("long.txt", next).await;
        assert!(second.text.len() > 100, "the next page has text");
    }

    #[tokio::test]
    async fn grep_ignores_case_without_capitals_and_skips_secrets_and_binaries() {
        let (_folder, tools) = tools();
        let output = tools.grep("hello", None).await;
        assert!(
            output.text.contains("README.md:2: hello world"),
            "{}",
            output.text
        );
        assert!(output.text.contains("src/main.rs:2:"), "{}", output.text);
        assert!(
            output.text.contains("src/deep/lib.rs:1:"),
            "{}",
            output.text
        );
        assert!(!output.text.contains(".env"), "{}", output.text);
        let exact = tools.grep("Hello", Some("src")).await;
        assert!(exact.text.contains("src/main.rs:2:") && !exact.text.contains("lib.rs"));
        assert!(
            tools
                .grep("absent", None)
                .await
                .text
                .starts_with("No lines")
        );
        assert!(
            tools
                .grep("x", Some(".."))
                .await
                .text
                .starts_with("Error: ")
        );
    }

    #[tokio::test]
    async fn grep_respects_gitignore() {
        let (folder, tools) = tools();
        fs::write(folder.path().join(".gitignore"), "ignored/\n").expect("file");
        fs::create_dir(folder.path().join("ignored")).expect("folder");
        fs::write(folder.path().join("ignored/x.txt"), "hello again\n").expect("file");
        let output = tools.grep("hello", None).await;
        assert!(!output.text.contains("ignored/"), "{}", output.text);
    }

    #[tokio::test]
    async fn glob_matches_at_any_depth_without_a_slash_and_by_path_with_one() {
        let (_folder, tools) = tools();
        let any = tools.glob("*.rs", None).await;
        assert!(any.text.contains("src/main.rs") && any.text.contains("src/deep/lib.rs"));
        let rooted = tools.glob("src/*.rs", None).await;
        assert!(rooted.text.contains("src/main.rs") && !rooted.text.contains("deep"));
        let below = tools.glob("**/*.rs", Some("src/deep")).await;
        assert_eq!(below.text, "src/deep/lib.rs");
        assert!(tools.glob("*.zzz", None).await.text.starts_with("No file"));
        assert!(!tools.glob("*", None).await.text.contains(".env"));
    }

    #[tokio::test]
    async fn the_footprint_path_resolves_and_refuses() {
        let (_folder, tools) = tools();
        assert_eq!(
            tools
                .footprint_path("./src/../src/main.rs")
                .await
                .as_deref(),
            Ok("src/main.rs")
        );
        assert_eq!(
            tools.footprint_path("new/file.txt").await.as_deref(),
            Ok("new/file.txt")
        );
        assert!(tools.footprint_path("../x").await.is_err());
        assert!(tools.footprint_path(".env").await.is_err());
    }

    #[tokio::test]
    async fn a_search_names_the_large_text_files_it_left_out() {
        let folder = tempfile::tempdir().expect("tempdir");
        let large = usize::try_from(MAX_SEARCHED_BYTES).expect("size") + 1;
        fs::write(
            folder.path().join("big.log"),
            "needle\n".repeat(large / 7 + 1),
        )
        .expect("file");
        fs::write(folder.path().join("big.bin"), vec![0; large]).expect("file");
        let files = LocalFiles::new(Workspace::open(folder.path()).expect("workspace"));
        let output = files.grep("needle", None).await;
        assert!(
            output.text.contains("larger than 2 MiB: big.log]"),
            "{}",
            output.text
        );
    }

    #[tokio::test]
    async fn a_file_that_ends_in_half_a_character_is_read_to_its_end() {
        let folder = tempfile::tempdir().expect("tempdir");
        fs::write(folder.path().join("latin.txt"), b"caf\xe9").expect("file");
        let files = LocalFiles::new(Workspace::open(folder.path()).expect("workspace"));
        let output = files.read_file("latin.txt", 0).await;
        assert_eq!(output.text, "caf\u{fffd}");
    }

    #[test]
    fn a_walk_nobody_waits_for_ends() {
        let folder = tempfile::tempdir().expect("tempdir");
        fs::write(folder.path().join("a.txt"), "needle").expect("file");
        let files = LocalFiles::new(Workspace::open(folder.path()).expect("workspace"));
        let left = CancellationToken::new();
        left.cancel();
        assert!(files.search("needle", None, &left).text.contains("stopped"));
        assert!(files.find("*.txt", None, &left).text.contains("stopped"));
    }
}
