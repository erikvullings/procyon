//! The HTTP headers protocol 2026-07-28 mirrors from the request body (task 0470): `Mcp-Method`,
//! `Mcp-Name` and the `Mcp-Param-*` headers a tool asks for with `x-mcp-header`.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;

/// `value` as an HTTP header value: as it is when it is plain visible ASCII without padding, else
/// `=?base64?…?=`. A plain value that looks like the sentinel is encoded too, so a server can tell
/// them apart.
pub(crate) fn encode_value(value: &str) -> String {
    let plain = value
        .bytes()
        .all(|byte| byte == b'\t' || (0x20..=0x7e).contains(&byte))
        && value.trim() == value
        && !(value.starts_with("=?base64?") && value.ends_with("?="));
    if plain {
        value.to_owned()
    } else {
        format!("=?base64?{}?=", STANDARD.encode(value))
    }
}

/// The value the `Mcp-Name` header carries: a tool or prompt name, or a resource URI.
pub(crate) fn name_of(method: &str, params: &Value) -> Option<String> {
    let field = match method {
        "tools/call" | "prompts/get" => "name",
        "resources/read" => "uri",
        _ => return None,
    };
    params.get(field)?.as_str().map(str::to_owned)
}

/// One tool argument a tool wants in a header: where it is, and the header's name part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParamHeader {
    /// The chain of `properties` keys to the argument.
    pub(crate) path: Vec<String>,
    /// The `x-mcp-header` value; the header is `Mcp-Param-{name}`.
    pub(crate) name: String,
}

fn is_token(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
}

/// The `x-mcp-header` annotations of an input schema, or why the tool must be left out: a bad
/// name, a name used twice (ignoring case), a type other than integer, string or boolean, or an
/// annotation anywhere but a chain of `properties` from the root.
pub(crate) fn param_headers(schema: &Value) -> Result<Vec<ParamHeader>, String> {
    let mut found = Vec::new();
    walk(schema, &mut Vec::new(), true, &mut found)?;
    let mut seen = std::collections::BTreeSet::new();
    for header in &found {
        if !seen.insert(header.name.to_ascii_lowercase()) {
            return Err(format!("x-mcp-header {:?} is used twice", header.name));
        }
    }
    Ok(found)
}

fn walk(
    node: &Value,
    path: &mut Vec<String>,
    reachable: bool,
    found: &mut Vec<ParamHeader>,
) -> Result<(), String> {
    let Some(object) = node.as_object() else {
        if let Some(items) = node.as_array() {
            for item in items {
                walk(item, path, false, found)?;
            }
        }
        return Ok(());
    };
    for (key, value) in object {
        match key.as_str() {
            "x-mcp-header" => {
                if !reachable || path.is_empty() {
                    return Err(
                        "x-mcp-header is not on a property reachable by `properties`".into(),
                    );
                }
                let name = value.as_str().unwrap_or_default();
                if !is_token(name) {
                    return Err(format!("{value} is not a usable x-mcp-header name"));
                }
                if !matches!(
                    object.get("type").and_then(Value::as_str),
                    Some("integer" | "string" | "boolean")
                ) {
                    return Err(format!(
                        "x-mcp-header {name:?} is on a property that is not an integer, string or boolean"
                    ));
                }
                found.push(ParamHeader {
                    path: path.clone(),
                    name: name.to_owned(),
                });
            }
            "properties" if reachable => {
                if let Some(properties) = value.as_object() {
                    for (property, schema) in properties {
                        path.push(property.clone());
                        walk(schema, path, true, found)?;
                        path.pop();
                    }
                }
            }
            _ => walk(value, path, false, found)?,
        }
    }
    Ok(())
}

