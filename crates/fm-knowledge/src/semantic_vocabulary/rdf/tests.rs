use super::super::{Vocabulary, VocabularyError, import_document, inspect_document};

const PREFIXES: &str = "@prefix skos: <http://www.w3.org/2004/02/skos/core#> .
@prefix ex: <https://example.test/c/> .
";

fn two_schemes() -> String {
    format!(
        "{PREFIXES}
ex:topics a skos:ConceptScheme ; skos:prefLabel \"Topics\"@en .
ex:places a skos:ConceptScheme ; skos:prefLabel \"Places\"@en ; skos:hasTopConcept ex:harbour .
ex:ai a skos:Concept ; skos:inScheme ex:topics ;
  skos:prefLabel \"AI\"@en ; skos:hiddenLabel \"A.I.\" ;
  skos:exactMatch <https://other.test/ai> ; <https://example.test/weight> \"3\" .
ex:ml skos:prefLabel \"Machine learning\"@en ; skos:broader ex:ai .
ex:harbour a skos:Concept ; skos:prefLabel \"Harbour\"@en ; skos:related ex:ai .
"
    )
}

#[test]
fn one_scheme_or_all_of_them_can_be_imported() {
    let file = two_schemes();
    let inspected = inspect_document(&file).unwrap();
    assert_eq!(
        inspected
            .schemes
            .iter()
            .map(|scheme| (scheme.name.as_str(), scheme.concepts))
            .collect::<Vec<_>>(),
        [("Places", 1), ("Topics", 2)]
    );
    assert_eq!(
        inspected.unknown_predicates,
        ["https://example.test/weight"]
    );

    let all = import_document(&file, None).unwrap();
    assert_eq!(all.concepts.len(), 3);

    let topics = import_document(&file, Some("https://example.test/c/topics")).unwrap();
    assert_eq!(topics.name, "Topics");
    let ai = &topics.concepts["https://example.test/c/ai"];
    // Declared only from the child, and present on the parent too.
    assert!(ai.narrower.contains("https://example.test/c/ml"));
    assert_eq!(ai.hidden_labels, ["A.I."]);
    // A relation into a scheme that was not chosen is kept, not followed.
    assert!(ai.related.is_empty());
    assert!(
        ai.extensions
            .contains_key("http://www.w3.org/2004/02/skos/core#exactMatch")
    );
    assert!(ai.extensions.contains_key("https://example.test/weight"));
    assert!(matches!(
        import_document(&file, Some("https://example.test/c/none")),
        Err(VocabularyError::UnknownScheme(_))
    ));
}

#[test]
fn turtle_n_triples_rdf_xml_and_json_ld_give_the_same_concepts() {
    let turtle = format!("{PREFIXES}ex:a a skos:Concept ; skos:prefLabel \"Haven\"@nl .");
    let n_triples = "<https://example.test/c/a> <http://www.w3.org/1999/02/22-rdf-syntax-ns#type> \
         <http://www.w3.org/2004/02/skos/core#Concept> .\n<https://example.test/c/a> \
         <http://www.w3.org/2004/02/skos/core#prefLabel> \"Haven\"@nl .";
    let rdf_xml = r#"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
         xmlns:skos="http://www.w3.org/2004/02/skos/core#">
  <skos:Concept rdf:about="https://example.test/c/a">
    <skos:prefLabel xml:lang="nl">Haven</skos:prefLabel>
  </skos:Concept>
</rdf:RDF>"#;
    let json_ld = r#"{"@context": {"skos": "http://www.w3.org/2004/02/skos/core#"},
        "@graph": [{"@id": "https://example.test/c/a", "@type": "skos:Concept",
                    "skos:prefLabel": {"@value": "Haven", "@language": "nl"}}]}"#;
    let concepts = |source: &str| import_document(source, None).unwrap().concepts;
    let expected = concepts(&turtle);
    assert_eq!(expected.len(), 1);
    for source in [n_triples, rdf_xml, json_ld] {
        assert_eq!(concepts(source), expected);
    }
}

#[test]
fn json_ld_outside_the_subset_is_refused_by_name() {
    let remote = r#"{"@context": "https://example.test/context.jsonld", "@graph": []}"#;
    let Err(VocabularyError::Malformed(message)) = import_document(remote, None) else {
        panic!("a remote context must be refused");
    };
    assert!(message.contains("`@context`"), "{message}");
}

/// The Dutch example written as Turtle and as JSON-LD (committed fixtures) imports to the same
/// concepts as the JSON it was made from.
#[test]
fn the_dutch_example_imports_identically_from_turtle_and_json_ld() {
    let mut json = import_document(
        include_str!("../../../../../docs/examples/subversieve-themas-nl.skos.json"),
        None,
    )
    .unwrap();
    // RDF has no order, so alternative labels import sorted.
    for concept in json.concepts.values_mut() {
        concept
            .alt_labels
            .values_mut()
            .for_each(|labels| labels.sort());
    }
    let same = |vocabulary: Vocabulary| {
        assert_eq!(vocabulary.concepts, json.concepts);
        assert_eq!(vocabulary.name, json.name);
    };
    same(
        import_document(
            include_str!("../../../../../docs/examples/subversieve-themas-nl.skos.ttl"),
            None,
        )
        .unwrap(),
    );
    same(
        import_document(
            include_str!("../../../../../docs/examples/subversieve-themas-nl.skos.jsonld"),
            None,
        )
        .unwrap(),
    );
}

#[test]
fn nested_xml_entities_are_refused_and_namespace_entities_are_not() {
    let document = |entities: &str| {
        format!(
            r#"<?xml version="1.0"?>
<!DOCTYPE rdf:RDF [{entities}]>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
         xmlns:skos="http://www.w3.org/2004/02/skos/core#">
  <skos:Concept rdf:about="&ex;a"><skos:prefLabel>Haven</skos:prefLabel></skos:Concept>
</rdf:RDF>"#
        )
    };
    let plain = document(r#"<!ENTITY ex "https://example.test/c/">"#);
    assert_eq!(import_document(&plain, None).unwrap().concepts.len(), 1);
    let bomb = document(r#"<!ENTITY a "aaaaaaaaaa"><!ENTITY ex "&a;&a;&a;&a;&a;&a;&a;&a;&a;&a;">"#);
    let Err(VocabularyError::Malformed(message)) = import_document(&bomb, None) else {
        panic!("nested entities must be refused");
    };
    assert!(message.contains("entities"), "{message}");
}
