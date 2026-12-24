use super::*;

impl IngestionCoordinator {
    /// Creates a coordinator around deterministic Docling PDF extraction,
    /// baseline fallback, and injected local boundaries.
    #[must_use]
    pub fn new(
        catalog: SemanticCatalog,
        embedder: Arc<dyn EmbeddingProvider>,
        index: Arc<dyn DerivedIndex>,
        resources: Arc<dyn ResourceProbe>,
        events: Arc<dyn IngestionEventSink>,
        priority: InteractivePriority,
    ) -> Self {
        Self::with_converter(
            catalog,
            Arc::new(converter_with_baseline_fallback()),
            embedder,
            index,
            resources,
            events,
            priority,
        )
    }

    /// Creates a coordinator with an explicitly composed converter.
    ///
    /// Hosts use this seam for opt-in capabilities such as OCR without adding
    /// format-specific branches to ingestion.
    #[must_use]
    pub fn with_converter(
        catalog: SemanticCatalog,
        converter: Arc<dyn DocumentConverter>,
        embedder: Arc<dyn EmbeddingProvider>,
        index: Arc<dyn DerivedIndex>,
        resources: Arc<dyn ResourceProbe>,
        events: Arc<dyn IngestionEventSink>,
        priority: InteractivePriority,
    ) -> Self {
        Self {
            catalog,
            converter,
            conversion_budgets: ConversionBudgets::default(),
            embedder,
            index,
            resources,
            events,
            priority,
            paused: AtomicBool::new(false),
            minimum_free_bytes: 512 * 1024 * 1024,
            maximum_attempts: 3,
        }
    }

    /// Replaces per-document conversion limits for explicitly configured
    /// capabilities such as OCR.
    #[must_use]
    pub fn with_conversion_budgets(mut self, budgets: ConversionBudgets) -> Self {
        self.conversion_budgets = budgets;
        self
    }

    /// Pauses new ingestion without affecting query visibility.
    pub fn pause(&self) {
        self.paused.store(true, Ordering::Release);
    }

    /// Resumes new ingestion.
    pub fn resume(&self) {
        self.paused.store(false, Ordering::Release);
    }

    /// Marks a failed candidate skipped.
    ///
    /// # Errors
    ///
    /// Returns a durable catalog error.
    pub fn skip(&self, job_id: &str) -> Result<(), IngestionError> {
        let job = self
            .catalog
            .job(job_id)?
            .ok_or(IngestionError::JobNotFound)?;
        if job.stage != IngestionStage::Failed.as_str() {
            return Err(IngestionError::JobNotSkippable { stage: job.stage });
        }
        self.catalog.upsert_job(
            job_id,
            IngestionStage::Skipped.as_str(),
            job.attempts,
            Some("skipped by user"),
        )?;
        self.events.publish(IngestionProgress {
            job_id: job_id.to_owned(),
            stage: IngestionStage::Skipped,
            completed: 0,
            total: 1,
            errors: 0,
        });
        Ok(())
    }

    /// Removes one source occurrence and reclaims its unreferenced derived data.
    ///
    /// Catalog deletion is authoritative: if derived cleanup fails, stale index
    /// candidates are no longer authorized as evidence and can be removed by a
    /// later index repair.
    ///
    /// # Errors
    ///
    /// Returns a durable catalog or derived-index failure.
    pub fn delete_occurrence(
        &self,
        job_id: &str,
        occurrence_id: &str,
    ) -> Result<(), IngestionError> {
        let attempts = self
            .catalog
            .job(job_id)?
            .map_or(1, |job| job.attempts.saturating_add(1));
        self.catalog
            .upsert_job(job_id, IngestionStage::Deleting.as_str(), attempts, None)?;
        self.events.publish(IngestionProgress {
            job_id: job_id.to_owned(),
            stage: IngestionStage::Deleting,
            completed: 0,
            total: 1,
            errors: 0,
        });
        let deleted = self.catalog.delete_occurrence(occurrence_id)?;
        self.index
            .delete(&deleted.record_ids)
            .map_err(IngestionError::DerivedCleanup)?;
        self.catalog
            .upsert_job(job_id, IngestionStage::Complete.as_str(), attempts, None)?;
        self.events.publish(IngestionProgress {
            job_id: job_id.to_owned(),
            stage: IngestionStage::Complete,
            completed: 1,
            total: 1,
            errors: 0,
        });
        Ok(())
    }

