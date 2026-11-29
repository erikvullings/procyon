//! A tool result's content as text for the model: text as it is, other kinds as short descriptions.

use serde_json::Value;

/// The text of a `tools/call` result, and whether the tool reported failure (`isError`).
pub(crate) fn result_text(result: &Value) -> (String, bool) {
    let failed = result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut parts: Vec<String> = result
        .get("content")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(item_text).collect())
        .unwrap_or_default();
    if parts.is_empty()
        && let Some(structured) = result.get("structuredContent")
    {
        parts.push(structured.to_string());
    }
    (parts.join("\n"), failed)
}

fn item_text(item: &Value) -> Option<String> {
    match item.get("type").and_then(Value::as_str)? {
        "text" => item.get("text").and_then(Value::as_str).map(str::to_owned),
        "image" | "audio" => {
            let kind = item.get("type").and_then(Value::as_str).unwrap_or("data");
            let mime = item
                .get("mimeType")
                .and_then(Value::as_str)
                .unwrap_or("unknown type");
            let size = item.get("data").and_then(Value::as_str).map_or(0, str::len);
            Some(format!(
                "[{kind}: {mime}, about {} bytes, not shown]",
                size / 4 * 3
            ))
        }
        "resource" => {
            let resource = item.get("resource")?;
            let uri = resource.get("uri").and_then(Value::as_str).unwrap_or("?");
            match resource.get("text").and_then(Value::as_str) {
                Some(text) => Some(format!("[resource {uri}]\n{text}")),
                None => Some(format!(
                    "[resource {uri}: {}, binary, not shown]",
                    resource
                        .get("mimeType")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown type")
                )),
            }
        }
        "resource_link" => item
            .get("uri")
            .and_then(Value::as_str)
            .map(|uri| format!("[resource link: {uri}]")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn text_images_and_resources_become_text() {
        let result = json!({"content": [
            {"type": "text", "text": "hello"},
            {"type": "image", "mimeType": "image/png", "data": "AAAAAAAA"},
            {"type": "resource", "resource": {"uri": "file:///a", "text": "body"}},
            {"type": "resource", "resource": {"uri": "file:///b", "mimeType": "application/pdf", "blob": "AA"}},
            {"type": "resource_link", "uri": "https://example.com/x"},
            {"type": "unknown"}
        ]});
        let (text, failed) = result_text(&result);
        assert!(!failed);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "hello");
        assert_eq!(lines[1], "[image: image/png, about 6 bytes, not shown]");
        assert_eq!(lines[2], "[resource file:///a]");
        assert_eq!(lines[3], "body");
        assert_eq!(
            lines[4],
            "[resource file:///b: application/pdf, binary, not shown]"
        );
        assert_eq!(lines[5], "[resource link: https://example.com/x]");
        assert_eq!(lines.len(), 6);
    }

    #[test]
    fn is_error_and_structured_content_are_read() {
        let (text, failed) =
            result_text(&json!({"isError": true, "content": [{"type": "text", "text": "boom"}]}));
        assert!(failed);
        assert_eq!(text, "boom");
        let (text, _) = result_text(&json!({"structuredContent": {"n": 1}}));
        assert_eq!(text, "{\"n\":1}");
    }
}
