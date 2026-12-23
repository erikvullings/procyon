use super::*;

#[test]
fn re_observing_and_re_confirming_an_unchanged_file_is_not_a_durable_change() {
    let service = SemanticLibraryService::deterministic_mock();
    let workspace_id = WorkspaceId::new();
    let folder = SemanticFolderContext::new(
        workspace_id,
        Location::parse("file:///semantic-library").unwrap(),
    );
    let preview = service
        .preview_enrolment(&SemanticAccessContext::Host, folder.clone(), true)
        .unwrap();
    service
        .confirm_enrolment(
            &SemanticAccessContext::Host,
            &preview.confirmation_id,
            preview.policy_revision,
            &folder,
        )
        .unwrap();
    let root_id: core::RootId = service.status(&SemanticAccessContext::Host).unwrap().roots[0]
        .id
        .parse()
        .unwrap();
    let fingerprint = core::ContentFingerprint::new("sha256:stable").unwrap();
    let entry_id = fm_domain::EntryId::new();
    let observation = || SemanticIndexingObservation {
        entry_id,
        location: Location::parse("file:///semantic-library/stable.md").unwrap(),
        content_fingerprint: fingerprint.clone(),
        root_id,
        workspace_ids: vec![workspace_id],
        source_bytes: 10,
        streamed_source: false,
    };
    let occurrence = service
        .record_indexing_observation(&SemanticAccessContext::Host, observation())
        .unwrap();
    let scope = core::OccurrenceScope::new(workspace_id, root_id);
    service
        .confirm_indexed_observation(
            &SemanticAccessContext::Host,
            occurrence,
            &fingerprint,
            scope,
        )
        .unwrap();
    let revision = || {
        service
            .status(&SemanticAccessContext::Host)
            .unwrap()
            .revision
    };
    let settled = revision();

    let again = service
        .record_indexing_observation(&SemanticAccessContext::Host, observation())
        .unwrap();
    service
        .confirm_indexed_observation(&SemanticAccessContext::Host, again, &fingerprint, scope)
        .unwrap();
    assert_eq!(again, occurrence);
    assert_eq!(
        revision(),
        settled,
        "nothing changed, so nothing was persisted"
    );
}

#[test]
fn desktop_entire_library_retrieves_roots_enrolled_from_another_workspace() {
    let service = SemanticLibraryService::deterministic_mock();
    let enrolled_workspace = WorkspaceId::new();
    let active_workspace = WorkspaceId::new();
    let root = SemanticFolderContext::new(
        enrolled_workspace,
        Location::parse("file:///semantic-library").unwrap(),
    );
    let preview = service
        .preview_enrolment(&SemanticAccessContext::Host, root.clone(), true)
        .unwrap();
    service
        .confirm_enrolment(
            &SemanticAccessContext::Host,
            &preview.confirmation_id,
            preview.policy_revision,
            &root,
        )
        .unwrap();
    let root_id = service.status(&SemanticAccessContext::Host).unwrap().roots[0]
        .id
        .parse()
        .unwrap();
    let occurrence_id = service
        .record_indexing_observation(
            &SemanticAccessContext::Host,
            SemanticIndexingObservation {
                entry_id: fm_domain::EntryId::new(),
                location: Location::parse("file:///semantic-library/su-fields.txt").unwrap(),
                content_fingerprint: core::ContentFingerprint::new("sha256:su-fields").unwrap(),
                root_id,
                workspace_ids: vec![enrolled_workspace],
                source_bytes: 128,
                streamed_source: false,
            },
        )
        .unwrap();

    let resolved = service
        .resolve_rag_scope(
            &SemanticAccessContext::Host,
            active_workspace,
            &RagScopeSelection::EntireLibrary,
            "SU-fields".to_owned(),
            RagRetrievalPolicy::default_ask(),
        )
        .unwrap();

    assert_eq!(
        resolved.retrieval.filters.tenant_id,
        enrolled_workspace.to_string()
    );
    assert!(resolved.retrieval.additional_tenant_ids.is_empty());
    assert!(
        resolved
            .retrieval
            .source_restriction
            .allowed_source_ids
            .contains(&occurrence_id.to_string())
    );
}

