use serde_json::json;

use super::*;

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "path": {"type": "string"},
            "count": {"type": "integer", "minimum": 1, "maximum": 10},
            "mode": {"type": "string", "enum": ["fast", "slow"]},
            "items": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {"name": {"type": "string"}, "size": {"type": "integer"}},
                    "required": ["name"]
                }
            },
            "note": {"type": "string"}
        },
        "required": ["path"]
    })
}

#[test]
fn a_valid_value_passes() {
    let value = json!({"path": "a", "count": 3, "mode": "fast", "items": [{"name": "x"}]});
    assert_eq!(validate(&schema(), &value), Ok(()));
}

#[test]
fn a_wrong_type_names_the_path_and_the_expected_type() {
    let error = validate(&schema(), &json!({"path": 5})).unwrap_err();
    assert_eq!(error, "path: expected string, got number");
}

#[test]
fn an_enum_mismatch_lists_the_members() {
    let error = validate(&schema(), &json!({"path": "a", "mode": "medium"})).unwrap_err();
    assert_eq!(error, "mode: must be one of \"fast\", \"slow\"");
}

#[test]
fn numbers_outside_the_range_are_refused() {
    let low = validate(&schema(), &json!({"path": "a", "count": 0})).unwrap_err();
    let high = validate(&schema(), &json!({"path": "a", "count": 11})).unwrap_err();
    assert_eq!(low, "count: must be at least 1");
    assert_eq!(high, "count: must be at most 10");
}

#[test]
fn a_nested_item_error_names_its_path() {
    let value = json!({"path": "a", "items": [{"name": "x"}, {"name": 4}, {"size": 1}]});
    let error = validate(&schema(), &value).unwrap_err();
    assert!(
        error.contains("items[1].name: expected string, got number"),
        "{error}"
    );
    assert!(
        error.contains("items[2].name: missing required field"),
        "{error}"
    );
}

#[test]
fn whole_floats_are_integers_but_fractions_are_not() {
    assert_eq!(
        validate(&schema(), &json!({"path": "a", "count": 3.0})),
        Ok(())
    );
    let error = validate(&schema(), &json!({"path": "a", "count": 2.5})).unwrap_err();
    assert_eq!(error, "count: expected integer, got number");
}

#[test]
fn whole_floats_become_integers_where_the_schema_wants_one() {
    let mut value = json!({"path": "a", "count": 3.0, "items": [{"name": "x", "size": 2.0}]});
    whole_floats_to_integers(&schema(), &mut value);
    assert_eq!(value["count"], json!(3));
    assert!(value["count"].is_i64());
    assert!(value["items"][0]["size"].is_i64());
    // A fraction stays, and the check then refuses it.
    let mut value = json!({"path": "a", "count": 2.5});
    whole_floats_to_integers(&schema(), &mut value);
    assert!(value["count"].is_f64());
}

#[test]
fn an_optional_field_may_be_null() {
    assert_eq!(
        validate(&schema(), &json!({"path": "a", "note": null})),
        Ok(())
    );
    assert!(validate(&schema(), &json!({"path": null})).is_err());
}

#[test]
fn additional_properties_false_rejects_unknown_fields() {
    let strict = json!({
        "type": "object",
        "properties": {"a": {"type": "string"}},
        "additionalProperties": false
    });
    assert_eq!(
        validate(&strict, &json!({"a": "x", "b": 1})).unwrap_err(),
        "b: unknown field"
    );
}

#[test]
fn const_is_checked() {
    let schema = json!({"const": 7});
    assert_eq!(validate(&schema, &json!(7)), Ok(()));
    assert_eq!(
        validate(&schema, &json!(8)).unwrap_err(),
        "arguments: must be 7"
    );
}

#[test]
fn unsupported_keywords_are_ignored_and_listed() {
    // Each of these would reject the value if it were checked; none is.
    let mut schema = serde_json::Map::new();
    for keyword in UNSUPPORTED_KEYWORDS {
        schema.insert((*keyword).to_owned(), json!(1));
    }
    schema.insert("type".to_owned(), json!("string"));
    assert_eq!(validate(&Value::Object(schema), &json!("ok")), Ok(()));
    assert!(UNSUPPORTED_KEYWORDS.contains(&"anyOf") && UNSUPPORTED_KEYWORDS.contains(&"pattern"));
}