    /// Runs or resumes one idempotent ingestion.
    ///
    /// # Errors
    ///
    /// Returns typed cancellation, pause, conversion, embedding, storage, and
    /// derived-index failures. Failures remain isolated to this job.
    pub fn ingest(
        &self,
        document: &IngestionDocument,
        cancellation: &CancellationToken,
    ) -> Result<IngestionReceipt, IngestionError> {
        let pdf_image_page_budget = if document.pdf_images_consented
            && document.media_type == "application/pdf"
            && let Some(cpu_budget) = self.embedder.cpu_pdf_image_page_budget()
        {
            Some(
                document
                    .pdf_image_page_budget
                    .map_or(cpu_budget, |requested| requested.min(cpu_budget)),
            )
        } else {
            document.pdf_image_page_budget
        };
        let previous_attempts = self
            .catalog
            .job(&document.job_id)?
            .map_or(0, |job| job.attempts);
        if previous_attempts >= self.maximum_attempts {
            return Err(IngestionError::RetryExhausted);
        }
        let retry_delay = retry_backoff(previous_attempts);
        let retry_started = std::time::Instant::now();
        while retry_started.elapsed() < retry_delay {
            self.check_cancelled(document, previous_attempts + 1, cancellation)?;
            std::thread::sleep(
                retry_delay
                    .saturating_sub(retry_started.elapsed())
                    .min(std::time::Duration::from_millis(10)),
            );
        }
        let attempts = previous_attempts + 1;
        self.transition(document, IngestionStage::Discovered, attempts, None, 0, 1)?;
        // Direct coordinator callers bypass IPC metadata validation. Reject an
        // invalid mapping before signature reuse as well as before conversion.
        if let Err(detail) = document.validate_jsonl_mapping() {
            return Err(self.fail(
                document,
                attempts,
                format!("invalid JSON Lines mapping: {detail}"),
            ));
        }
        self.check_preconditions(document, attempts, cancellation)?;

        self.transition(document, IngestionStage::Hashing, attempts, None, 0, 1)?;
        #[cfg(feature = "experimental-large-pdf")]
        let content_hash = if let Some(pdf) = &document.pdf_text {
            if !document.bytes.is_empty()
                || document.media_type != "application/pdf"
                || document.pdf_images_consented != pdf.visual_stage.is_some()
                || pdf.converted.format() != FormatKind::Pdf
                || pdf.converted.is_partial()
                || (pdf.converted.units().is_empty() && pdf.visual_stage.is_none())
                || !pdf.converted.visuals().is_empty()
                || !pdf.converted.visual_omissions().is_empty()
                || pdf.content_hash.len() != 64
                || !pdf
                    .content_hash
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit())
                || pdf.visual_stage.as_ref().is_some_and(|stage| {
                    stage.lock().map_or(true, |stage| {
                        stage.source_digest() != pdf.content_hash || stage.page_count() == 0
                    })
                })
            {
                return Err(self.fail(
                    document,
                    attempts,
                    "isolated PDF text source is incomplete or inconsistent".into(),
                ));
            }
            pdf.content_hash.clone()
        } else {
            sha256_hex(&document.bytes)
        };
        #[cfg(not(feature = "experimental-large-pdf"))]
        let content_hash = sha256_hex(&document.bytes);
        self.check_cancelled(document, attempts, cancellation)?;

        // A document published before with exactly the same source, identity and pipeline needs
        // no conversion, embedding or new generation.
        let signature = self.ingest_signature(document, &content_hash);
        if let Some((generation, chunks)) = self.catalog.generation_with_signature(
            &document.tenant_id,
            &document.library_id,
            &document.document_id,
            &document.occurrence_id,
            &signature,
        )? {
            // The bytes are unchanged though the stamp may not be (a touched file).
            if let Some(stat) = self.stat_signature(document) {
                self.catalog.record_stat_signature(
                    &document.tenant_id,
                    &document.library_id,
                    &document.document_id,
                    generation,
                    &stat,
                )?;
            }
            let invalid_facet_counts = self
                .catalog
                .generation_facet_errors(
                    &document.tenant_id,
                    &document.library_id,
                    &document.document_id,
                    generation,
                    &signature,
                )?
                .into_iter()
                .collect::<std::collections::BTreeMap<_, _>>();
            self.catalog
                .replace_job_facet_errors(&document.job_id, &invalid_facet_counts)?;
            self.transition(
                document,
                IngestionStage::Complete,
                attempts,
                None,
                chunks as u64,
                chunks as u64,
            )?;
            return Ok(IngestionReceipt {
                generation,
                chunks,
                embedded: 0,
                reused: chunks,
            });
        }

        if is_media_type(&document.media_type) {
            return self.ingest_media(document, attempts, content_hash, &signature, cancellation);
        }
        if (document.pdf_images_consented
            && (document.media_type != "application/pdf"
                || self.embedder.identity().model_id != "google-embeddinggemma-2"))
            || (pdf_image_page_budget.is_some()
                && (!document.pdf_images_consented || document.media_type != "application/pdf"))
        {
            return Err(self.fail(
                document,
                attempts,
                "PDF images require an authorized Gemma image-enabled library".into(),
            ));
        }

