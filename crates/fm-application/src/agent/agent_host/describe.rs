//! Images for a model that cannot take them in a tool result (task 0472): `read_file` asks a model
//! that can see to describe the image, and hands over the description as text.

use async_trait::async_trait;
use sendril_agent::{
    FileTools, ImageDescriber, ImagePart, ToolOutput, WholeText, described_image, image_media_type,
};
use sendril_llm::{LlmChatGeneration, LlmImageAttachment, ReplyFormat, ThinkingRequest};
use tokio_util::sync::CancellationToken;

use super::FolderTools;
use crate::agent::chat_generator::ChatGenerator;
use crate::agent::llm_profiles::LlmRole;

/// The folder tools of a turn, which describe images the turn's model cannot see.
pub(super) struct SeeingFiles<'a, G> {
    pub(super) folder: &'a FolderTools,
    pub(super) generator: &'a G,
    pub(super) cancellation: CancellationToken,
}

impl<G: ChatGenerator> SeeingFiles<'_, G> {
    /// The role that can look at images: the `vision` role when one is assigned, else the chat
    /// model when it has vision.
    async fn describer(&self) -> Option<LlmRole> {
        for role in [LlmRole::Vision, LlmRole::Chat] {
            if self.generator.accepts_images(role).await.unwrap_or(false) {
                return Some(role);
            }
        }
        None
    }

    /// The description of the image at `path` as a result; `None` when `path` is no image, the
    /// model sees images itself or nothing can look at it, so the folder tools answer.
    async fn described(&self, path: &str) -> Option<ToolOutput> {
        if self.folder.sees_images() {
            return None;
        }
        let media_type = image_media_type(path)?;
        self.folder.host()?;
        let role = self.describer().await?;
        let data = match self.folder.image_bytes(path).await {
            Ok(data) => data,
            Err(error) => {
                return Some(ToolOutput::error(format!("Could not read {path}"), error));
            }
        };
        let image = ImagePart {
            media_type: media_type.to_owned(),
            data,
        };
        Some(self.looked(role, path, &image).await)
    }

    /// The description of a PDF page as a result; `None` when the model sees pictures itself or
    /// nothing can look at it, so the folder tools answer.
    async fn described_page(&self, path: &str, page: u32) -> Option<ToolOutput> {
        if self.folder.sees_images() {
            return None;
        }
        self.folder.host()?;
        let role = self.describer().await?;
        let shown = match self.folder.page_picture(path, page).await {
            Ok(shown) => shown,
            Err(error) => {
                return Some(ToolOutput::error(format!("Could not read {path}"), error));
            }
        };
        let image = ImagePart {
            media_type: "image/png".to_owned(),
            data: shown.png,
        };
        let name = format!("page {page} of {} of {path}", shown.pages);
        Some(self.looked(role, &name, &image).await)
    }

    async fn looked(&self, role: LlmRole, name: &str, image: &ImagePart) -> ToolOutput {
        let looking = Looker {
            generator: self.generator,
            role,
            cancellation: &self.cancellation,
        };
        described_image(&looking, name, image).await
    }
}

/// The model of `role`, asked about an image.
struct Looker<'a, G> {
    generator: &'a G,
    role: LlmRole,
    cancellation: &'a CancellationToken,
}

#[async_trait]
impl<G: ChatGenerator> ImageDescriber for Looker<'_, G> {
    async fn describe(
        &self,
        system: &str,
        prompt: &str,
        image: &ImagePart,
    ) -> Result<String, String> {
        let generation = LlmChatGeneration {
            followups: Vec::new(),
            tools: Vec::new(),
            system_prompt: system.to_owned(),
            user_prompt: prompt.to_owned(),
            images: vec![LlmImageAttachment {
                media_type: image.media_type.clone(),
                data: image.data.clone(),
            }],
            maximum_tokens: None,
            context_window: None,
            temperature: Some(0.0),
            reply: ReplyFormat::Text,
            thinking: ThinkingRequest::Background,
        };
        self.generator
            .generate_for_role(self.role, generation, self.cancellation, &mut |_| {})
            .await
            .map_err(|error| error.to_string())
    }
}

