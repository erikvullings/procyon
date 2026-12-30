//! The `FileManagerService` capabilities for case files and their reproducible export (task 0484).

use std::collections::{BTreeSet, HashMap};

use fm_transport_dto::{
    CaseChangeDto, CaseDto, CaseItemDto, CaseManifestDto, ExportCaseRequestDto, ExportedCaseDto,
    ListCasesRequestDto, ManifestCheckDto, ManifestCountDto, ManifestSourceDto, NewCaseItemDto,
    RagScopeDto, RagScopeKindDto, ResolveKnowledgeSourceRequestDto, UpdateCaseRequestDto,
    VerifyManifestRequestDto,
};
use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt as _;

use super::*;
use crate::cases::{CaseEdit, manifest, position_of, render, retained_field};

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

impl FileManagerService {
    /// The cases of a workspace.
    pub async fn list_cases(
        &self,
        access: &SemanticAccessContext,
        request: ListCasesRequestDto,
    ) -> Result<Vec<CaseDto>, ApplicationError> {
        self.authorized_semantic_status(access).await?;
        let workspace = self.semantic_workspace_uuid(request.workspace_id).await;
        Ok(self.cases.list(workspace)?)
    }

    /// Creates or edits a case. A pinned passage is located and judged here, not by the caller.
    pub async fn update_case(
        &self,
        access: &SemanticAccessContext,
        request: UpdateCaseRequestDto,
    ) -> Result<CaseDto, ApplicationError> {
        self.authorized_semantic_status(access).await?;
        // The desktop owns the file; a second host writing it would lose changes.
        self.ensure_semantic_shared_store_writable()?;
        let workspace = self.semantic_workspace_uuid(request.workspace_id).await;
        let (case_id, edit) = match request.change {
            CaseChangeDto::Create { name } => {
                return Ok(self.cases.create(workspace, &name, now_ms())?);
            }
            CaseChangeDto::Rename { case_id, name } => (case_id, CaseEdit::Rename(name)),
            CaseChangeDto::Add { case_id, item } => {
                let item = self.case_item(access, request.workspace_id, *item).await?;
                (case_id, CaseEdit::Add(Box::new(item)))
            }
            CaseChangeDto::Remove { case_id, item_id } => (case_id, CaseEdit::Remove(item_id)),
            CaseChangeDto::Annotate {
                case_id,
                item_id,
                note,
                tags,
            } => (
                case_id,
                CaseEdit::Annotate {
                    item_id,
                    note,
                    tags,
                },
            ),
        };
        Ok(self.cases.edit(workspace, case_id, edit, now_ms())?)
    }

    /// A case as a file, with the manifest of what produced it.
    pub async fn export_case(
        &self,
        access: &SemanticAccessContext,
        request: ExportCaseRequestDto,
    ) -> Result<ExportedCaseDto, ApplicationError> {
        let workspace = self
            .semantic_workspace_uuid(request.analysis.scope.workspace_id)
            .await;
        let case = self.cases.get(workspace, request.case_id)?;
        self.ensure_semantic_shared_store_writable()?;
        let files = case
            .items
            .iter()
            .map(|item| (item.source_file.clone(), item.source_id.clone()))
            .collect::<HashMap<_, _>>();
        let mut manifest = self
            .case_manifest(access, request.analysis.clone(), files)
            .await?;
        let distinct = |value: fn(&CaseItemDto) -> Option<&String>| {
            case.items
                .iter()
                .filter_map(value)
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect()
        };
        for source in &mut manifest.sources {
            source.changed_since_pinned = case.items.iter().any(|item| {
                item.source_file == source.file
                    && item.source_sha256.is_some()
                    && item.source_sha256 != source.sha256
            });
        }
        manifest.verifier_models = distinct(|item| item.verifier_model.as_ref());
        manifest.prompt_digests = distinct(|item| item.prompt_digest.as_ref());
        let (file_name, content) = render::render(request.format, &case, &manifest)?;
        self.cases.edit(
            workspace,
            request.case_id,
            CaseEdit::Exported(file_name.clone()),
            now_ms(),
        )?;
        Ok(ExportedCaseDto {
            file_name,
            content,
            manifest,
        })
    }

