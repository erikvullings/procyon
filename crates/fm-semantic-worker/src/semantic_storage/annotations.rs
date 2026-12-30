use std::collections::HashMap;

use super::analyst_decisions::{load_decision_map, overridden_concept, overridden_folder_pairs};
use super::*;

impl SemanticCatalog {
    /// Stages a complete replaceable concept-labelling generation.
    ///
    /// Existing published labels remain visible until [`Self::publish_concept_annotations`].
    pub fn stage_concept_annotations(
        &self,
        staged: &ConceptAnnotationGeneration,
    ) -> Result<(), StorageError> {
        validate_identifier(&staged.tenant_id, "tenant_id")?;
        validate_identifier(&staged.library_id, "library_id")?;
        validate_identifier(&staged.vocabulary_id, "vocabulary_id")?;
        if staged.generation == 0 {
            return Err(StorageError::InvalidIdentifier(
                "concept_annotation_generation",
            ));
        }
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        load_manifest(&transaction, &staged.tenant_id, &staged.library_id)?;
        transaction.execute(
            "INSERT INTO concept_annotation_generations
             (tenant_id, library_id, vocabulary_id, generation, state)
             VALUES (?1, ?2, ?3, ?4, 'staging')
             ON CONFLICT(tenant_id, library_id, vocabulary_id, generation)
             DO UPDATE SET state = 'staging'",
            params![
                staged.tenant_id,
                staged.library_id,
                staged.vocabulary_id,
                i64_generation(staged.generation)?
            ],
        )?;
        transaction.execute(
            "DELETE FROM concept_annotations
             WHERE tenant_id = ?1 AND library_id = ?2
               AND vocabulary_id = ?3 AND label_generation = ?4",
            params![
                staged.tenant_id,
                staged.library_id,
                staged.vocabulary_id,
                i64_generation(staged.generation)?
            ],
        )?;
        for annotation in &staged.annotations {
            validate_identifier(&annotation.record_id, "record_id")?;
            validate_identifier(&annotation.concept_uri, "concept_uri")?;
            if !annotation.confidence.is_finite()
                || !(0.0..=1.0).contains(&annotation.confidence)
                || !annotation.score.is_finite()
                || !(0.0..=1.0).contains(&annotation.score)
                || !annotation.threshold.is_finite()
                || annotation.threshold < 0.0
                || annotation.best_label_text.len()
                    > crate::vocabulary_labelling::MAX_CONCEPT_TEXT_BYTES
                || annotation.best_label_text.contains('\0')
                || annotation.supporting_chunk_ids.len() > 32
            {
                return Err(StorageError::InvalidConceptAnnotation);
            }
            let visible = transaction.query_row(
                "SELECT EXISTS (
                   SELECT 1 FROM records r
                   JOIN generations g
                     ON g.tenant_id = r.tenant_id AND g.library_id = r.library_id
                    AND g.document_id = r.document_id AND g.generation = r.generation
                   WHERE r.record_id = ?1 AND r.tenant_id = ?2 AND r.library_id = ?3
                     AND g.state = 'complete'
                 )",
                params![annotation.record_id, staged.tenant_id, staged.library_id],
                |row| row.get::<_, bool>(0),
            )?;
            if !visible {
                return Err(StorageError::ConceptAnnotationSourceNotFound);
            }
            for chunk_id in &annotation.supporting_chunk_ids {
                validate_identifier(chunk_id, "supporting_chunk_id")?;
            }
            transaction.execute(
                "INSERT INTO concept_annotations
                 (tenant_id, library_id, vocabulary_id, label_generation,
                  record_id, concept_uri, confidence, supporting_chunk_ids_json,
                  evidence_kind, best_label_text, score, threshold)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    staged.tenant_id,
                    staged.library_id,
                    staged.vocabulary_id,
                    i64_generation(staged.generation)?,
                    annotation.record_id,
                    annotation.concept_uri,
                    annotation.confidence,
                    serde_json::to_string(&annotation.supporting_chunk_ids)?,
                    annotation.evidence_kind.as_str(),
                    annotation.best_label_text,
                    annotation.score,
                    annotation.threshold
                ],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Atomically activates one complete concept-labelling generation.
    pub fn publish_concept_annotations(
        &self,
        tenant_id: &str,
        library_id: &str,
        vocabulary_id: &str,
        generation: u64,
    ) -> Result<(), StorageError> {
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        let generation = i64_generation(generation)?;
        let staged = transaction.query_row(
            "SELECT EXISTS (
               SELECT 1 FROM concept_annotation_generations
               WHERE tenant_id = ?1 AND library_id = ?2 AND vocabulary_id = ?3
                 AND generation = ?4 AND state = 'staging'
             )",
            params![tenant_id, library_id, vocabulary_id, generation],
            |row| row.get::<_, bool>(0),
        )?;
        if !staged {
            return Err(StorageError::ConceptAnnotationGenerationNotStaged);
        }
        transaction.execute(
            "UPDATE concept_annotation_generations SET state = 'superseded'
             WHERE tenant_id = ?1 AND library_id = ?2 AND vocabulary_id = ?3
               AND state = 'complete'",
            params![tenant_id, library_id, vocabulary_id],
        )?;
        transaction.execute(
            "UPDATE concept_annotation_generations SET state = 'complete'
             WHERE tenant_id = ?1 AND library_id = ?2 AND vocabulary_id = ?3
               AND generation = ?4",
            params![tenant_id, library_id, vocabulary_id, generation],
        )?;
        transaction.execute(
            "DELETE FROM concept_annotations
             WHERE tenant_id = ?1 AND library_id = ?2 AND vocabulary_id = ?3
               AND label_generation <> ?4",
            params![tenant_id, library_id, vocabulary_id, generation],
        )?;
        transaction.execute(
            "DELETE FROM concept_annotation_generations
             WHERE tenant_id = ?1 AND library_id = ?2 AND vocabulary_id = ?3
               AND state = 'superseded'",
            params![tenant_id, library_id, vocabulary_id],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// The generation number the next relabelling of a vocabulary should use: above every
    /// generation it has ever had, staged or published.
    ///
    /// # Errors
    ///
    /// Returns a typed validation or database error.
    pub fn next_concept_generation(
        &self,
        tenant_id: &str,
        library_id: &str,
        vocabulary_id: &str,
    ) -> Result<u64, StorageError> {
        validate_identifier(tenant_id, "tenant_id")?;
        validate_identifier(library_id, "library_id")?;
        validate_identifier(vocabulary_id, "vocabulary_id")?;
        let highest = self.connection()?.query_row(
            "SELECT COALESCE(MAX(generation), 0) FROM concept_annotation_generations
             WHERE tenant_id = ?1 AND library_id = ?2 AND vocabulary_id = ?3",
            params![tenant_id, library_id, vocabulary_id],
            |row| row.get::<_, i64>(0),
        )?;
        u64::try_from(highest)
            .ok()
            .and_then(|highest| highest.checked_add(1))
            .ok_or(StorageError::CorruptCatalog)
    }

    /// Removes all replaceable labels owned by a deleted vocabulary.
    pub fn remove_vocabulary_annotations(
        &self,
        tenant_id: &str,
        library_id: &str,
        vocabulary_id: &str,
    ) -> Result<(), StorageError> {
        let connection = self.connection()?;
        for table in [
            "concept_annotation_generations",
            "concept_labelling_memos",
            "concept_labelled_texts",
            "concept_labelled_scopes",
            "concept_vector_parts",
        ] {
            connection.execute(
                &format!(
                    "DELETE FROM {table}
                     WHERE tenant_id = ?1 AND library_id = ?2 AND vocabulary_id = ?3"
                ),
                params![tenant_id, library_id, vocabulary_id],
            )?;
        }
        Ok(())
    }

    /// Returns the complete active annotation generation, including evidence provenance.
    pub fn active_concept_annotations(
        &self,
        tenant_id: &str,
        library_id: &str,
        vocabulary_id: &str,
    ) -> Result<Vec<ConceptAnnotation>, StorageError> {
        validate_identifier(tenant_id, "tenant_id")?;
        validate_identifier(library_id, "library_id")?;
        validate_identifier(vocabulary_id, "vocabulary_id")?;
        let connection = self.connection()?;
        let decisions = load_decision_map(&connection, tenant_id, library_id, vocabulary_id)?;
        let mut statement = connection.prepare(
            "SELECT a.record_id, a.concept_uri, a.confidence, a.supporting_chunk_ids_json,
                    a.evidence_kind, a.best_label_text, a.score, a.threshold, r.content
             FROM concept_annotations a
             JOIN records r ON r.record_id = a.record_id
              AND r.tenant_id = a.tenant_id AND r.library_id = a.library_id
             JOIN concept_annotation_generations ag
               ON ag.tenant_id = a.tenant_id AND ag.library_id = a.library_id
              AND ag.vocabulary_id = a.vocabulary_id
              AND ag.generation = a.label_generation AND ag.state = 'complete'
             WHERE a.tenant_id = ?1 AND a.library_id = ?2 AND a.vocabulary_id = ?3
             ORDER BY a.record_id, a.concept_uri",
        )?;
        let rows = statement.query_map(params![tenant_id, library_id, vocabulary_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, f32>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, f32>(6)?,
                row.get::<_, f32>(7)?,
                row.get::<_, String>(8)?,
            ))
        })?;
        let annotations = rows
            .map(|row| -> Result<Option<ConceptAnnotation>, StorageError> {
                let (
                    record_id,
                    concept_uri,
                    confidence,
                    supporting_json,
                    evidence_kind,
                    best_label_text,
                    score,
                    threshold,
                    content,
                ) = row?;
                let mut concept_uri = concept_uri;
                let Some((overridden, _)) =
                    overridden_concept(&concept_uri, &record_id, &content, &decisions)
                else {
                    return Ok(None);
                };
                concept_uri = overridden;
                Ok(Some(ConceptAnnotation {
                    record_id,
                    concept_uri,
                    confidence,
                    supporting_chunk_ids: serde_json::from_str(&supporting_json)?,
                    evidence_kind: ConceptEvidenceKind::from_str(&evidence_kind)
                        .ok_or(StorageError::CorruptCatalog)?,
                    best_label_text,
                    score,
                    threshold,
                }))
            })
            .filter_map(Result::transpose)
            .collect::<Result<Vec<_>, _>>()?;

        // A reassignment can make two original concepts converge on one (record, concept)
        // key. Keep the first row's position in the SQL order, retain the strongest annotation,
        // and merge its supporting evidence with any later duplicates.
        let mut merged = Vec::with_capacity(annotations.len());
        let mut positions = HashMap::new();
        for mut annotation in annotations {
            let key = (annotation.record_id.clone(), annotation.concept_uri.clone());
            let Some(&index) = positions.get(&key) else {
                positions.insert(key, merged.len());
                merged.push(annotation);
                continue;
            };
            let existing = &mut merged[index];
            let mut supporting_chunk_ids = std::mem::take(&mut existing.supporting_chunk_ids);
            supporting_chunk_ids.extend(std::mem::take(&mut annotation.supporting_chunk_ids));
            supporting_chunk_ids.sort();
            supporting_chunk_ids.dedup();
            supporting_chunk_ids.truncate(32);
            if annotation.confidence > existing.confidence {
                annotation.supporting_chunk_ids = supporting_chunk_ids;
                *existing = annotation;
            } else {
                existing.supporting_chunk_ids = supporting_chunk_ids;
            }
        }
        Ok(merged)
    }

