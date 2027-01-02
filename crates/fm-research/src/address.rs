//! The address that identifies a page: the same page reached in different ways gives one address.

use url::Url;

/// Query parameters that say how someone got to a page, not which page it is.
const TRACKING: &[&str] = &[
    "fbclid", "gclid", "dclid", "msclkid", "yclid", "igshid", "mc_cid", "mc_eid", "_ga",
];

/// `address` without its fragment and tracking parameters. Forms of one YouTube video (short links,
/// shorts, a time, a comment) and of one Telegram post give that video's or post's own address.
/// Text that is no address is returned as it is.
#[must_use]
pub fn canonical_url(address: &str) -> String {
    let address = address.trim();
    if let Some(video) = youtube_video_id(address) {
        return format!("https://www.youtube.com/watch?v={video}");
    }
    let Ok(mut url) = Url::parse(address) else {
        return address.to_owned();
    };
    url.set_fragment(None);
    if url.host_str() == Some("t.me") {
        if let Some(path) = url
            .path()
            .strip_prefix("/s/")
            .map(|rest| format!("/{rest}"))
        {
            url.set_path(&path);
        }
        url.set_query(None);
        return url.to_string();
    }
    if url.query().is_some() {
        let kept: Vec<(String, String)> = url
            .query_pairs()
            .filter(|(name, _)| !is_tracking(name))
            .map(|(name, value)| (name.into_owned(), value.into_owned()))
            .collect();
        if kept.len() != url.query_pairs().count() {
            url.set_query(None);
            if !kept.is_empty() {
                url.query_pairs_mut().extend_pairs(kept);
            }
        }
    }
    url.to_string()
}

fn is_tracking(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("utm_") || TRACKING.contains(&name.as_str())
}

/// The id of the YouTube video `address` points to.
#[must_use]
pub fn youtube_video_id(address: &str) -> Option<String> {
    let url = Url::parse(address.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?;
    let first_segment = |url: &Url| url.path_segments()?.next().map(str::to_owned);
    let id = match host {
        "youtu.be" => first_segment(&url)?,
        "youtube.com"
        | "www.youtube.com"
        | "m.youtube.com"
        | "music.youtube.com"
        | "www.youtube-nocookie.com" => {
            let mut segments = url.path_segments()?;
            match segments.next()? {
                "watch" => url
                    .query_pairs()
                    .find(|(name, _)| name == "v")
                    .map(|(_, value)| value.into_owned())?,
                "shorts" | "live" | "embed" | "v" => segments.next()?.to_owned(),
                _ => return None,
            }
        }
        _ => return None,
    };
    is_video_id(&id).then_some(id)
}

/// Whether `id` has the form of a YouTube video id.
fn is_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_form_of_a_video_address_is_one_address() {
        let own = "https://www.youtube.com/watch?v=XLcHvJLLaKs";
        for form in [
            own,
            "https://youtu.be/XLcHvJLLaKs?si=abc",
            "https://m.youtube.com/watch?list=PL1&v=XLcHvJLLaKs&t=14s",
            "https://www.youtube.com/shorts/XLcHvJLLaKs",
            "https://www.youtube.com/watch?v=XLcHvJLLaKs&lc=UgxComment",
        ] {
            assert_eq!(canonical_url(form), own, "{form}");
        }
        assert_eq!(youtube_video_id("https://www.youtube.com/@JornLuka"), None);
        assert_eq!(
            youtube_video_id("https://evil.example/watch?v=XLcHvJLLaKs"),
            None
        );
        assert_eq!(youtube_video_id("https://youtu.be/--exec"), None);
    }

    #[test]
    fn tracking_goes_and_the_rest_of_the_query_stays() {
        assert_eq!(
            canonical_url("https://News.example/a?id=7&utm_source=x&fbclid=y#top"),
            "https://news.example/a?id=7"
        );
        assert_eq!(
            canonical_url("https://news.example/a?utm_source=x"),
            "https://news.example/a"
        );
        // Untouched queries keep their exact spelling.
        assert_eq!(
            canonical_url("https://news.example/a?q=een%20twee"),
            "https://news.example/a?q=een%20twee"
        );
        assert_eq!(
            canonical_url("https://t.me/s/durov/565?single"),
            "https://t.me/durov/565"
        );
        assert_eq!(canonical_url(" no address "), "no address");
    }
}
