use super::*;
use tempfile::tempdir;

#[test]
fn skos_subset_round_trips_multilingual_labels_and_safe_extensions() {
    let vocabulary = import_skos_json(VALID_VOCABULARY).expect("valid vocabulary");
    assert_eq!(vocabulary.id.as_str(), "research-topics");
    assert_eq!(
        vocabulary.concepts["https://example.test/concepts/ai"].pref_labels["nl"],
        "Kunstmatige intelligentie"
    );

    let exported = export_skos_json(&vocabulary).expect("export");
    let round_trip = import_skos_json(&exported).expect("round trip");
    assert_eq!(round_trip, vocabulary);
    assert_eq!(
        round_trip.extensions["https://example.test/license"],
        serde_json::json!("CC0")
    );
}

#[test]
fn skos_examples_negative_examples_and_hidden_labels_round_trip() {
    let source = VALID_VOCABULARY.replace(
        "\"altLabels\": {\"en\": [\"AI\"]},",
        r#""altLabels": {"en": ["AI"]},
      "example": ["AI systems can make mistakes.", "Another worked example."],
      "hiddenLabel": ["machine intelligence"],
      "procyonNegativeExample": ["A passage about a different subject."],"#,
    );
    let vocabulary = import_skos_json(&source).expect("valid vocabulary");

    let exported = export_skos_json(&vocabulary).expect("export");
    let document: Value = serde_json::from_str(&exported).expect("exported JSON");
    let concept = &document["concepts"][0];
    assert_eq!(
        concept["example"],
        serde_json::json!(["AI systems can make mistakes.", "Another worked example."])
    );
    assert_eq!(
        concept["hiddenLabel"],
        serde_json::json!(["machine intelligence"])
    );
    assert_eq!(
        concept["procyonNegativeExample"],
        serde_json::json!(["A passage about a different subject."])
    );

    let round_trip = import_skos_json(&exported).expect("round trip");
    assert_eq!(round_trip, vocabulary);
}

#[test]
fn exact_alt_labels_and_camel_case_labelling_config_round_trip() {
    let source = VALID_VOCABULARY
        .replace(
            "\"altLabels\": {\"en\": [\"AI\"]},",
            r#""altLabels": {"en": [{"text": "AI", "exact": true}, "machine learning"]},
      "exactAltLabels": {"nl": ["exact verborgen"]},
      "hiddenLabel": ["coded label"],"#,
        )
        .replace(
            "      \"extensions\": {\"https://example.test/license\": \"CC0\"}",
            "      \"labellingConfig\": {\n        \"spreadFactor\": 4.5,\n        \"minScore\": 0.35,\n        \"maxConceptsPerChunk\": 5,\n        \"lexicalFuzzyDistance\": 1\n      },\n      \"extensions\": {\"https://example.test/license\": \"CC0\"}",
        );
    let vocabulary = import_skos_json(&source).expect("valid vocabulary");
    let concept = &vocabulary.concepts["https://example.test/concepts/ai"];
    assert_eq!(concept.alt_labels["en"], vec!["machine learning"]);
    assert_eq!(concept.exact_alt_labels["en"], vec!["AI"]);
    assert_eq!(concept.exact_alt_labels["nl"], vec!["exact verborgen"]);
    assert_eq!(vocabulary.labelling_config.spread_factor, 4.5);
    assert_eq!(vocabulary.labelling_config.min_score, 0.35);
    assert_eq!(vocabulary.labelling_config.max_concepts_per_chunk, 5);
    assert_eq!(vocabulary.labelling_config.lexical_fuzzy_distance, 1);

    let exported = export_skos_json(&vocabulary).expect("export");
    let document: Value = serde_json::from_str(&exported).expect("exported JSON");
    assert_eq!(document["labellingConfig"]["spreadFactor"], 4.5);
    assert!(document.get("labelling_config").is_none());
    assert_eq!(
        document["concepts"][0]["altLabels"]["en"],
        serde_json::json!(["machine learning"])
    );
    assert_eq!(
        document["concepts"][0]["exactAltLabels"]["en"],
        serde_json::json!(["AI"])
    );
    assert_eq!(import_skos_json(&exported).expect("round trip"), vocabulary);
}

#[test]
fn legacy_snake_case_labelling_config_is_accepted() {
    let source = VALID_VOCABULARY.replace(
        "      \"extensions\": {\"https://example.test/license\": \"CC0\"}",
        "      \"labelling_config\": {\n        \"spread_factor\": 3.25,\n        \"min_score\": 0.4,\n        \"max_concepts_per_chunk\": 2,\n        \"lexical_fuzzy_distance\": 2\n      },\n      \"extensions\": {\"https://example.test/license\": \"CC0\"}",
    );
    let vocabulary = import_skos_json(&source).expect("legacy config");
    assert_eq!(vocabulary.labelling_config.spread_factor, 3.25);
    assert_eq!(vocabulary.labelling_config.min_score, 0.4);
    assert_eq!(vocabulary.labelling_config.max_concepts_per_chunk, 2);
    assert_eq!(vocabulary.labelling_config.lexical_fuzzy_distance, 2);
}

