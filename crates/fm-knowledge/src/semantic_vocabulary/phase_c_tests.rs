use std::fs;

use serde_json::Value;
use tempfile::tempdir;

use super::*;

#[test]
fn importer_accepts_legacy_aliases_and_rejects_malformed_phase_c_documents() {
    let base: Value = serde_json::from_str(VALID_VOCABULARY).expect("valid fixture");
    let mut accepted = base.clone();
    accepted["labelling_config"] = serde_json::json!({
        "spread_factor": 2.5,
        "min_score": 0.4,
        "max_concepts_per_chunk": 2,
        "lexical_fuzzy_distance": 2
    });
    accepted["concepts"][0]["altLabels"]["en"] =
        serde_json::json!([{"text": "AI", "exact": false}]);
    let vocabulary = import_skos_json(&accepted.to_string()).expect("legacy aliases");
    assert_eq!(
        vocabulary.concepts["https://example.test/concepts/ai"].alt_labels["en"],
        vec!["AI"]
    );
    assert_eq!(vocabulary.labelling_config.spread_factor, 2.5);

    let mut cases = Vec::new();
    let mut document = base.clone();
    document["labellingConfig"] = Value::Null;
    cases.push(document);
    let mut document = base.clone();
    document["labellingConfig"] = serde_json::json!({"spreadFactor": null});
    cases.push(document);
    let mut document = base.clone();
    document["concepts"][0]["altLabels"]["en"] =
        serde_json::json!([{"text": "AI", "exact": "true"}]);
    cases.push(document);
    let mut document = base.clone();
    document["concepts"][0]["exactAltLabels"] = serde_json::json!({"en_US": ["AI"]});
    cases.push(document);
    let mut document = base.clone();
    document.as_object_mut().expect("document").remove("format");
    cases.push(document);
    let mut document = base.clone();
    document["concepts"] = serde_json::json!([]);
    cases.push(document);
    let mut document = base.clone();
    document["concepts"][0]["hiddenLabel"] = serde_json::json!(["\u{0301}"]);
    cases.push(document);
    let mut document = base.clone();
    document["concepts"][0]["prefLabels"]["en"] = Value::String("\u{0301}".into());
    cases.push(document);
    let mut document = base.clone();
    document["concepts"][0]["hiddenLabel"] = serde_json::json!(["\u{0085}"]);
    cases.push(document);
    let mut document = base.clone();
    document["concepts"][0]["uri"] = Value::String("not a uri".into());
    cases.push(document);
    let mut document = base.clone();
    let duplicate = document["concepts"][0].clone();
    document["concepts"]
        .as_array_mut()
        .expect("concepts")
        .push(duplicate);
    cases.push(document);

    for document in cases {
        let source = document.to_string();
        assert!(
            import_skos_json(&source).is_err(),
            "backend accepted malformed document: {source}"
        );
    }
}

#[test]
fn vocabulary_dto_round_trips_root_extensions_with_legacy_default() {
    let vocabulary = import_skos_json(VALID_VOCABULARY).expect("valid fixture");
    let encoded = serde_json::to_value(vocabulary_to_dto(vocabulary)).expect("DTO JSON");
    let extensions = serde_json::json!({"https://example.test/license": "CC0"});
    assert_eq!(encoded["extensions"], extensions);

    let decoded: SemanticVocabularyDto =
        serde_json::from_value(encoded.clone()).expect("current DTO");
    assert_eq!(
        serde_json::to_value(decoded).expect("current DTO JSON")["extensions"],
        extensions
    );

    let mut legacy = encoded;
    legacy
        .as_object_mut()
        .expect("DTO object")
        .remove("extensions");
    let decoded: SemanticVocabularyDto =
        serde_json::from_value(legacy).expect("legacy DTO without extensions");
    assert_eq!(
        serde_json::to_value(decoded).expect("legacy DTO JSON")["extensions"],
        serde_json::json!({})
    );
}

#[test]
fn labelling_config_update_persists_and_rejects_invalid_values() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("vocabularies.json");
    let catalog = VocabularyCatalog { path: path.clone() };
    let imported = catalog
        .open()
        .unwrap()
        .import(VALID_VOCABULARY, None)
        .unwrap();
    let request = fm_transport_dto::UpdateSemanticVocabularyLabellingRequestDto {
        vocabulary_id: imported.id.as_str().to_owned(),
        labelling_config: fm_transport_dto::LabellingConfigDto {
            spread_factor: 4.5,
            min_score: 0.35,
            max_concepts_per_chunk: 5,
            lexical_fuzzy_distance: 1,
        },
    };
    let updated = catalog.update_labelling_config(request.clone()).unwrap();
    assert_eq!(updated.labelling_config.spread_factor, 4.5);
    let stored: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let stored_config = &stored["vocabularies"][imported.id.as_str()]["labelling_config"];
    assert_eq!(stored_config["spread_factor"], 4.5);
    assert!(stored_config.get("spreadFactor").is_none());
    let reopened = VocabularyCatalog { path: path.clone() };
    assert_eq!(
        reopened
            .open()
            .unwrap()
            .get(imported.id.as_str())
            .unwrap()
            .labelling_config,
        fm_semantic_worker::vocabulary_labelling::LabellingConfig {
            spread_factor: 4.5,
            min_score: 0.35,
            max_concepts_per_chunk: 5,
            lexical_fuzzy_distance: 1,
        }
    );
    let mut invalid = request;
    invalid.labelling_config.spread_factor = f32::NAN;
    assert!(reopened.update_labelling_config(invalid).is_err());
    assert_eq!(
        reopened
            .open()
            .unwrap()
            .get(imported.id.as_str())
            .unwrap()
            .labelling_config
            .spread_factor,
        4.5
    );
}