    /// Runs a manifest's analysis again and says what changed.
    pub async fn verify_case_manifest(
        &self,
        access: &SemanticAccessContext,
        request: VerifyManifestRequestDto,
    ) -> Result<ManifestCheckDto, ApplicationError> {
        let then = request.manifest;
        let workspace = self
            .semantic_workspace_uuid(then.analysis.scope.workspace_id)
            .await;
        // Only files a case of this workspace pinned are read again; a manifest is outside input.
        let pinned = self
            .cases
            .list(workspace)?
            .into_iter()
            .flat_map(|case| case.items)
            .map(|item| (item.source_file, item.source_id))
            .collect::<HashMap<_, _>>();
        let files = then
            .sources
            .iter()
            .filter_map(|source| Some((source.file.clone(), pinned.get(&source.file)?.clone())))
            .collect();
        let now = self
            .case_manifest(access, then.analysis.clone(), files)
            .await?;
        Ok(manifest::compare(&then, &now))
    }

    /// The pinned passage as the index holds it now.
    async fn case_item(
        &self,
        access: &SemanticAccessContext,
        workspace_id: Uuid,
        new: NewCaseItemDto,
    ) -> Result<CaseItemDto, ApplicationError> {
        let source = self
            .resolve_knowledge_source(
                access,
                ResolveKnowledgeSourceRequestDto {
                    workspace_id,
                    source_id: new.source_id.clone(),
                },
            )
            .await?;
        let library = RagScopeDto {
            kind: RagScopeKindDto::EntireLibrary,
            workspace_id,
            label: String::new(),
            selected_files: Vec::new(),
            folder: None,
            semantic_source_ids: Vec::new(),
            enrolled_root_ids: Vec::new(),
        };
        let (mut scope, titles) = self
            .resolve_corpus_theme_scope(access, &library, &[])
            .await?;
        scope.source_ids.retain(|id| *id == new.source_id);
        let asked = new.vocabulary_id.clone().zip(new.concept_uri.clone());
        let evidence = self
            .corpus_themes
            .chunk_evidence(scope, &new.chunk_id, asked.clone())
            .await?;
        let (line, byte_offset) = position_of(&evidence.provenance);
        let text = |key: &str| {
            evidence
                .facets
                .iter()
                .find(|facet| facet.key == key)
                .and_then(|facet| facet.value_text.clone())
                .or_else(|| retained_field(&evidence.provenance, &[key]))
        };
        let date = evidence
            .facets
            .iter()
            .find(|facet| facet.kind == "date")
            .and_then(|facet| facet.value_num)
            .and_then(|ms| {
                #[allow(clippy::cast_possible_truncation)]
                chrono::DateTime::from_timestamp_millis(ms as i64)
            })
            .map(|date| date.format("%Y-%m-%d").to_string());
        let mut item = CaseItemDto {
            id: Uuid::new_v4(),
            added_at_ms: now_ms(),
            source_file: fm_domain::Location::from(source.location).uri,
            source_sha256: self
                .source_digest(access, workspace_id, new.source_id.clone())
                .await,
            line,
            byte_offset,
            reference_url: ["url", "reference", "link"].into_iter().find_map(text),
            date,
            source: ["source", "channel", "author"].into_iter().find_map(text),
            confidence: evidence.confidence,
            decision: evidence.decision.and_then(|decision| {
                serde_json::to_value(decision)
                    .ok()
                    .and_then(|value| value.as_str().map(str::to_owned))
            }),
            title: titles.get(&new.source_id).cloned().unwrap_or_default(),
            source_id: new.source_id,
            chunk_id: new.chunk_id,
            excerpt: evidence.content,
            ..CaseItemDto::default()
        };
        if let Some((vocabulary_id, annotated)) = asked {
            let vocabulary = self.device_vocabulary(&vocabulary_id)?;
            let concept_uri = evidence.concept_uri.unwrap_or_else(|| annotated.clone());
            item.concept_label = vocabulary.concepts.get(&concept_uri).map(|concept| {
                concept
                    .pref_labels
                    .get("nl")
                    .or_else(|| concept.pref_labels.get("en"))
                    .or_else(|| concept.pref_labels.values().next())
                    .cloned()
                    .unwrap_or_else(|| concept_uri.clone())
            });
            item.concept_uri = Some(concept_uri);
            let verdicts = self.stance.verdicts(vocabulary.id.as_str())?;
            // Verdicts were given for the concept the passage was annotated with.
            if let Some(verdict) = verdicts
                .get(&annotated)
                .and_then(|passages| passages.get(&evidence.chunk_hash))
            {
                item.stance = serde_json::to_value(verdict.stance)
                    .ok()
                    .and_then(|value| value.as_str().map(str::to_owned));
                item.rationale = Some(verdict.rationale.clone());
                item.verifier_model = Some(verdict.model.clone());
                item.prompt_digest = Some(verdict.prompt_digest.clone());
            }
        }
        Ok(item)
    }