#[test]
fn desktop_knowledge_scopes_exclude_other_workspaces() {
    let service = SemanticLibraryService::deterministic_mock();
    let enrolled_workspace = WorkspaceId::new();
    let other_workspace = WorkspaceId::new();
    let root = SemanticFolderContext::new(
        enrolled_workspace,
        Location::parse("file:///semantic-library").unwrap(),
    );
    let preview = service
        .preview_enrolment(&SemanticAccessContext::Host, root.clone(), true)
        .unwrap();
    service
        .confirm_enrolment(
            &SemanticAccessContext::Host,
            &preview.confirmation_id,
            preview.policy_revision,
            &root,
        )
        .unwrap();
    let root_id: core::RootId = service.status(&SemanticAccessContext::Host).unwrap().roots[0]
        .id
        .parse()
        .unwrap();
    let occurrence_id = service
        .record_indexing_observation(
            &SemanticAccessContext::Host,
            SemanticIndexingObservation {
                entry_id: fm_domain::EntryId::new(),
                location: Location::parse("file:///semantic-library/turbines.md").unwrap(),
                content_fingerprint: core::ContentFingerprint::new("sha256:turbines").unwrap(),
                root_id,
                workspace_ids: vec![enrolled_workspace],
                source_bytes: 256,
                streamed_source: false,
            },
        )
        .unwrap();

    let authorized = service
        .resolve_knowledge_scope(
            &SemanticAccessContext::Host,
            enrolled_workspace,
            &RagScopeSelection::EnrolledRoots(vec![root_id]),
        )
        .unwrap();
    assert_eq!(authorized.filters.tenant_id, enrolled_workspace.to_string());
    // A desktop tenant is the workspace, so the workspace is named on the
    // wire as well; the scope stays exactly representable by filters.
    assert_eq!(
        authorized.filters.workspace_id,
        Some(enrolled_workspace.to_string())
    );
    assert!(authorized.filters_are_exact);
    assert_eq!(
        authorized.sources_by_root.get(&root_id.to_string()),
        Some(&BTreeSet::from([occurrence_id.to_string()]))
    );
    assert!(
        authorized
            .allowed_source_ids
            .contains(&occurrence_id.to_string())
    );
    // Current source truth travels with the scope so evidence staleness is
    // measured rather than assumed.
    assert_eq!(
        authorized
            .fingerprints
            .get(&occurrence_id.to_string())
            .map(String::as_str),
        Some("sha256:turbines")
    );
    assert!(authorized.unavailable_source_ids.is_empty());
    assert_eq!(authorized.eligible, 1);

    // Even an explicit whole-library Knowledge scope cannot search a root
    // that belongs only to another workspace.
    let foreign = service
        .resolve_knowledge_scope(
            &SemanticAccessContext::Host,
            other_workspace,
            &RagScopeSelection::EntireLibrary,
        )
        .unwrap();
    assert_eq!(foreign.filters.tenant_id, other_workspace.to_string());
    assert_eq!(
        foreign.filters.workspace_id,
        Some(other_workspace.to_string())
    );
    assert!(foreign.additional_tenant_ids.is_empty());
    assert!(foreign.allowed_source_ids.is_empty());
    assert_eq!(foreign.eligible, 0);
    let own_library = service
        .resolve_knowledge_scope(
            &SemanticAccessContext::Host,
            enrolled_workspace,
            &RagScopeSelection::EntireLibrary,
        )
        .unwrap();
    assert!(
        own_library
            .allowed_source_ids
            .contains(&occurrence_id.to_string())
    );
    let opened = service
        .resolve_occurrence(
            &SemanticAccessContext::Host,
            other_workspace,
            &occurrence_id.to_string(),
        )
        .unwrap()
        .expect("host-wide evidence remains openable after workspace replacement");
    assert_eq!(opened.root_id, root_id);
    assert_eq!(opened.location.uri, "file:///semantic-library/turbines.md");

    // A root enrolled through another workspace cannot be named as a scope.
    let denied = service.resolve_knowledge_scope(
        &SemanticAccessContext::Host,
        other_workspace,
        &RagScopeSelection::EnrolledRoots(vec![root_id]),
    );
    assert!(matches!(denied, Err(SemanticLibraryError::InvalidRequest)));
}

#[test]
fn knowledge_scope_partitions_only_the_requested_overlapping_root() {
    let service = SemanticLibraryService::deterministic_mock();
    let workspace_id = WorkspaceId::new();
    let parent = SemanticFolderContext::new(
        workspace_id,
        Location::parse("file:///semantic-library").unwrap(),
    );
    let child = SemanticFolderContext::new(
        workspace_id,
        Location::parse("file:///semantic-library/child").unwrap(),
    );
    for folder in [&parent, &child] {
        let preview = service
            .preview_enrolment(&SemanticAccessContext::Host, folder.clone(), true)
            .unwrap();
        service
            .confirm_enrolment(
                &SemanticAccessContext::Host,
                &preview.confirmation_id,
                preview.policy_revision,
                folder,
            )
            .unwrap();
    }
    let status = service.status(&SemanticAccessContext::Host).unwrap();
    let parent_id: core::RootId = status
        .roots
        .iter()
        .find(|root| root.location == parent.location)
        .unwrap()
        .id
        .parse()
        .unwrap();
    let child_id: core::RootId = status
        .roots
        .iter()
        .find(|root| root.location == child.location)
        .unwrap()
        .id
        .parse()
        .unwrap();
    let entry_id = fm_domain::EntryId::new();
    let location = Location::parse("file:///semantic-library/child/guide.md").unwrap();
    let fingerprint = core::ContentFingerprint::new("sha256:overlapping").unwrap();
    for root_id in [parent_id, child_id] {
        service
            .record_indexing_observation(
                &SemanticAccessContext::Host,
                SemanticIndexingObservation {
                    entry_id,
                    location: location.clone(),
                    content_fingerprint: fingerprint.clone(),
                    root_id,
                    workspace_ids: vec![workspace_id],
                    source_bytes: 256,
                    streamed_source: false,
                },
            )
            .unwrap();
    }

    let authorized = service
        .resolve_knowledge_scope(
            &SemanticAccessContext::Host,
            workspace_id,
            &RagScopeSelection::EnrolledRoots(vec![child_id]),
        )
        .unwrap();

    assert_eq!(
        authorized
            .sources_by_root
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
        vec![child_id.to_string()]
    );
}

#[test]
fn desktop_worker_tenant_matches_the_ingestion_workspace() {
    let workspace_id = WorkspaceId::new();

    assert_eq!(
        semantic_worker_tenant(&SemanticAccessContext::Host, workspace_id).unwrap(),
        workspace_id.to_string()
    );
}
