//! Checks values against the JSON Schema of a tool's arguments or of a structured answer (tasks
//! 0369 and 0368). Only the keywords the schemas `schemars` writes for our types use are checked;
//! the rest are ignored, and [`UNSUPPORTED_KEYWORDS`] names them so nobody assumes otherwise.

use serde_json::Value;

/// Schema keywords this checker ignores. A schema that uses one still validates; the value is just
/// not tested against it, so a tool must not rely on it for safety.
pub const UNSUPPORTED_KEYWORDS: &[&str] = &[
    "$ref",
    "allOf",
    "anyOf",
    "oneOf",
    "not",
    "if",
    "then",
    "else",
    "pattern",
    "format",
    "minLength",
    "maxLength",
    "minItems",
    "maxItems",
    "uniqueItems",
    "multipleOf",
    "exclusiveMinimum",
    "exclusiveMaximum",
    "patternProperties",
    "propertyNames",
    "prefixItems",
    "contains",
    "dependentRequired",
];

/// Most problems reported at once; the first few are enough for the model to fix a call.
const MAX_PROBLEMS: usize = 3;

/// `Ok` when `value` fits `schema`, else the problems, each naming the JSON path and what was
/// expected (`items[1].count: expected integer, got string`).
pub(crate) fn validate(schema: &Value, value: &Value) -> Result<(), String> {
    let mut problems = Vec::new();
    check(schema, value, "", &mut problems);
    if problems.is_empty() {
        Ok(())
    } else {
        problems.truncate(MAX_PROBLEMS);
        Err(problems.join("; "))
    }
}

/// Turns whole floats (`3.0`) into integers wherever the schema asks for one. Models write
/// integers that way, the check accepts them, and serde would refuse them for an integer field.
pub(crate) fn whole_floats_to_integers(schema: &Value, value: &mut Value) {
    let integer = match schema.get("type") {
        Some(Value::String(kind)) => kind == "integer",
        Some(Value::Array(kinds)) => kinds.iter().any(|kind| kind == "integer"),
        _ => false,
    };
    if integer
        && let Some(number) = value.as_f64()
        && value.is_f64()
        && number.fract() == 0.0
        && number.abs() < 9.0e15
    {
        *value = Value::from(number as i64);
        return;
    }
    if let (Some(properties), Some(object)) = (
        schema.get("properties").and_then(Value::as_object),
        value.as_object_mut(),
    ) {
        for (name, property) in properties {
            if let Some(child) = object.get_mut(name) {
                whole_floats_to_integers(property, child);
            }
        }
    }
    if let (Some(items), Some(list)) = (schema.get("items"), value.as_array_mut()) {
        for item in list {
            whole_floats_to_integers(items, item);
        }
    }
}

fn check(schema: &Value, value: &Value, path: &str, problems: &mut Vec<String>) {
    let at = if path.is_empty() { "arguments" } else { path };
    if let Some(expected) = schema.get("type")
        && !type_matches(expected, value)
    {
        problems.push(format!(
            "{at}: expected {}, got {}",
            expected_text(expected),
            kind_of(value)
        ));
        return;
    }
    if let Some(members) = schema.get("enum").and_then(Value::as_array)
        && !members.contains(value)
    {
        let listed: Vec<String> = members.iter().map(Value::to_string).collect();
        problems.push(format!("{at}: must be one of {}", listed.join(", ")));
        return;
    }
    if let Some(constant) = schema.get("const")
        && constant != value
    {
        problems.push(format!("{at}: must be {constant}"));
        return;
    }
    if let Some(number) = value.as_f64() {
        if let Some(minimum) = schema.get("minimum").and_then(Value::as_f64)
            && number < minimum
        {
            problems.push(format!("{at}: must be at least {minimum}"));
        }
        if let Some(maximum) = schema.get("maximum").and_then(Value::as_f64)
            && number > maximum
        {
            problems.push(format!("{at}: must be at most {maximum}"));
        }
    }
    if let Some(object) = value.as_object() {
        check_object(schema, object, path, problems);
    }
    if let (Some(items), Some(list)) = (schema.get("items"), value.as_array()) {
        for (index, item) in list.iter().enumerate() {
            check(items, item, &format!("{path}[{index}]"), problems);
        }
    }
}

fn check_object(
    schema: &Value,
    object: &serde_json::Map<String, Value>,
    path: &str,
    problems: &mut Vec<String>,
) {
    let required: Vec<&str> = schema
        .get("required")
        .and_then(Value::as_array)
        .map(|names| names.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let properties = schema.get("properties").and_then(Value::as_object);
    let join = |name: &str| {
        if path.is_empty() {
            name.to_owned()
        } else {
            format!("{path}.{name}")
        }
    };
    for name in &required {
        if !object.contains_key(*name) {
            problems.push(format!("{}: missing required field", join(name)));
        }
    }
    for (name, value) in object {
        match properties.and_then(|properties| properties.get(name)) {
            // An optional field may be sent as null: serde reads it as absent.
            Some(_) if value.is_null() && !required.contains(&name.as_str()) => {}
            Some(property) => check(property, value, &join(name), problems),
            None => match schema.get("additionalProperties") {
                Some(Value::Bool(false)) => {
                    problems.push(format!("{}: unknown field", join(name)));
                }
                Some(extra @ Value::Object(_)) => check(extra, value, &join(name), problems),
                _ => {}
            },
        }
    }
}

fn type_matches(expected: &Value, value: &Value) -> bool {
    match expected {
        Value::String(kind) => kind_matches(kind, value),
        Value::Array(kinds) => kinds
            .iter()
            .filter_map(Value::as_str)
            .any(|kind| kind_matches(kind, value)),
        _ => true,
    }
}

fn kind_matches(kind: &str, value: &Value) -> bool {
    match kind {
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        "number" => value.is_number(),
        // Whole floats (`3.0`) count as integers, as serde reads them.
        "integer" => value
            .as_f64()
            .is_some_and(|number| number.is_finite() && number.fract() == 0.0),
        _ => true,
    }
}

fn expected_text(expected: &Value) -> String {
    match expected {
        Value::Array(kinds) => kinds
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" or "),
        other => other.as_str().unwrap_or("a different type").to_owned(),
    }
}

fn kind_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

#[cfg(test)]
mod tests;
