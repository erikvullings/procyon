//! Comparing an earlier export's manifest with the state now.

use std::collections::BTreeMap;

use fm_transport_dto::{CaseManifestDto, ManifestChangeDto, ManifestCheckDto};

/// What differs between two manifests, export time and verdict provenance aside. The analysis is
/// reproduced when its counts are equal, whatever else moved.
#[must_use]
pub fn compare(then: &CaseManifestDto, now: &CaseManifestDto) -> ManifestCheckDto {
    let mut changes = Vec::new();
    let mut note = |field: String, then: String, now: String| {
        if then != now {
            changes.push(ManifestChangeDto {
                field,
                before: then,
                after: now,
            });
        }
    };
    for (field, before, after) in [
        (
            "procyonVersion",
            &then.procyon_version,
            &now.procyon_version,
        ),
        ("indexRevision", &then.index_revision, &now.index_revision),
        (
            "embeddingModel",
            &then.embedding_model,
            &now.embedding_model,
        ),
        (
            "vocabularyDigest",
            &then.vocabulary_digest,
            &now.vocabulary_digest,
        ),
        (
            "labellingConfig",
            &then.labelling_config,
            &now.labelling_config,
        ),
    ] {
        note(field.to_owned(), before.clone(), after.clone());
    }
    note(
        "matchingRecords".to_owned(),
        then.matching_records.to_string(),
        now.matching_records.to_string(),
    );
    let counts = |manifest: &CaseManifestDto| {
        manifest
            .concepts
            .iter()
            .map(|count| (count.concept_uri.clone(), count.records))
            .collect::<BTreeMap<_, _>>()
    };
    let (before, after) = (counts(then), counts(now));
    let reproduced = before == after && then.matching_records == now.matching_records;
    for uri in before
        .keys()
        .chain(after.keys().filter(|uri| !before.contains_key(*uri)))
    {
        let count = |counts: &BTreeMap<String, u64>| {
            counts.get(uri).copied().unwrap_or_default().to_string()
        };
        note(format!("records {uri}"), count(&before), count(&after));
    }
    let digests = now
        .sources
        .iter()
        .map(|source| (&source.file, source.sha256.as_deref()))
        .collect::<BTreeMap<_, _>>();
    for source in &then.sources {
        // A file no case pins any more is not read again, which is not a change.
        let current = digests
            .get(&source.file)
            .map_or("not checked", |digest| digest.unwrap_or("-"));
        note(
            format!("sha256 {}", source.file),
            source.sha256.clone().unwrap_or_else(|| "-".to_owned()),
            current.to_owned(),
        );
    }
    ManifestCheckDto {
        reproduced,
        changes,
    }
}
