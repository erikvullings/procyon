//! `web_search` through a SearXNG instance (task 0472): `GET {base}/search?q=…&format=json`.
//! The instance is the person's choice (often on their own machine or network), so its address is
//! allowed where `web_fetch` would refuse it; only the query leaves, and the answer is bounded.
//! The instance is the `webSearchUrl` setting; `PROCYON_SEARXNG_URL` names it for headless runs that
//! have no settings. Without either the tool is hidden from the model.

use std::time::Duration;

use async_trait::async_trait;
use reqwest::Url;
use sendril_agent::{SearchHit, WebError, WebSearch};
use serde_json::Value;

/// Most bytes read from one answer.
const MAX_ANSWER_BYTES: usize = 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20);

/// A SearXNG instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Searxng {
    base: Url,
}

impl Searxng {
    /// The instance at `base` (`http://localhost:8080`); `None` for an address that is no web
    /// address.
    pub(crate) fn new(base: &str) -> Option<Self> {
        let base = Url::parse(base.trim().trim_end_matches('/')).ok()?;
        matches!(base.scheme(), "http" | "https").then_some(Self { base })
    }

    /// The instance named by `PROCYON_SEARXNG_URL`, if any.
    pub(crate) fn from_env() -> Option<Self> {
        Self::new(&std::env::var("PROCYON_SEARXNG_URL").ok()?)
    }

    fn url(&self, query: &str) -> Url {
        let mut url = self.base.clone();
        let path = format!("{}/search", url.path().trim_end_matches('/'));
        url.set_path(&path);
        url.query_pairs_mut()
            .append_pair("q", query)
            .append_pair("format", "json");
        url
    }
}

/// The hits of a SearXNG JSON answer, at most `limit`; entries without a web address are skipped.
pub(crate) fn hits_of(answer: &Value, limit: usize) -> Vec<SearchHit> {
    let text = |value: &Value, key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    answer
        .get("results")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|hit| {
            text(hit, "url").starts_with("https://") || text(hit, "url").starts_with("http://")
        })
        .take(limit)
        .map(|hit| SearchHit {
            title: text(hit, "title"),
            url: text(hit, "url"),
            snippet: text(hit, "content"),
        })
        .collect()
}

#[async_trait]
impl WebSearch for Searxng {
    async fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, WebError> {
        let unreachable = |why: String| WebError::Unreachable(format!("the search failed: {why}"));
        let client = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("Procyon/web_search")
            .build()
            .map_err(|error| unreachable(error.to_string()))?;
        let mut response = client
            .get(self.url(query))
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(|error| unreachable(error.to_string()))?;
        if !response.status().is_success() {
            return Err(unreachable(format!(
                "the search engine answered {} (does it allow format=json?)",
                response.status()
            )));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|error| unreachable(error.to_string()))?
        {
            body.extend_from_slice(&chunk);
            if body.len() > MAX_ANSWER_BYTES {
                return Err(WebError::Unreadable(
                    "the search answer is too large.".to_owned(),
                ));
            }
        }
        let answer: Value = serde_json::from_slice(&body)
            .map_err(|_| WebError::Unreadable("the search answer is not JSON.".to_owned()))?;
        Ok(hits_of(&answer, limit))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_request_url_carries_only_the_query() {
        let engine = Searxng::new(" http://localhost:8080/ ").unwrap();
        assert_eq!(
            engine.url("rust & async").as_str(),
            "http://localhost:8080/search?q=rust+%26+async&format=json"
        );
        let nested = Searxng::new("https://example.org/searx/").unwrap();
        assert_eq!(nested.url("x").path(), "/searx/search");
        assert!(Searxng::new("ftp://x").is_none() && Searxng::new("nonsense").is_none());
    }

    #[test]
    fn hits_are_read_bounded_and_without_non_web_addresses() {
        let answer = json!({"results": [
            {"title": " A ", "url": "https://a.example/", "content": "about a"},
            {"title": "B", "url": "javascript:alert(1)", "content": "bad"},
            {"title": "C", "url": "http://c.example/"},
            {"title": "D", "url": "https://d.example/"},
        ]});
        let hits = hits_of(&answer, 2);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].title, "A");
        assert_eq!(hits[1].snippet, "");
        assert!(hits_of(&json!({}), 5).is_empty());
    }

    #[tokio::test]
    async fn a_real_answer_over_http_is_parsed() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = vec![0; 2048];
            let read = socket.read(&mut request).await.unwrap();
            assert!(
                String::from_utf8_lossy(&request[..read])
                    .starts_with("GET /search?q=hello&format=json")
            );
            let body =
                r#"{"results":[{"title":"Hi","url":"https://h.example/","content":"hello"}]}"#;
            let reply = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(reply.as_bytes()).await.unwrap();
        });
        let engine = Searxng::new(&format!("http://127.0.0.1:{port}")).unwrap();
        let hits = engine.search("hello", 5).await.unwrap();
        assert_eq!(
            hits,
            vec![SearchHit {
                title: "Hi".into(),
                url: "https://h.example/".into(),
                snippet: "hello".into()
            }]
        );
    }
}
