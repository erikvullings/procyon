use super::*;
use crate::corpus_theme_ipc::decode_request;
use crate::semantic_storage::AnalystDecisionKind;

fn labelling_request() -> ThemeRequest {
    ThemeRequest::LabelConcepts {
        scope: CorpusScope {
            tenant_id: "tenant".to_owned(),
            library_id: "library".to_owned(),
            source_ids: Vec::new(),
            facet_filters: Vec::new(),
        },
        vocabulary_id: "topics".to_owned(),
        request_digest: "digest".to_owned(),
        concepts: vec![
            ConceptVector {
                uri: "urn:concept:a".to_owned(),
                kind: ConceptVectorKind::PrefLabel,
                text: "preferred label".to_owned(),
                vector: vec![1.0, 0.0],
            },
            ConceptVector {
                uri: "urn:concept:a".to_owned(),
                kind: ConceptVectorKind::AltLabel,
                text: "alternative label".to_owned(),
                vector: vec![0.0, 1.0],
            },
        ],
        lexical_labels: vec![ConceptLexicalLabel {
            uri: "urn:concept:a".to_owned(),
            text: "hidden coded".to_owned(),
        }],
        config: LabellingConfig {
            spread_factor: 4.5,
            lexical_fuzzy_distance: 1,
            ..LabellingConfig::default()
        },
    }
}

fn typed_wire(request: &ThemeRequest) -> v1::CorpusThemesRequest {
    request_to_wire(
        request,
        v1::SessionContext {
            session_id: "session".to_owned(),
            session_token: vec![1; 32],
        },
        "request".to_owned(),
    )
    .expect("typed labelling request")
}

#[test]
fn labelling_vectors_preserve_multiple_kinds_and_source_text() {
    let request = labelling_request();
    let decoded = request_from_wire(&typed_wire(&request))
        .expect("valid labelling request")
        .expect("typed labelling request");
    assert_eq!(decoded, request);
}

#[test]
fn explicit_protobuf_unspecified_kind_is_the_legacy_preferred_label() {
    let request = labelling_request();
    let mut wire = typed_wire(&request);
    wire.label_concepts
        .as_mut()
        .expect("labelling payload")
        .concepts[0]
        .kind = v1::ConceptVectorKind::Unspecified as i32;

    let decoded = request_from_wire(&wire)
        .expect("valid labelling request")
        .expect("typed labelling request");
    assert_eq!(decoded, request);
}

#[test]
fn legacy_json_with_omitted_kind_and_text_defaults_to_preferred_label() {
    let request = labelling_request();
    let mut legacy = serde_json::to_value(&request).expect("labelling JSON");
    let concept = legacy["concepts"][0]
        .as_object_mut()
        .expect("concept object");
    concept.remove("kind");
    concept.remove("text");

    let decoded = decode_request(&serde_json::to_vec(&legacy).expect("legacy JSON bytes"))
        .expect("legacy request");
    let ThemeRequest::LabelConcepts { concepts, .. } = decoded else {
        panic!("expected legacy labelling request");
    };
    assert_eq!(concepts[0].kind, ConceptVectorKind::PrefLabel);
    assert!(concepts[0].text.is_empty());
    assert_eq!(concepts[1].kind, ConceptVectorKind::AltLabel);
}

#[test]
fn lexical_labels_and_config_survive_typed_and_legacy_json() {
    let request = labelling_request();
    let decoded = request_from_wire(&typed_wire(&request))
        .expect("valid typed request")
        .expect("typed request");
    assert_eq!(decoded, request);

    let mut legacy = serde_json::to_value(&request).expect("request JSON");
    legacy["config"] = serde_json::json!({
        "spread_factor": 4.5,
        "min_score": 0.2,
        "max_concepts_per_chunk": 3,
        "lexical_fuzzy_distance": 1
    });
    let request_object = legacy.as_object_mut().expect("request object");
    request_object.remove("lexicalLabels");
    request_object.remove("lexical_labels");
    let decoded = decode_request(&serde_json::to_vec(&legacy).expect("legacy bytes"))
        .expect("legacy request");
    let ThemeRequest::LabelConcepts {
        lexical_labels,
        config,
        ..
    } = decoded
    else {
        panic!("expected labelling request");
    };
    assert!(lexical_labels.is_empty());
    assert_eq!(config.spread_factor, 4.5);
    assert_eq!(config.lexical_fuzzy_distance, 1);
}