#[test]
fn lexical_label_limit_is_actionable_and_matches_the_worker_bound() {
    let too_long = "x".repeat(257);
    let source = VALID_VOCABULARY.replace(
        "\"altLabels\": {\"en\": [\"AI\"]},",
        &format!(
            "\"altLabels\": {{\"en\": [\"AI\"]}},\n          \"hiddenLabel\": [\"{too_long}\"],"
        ),
    );
    assert!(matches!(
        import_skos_json(&source),
        Err(VocabularyError::InvalidLexicalLabel {
            bytes: 257,
            maximum: 256
        })
    ));

    let accepted = "x".repeat(256);
    let source = VALID_VOCABULARY.replace(
        "\"altLabels\": {\"en\": [\"AI\"]},",
        &format!(
            "\"altLabels\": {{\"en\": [\"AI\"]}},\n          \"hiddenLabel\": [\"{accepted}\"],"
        ),
    );
    import_skos_json(&source).expect("the worker's maximum lexical label is accepted");
}

#[test]
fn pinned_starter_excerpts_import_without_attachments() {
    let starters = [
        include_str!(
            "../../../../frontend/src/features/settings/skos-starters/agrovoc-sustainable-food.json"
        ),
        include_str!(
            "../../../../frontend/src/features/settings/skos-starters/gemet-climate-energy.json"
        ),
        include_str!(
            "../../../../frontend/src/features/settings/skos-starters/unesco-natural-sciences.json"
        ),
        include_str!(
            "../../../../frontend/src/features/settings/skos-starters/unesco-information-technology.json"
        ),
        include_str!(
            "../../../../frontend/src/features/settings/skos-starters/unesco-psychology.json"
        ),
        include_str!(
            "../../../../frontend/src/features/settings/skos-starters/unesco-defence.json"
        ),
    ];
    for source in starters {
        let vocabulary = import_skos_json(source).expect("starter must satisfy SKOS subset");
        assert!(!vocabulary.concepts.is_empty());
        assert!(vocabulary.root_ids.is_empty());
        assert!(vocabulary.workspace_ids.is_empty());
        let expected_license = if vocabulary.id.as_str().starts_with("unesco-") {
            "https://creativecommons.org/licenses/by-sa/3.0/igo/"
        } else {
            "https://creativecommons.org/licenses/by/4.0/"
        };
        assert_eq!(
            vocabulary.extensions["https://procyon.app/ns/skos-starter/license"],
            expected_license
        );
        if vocabulary.id.as_str().starts_with("unesco-") {
            assert!(vocabulary.concepts.values().all(|concept| {
                concept
                    .definitions
                    .get("en")
                    .is_some_and(|definition| !definition.trim().is_empty())
            }));
            assert!(
                vocabulary.extensions["https://procyon.app/ns/skos-starter/enrichment"]
                    .as_str()
                    .is_some_and(|notice| notice.contains("not authored by UNESCO"))
            );
        }
    }
}

#[test]
fn invalid_identities_missing_links_and_hierarchy_cycles_are_actionable() {
    let duplicate = VALID_VOCABULARY.replace(
        "\"https://example.test/concepts/ml\",\n          \"prefLabels\"",
        "\"https://example.test/concepts/ai\",\n          \"prefLabels\"",
    );
    assert!(matches!(
        import_skos_json(&duplicate),
        Err(VocabularyError::DuplicateConcept(uri)) if uri.ends_with("/ai")
    ));

    let missing = VALID_VOCABULARY.replace(
        "\"https://example.test/concepts/ml\"]",
        "\"https://example.test/concepts/missing\"]",
    );
    assert!(matches!(
        import_skos_json(&missing),
        Err(VocabularyError::UnknownRelationship { .. })
    ));

    let cycle = VALID_VOCABULARY
        .replace(
            "\"broader\": [],",
            "\"broader\": [\"https://example.test/concepts/ml\"],",
        )
        .replace(
            "\"narrower\": [],\n          \"related\"",
            "\"narrower\": [\"https://example.test/concepts/ai\"],\n          \"related\"",
        );
    assert!(matches!(
        import_skos_json(&cycle),
        Err(VocabularyError::HierarchyCycle(_))
    ));
}

