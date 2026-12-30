use fm_transport_dto::{
    CaseExportFormatDto, CaseItemDto, CaseManifestDto, ConceptAnalysisRequestDto, ManifestCountDto,
    ManifestSourceDto, RagScopeDto,
};
use uuid::Uuid;

use super::*;

fn item() -> CaseItemDto {
    let (line, byte_offset) = position_of(r#"{"kind":"jsonlRecord","line":7,"byte_offset":1234}"#);
    CaseItemDto {
        id: Uuid::new_v4(),
        source_id: "s".into(),
        chunk_id: "c".into(),
        title: "posts.jsonl".into(),
        source_file: "file:///data/posts.jsonl".into(),
        line,
        byte_offset,
        excerpt: "=cmd <script>".into(),
        ..CaseItemDto::default()
    }
}

fn manifest() -> CaseManifestDto {
    CaseManifestDto {
        procyon_version: "1".into(),
        exported_at_ms: 1,
        index_revision: "r1".into(),
        embedding_model: "m".into(),
        vocabulary_id: "v".into(),
        vocabulary_digest: "d1".into(),
        labelling_config: "{}".into(),
        verifier_models: Vec::new(),
        prompt_digests: Vec::new(),
        analysis: ConceptAnalysisRequestDto {
            scope: serde_json::from_value::<RagScopeDto>(serde_json::json!({
                "kind": "entireLibrary", "label": "Library", "workspaceId": Uuid::nil(),
                "selectedFiles": [], "semanticSourceIds": [], "enrolledRootIds": [],
            }))
            .unwrap(),
            vocabulary_id: "v".into(),
            focus: None,
            period: None,
            weight_key: None,
            stance: None,
            facets: Vec::new(),
        },
        matching_records: 3,
        concepts: vec![ManifestCountDto {
            concept_uri: "urn:a".into(),
            records: 3,
        }],
        sources: vec![ManifestSourceDto {
            file: "file:///data/posts.jsonl".into(),
            sha256: Some("aa".into()),
            changed_since_pinned: false,
        }],
    }
}

#[test]
fn a_pinned_record_exports_with_its_line_and_byte_offset_and_the_log_only_grows() {
    let directory = tempfile::tempdir().unwrap();
    let store = CaseStore::new(directory.path().join("cases.json"));
    let workspace = Uuid::new_v4();
    let case = store.create(workspace, " Harbour ", 1).unwrap();
    let pinned = item();
    store
        .edit(
            workspace,
            case.id,
            CaseEdit::Add(Box::new(pinned.clone())),
            2,
        )
        .unwrap();
    // The same passage again is not a second finding.
    let case = store
        .edit(workspace, case.id, CaseEdit::Add(Box::new(item())), 3)
        .unwrap();
    assert_eq!(case.items.len(), 1);

    let (name, csv) = render::render(CaseExportFormatDto::Csv, &case, &manifest()).unwrap();
    assert_eq!(name, "Harbour.csv");
    assert!(csv.contains("# vocabularyDigest: d1\r\n"));
    assert!(csv.contains("file:///data/posts.jsonl,7,1234,"));
    assert!(csv.contains("'=cmd <script>"));
    let (_, html) = render::render(CaseExportFormatDto::Html, &case, &manifest()).unwrap();
    assert!(html.contains("=cmd &lt;script&gt;") && !html.contains("<script>"));
    let (_, jsonl) = render::render(CaseExportFormatDto::Jsonl, &case, &manifest()).unwrap();
    assert!(
        jsonl
            .lines()
            .nth(1)
            .unwrap()
            .contains("\"byteOffset\":1234")
    );

    let case = store
        .edit(workspace, case.id, CaseEdit::Remove(pinned.id), 4)
        .unwrap();
    let actions = case.log.iter().map(|entry| entry.action.as_str());
    assert_eq!(actions.collect::<Vec<_>>(), ["created", "added", "removed"]);
    assert_eq!(store.list(Uuid::new_v4()).unwrap(), []);
}

#[test]
fn a_damaged_store_is_reported_and_left_alone() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("cases.json");
    std::fs::write(&path, "not json").unwrap();
    let store = CaseStore::new(path.clone());
    assert!(store.create(Uuid::nil(), "x", 1).is_err());
    assert_eq!(std::fs::read_to_string(path).unwrap(), "not json");
}

#[test]
fn a_changed_vocabulary_or_source_is_reported_on_rerun() {
    let then = manifest();
    let unchanged = manifest::compare(&then, &then);
    assert!(unchanged.reproduced && unchanged.changes.is_empty());

    let mut now = then.clone();
    now.vocabulary_digest = "d2".into();
    now.matching_records = 4;
    now.concepts[0].records = 4;
    now.sources[0].sha256 = Some("bb".into());
    let check = manifest::compare(&then, &now);
    assert!(!check.reproduced);
    let fields = check.changes.iter().map(|change| change.field.as_str());
    assert_eq!(
        fields.collect::<Vec<_>>(),
        [
            "vocabularyDigest",
            "matchingRecords",
            "records urn:a",
            "sha256 file:///data/posts.jsonl"
        ]
    );
}

#[test]
fn a_source_that_is_no_longer_pinned_is_not_called_changed() {
    let then = manifest();
    let mut now = then.clone();
    now.sources.clear();
    let check = manifest::compare(&then, &now);
    assert!(check.reproduced);
    assert_eq!(check.changes[0].after, "not checked");
}