        self.transition(document, IngestionStage::Converting, attempts, None, 0, 1)?;
        let mut metadata = DocumentMetadata::unknown()
            .with_media_type(&document.media_type)
            .with_byte_length(document.bytes.len() as u64);
        if let Some(window) = &document.jsonl_window {
            metadata = metadata.with_jsonl_origin(window.line, window.byte_offset);
        }
        if let Some(mapping) = document.effective_jsonl_mapping() {
            metadata = metadata.with_jsonl_mapping(mapping.clone());
        }
        let context = ConversionContext::new()
            .with_budgets(self.conversion_budgets.clone())
            .with_visual_evidence(document.pdf_images_consented)
            .with_cancellation(Cancellation::new(Arc::new(TokenSignal(
                cancellation.clone(),
            ))));
        #[cfg(feature = "experimental-large-pdf")]
        let outcome = if let Some(pdf) = &document.pdf_text {
            ConversionOutcome::Converted(pdf.converted.clone())
        } else {
            self.converter
                .convert(SourceContent::Bytes(&document.bytes), &metadata, &context)
                .map_err(|error| self.fail(document, attempts, error.to_string()))?
        };
        #[cfg(not(feature = "experimental-large-pdf"))]
        let outcome = self
            .converter
            .convert(SourceContent::Bytes(&document.bytes), &metadata, &context)
            .map_err(|error| self.fail(document, attempts, error.to_string()))?;
        let mut empty_jsonl_window = false;
        let converted = match outcome {
            ConversionOutcome::Converted(converted) => converted,
            ConversionOutcome::Cancelled => {
                self.transition(
                    document,
                    IngestionStage::Cancelled,
                    attempts,
                    Some("cancelled"),
                    0,
                    1,
                )?;
                return Err(IngestionError::Cancelled);
            }
            ConversionOutcome::NoTextLayer { detail } => {
                if self.catalog.next_generation(
                    &document.tenant_id,
                    &document.library_id,
                    &document.document_id,
                )? > 1
                {
                    return Err(self.fail(document, attempts, detail));
                }
                self.transition(
                    document,
                    IngestionStage::Skipped,
                    attempts,
                    Some(&detail),
                    0,
                    1,
                )?;
                return Err(IngestionError::Excluded(detail));
            }
            ConversionOutcome::InvalidMapping { detail } => {
                return Err(self.fail(document, attempts, detail));
            }
            // A window of a larger JSON Lines file may hold no usable record
            // (blank or unreadable lines only). It still publishes, empty, so
            // that records it held in an earlier version are replaced. Invalid
            // mapping configuration is handled separately above and must fail.
            ConversionOutcome::Skipped { .. } | ConversionOutcome::Malformed { .. }
                if document.jsonl_window.is_some() =>
            {
                empty_jsonl_window = true;
                fm_semantic_conversion::ConvertedDocument::new(
                    self.converter.version(),
                    FormatKind::Jsonl,
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                )
            }
            ConversionOutcome::Malformed { detail } => {
                return Err(self.fail(document, attempts, detail));
            }
            outcome => {
                let detail = format!("{outcome:?}");
                return Err(self.fail(document, attempts, detail));
            }
        };
        if document.media_type == "application/pdf" && converted.is_partial() {
            return Err(self.fail(
                document,
                attempts,
                "PDF conversion reached its text/output budget; no partial generation published"
                    .into(),
            ));
        }

        self.transition(document, IngestionStage::Chunking, attempts, None, 0, 1)?;
        let chunks = Chunker::default().chunk(&converted);
        let total_chunks = chunks.len();
        let chunks = chunks
            .into_iter()
            .filter(|chunk| {
                chunk.format != FormatKind::Pdf || !is_corrupted_pdf_text(&chunk.embedding_input)
            })
            .collect::<Vec<_>>();
        let excluded_chunks = total_chunks - chunks.len();
        if excluded_chunks > 0 {
            return Err(self.fail(
                document,
                attempts,
                format!(
                    "unreadable PDF text in {excluded_chunks} of {total_chunks} chunks; no partial generation published"
                ),
            ));
        }
        self.check_cancelled(document, attempts, cancellation)?;

        self.transition(
            document,
            IngestionStage::Embedding,
            attempts,
            None,
            0,
            chunks.len() as u64,
        )?;
        let identity = self.embedder.identity();
        let keys = chunks
            .iter()
            .map(|chunk| {
                let normalized = self
                    .embedder
                    .cache_document_input(document.title.as_deref(), &chunk.embedding_input);
                EmbeddingCacheKey::calculate(
                    &normalized,
                    identity,
                    self.embedder.preprocessing_version(),
                    &fm_semantic_conversion::STRUCTURAL_CHUNKER_VERSION.to_string(),
                )
            })
            .collect::<Vec<_>>();
        let mut vectors = vec![None; chunks.len()];
        let mut missing_positions = Vec::new();
        for (position, key) in keys.iter().copied().enumerate() {
            if let Some(vector) = self.catalog.cached_vector(key)? {
                vectors[position] = Some(vector);
            } else {
                missing_positions.push(position);
            }
        }
        let embedded_count = missing_positions.len();
        let mut completed = 0_u64;
        for positions in missing_positions.chunks(self.embedder.batch_hint().max(1)) {
            let inputs = positions
                .iter()
                .map(|position| DocumentEmbeddingInput {
                    text: chunks[*position].embedding_input.clone(),
                    title: document.title.clone(),
                })
                .collect::<Vec<_>>();
            let embedded = self
                .embedder
                .embed_documents(&inputs, cancellation)
                .map_err(|error| self.embedding_error(document, attempts, error))?;
            let checkpoint = positions
                .iter()
                .copied()
                .zip(embedded.iter().cloned())
                .map(|(position, vector)| (keys[position], vector))
                .collect::<Vec<_>>();
            self.catalog
                .cache_vectors(&checkpoint, identity.dimensions)?;
            for (position, vector) in positions.iter().copied().zip(embedded) {
                vectors[position] = Some(vector);
            }
            completed = completed.saturating_add(positions.len() as u64);
            self.transition(
                document,
                IngestionStage::Embedding,
                attempts,
                None,
                completed,
                embedded_count as u64,
            )?;
        }
        self.check_cancelled(document, attempts, cancellation)?;

