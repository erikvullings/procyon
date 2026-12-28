//! Headers, body and attachment list of an e-mail file (task 0520).

use base64::Engine as _;
use fm_domain::Location;
use fm_transport_dto::{MailAttachmentDto, MailInlineImageDto, MailPreviewDto, ReadMailRequestDto};
use fm_vfs::ProviderRegistry;

use crate::error::ApplicationError;
use crate::media::thumbnails::read_whole_file_within;

/// Longest body text handed to the web view, per form.
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
/// Largest total of inline images.
const MAX_INLINE_BYTES: usize = 8 * 1024 * 1024;

pub(crate) async fn read_mail(
    providers: &ProviderRegistry,
    request: ReadMailRequestDto,
) -> Result<MailPreviewDto, ApplicationError> {
    let location: Location = request.location.into();
    let bytes =
        read_whole_file_within(providers, &location, fm_archive::mail::MAX_MAIL_BYTES).await?;
    tokio::task::spawn_blocking(move || fm_archive::mail::read_mail(&bytes).map(preview))
        .await
        .map_err(|_| ApplicationError::Internal)?
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))
}

/// Cuts a long body at a character boundary.
fn bounded(text: Option<String>, truncated: &mut bool) -> Option<String> {
    text.map(|mut text| {
        if text.len() > MAX_BODY_BYTES {
            let mut end = MAX_BODY_BYTES;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            *truncated = true;
        }
        text
    })
}

fn preview(mail: fm_archive::mail::MailMessage) -> MailPreviewDto {
    let mut truncated = mail.truncated;
    let mut inline = 0;
    let mut inline_images = Vec::new();
    for attachment in &mail.attachments {
        let (Some(content_id), true) = (
            &attachment.content_id,
            matches!(
                attachment.content_type.as_str(),
                "image/png" | "image/jpeg" | "image/gif" | "image/webp"
            ),
        ) else {
            continue;
        };
        if inline + attachment.data.len() > MAX_INLINE_BYTES {
            truncated = true;
            continue;
        }
        inline += attachment.data.len();
        inline_images.push(MailInlineImageDto {
            content_id: content_id.clone(),
            data_uri: format!(
                "data:{};base64,{}",
                attachment.content_type,
                base64::engine::general_purpose::STANDARD.encode(&attachment.data)
            ),
        });
    }
    let text = bounded(mail.text, &mut truncated);
    let html = bounded(mail.html, &mut truncated);
    MailPreviewDto {
        subject: mail.subject,
        from: mail.from,
        to: mail.to,
        cc: mail.cc,
        date: mail.date.map(|date| date.timestamp()),
        text,
        html,
        inline_images,
        attachments: mail
            .attachments
            .into_iter()
            .map(|attachment| MailAttachmentDto {
                size: attachment.data.len() as u64,
                name: attachment.name,
                content_type: attachment.content_type,
            })
            .collect(),
        truncated,
    }
}

#[cfg(test)]
mod tests {
    use fm_vfs_local::LocalFileSystemProvider;

    use super::*;

    const EML: &str = "Subject: Chart\nFrom: a@example.com\n\
        Content-Type: multipart/related; boundary=b\n\n--b\nContent-Type: text/html\n\n\
        <img src=\"cid:c1\">\n--b\nContent-Type: image/png\nContent-ID: <c1>\n\
        Content-Transfer-Encoding: base64\n\niVBORw0K\n--b--\n";

    async fn read(name: &str, contents: &[u8]) -> Result<MailPreviewDto, ApplicationError> {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join(name);
        std::fs::write(&path, contents).expect("write fixture");
        let mut providers = ProviderRegistry::new();
        providers.register(std::sync::Arc::new(LocalFileSystemProvider));
        let location = Location::from_native_path(&path).expect("location");
        read_mail(
            &providers,
            ReadMailRequestDto {
                location: location.into(),
            },
        )
        .await
    }

    #[tokio::test]
    async fn preview_returns_the_body_with_its_inline_images() {
        let mail = read("chart.eml", EML.as_bytes()).await.expect("mail");
        assert_eq!(mail.subject.as_deref(), Some("Chart"));
        assert_eq!(mail.inline_images[0].content_id, "c1");
        assert_eq!(
            mail.inline_images[0].data_uri,
            "data:image/png;base64,iVBORw0K"
        );
        assert_eq!(mail.attachments[0].size, 6);
        assert!(!mail.truncated);
    }

    #[tokio::test]
    async fn preview_refuses_a_file_that_is_not_mail() {
        assert!(matches!(
            read("notes.eml", b"plain notes").await,
            Err(ApplicationError::InvalidRequest(_))
        ));
    }
}
