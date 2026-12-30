use super::*;
use fm_semantic_worker::vocabulary_labelling::MAX_LABEL_VECTORS_PER_CONCEPT;

const SOURCE: &str = r#"{
  "format": "procyon-skos-1",
  "id": "topics",
  "name": "Topics",
  "concepts": [{
    "uri": "urn:concept:a",
    "prefLabels": {"en": "Concept A"},
    "altLabels": {},
    "definitions": {},
    "broader": [],
    "narrower": [],
    "related": []
  }]
}"#;

#[test]
fn analyst_examples_are_deduped_and_bump_revision_once_per_change() {
    let directory = tempfile::tempdir().expect("temporary vocabulary directory");
    let catalog = VocabularyCatalog::in_directory(directory.path());
    catalog
        .open()
        .expect("open catalog")
        .import(SOURCE, None)
        .expect("import");

    let updated = catalog
        .add_analyst_examples(
            "topics",
            "urn:concept:a",
            vec!["positive".into(), "positive".into()],
            vec!["negative".into(), "negative".into()],
        )
        .expect("append examples")
        .vocabulary;
    assert_eq!(updated.revision, 2);
    let concept = &updated.concepts["urn:concept:a"];
    assert_eq!(concept.examples, vec!["positive"]);
    assert_eq!(concept.negative_examples, vec!["negative"]);

    let repeated = catalog
        .add_analyst_examples(
            "topics",
            "urn:concept:a",
            vec!["positive".into()],
            vec!["negative".into()],
        )
        .expect("repeat examples")
        .vocabulary;
    assert_eq!(repeated.revision, 2, "idempotent application does not bump");

    let overlap = catalog
        .add_analyst_examples(
            "topics",
            "urn:concept:a",
            vec!["negative".into()],
            vec!["positive".into()],
        )
        .expect("positive evidence wins overlap")
        .vocabulary;
    assert_eq!(overlap.revision, 3);
    let concept = &overlap.concepts["urn:concept:a"];
    assert!(concept.examples.contains(&"negative".to_owned()));
    assert!(!concept.negative_examples.contains(&"positive".to_owned()));

    let before = catalog
        .open()
        .expect("open")
        .get("topics")
        .expect("vocabulary");
    assert!(
        catalog
            .add_analyst_examples(
                "topics",
                "urn:concept:a",
                vec!["valid but must not be partially appended".into()],
                vec!["invalid\0text".into()],
            )
            .is_err()
    );
    let after = catalog
        .open()
        .expect("open")
        .get("topics")
        .expect("vocabulary");
    assert_eq!(after, before, "invalid input leaves the store untouched");
}

#[test]
fn applied_examples_stop_at_the_vector_limit_of_a_concept() {
    let directory = tempfile::tempdir().expect("temporary vocabulary directory");
    let catalog = VocabularyCatalog::in_directory(directory.path());
    catalog
        .open()
        .expect("open catalog")
        .import(SOURCE, None)
        .expect("import");
    let texts = |kind: &str| (0..40).map(|n| format!("{kind} {n}")).collect::<Vec<_>>();

    let applied = catalog
        .add_analyst_examples("topics", "urn:concept:a", texts("yes"), texts("no"))
        .expect("append examples");

    let concept = &applied.vocabulary.concepts["urn:concept:a"];
    let used = super::analyst::vector_texts(concept);
    assert_eq!(used, MAX_LABEL_VECTORS_PER_CONCEPT);
    assert_eq!(
        applied.skipped,
        80 - concept.examples.len() - concept.negative_examples.len()
    );
    // Both kinds get their share of the room.
    assert!(
        concept
            .examples
            .len()
            .abs_diff(concept.negative_examples.len())
            <= 1
    );

    let repeated = catalog
        .add_analyst_examples("topics", "urn:concept:a", texts("yes"), texts("no"))
        .expect("repeat examples");
    assert_eq!(repeated.vocabulary.revision, applied.vocabulary.revision);
    assert_eq!(repeated.skipped, applied.skipped);
}