    /// The state an analysis runs in now. `files` maps each file to hash to its source.
    async fn case_manifest(
        &self,
        access: &SemanticAccessContext,
        analysis: fm_transport_dto::ConceptAnalysisRequestDto,
        files: HashMap<String, String>,
    ) -> Result<CaseManifestDto, ApplicationError> {
        let (scope, _) = self
            .resolve_corpus_theme_scope(access, &analysis.scope, &analysis.facets)
            .await?;
        let status = self.corpus_themes.status(scope).await?;
        let vocabulary = self.device_vocabulary(&analysis.vocabulary_id)?;
        let vocabulary_digest = hex(&Sha256::digest(
            serde_json::to_vec(&vocabulary.concepts).map_err(|_| ApplicationError::Internal)?,
        ));
        let counted = self.concept_analysis(access, analysis.clone()).await?;
        let mut sources = Vec::with_capacity(files.len());
        for (file, source_id) in files {
            let sha256 = self
                .source_digest(access, analysis.scope.workspace_id, source_id)
                .await;
            sources.push(ManifestSourceDto {
                file,
                sha256,
                changed_since_pinned: false,
            });
        }
        sources.sort_by(|left, right| left.file.cmp(&right.file));
        Ok(CaseManifestDto {
            procyon_version: env!("CARGO_PKG_VERSION").to_owned(),
            exported_at_ms: now_ms(),
            index_revision: status.index_revision,
            embedding_model: status.model_id,
            vocabulary_id: analysis.vocabulary_id.clone(),
            vocabulary_digest,
            labelling_config: serde_json::to_string(
                &fm_semantic_worker::vocabulary_labelling::LabellingConfig::default(),
            )
            .map_err(|_| ApplicationError::Internal)?,
            verifier_models: Vec::new(),
            prompt_digests: Vec::new(),
            analysis,
            matching_records: counted.matching_records,
            concepts: counted
                .concepts
                .into_iter()
                .map(|concept| ManifestCountDto {
                    concept_uri: concept.concept_uri,
                    records: concept.volume.records,
                })
                .collect(),
            sources,
        })
    }

    /// SHA-256 of a source file, if it can still be resolved and read.
    async fn source_digest(
        &self,
        access: &SemanticAccessContext,
        workspace_id: Uuid,
        source_id: String,
    ) -> Option<String> {
        let source = self
            .resolve_knowledge_source(
                access,
                ResolveKnowledgeSourceRequestDto {
                    workspace_id,
                    source_id,
                },
            )
            .await
            .ok()?;
        let entry = fm_vfs::EntryRef {
            id: fm_domain::EntryId::from(source.entry_id),
            location: source.location.into(),
        };
        let mut reader = self
            .providers
            .resolve(&entry.location)
            .ok()?
            .open_read(&entry, tokio_util::sync::CancellationToken::new())
            .await
            .ok()?;
        let mut digest = Sha256::new();
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let read = reader.read(&mut buffer).await.ok()?;
            if read == 0 {
                break;
            }
            digest.update(&buffer[..read]);
        }
        Some(hex(&digest.finalize()))
    }
}
