//! One collected item.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::address::canonical_url;

/// The value of `format` in every record written here.
pub const RESEARCH_FORMAT: &str = "research/1";

/// What a record is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordType {
    /// What is said in a video.
    YoutubeCaptions,
    /// A comment under a video.
    YoutubeComment,
    /// A post in a Telegram channel.
    TelegramPost,
    /// A page of a website.
    WebArticle,
}

impl RecordType {
    /// The name in the file.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::YoutubeCaptions => "youtube_captions",
            Self::YoutubeComment => "youtube_comment",
            Self::TelegramPost => "telegram_post",
            Self::WebArticle => "web_article",
        }
    }

    /// The type with this name in a file.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        [
            Self::YoutubeCaptions,
            Self::YoutubeComment,
            Self::TelegramPost,
            Self::WebArticle,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == name)
    }
}

/// Where a record was published. Everything else known about a channel is kept once, in
/// `channels.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Channel {
    /// The channel's own id: a YouTube channel id, a Telegram name, a host name.
    pub name: String,
    /// The name people know it by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// `youtube`, `telegram` or `web`.
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

/// A piece of a transcript: the second it starts at and its text. Written as `[14,"text"]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Segment(pub u32, pub String);

/// One line of a research file. Unknown values are `None` and left out of the file; in particular
/// `pub_date` is never filled with the time of collecting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResearchRecord {
    /// [`RESEARCH_FORMAT`].
    pub format: String,
    /// The same each time the item is collected.
    pub id: String,
    /// What it is.
    #[serde(rename = "type")]
    pub kind: RecordType,
    /// Title, or the first line of a post.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The content, plain text or Markdown.
    pub text: String,
    /// Where it can be read.
    pub url: String,
    /// Language code, e.g. `nl`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Where it was published.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<Channel>,
    /// When it was published, Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pub_date: Option<i64>,
    /// When it was collected, Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<i64>,
    /// The record this one answers: the video of a comment, or the comment of a reply.
    #[serde(rename = "parentId", default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    /// Views when collected.
    #[serde(
        rename = "viewsCount",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub views: Option<u64>,
    /// Likes when collected.
    #[serde(
        rename = "likesCount",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub likes: Option<u64>,
    /// Comments when collected.
    #[serde(
        rename = "commentsCount",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub comments: Option<u64>,
    /// A transcript with its times.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub segments: Vec<Segment>,
}

impl ResearchRecord {
    /// A record of an item that its source gives an id (a video, comment or post).
    #[must_use]
    pub fn with_source_id(
        kind: RecordType,
        source_id: &str,
        url: impl Into<String>,
        text: impl Into<String>,
    ) -> Self {
        Self::new(kind, Self::id_of(kind, source_id), url.into(), text.into())
    }

    /// A record of a page, identified by its [canonical address](canonical_url).
    #[must_use]
    pub fn article(url: &str, text: impl Into<String>) -> Self {
        let url = canonical_url(url);
        let mut short = String::with_capacity(32);
        for byte in &Sha256::digest(url.as_bytes())[..16] {
            let _ = write!(short, "{byte:02x}");
        }
        let id = Self::id_of(RecordType::WebArticle, &short);
        Self::new(RecordType::WebArticle, id, url, text.into())
    }

    /// The record id of the item with `source_id` at its source.
    #[must_use]
    pub fn id_of(kind: RecordType, source_id: &str) -> String {
        format!("{}:{source_id}", kind.as_str())
    }

    fn new(kind: RecordType, id: String, url: String, text: String) -> Self {
        Self {
            format: RESEARCH_FORMAT.to_owned(),
            id,
            kind,
            title: None,
            text,
            url,
            language: None,
            channel: None,
            pub_date: None,
            created: None,
            parent_id: None,
            views: None,
            likes: None,
            comments: None,
            segments: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_round_trips_with_the_names_of_the_format() {
        let mut record = ResearchRecord::with_source_id(
            RecordType::YoutubeCaptions,
            "XLcHvJLLaKs",
            "https://www.youtube.com/watch?v=XLcHvJLLaKs",
            "een\ntwee",
        );
        record.title = Some("Titel".to_owned());
        record.language = Some("nl".to_owned());
        record.channel = Some(Channel {
            name: "UC1".to_owned(),
            title: Some("Kanaal".to_owned()),
            kind: Some("youtube".to_owned()),
        });
        record.pub_date = Some(1_764_201_600);
        record.created = Some(1_764_341_240);
        record.parent_id = Some("p".to_owned());
        record.views = Some(3);
        record.likes = Some(2);
        record.comments = Some(1);
        record.segments = vec![Segment(0, "een".to_owned()), Segment(14, "twee".to_owned())];
        let line = serde_json::to_string(&record).expect("line");
        assert_eq!(
            line,
            r#"{"format":"research/1","id":"youtube_captions:XLcHvJLLaKs","type":"youtube_captions","title":"Titel","text":"een\ntwee","url":"https://www.youtube.com/watch?v=XLcHvJLLaKs","language":"nl","channel":{"name":"UC1","title":"Kanaal","type":"youtube"},"pub_date":1764201600,"created":1764341240,"parentId":"p","viewsCount":3,"likesCount":2,"commentsCount":1,"segments":[[0,"een"],[14,"twee"]]}"#
        );
        assert_eq!(
            serde_json::from_str::<ResearchRecord>(&line).expect("record"),
            record
        );
    }

    #[test]
    fn unknown_values_are_left_out() {
        let record = ResearchRecord::with_source_id(
            RecordType::TelegramPost,
            "durov/565",
            "https://t.me/durov/565",
            "post",
        );
        assert_eq!(
            serde_json::to_string(&record).expect("line"),
            r#"{"format":"research/1","id":"telegram_post:durov/565","type":"telegram_post","text":"post","url":"https://t.me/durov/565"}"#
        );
    }

    #[test]
    fn an_article_has_one_id_however_it_is_reached() {
        let one = ResearchRecord::article("https://news.example/a?utm_source=rss", "x");
        let two = ResearchRecord::article("https://news.example/a#comments", "x");
        assert_eq!(one.id, two.id);
        assert_eq!(one.url, "https://news.example/a");
        assert_ne!(
            one.id,
            ResearchRecord::article("https://news.example/b", "x").id
        );
    }
}