#[test]
fn explicit_exact_labels_precede_detailed_exact_labels_in_one_language() {
    let mut document: Value = serde_json::from_str(VALID_VOCABULARY).expect("valid fixture");
    document["concepts"][0]["altLabels"]["en"] = serde_json::json!([
        {"text": "detailed exact", "exact": true},
        "embedded alternative"
    ]);
    document["concepts"][0]["exactAltLabels"] = serde_json::json!({"en": ["explicit exact"]});
    let vocabulary = import_skos_json(&document.to_string()).expect("valid exact labels");
    let concept = &vocabulary.concepts["https://example.test/concepts/ai"];
    assert_eq!(
        concept.exact_alt_labels["en"],
        vec!["explicit exact", "detailed exact"]
    );
    assert_eq!(concept.alt_labels["en"], vec!["embedded alternative"]);

    let exported = export_skos_json(&vocabulary).expect("export");
    assert_eq!(import_skos_json(&exported).expect("round trip"), vocabulary);
}

#[test]
fn feff_is_whitespace_but_keycap_marks_survive_normalization() {
    for value in ["\u{feff}", "\u{feff}\u{0301}", "\u{0085}"] {
        let mut document: Value = serde_json::from_str(VALID_VOCABULARY).expect("valid fixture");
        document["concepts"][0]["hiddenLabel"] = serde_json::json!([value]);
        assert!(
            import_skos_json(&document.to_string()).is_err(),
            "normalized-empty label was accepted: {value:?}"
        );
    }

    let keycap = "1\u{fe0f}\u{20e3}";
    let mut document: Value = serde_json::from_str(VALID_VOCABULARY).expect("valid fixture");
    document["concepts"][0]["hiddenLabel"] = serde_json::json!([keycap]);
    let vocabulary = import_skos_json(&document.to_string()).expect("keycap label");
    assert_eq!(
        vocabulary.concepts["https://example.test/concepts/ai"].hidden_labels,
        vec![keycap]
    );
    assert!(!fm_semantic_worker::vocabulary_labelling::normalized_text_is_empty("\u{20e3}"));
}

#[test]
fn importer_enforces_relationship_extension_and_source_size_validation() {
    let base: Value = serde_json::from_str(VALID_VOCABULARY).expect("valid fixture");
    let mut normalized = base.clone();
    normalized["concepts"][0]["narrower"] = serde_json::json!([
        "https://example.test/concepts/ml",
        "https://example.test/concepts/ml"
    ]);
    normalized["concepts"][1]["broader"] = serde_json::json!([
        "https://example.test/concepts/ai",
        "https://example.test/concepts/ai"
    ]);
    let vocabulary = import_skos_json(&normalized.to_string()).expect("normalized relationships");
    assert_eq!(
        vocabulary.concepts["https://example.test/concepts/ai"].narrower,
        BTreeSet::from(["https://example.test/concepts/ml".to_owned()])
    );
    assert_eq!(
        vocabulary.concepts["https://example.test/concepts/ml"].broader,
        BTreeSet::from(["https://example.test/concepts/ai".to_owned()])
    );

    let mut self_relationship = base.clone();
    self_relationship["concepts"][0]["related"] =
        serde_json::json!(["https://example.test/concepts/ai"]);
    assert!(matches!(
        import_skos_json(&self_relationship.to_string()),
        Err(VocabularyError::UnknownRelationship { .. })
    ));

    let mut asymmetric = base.clone();
    asymmetric["concepts"][1]["broader"] = serde_json::json!([]);
    assert!(matches!(
        import_skos_json(&asymmetric.to_string()),
        Err(VocabularyError::AsymmetricHierarchy { .. })
    ));

    let mut bad_extension_shape = base.clone();
    bad_extension_shape["concepts"][0]["extensions"] = serde_json::json!([]);
    assert!(import_skos_json(&bad_extension_shape.to_string()).is_err());
    let mut bad_extension_uri = base.clone();
    bad_extension_uri["concepts"][0]["extensions"] = serde_json::json!({"not a uri": "value"});
    assert!(import_skos_json(&bad_extension_uri.to_string()).is_err());
    let mut large_extension = base.clone();
    large_extension["concepts"][0]["extensions"] =
        serde_json::json!({"https://example.test/large": "x".repeat(256 * 1024)});
    assert!(matches!(
        import_skos_json(&large_extension.to_string()),
        Err(VocabularyError::ExtensionTooLarge(_))
    ));

    let oversized = format!("{VALID_VOCABULARY}{}", " ".repeat(16 * 1024 * 1024));
    assert!(matches!(
        import_skos_json(&oversized),
        Err(VocabularyError::DocumentTooLarge)
    ));
}