#[async_trait]
impl<G: ChatGenerator> FileTools for SeeingFiles<'_, G> {
    async fn list_dir(&self, path: &str) -> ToolOutput {
        self.folder.list_dir(path).await
    }

    async fn read_file(&self, path: &str, offset: usize) -> ToolOutput {
        if offset == 0
            && let Some(output) = self.described(path).await
        {
            return output;
        }
        self.folder.read_file(path, offset).await
    }

    async fn read_page(&self, path: &str, page: u32) -> ToolOutput {
        if let Some(output) = self.described_page(path, page).await {
            return output;
        }
        self.folder.read_page(path, page).await
    }

    async fn grep(&self, pattern: &str, path: Option<&str>) -> ToolOutput {
        self.folder.grep(pattern, path).await
    }

    async fn glob(&self, pattern: &str, path: Option<&str>) -> ToolOutput {
        self.folder.glob(pattern, path).await
    }

    async fn footprint_path(&self, path: &str) -> Result<String, String> {
        self.folder.footprint_path(path).await
    }

    async fn read_whole(&self, path: &str, max: usize) -> Result<WholeText, String> {
        self.folder.read_whole(path, max).await
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use fm_vfs::ProviderRegistry;

    use super::*;
    use crate::agent::llm_profiles::LlmProfileError;

    /// Models of which only the `sighted` roles see, recording the images each was sent.
    struct Looking {
        sighted: &'static [LlmRole],
        seen: Mutex<Vec<(LlmRole, usize)>>,
    }

    #[async_trait]
    impl ChatGenerator for Looking {
        async fn accepts_images(&self, role: LlmRole) -> Result<bool, LlmProfileError> {
            Ok(self.sighted.contains(&role))
        }

        async fn generate_for_role(
            &self,
            role: LlmRole,
            generation: LlmChatGeneration,
            _cancellation: &CancellationToken,
            _on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
        ) -> Result<String, LlmProfileError> {
            let mut seen = self.seen.lock().expect("seen");
            seen.push((role, generation.images[0].data.len()));
            Ok("A red square.".to_owned())
        }
    }

    fn folder(path: &std::path::Path) -> FolderTools {
        let mut providers = ProviderRegistry::new();
        providers.register(std::sync::Arc::new(
            fm_vfs_local::LocalFileSystemProvider::new(),
        ));
        let location = url::Url::from_directory_path(path).expect("url");
        FolderTools::open(&providers, location.as_str())
    }

    #[tokio::test]
    async fn a_pdf_page_is_a_picture_for_a_model_that_sees_and_words_for_one_that_does_not() {
        const PDF: &[u8] = b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Count 1/Kids[3 0 R]>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n";
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("a.pdf"), PDF).expect("file");
        let model = Looking {
            sighted: &[LlmRole::Vision],
            seen: Mutex::new(Vec::new()),
        };
        for vision in [false, true] {
            let files = folder(dir.path()).with_vision(vision);
            let seeing = SeeingFiles {
                folder: &files,
                generator: &model,
                cancellation: CancellationToken::new(),
            };
            let output = seeing.read_page("a.pdf", 1).await;
            assert_eq!(output.images.len(), usize::from(vision), "{}", output.text);
            assert_eq!(output.text.contains("A red square."), !vision);
        }
        assert_eq!(model.seen.lock().expect("seen").len(), 1);
    }

    #[tokio::test]
    async fn an_image_is_described_only_when_something_can_see_it_and_the_model_cannot() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("a.png"), [1, 2, 3]).expect("file");
        let files = folder(dir.path());
        for (sighted, describer) in [
            (&[LlmRole::Chat][..], Some(LlmRole::Chat)),
            (&[LlmRole::Vision], Some(LlmRole::Vision)),
            (&[LlmRole::Chat, LlmRole::Vision], Some(LlmRole::Vision)),
            (&[], None),
        ] {
            let model = Looking {
                sighted,
                seen: Mutex::new(Vec::new()),
            };
            let seeing = SeeingFiles {
                folder: &files,
                generator: &model,
                cancellation: CancellationToken::new(),
            };
            let output = seeing.read_file("a.png", 0).await;
            assert_eq!(output.text.contains("A red square."), describer.is_some());
            assert!(output.images.is_empty());
            let asked: Vec<_> = model
                .seen
                .lock()
                .expect("seen")
                .iter()
                .map(|seen| seen.0)
                .collect();
            assert_eq!(asked, describer.into_iter().collect::<Vec<_>>());
        }
        // A model that sees gets the image itself, with no extra call.
        let files = folder(dir.path()).with_vision(true);
        let model = Looking {
            sighted: &[LlmRole::Chat],
            seen: Mutex::new(Vec::new()),
        };
        let seeing = SeeingFiles {
            folder: &files,
            generator: &model,
            cancellation: CancellationToken::new(),
        };
        assert_eq!(seeing.read_file("a.png", 0).await.images.len(), 1);
        assert!(model.seen.lock().expect("seen").is_empty());
    }
}