/// The `Mcp-Param-*` headers for one call: each annotated argument that is present, as text.
pub(crate) fn param_header_values(
    headers: &[ParamHeader],
    arguments: &Value,
) -> Vec<(String, String)> {
    headers
        .iter()
        .filter_map(|header| {
            let value = header
                .path
                .iter()
                .try_fold(arguments, |value, key| value.get(key))?;
            let text = match value {
                Value::String(text) => text.clone(),
                Value::Bool(flag) => flag.to_string(),
                Value::Number(number) if number.is_i64() || number.is_u64() => number.to_string(),
                _ => return None,
            };
            Some((format!("Mcp-Param-{}", header.name), encode_value(&text)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn values_are_sent_as_they_are_or_in_the_base64_sentinel() {
        assert_eq!(encode_value("us-west1"), "us-west1");
        assert_eq!(
            encode_value("Hello, 世界"),
            "=?base64?SGVsbG8sIOS4lueVjA==?="
        );
        assert_eq!(encode_value(" padded "), "=?base64?IHBhZGRlZCA=?=");
        assert_eq!(encode_value("line1\nline2"), "=?base64?bGluZTEKbGluZTI=?=");
        assert_eq!(
            encode_value("=?base64?literal?="),
            "=?base64?PT9iYXNlNjQ/bGl0ZXJhbD89?="
        );
    }

    #[test]
    fn the_name_header_follows_the_method() {
        let params = json!({"name": "get_weather", "uri": "file:///a"});
        assert_eq!(
            name_of("tools/call", &params).as_deref(),
            Some("get_weather")
        );
        assert_eq!(
            name_of("prompts/get", &params).as_deref(),
            Some("get_weather")
        );
        assert_eq!(
            name_of("resources/read", &params).as_deref(),
            Some("file:///a")
        );
        assert_eq!(name_of("tools/list", &params), None);
    }

    #[test]
    fn annotated_arguments_become_headers() {
        let schema = json!({
            "type": "object",
            "properties": {
                "region": {"type": "string", "x-mcp-header": "Region"},
                "query": {"type": "string"},
                "opts": {"type": "object", "properties": {
                    "dry": {"type": "boolean", "x-mcp-header": "Dry"},
                    "n": {"type": "integer", "x-mcp-header": "Count"}
                }}
            }
        });
        let headers = param_headers(&schema).unwrap();
        assert_eq!(headers.len(), 3);
        let values = param_header_values(
            &headers,
            &json!({"region": "us-west1", "query": "x", "opts": {"dry": true, "n": 42}}),
        );
        assert!(values.contains(&("Mcp-Param-Region".into(), "us-west1".into())));
        assert!(values.contains(&("Mcp-Param-Dry".into(), "true".into())));
        assert!(values.contains(&("Mcp-Param-Count".into(), "42".into())));
        // A missing or null argument has no header.
        let none = param_header_values(&headers, &json!({"region": null, "opts": {}}));
        assert!(none.is_empty(), "{none:?}");
    }

    #[test]
    fn a_tool_with_a_bad_annotation_is_refused() {
        let bad = |schema: Value| param_headers(&schema).unwrap_err();
        let on = |inner: Value| json!({"type": "object", "properties": {"a": inner}});
        assert!(bad(on(json!({"type": "number", "x-mcp-header": "A"}))).contains("not an integer"));
        assert!(bad(on(json!({"type": "string", "x-mcp-header": ""}))).contains("usable"));
        assert!(bad(on(json!({"type": "string", "x-mcp-header": "a b"}))).contains("usable"));
        assert!(
            bad(json!({"type": "object", "properties": {
                "a": {"type": "string", "x-mcp-header": "Same"},
                "b": {"type": "string", "x-mcp-header": "same"}}}))
            .contains("twice")
        );
        // Under items, a composition keyword or a $ref the chain is not just `properties`.
        assert!(
            bad(on(
                json!({"type": "array", "items": {"type": "string", "x-mcp-header": "A"}})
            ))
            .contains("reachable")
        );
        assert!(bad(json!({"type": "object", "anyOf": [{"properties": {"a": {"type": "string", "x-mcp-header": "A"}}}]}))
            .contains("reachable"));
        assert!(bad(json!({"type": "string", "x-mcp-header": "Root"})).contains("reachable"));
    }
}