        let generation = self.catalog.resume_or_next_generation(
            &document.tenant_id,
            &document.library_id,
            &document.document_id,
        )?;
        let occurrence = Occurrence {
            occurrence_id: document.occurrence_id.clone(),
            source_id: document.source_id.clone(),
            root_id: document.root_id.clone(),
            workspace_id: document.workspace_id.clone(),
            media_type: document.media_type.clone(),
            modified_at_ms: document.modified_at_ms,
            available: true,
            provenance: "worker-conversion".into(),
        };
        let mut staged_records = Vec::with_capacity(chunks.len() + converted.visuals().len());
        let mut derived_records = Vec::with_capacity(chunks.len() + converted.visuals().len());
        for (position, ((chunk, key), vector)) in chunks.iter().zip(keys).zip(vectors).enumerate() {
            let vector = vector.ok_or(IngestionError::EmbeddingOutputMissing)?;
            let record_id = record_id(document, generation, position);
            let provenance = serde_json::to_string(&chunk.provenance)
                .map_err(|error| self.fail(document, attempts, error.to_string()))?;
            staged_records.push(StagedRecord {
                record_id: record_id.clone(),
                occurrence_id: document.occurrence_id.clone(),
                cache_key: key,
                vector: vector.clone(),
                record_kind: if chunk.is_navigation {
                    "navigation"
                } else {
                    "chunk"
                }
                .into(),
                excerpt: chunk.display_excerpt.clone(),
                content: chunk.embedding_input.clone(),
                token_count: chunk.estimated_tokens,
                section_path: chunk.section_path.clone(),
                structural_role: structural_role(&chunk.section_path, chunk.source_order).into(),
                record_line: chunk.record_line(),
                facets: chunk.facets.clone(),
                provenance,
                source_position: chunk.source_order,
                generated: false,
                concept_id: None,
            });
            derived_records.push(DerivedRecord {
                record_id,
                tenant_id: document.tenant_id.clone(),
                library_id: document.library_id.clone(),
                root_id: document.root_id.clone(),
                workspace_id: document.workspace_id.clone(),
                media_type: document.media_type.clone(),
                modified_at_ms: document.modified_at_ms,
                generation,
                embedding: vector,
                content: chunk.embedding_input.clone(),
                excerpt: chunk.display_excerpt.clone(),
            });
        }
        let mut image_embedded = 0;
        let mut image_progress = 0_u64;
        let mut seen = std::collections::HashSet::new();
        let mut image_pages_skipped = std::collections::HashSet::new();
        let mut converted_visuals = converted.visuals().iter();
        #[cfg(feature = "experimental-large-pdf")]
        let mut staged_visuals = document
            .pdf_text
            .as_ref()
            .and_then(|pdf| pdf.visual_stage.as_ref())
            .map(|stage| {
                stage.lock().map_err(|_| {
                    self.fail(document, attempts, "PDF visual stage unavailable".into())
                })
            })
            .transpose()?;
        #[cfg(feature = "experimental-large-pdf")]
        if let Some(stage) = staged_visuals.as_mut() {
            stage
                .rewind()
                .map_err(|error| self.fail(document, attempts, error.to_string()))?;
        }
        #[cfg(feature = "experimental-large-pdf")]
        let mut staged_page_images = std::collections::VecDeque::new();
        let mut next_visual =
            || -> Result<Option<std::borrow::Cow<'_, fm_semantic_conversion::VisualAttachment>>, IngestionError> {
                if let Some(visual) = converted_visuals.next() {
                    return Ok(Some(std::borrow::Cow::Borrowed(visual)));
                }
                #[cfg(feature = "experimental-large-pdf")]
                if let Some(stage) = staged_visuals.as_mut() {
                    if let Some(image) = staged_page_images.pop_front() {
                        return Ok(Some(std::borrow::Cow::Owned(image)));
                    }
                    while let Some(images) = stage
                        .next_page()
                        .map_err(|error| self.fail(document, attempts, error.to_string()))?
                    {
                        staged_page_images.extend(images);
                        if let Some(image) = staged_page_images.pop_front() {
                            return Ok(Some(std::borrow::Cow::Owned(image)));
                        }
                    }
                }
                Ok(None)
            };
        while let Some(visual) = next_visual()? {
            let (page_number, provenance, excerpt, cache_source) = match visual.provenance {
                fm_semantic_conversion::VisualProvenance::PdfImage {
                    page_number,
                    image_index,
                } => (
                    page_number,
                    fm_semantic_conversion::Provenance::PdfImage {
                        page_number,
                        image_index: image_index + 1,
                    },
                    format!("PDF page {page_number}, image {}", image_index + 1),
                    format!("pdf-visual/2:{}", converted.converter()),
                ),
                #[cfg(feature = "experimental-pdf-render")]
                fm_semantic_conversion::VisualProvenance::PdfPageRender { page_number } => (
                    page_number,
                    fm_semantic_conversion::Provenance::PdfPageRender { page_number },
                    format!("PDF page {page_number}, rendered image"),
                    crate::pdf_render_child::RENDER_IDENTITY.to_owned(),
                ),
                _ => continue,
            };
            if pdf_image_page_budget.is_some_and(|page_budget| page_number > page_budget) {
                image_pages_skipped.insert(page_number);
                continue;
            }
            self.check_cancelled(document, attempts, cancellation)?;
            if !seen.insert((page_number, visual.id.clone())) {
                continue;
            }
            let key = EmbeddingCacheKey::calculate(
                &format!("pdf-image/2:{}:{}", visual.media_type.as_str(), visual.id),
                identity,
                self.embedder.preprocessing_version(),
                &cache_source,
            );
            let vector = if let Some(vector) = self.catalog.cached_vector(key)? {
                vector
            } else {
                let media = self
                    .embedder
                    .embed_media(visual.media_type.as_str(), &visual.data, cancellation)
                    .map_err(|error| self.embedding_error(document, attempts, error))?;
                self.catalog
                    .cache_vectors(&[(key, media.vector.clone())], identity.dimensions)?;
                image_embedded += 1;
                media.vector
            };
            let provenance =
                serde_json::to_string(&fm_semantic_conversion::ChunkProvenance::Exact(provenance))
                    .map_err(|error| self.fail(document, attempts, error.to_string()))?;
            let position = staged_records.len();
            let record_id = record_id(document, generation, position);
            staged_records.push(StagedRecord {
                record_id: record_id.clone(),
                occurrence_id: document.occurrence_id.clone(),
                cache_key: key,
                vector: vector.clone(),
                record_kind: "pdf_image".into(),
                excerpt: excerpt.clone(),
                content: String::new(),
                token_count: 0,
                section_path: vec![],
                structural_role: "body".into(),
                record_line: None,
                facets: Vec::new(),
                provenance,
                source_position: page_number,
                generated: false,
                concept_id: None,
            });
            derived_records.push(DerivedRecord {
                record_id,
                tenant_id: document.tenant_id.clone(),
                library_id: document.library_id.clone(),
                root_id: document.root_id.clone(),
                workspace_id: document.workspace_id.clone(),
                media_type: document.media_type.clone(),
                modified_at_ms: document.modified_at_ms,
                generation,
                embedding: vector,
                content: String::new(),
                excerpt,
            });
            image_progress += 1;
            self.transition(
                document,
                IngestionStage::Embedding,
                attempts,
                None,
                chunks.len() as u64 + image_progress,
                0,
            )?;
        }
        #[cfg(feature = "experimental-large-pdf")]
        if staged_records.is_empty() && document.pdf_text.is_some() {
            return Err(self.fail(
                document,
                attempts,
                "PDF conversion produced no searchable text or images".into(),
            ));
        }
        self.check_cancelled(document, attempts, cancellation)?;
        let mut coverage_details = Vec::new();
        let mut facet_details = Vec::new();
        let mut invalid_facet_counts = std::collections::BTreeMap::new();
        if !converted.visual_omissions().is_empty() {
            let omitted_pages = converted
                .visual_omissions()
                .iter()
                .filter(|omission| {
                    matches!(
                        omission.provenance,
                        Some(fm_semantic_conversion::VisualProvenance::PdfPage { .. })
                    )
                })
                .count();
            let omitted_images = converted.visual_omissions().len() - omitted_pages;
            let examples = converted
                .visual_omissions()
                .iter()
                .take(3)
                .map(|omission| omission.detail.as_str())
                .collect::<Vec<_>>()
                .join("; ");
            coverage_details.push(format!(
                "{} PDF image/page omissions ({omitted_pages} {} with missing visual evidence, {omitted_images} image/XObject {}): {examples}",
                converted.visual_omissions().len(),
                if omitted_pages == 1 { "page" } else { "pages" },
                if omitted_images == 1 { "omission" } else { "omissions" },
            ));
        }
        if let Some(page_budget) = pdf_image_page_budget
            && !image_pages_skipped.is_empty()
        {
            coverage_details.push(format!(
                "PDF images partially indexed (slow device): images on {} page(s) after the first {page_budget} were skipped; PDF text remains indexed.",
                image_pages_skipped.len(),
            ));
        }
        if document.media_type == "application/x-ndjson" {
            let window_line = document
                .jsonl_window
                .as_ref()
                .map_or(1, |window| window.line);
            coverage_details.extend(jsonl_coverage_notes(
                &converted,
                window_line,
                empty_jsonl_window,
            ));
            facet_details.extend(jsonl_facet_coverage_notes(&converted));
            invalid_facet_counts.extend(jsonl_invalid_facet_counts(&converted));
        }
        let omission_detail = (!coverage_details.is_empty()).then(|| coverage_details.join("; "));
        let facet_detail = (!facet_details.is_empty()).then(|| facet_details.join("; "));
        let job_detail = match (&omission_detail, &facet_detail) {
            (Some(existing), Some(facets)) => Some(format!("{existing}; {facets}")),
            (Some(existing), None) => Some(existing.clone()),
            (None, Some(facets)) => Some(facets.clone()),
            (None, None) => None,
        };

        self.transition(
            document,
            IngestionStage::Staging,
            attempts,
            None,
            0,
            derived_records.len() as u64,
        )?;
        let source_complete = !converted.is_partial()
            && excluded_chunks == 0
            && converted.visual_omissions().is_empty();
        self.catalog.stage_generation(&StagedGeneration {
            tenant_id: document.tenant_id.clone(),
            library_id: document.library_id.clone(),
            document_id: document.document_id.clone(),
            content_hash,
            source_complete,
            pdf_image_skipped_pages: Some(
                u32::try_from(image_pages_skipped.len())
                    .map_err(|_| IngestionError::InvalidImageCoverage)?,
            ),
            generation,
            occurrences: vec![occurrence],
            records: staged_records,
        })?;

        self.transition(
            document,
            IngestionStage::Publishing,
            attempts,
            None,
            0,
            derived_records.len() as u64,
        )?;
        self.index
            .upsert(&derived_records)
            .map_err(|error| self.fail(document, attempts, error))?;
        self.catalog.publish_generation(
            &document.tenant_id,
            &document.library_id,
            &document.document_id,
            generation,
        )?;
        self.catalog
            .replace_job_facet_errors(&document.job_id, &invalid_facet_counts)?;
        self.catalog.replace_generation_facet_errors(
            &document.tenant_id,
            &document.library_id,
            &document.document_id,
            generation,
            &signature,
            &invalid_facet_counts,
        )?;
        // Only a document that kept all its source text is recognised as unchanged later;
        // the others (partial, with omissions) are ingested again each time, as before.
        if source_complete && omission_detail.is_none() {
            self.catalog.record_ingest_signature(
                &document.tenant_id,
                &document.library_id,
                &document.document_id,
                generation,
                &signature,
            )?;
            if let Some(stat) = self.stat_signature(document) {
                self.catalog.record_stat_signature(
                    &document.tenant_id,
                    &document.library_id,
                    &document.document_id,
                    generation,
                    &stat,
                )?;
            }
        }
        if let Some(window) = &document.jsonl_window {
            self.prune_stale_jsonl_windows(window)?;
        }
        match self.catalog.reclaim_superseded() {
            Ok(reclaimed) => {
                self.index
                    .delete(&reclaimed.record_ids)
                    .map_err(IngestionError::DerivedCleanup)?;
            }
            Err(StorageError::ReadersActive) => {}
            Err(error) => return Err(error.into()),
        }
        self.transition(
            document,
            IngestionStage::Complete,
            attempts,
            job_detail.as_deref(),
            derived_records.len() as u64,
            derived_records.len() as u64,
        )?;
        Ok(IngestionReceipt {
            generation,
            chunks: derived_records.len(),
            embedded: embedded_count + image_embedded,
            reused: derived_records
                .len()
                .saturating_sub(embedded_count + image_embedded),
        })
    }

    /// The signature of a document by the host's size-and-time stamp instead of its bytes.
    pub(crate) fn stat_signature(&self, document: &IngestionDocument) -> Option<String> {
        document
            .stat_stamp
            .as_ref()
            .map(|stamp| self.ingest_signature(document, &format!("stat:{stamp}")))
    }

    /// Whether the host may skip reading this document: a complete generation was published
    /// from a file with the same stamp, identity and pipeline.
    ///
    /// # Errors
    ///
    /// Returns a typed catalog failure.
    pub fn unchanged_by_stat(&self, document: &IngestionDocument) -> Result<bool, IngestionError> {
        document.validate_jsonl_mapping().map_err(|detail| {
            IngestionError::PipelineFailed(format!("invalid JSON Lines mapping: {detail}"))
        })?;
        let Some(signature) = self.stat_signature(document) else {
            return Ok(false);
        };
        Ok(self
            .catalog
            .generation_with_stat_signature(
                &document.tenant_id,
                &document.library_id,
                &document.document_id,
                &document.occurrence_id,
                &signature,
            )?
            .is_some())
    }

    /// Digest of everything that shapes a document's published records: the source bytes, who
    /// and where it is, how it is read, and the pipeline and model that process it.
    pub(crate) fn ingest_signature(
        &self,
        document: &IngestionDocument,
        content_hash: &str,
    ) -> String {
        let mapping = document.effective_jsonl_mapping();
        let mapping_json = serde_json::to_string(&mapping).unwrap_or_default();
        let window = document.jsonl_window.as_ref().map(|window| {
            format!(
                "{}/{}/{}/{}/{}/{}/layout{}/facets{}",
                window.set_id,
                window.index,
                window.count,
                window.line,
                window.byte_offset,
                mapping_json,
                fm_semantic_conversion::JSONL_EMBEDDING_LAYOUT_VERSION,
                fm_semantic_conversion::JSONL_FACET_LAYOUT_VERSION
            )
        });
        let identity = self.embedder.identity();
        // Part of the signature of the whole file as well as of its windows: the host asks
        // "unchanged?" about the file (no window) before it feeds any window. Include the
        // mapping here too, so direct whole-file ingestion cannot reuse a different facet plan.
        let jsonl_layout = if document.media_type == "application/x-ndjson" {
            format!(
                "layout{}/facets{}/mapping{}",
                fm_semantic_conversion::JSONL_EMBEDDING_LAYOUT_VERSION,
                fm_semantic_conversion::JSONL_FACET_LAYOUT_VERSION,
                mapping_json
            )
        } else {
            String::new()
        };
        let parts = [
            content_hash.to_owned(),
            jsonl_layout,
            document.media_type.clone(),
            document.title.clone().unwrap_or_default(),
            document.source_id.clone(),
            document.root_id.clone(),
            document.workspace_id.clone().unwrap_or_default(),
            document.modified_at_ms.to_string(),
            document.pdf_images_consented.to_string(),
            format!("{:?}", document.pdf_image_page_budget),
            window.unwrap_or_default(),
            format!("{:?}", self.converter.version()),
            fm_semantic_conversion::STRUCTURAL_CHUNKER_VERSION.to_string(),
            identity.model_id.clone(),
            identity.model_revision.clone(),
            self.embedder.preprocessing_version().to_owned(),
        ];
        sha256_hex(parts.join("\u{0}").as_bytes())
    }

    /// Removes windows of a JSON Lines file that a shorter current version no
    /// longer has, so their records stop being evidence immediately.
    pub(crate) fn prune_stale_jsonl_windows(
        &self,
        window: &JsonlWindowSet,
    ) -> Result<(), IngestionError> {
        let prefix = format!("{}{WINDOW_OCCURRENCE_SEPARATOR}", window.set_id);
        for occurrence_id in self.catalog.occurrence_ids_with_prefix(&prefix)? {
            let stale = occurrence_id[prefix.len()..]
                .parse::<u32>()
                .is_ok_and(|index| index >= window.count);
            if stale {
                let deleted = self.catalog.delete_occurrence(&occurrence_id)?;
                self.index
                    .delete(&deleted.record_ids)
                    .map_err(IngestionError::DerivedCleanup)?;
            }
        }
        Ok(())
    }

    pub(crate) fn ingest_media(
        &self,
        document: &IngestionDocument,
        attempts: u32,
        content_hash: String,
        signature: &str,
        cancellation: &CancellationToken,
    ) -> Result<IngestionReceipt, IngestionError> {
        self.transition(document, IngestionStage::Embedding, attempts, None, 0, 1)?;
        let identity = self.embedder.identity();
        let cache_key = EmbeddingCacheKey::calculate(
            &format!("{}:{content_hash}", document.media_type),
            identity,
            self.embedder.preprocessing_version(),
            "original-media/1",
        );
        let cached = self.catalog.cached_vector(cache_key)?;
        let (embedding, embedded) = if let Some(vector) = cached {
            let sampled_timestamps_ms = self
                .embedder
                .media_coverage(&document.media_type, &document.bytes, cancellation)
                .map_err(|error| self.embedding_error(document, attempts, error))?;
            (
                MediaEmbedding {
                    vector,
                    sampled_timestamps_ms,
                },
                0,
            )
        } else {
            let media = self
                .embedder
                .embed_media(&document.media_type, &document.bytes, cancellation)
                .map_err(|error| self.embedding_error(document, attempts, error))?;
            self.catalog
                .cache_vectors(&[(cache_key, media.vector.clone())], identity.dimensions)?;
            (media, 1)
        };
        self.check_cancelled(document, attempts, cancellation)?;
        let generation = self.catalog.resume_or_next_generation(
            &document.tenant_id,
            &document.library_id,
            &document.document_id,
        )?;
        let kind = document.media_type.split('/').next().unwrap_or("media");
        let title = document
            .title
            .as_deref()
            .unwrap_or(kind)
            .chars()
            .take(256)
            .collect::<String>();
        let excerpt = if embedding.sampled_timestamps_ms.is_empty() {
            format!("{kind}: {title} (file-level evidence)")
        } else {
            format!(
                "{kind}: {title} ({} sampled frames; partial temporal coverage)",
                embedding.sampled_timestamps_ms.len()
            )
        };
        let provenance = serde_json::to_string(&fm_semantic_conversion::ChunkProvenance::Exact(
            fm_semantic_conversion::Provenance::Media {
                sampled_timestamps_ms: embedding.sampled_timestamps_ms,
            },
        ))
        .map_err(|error| self.fail(document, attempts, error.to_string()))?;
        let record_id = record_id(document, generation, 0);
        let occurrence = Occurrence {
            occurrence_id: document.occurrence_id.clone(),
            source_id: document.source_id.clone(),
            root_id: document.root_id.clone(),
            workspace_id: document.workspace_id.clone(),
            media_type: document.media_type.clone(),
            modified_at_ms: document.modified_at_ms,
            available: true,
            provenance: "worker-media".into(),
        };
        self.transition(document, IngestionStage::Staging, attempts, None, 0, 1)?;
        self.catalog.stage_generation(&StagedGeneration {
            tenant_id: document.tenant_id.clone(),
            library_id: document.library_id.clone(),
            document_id: document.document_id.clone(),
            content_hash,
            source_complete: false,
            pdf_image_skipped_pages: None,
            generation,
            occurrences: vec![occurrence],
            records: vec![StagedRecord {
                record_id: record_id.clone(),
                occurrence_id: document.occurrence_id.clone(),
                cache_key,
                vector: embedding.vector.clone(),
                record_kind: kind.into(),
                excerpt: excerpt.clone(),
                content: title.clone(),
                token_count: 0,
                section_path: vec![],
                structural_role: "media".into(),
                record_line: None,
                facets: Vec::new(),
                provenance,
                source_position: 0,
                generated: false,
                concept_id: None,
            }],
        })?;
        self.transition(document, IngestionStage::Publishing, attempts, None, 0, 1)?;
        self.index
            .upsert(&[DerivedRecord {
                record_id,
                tenant_id: document.tenant_id.clone(),
                library_id: document.library_id.clone(),
                root_id: document.root_id.clone(),
                workspace_id: document.workspace_id.clone(),
                media_type: document.media_type.clone(),
                modified_at_ms: document.modified_at_ms,
                generation,
                embedding: embedding.vector,
                content: title,
                excerpt,
            }])
            .map_err(|error| self.fail(document, attempts, error))?;
        self.catalog.publish_generation(
            &document.tenant_id,
            &document.library_id,
            &document.document_id,
            generation,
        )?;
        self.catalog.record_ingest_signature(
            &document.tenant_id,
            &document.library_id,
            &document.document_id,
            generation,
            signature,
        )?;
        if let Some(stat) = self.stat_signature(document) {
            self.catalog.record_stat_signature(
                &document.tenant_id,
                &document.library_id,
                &document.document_id,
                generation,
                &stat,
            )?;
        }
        match self.catalog.reclaim_superseded() {
            Ok(reclaimed) => self
                .index
                .delete(&reclaimed.record_ids)
                .map_err(IngestionError::DerivedCleanup)?,
            Err(StorageError::ReadersActive) => {}
            Err(error) => return Err(error.into()),
        }
        self.transition(document, IngestionStage::Complete, attempts, None, 1, 1)?;
        Ok(IngestionReceipt {
            generation,
            chunks: 1,
            embedded,
            reused: 1 - embedded,
        })
    }

    pub(crate) fn check_preconditions(
        &self,
        document: &IngestionDocument,
        attempts: u32,
        cancellation: &CancellationToken,
    ) -> Result<(), IngestionError> {
        self.check_cancelled(document, attempts, cancellation)?;
        let reason = if self.paused.load(Ordering::Acquire) {
            Some("paused by user")
        } else if self.priority.query_active() {
            Some("interactive query has priority")
        } else {
            let resources = self.resources.state();
            if resources.available_disk_bytes < self.minimum_free_bytes {
                Some("insufficient free disk space")
            } else if resources.thermal_pressure {
                Some("thermal pressure")
            } else if resources.on_battery
                && resources
                    .battery_percent
                    .is_some_and(|percent| percent < 15)
            {
                Some("low battery")
            } else {
                None
            }
        };
        if let Some(reason) = reason {
            self.transition(
                document,
                IngestionStage::Paused,
                attempts,
                Some(reason),
                0,
                1,
            )?;
            return Err(IngestionError::Paused(reason.to_owned()));
        }
        Ok(())
    }

    pub(crate) fn check_cancelled(
        &self,
        document: &IngestionDocument,
        attempts: u32,
        cancellation: &CancellationToken,
    ) -> Result<(), IngestionError> {
        if cancellation.is_cancelled() {
            self.transition(
                document,
                IngestionStage::Cancelled,
                attempts,
                Some("cancelled"),
                0,
                1,
            )?;
            return Err(IngestionError::Cancelled);
        }
        Ok(())
    }

    pub(crate) fn embedding_error(
        &self,
        document: &IngestionDocument,
        attempts: u32,
        error: EmbeddingError,
    ) -> IngestionError {
        if matches!(error, EmbeddingError::Cancelled) {
            match self.transition(
                document,
                IngestionStage::Cancelled,
                attempts,
                Some("cancelled"),
                0,
                1,
            ) {
                Ok(()) => IngestionError::Cancelled,
                Err(storage) => storage,
            }
        } else {
            self.fail(document, attempts, error.to_string())
        }
    }

    pub(crate) fn fail(
        &self,
        document: &IngestionDocument,
        attempts: u32,
        detail: String,
    ) -> IngestionError {
        let sanitized = if detail.chars().count() > 256 {
            format!("{}...", detail.chars().take(253).collect::<String>())
        } else {
            detail
        };
        match self.transition(
            document,
            IngestionStage::Failed,
            attempts,
            Some(&sanitized),
            0,
            1,
        ) {
            Ok(()) => IngestionError::PipelineFailed(sanitized),
            Err(error) => error,
        }
    }

    pub(crate) fn transition(
        &self,
        document: &IngestionDocument,
        stage: IngestionStage,
        attempts: u32,
        detail: Option<&str>,
        completed: u64,
        total: u64,
    ) -> Result<(), IngestionError> {
        let (completed, total) =
            if matches!(stage, IngestionStage::Paused | IngestionStage::Cancelled)
                && completed == 0
                && total == 1
            {
                match self.catalog.job(&document.job_id)? {
                    Some(job)
                        if job.stage == IngestionStage::Embedding.as_str() && job.total == 0 =>
                    {
                        (job.completed, job.total)
                    }
                    _ => (completed, total),
                }
            } else {
                (completed, total)
            };
        self.catalog.upsert_job_progress(
            &document.job_id,
            stage.as_str(),
            if matches!(stage, IngestionStage::Paused | IngestionStage::Cancelled) {
                attempts.saturating_sub(1)
            } else {
                attempts
            },
            detail,
            completed,
            total,
        )?;
        self.events.publish(IngestionProgress {
            job_id: document.job_id.clone(),
            stage,
            completed,
            total,
            errors: u64::from(stage == IngestionStage::Failed),
        });
        Ok(())
    }
}