#[test]
fn legacy_rpc_config_remains_snake_case() {
    let request = labelling_request();
    let value = serde_json::to_value(request).expect("request JSON");
    let config = value["config"].as_object().expect("config object");
    assert!(config.contains_key("spread_factor"));
    assert!(config.contains_key("min_score"));
    assert!(config.contains_key("max_concepts_per_chunk"));
    assert!(config.contains_key("lexical_fuzzy_distance"));
    assert!(!config.contains_key("spreadFactor"));
}

#[test]
fn scope_facet_filters_round_trip_through_typed_protobuf() {
    let scope = CorpusScope {
        tenant_id: "tenant".into(),
        library_id: "library".into(),
        source_ids: vec!["source".into()],
        facet_filters: vec![crate::facet_filter::FacetFilter {
            key: "source".into(),
            op: crate::facet_filter::FacetFilterOp::In,
            value: crate::facet_filter::FacetFilterValue::IncludeExclude {
                include: vec![crate::facet_filter::FacetFilterValue::Text("news".into())],
                exclude: vec![crate::facet_filter::FacetFilterValue::Text("social".into())],
            },
        }],
    };
    let decoded = scope_from_wire(scope_to_wire(&scope)).expect("scope round trip");
    assert_eq!(decoded, scope);
}

#[test]
fn analyst_decision_request_stays_on_the_legacy_json_path() {
    let request = ThemeRequest::RecordAnalystDecision {
        scope: CorpusScope {
            tenant_id: "tenant".into(),
            library_id: "library".into(),
            source_ids: vec!["source".into()],
            facet_filters: Vec::new(),
        },
        vocabulary_id: "topics".into(),
        decision: crate::semantic_storage::AnalystDecision {
            tenant_id: "tenant".into(),
            library_id: "library".into(),
            vocabulary_id: "topics".into(),
            concept_uri: "urn:concept:a".into(),
            record_id: "chunk".into(),
            chunk_hash: "a".repeat(64),
            decision: AnalystDecisionKind::Confirm,
            target_concept_uri: None,
            at_ms: 1,
            note: None,
        },
    };
    let wire = request_to_wire(
        &request,
        v1::SessionContext {
            session_id: "session".into(),
            session_token: "token".into(),
        },
        "request".into(),
    );
    assert!(wire.is_none());
    let bytes = crate::corpus_theme_ipc::encode_request(&request).expect("legacy request");
    let legacy = v1::CorpusThemesRequest {
        payload: bytes.clone(),
        ..Default::default()
    };
    assert!(
        request_from_wire(&legacy)
            .expect("legacy envelope")
            .is_none()
    );
    assert_eq!(
        decode_request(&bytes).expect("decode legacy request"),
        request
    );
}

#[test]
fn concept_passage_preserves_hash_decision_and_original_concept() {
    let passage = ConceptPassage {
        confidence: 0.9,
        passage: ThemePassage {
            chunk_id: "chunk".into(),
            document_id: "document".into(),
            source_id: "source".into(),
            source_position: 1,
            section_path: Vec::new(),
            provenance: String::new(),
            excerpt: "text".into(),
            distance: 0.0,
        },
        chunk_hash: "a".repeat(64),
        original_concept_uri: "urn:concept:a".into(),
        decision: Some(AnalystDecisionKind::Reassign),
    };
    let wire = concept_passage_to_wire(passage.clone());
    assert_eq!(
        concept_passage_from_wire(wire).expect("passage round trip"),
        passage
    );
}