    /// Returns stable, paged concept-folder documents from active labels only.
    pub fn concept_folder_documents(
        &self,
        filters: &QueryFilters,
        vocabulary_id: &str,
        concept_uris: &[String],
        offset: usize,
        limit: usize,
    ) -> Result<Vec<ConceptFolderDocument>, StorageError> {
        if concept_uris.is_empty() || concept_uris.len() > 256 || limit == 0 || limit > 200 {
            return Err(StorageError::InvalidConceptFolderQuery);
        }
        validate_identifier(&filters.tenant_id, "tenant_id")?;
        validate_identifier(vocabulary_id, "vocabulary_id")?;
        let connection = self.connection()?;
        let pairs = overridden_folder_pairs(
            &connection,
            &filters.tenant_id,
            filters.library_id.as_deref(),
            vocabulary_id,
            concept_uris,
        )?;
        let concept_json = serde_json::to_string(&pairs)?;
        let mut statement = connection.prepare(
            "SELECT r.document_id, MIN(o.source_id), MAX(o.available),
                    MAX(a.confidence), r.generation,
                    json_group_array(a.supporting_chunk_ids_json)
             FROM concept_annotations a
             JOIN concept_annotation_generations ag
               ON ag.tenant_id = a.tenant_id AND ag.library_id = a.library_id
              AND ag.vocabulary_id = a.vocabulary_id
              AND ag.generation = a.label_generation AND ag.state = 'complete'
             JOIN records r ON r.record_id = a.record_id
              AND r.tenant_id = a.tenant_id AND r.library_id = a.library_id
             JOIN generations g
               ON g.tenant_id = r.tenant_id AND g.library_id = r.library_id
              AND g.document_id = r.document_id AND g.generation = r.generation
              AND g.state = 'complete'
             JOIN occurrences o
               ON o.tenant_id = r.tenant_id AND o.library_id = r.library_id
              AND o.document_id = r.document_id AND o.generation = r.generation
             WHERE a.tenant_id = ?1 AND a.vocabulary_id = ?2
               AND (?3 IS NULL OR a.library_id = ?3)
               AND EXISTS (
                 SELECT 1 FROM json_each(?4) pair
                 WHERE json_extract(pair.value, '$[0]') = a.record_id
                   AND json_extract(pair.value, '$[1]') = a.concept_uri
               )
               AND (?5 IS NULL OR o.root_id = ?5)
               AND (?6 IS NULL OR o.workspace_id = ?6)
               AND (?7 OR o.available = 1)
             GROUP BY r.document_id, r.generation
             ORDER BY MAX(a.confidence) DESC, r.document_id
             LIMIT ?8 OFFSET ?9",
        )?;
        let rows = statement.query_map(
            params![
                filters.tenant_id,
                vocabulary_id,
                filters.library_id,
                concept_json,
                filters.root_id,
                filters.workspace_id,
                filters.include_unavailable,
                i64::try_from(limit).map_err(|_| StorageError::InvalidConceptFolderQuery)?,
                i64::try_from(offset).map_err(|_| StorageError::InvalidConceptFolderQuery)?
            ],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, bool>(2)?,
                    row.get::<_, f32>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, String>(5)?,
                ))
            },
        )?;
        rows.map(|row| {
            let (document_id, source_id, available, confidence, generation, evidence_json) = row?;
            let mut supporting_chunk_ids = serde_json::from_str::<Vec<String>>(&evidence_json)?
                .into_iter()
                .map(|value| serde_json::from_str::<Vec<String>>(&value))
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .flatten()
                .collect::<Vec<_>>();
            supporting_chunk_ids.sort();
            supporting_chunk_ids.dedup();
            supporting_chunk_ids.truncate(32);
            Ok(ConceptFolderDocument {
                document_id,
                source_id,
                available,
                confidence,
                supporting_chunk_ids,
                source_generation: u64::try_from(generation)
                    .map_err(|_| StorageError::CorruptCatalog)?,
            })
        })
        .collect()
    }
}