#[test]
fn candidates_remain_review_only_until_acceptance_and_decisions_persist() {
    let mut vocabulary = import_skos_json(VALID_VOCABULARY).expect("valid vocabulary");
    let candidate = ConceptCandidate::new(
        "candidate-neural",
        "Neural networks",
        vec!["Deep learning".into()],
        vec!["chunk-2".into(), "chunk-1".into()],
        0.71,
        14,
        CandidateProvenance::Statistical,
    )
    .expect("candidate");
    vocabulary.queue_candidate(candidate).expect("queue");
    assert!(
        !vocabulary
            .concepts
            .contains_key("urn:procyon:candidate-neural")
    );

    vocabulary
        .review_candidate(
            "candidate-neural",
            ReviewDecision::AcceptEdited {
                concept_uri: "https://example.test/concepts/neural-networks".into(),
                pref_label: "Neural network".into(),
            },
        )
        .expect("accept");
    assert!(
        vocabulary
            .concepts
            .contains_key("https://example.test/concepts/neural-networks")
    );
    assert_eq!(
        vocabulary.review_queue["candidate-neural"].status,
        CandidateStatus::Accepted
    );
}

#[test]
fn extracted_candidates_are_deterministic_review_only_aggregates() {
    let labels = vec![
        ExtractedConceptLabel {
            chunk_id: "chunk-b".into(),
            label: "Machine Learning".into(),
            synonyms: vec!["ML".into()],
        },
        ExtractedConceptLabel {
            chunk_id: "chunk-a".into(),
            label: "machine learning".into(),
            synonyms: vec!["Statistical learning".into()],
        },
        ExtractedConceptLabel {
            chunk_id: "chunk-c".into(),
            label: "Artificial intelligence".into(),
            synonyms: Vec::new(),
        },
    ];
    let mut reversed = labels
        .iter()
        .map(|label| ExtractedConceptLabel {
            chunk_id: label.chunk_id.clone(),
            label: label.label.clone(),
            synonyms: label.synonyms.clone(),
        })
        .collect::<Vec<_>>();
    reversed.reverse();

    let extracted = extract_concept_candidates(&labels, 10).unwrap();
    assert_eq!(
        extracted,
        extract_concept_candidates(&reversed, 10).unwrap()
    );
    assert_eq!(extracted[0].corpus_frequency, 2);
    assert_eq!(extracted[0].status, CandidateStatus::Pending);
    assert_eq!(
        extracted[0].supporting_chunk_ids,
        vec!["chunk-a", "chunk-b"]
    );
    assert_eq!(
        extracted[0].synonyms,
        vec!["ML".to_owned(), "Statistical learning".to_owned()]
    );
}

#[test]
fn authoritative_store_round_trips_sources_reviews_and_deletion() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("semantic/vocabularies.json");
    let store = VocabularyStore::open(&path).unwrap();
    let imported = store.import(VALID_VOCABULARY, None).unwrap();
    store
        .update(imported.id.as_str(), |vocabulary| {
            vocabulary.queue_candidate(
                ConceptCandidate::new(
                    "candidate-1",
                    "Retrieval augmented generation",
                    vec!["RAG".into()],
                    vec!["chunk-1".into()],
                    0.72,
                    4,
                    CandidateProvenance::Statistical,
                )
                .unwrap(),
            )
        })
        .unwrap();
    store
        .update(imported.id.as_str(), |vocabulary| {
            vocabulary.review_candidate("candidate-1", ReviewDecision::Reject)
        })
        .unwrap();
    drop(store);

    let reopened = VocabularyStore::open(&path).unwrap();
    let restored = reopened.get(imported.id.as_str()).unwrap();
    assert_eq!(
        restored.review_queue["candidate-1"].status,
        CandidateStatus::Rejected
    );
    assert_eq!(reopened.list().unwrap().len(), 1);
    reopened.delete(imported.id.as_str()).unwrap();
    assert!(matches!(
        reopened.get(imported.id.as_str()),
        Err(VocabularyError::UnknownVocabulary(_))
    ));
}
/// The shipped Dutch example for vocabulary-driven themes (task 0456) must stay importable.
#[test]
fn the_dutch_example_vocabulary_imports_with_a_consistent_hierarchy() {
    let source = include_str!("../../../../docs/examples/subversieve-themas-nl.skos.json");
    let vocabulary = import_skos_json(source).unwrap();
    assert_eq!(vocabulary.id.as_str(), "subversieve-themas-nl");
    assert!(vocabulary.concepts.len() >= 30);
    assert!(
        vocabulary
            .concepts
            .values()
            .all(|concept| concept.pref_labels.contains_key("nl")
                && concept.definitions.contains_key("nl")),
        "every concept has a Dutch label and definition"
    );
    let tops = vocabulary
        .concepts
        .values()
        .filter(|concept| concept.broader.is_empty())
        .count();
    assert!((6..=12).contains(&tops), "{tops} top concepts");
    // The Dutch label is what the themes view shows.
    let labels = preferred_labels(std::slice::from_ref(&vocabulary));
    assert!(labels.values().any(|label| label == "Complotdenken"));
}
