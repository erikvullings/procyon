use super::*;

impl PipelineIngestionBackend {
    /// Creates an IPC-facing queue around one configured pipeline.
    #[must_use]
    pub const fn new(coordinator: Arc<IngestionCoordinator>) -> Self {
        Self {
            coordinator,
            library_manifest: None,
        }
    }

    /// Creates a pipeline that registers each host-approved library against
    /// one immutable manifest before accepting its first document.
    #[must_use]
    pub const fn with_library_manifest(
        coordinator: Arc<IngestionCoordinator>,
        library_manifest: LibraryIndexManifest,
    ) -> Self {
        Self {
            coordinator,
            library_manifest: Some(library_manifest),
        }
    }
}

/// Reads and validates an optional JSON Lines mapping, including for a
/// whole-file document that has no window metadata.
pub(crate) fn parse_jsonl_mapping(
    metadata: &std::collections::BTreeMap<String, String>,
) -> Result<Option<fm_semantic_conversion::JsonlFieldMapping>, String> {
    match metadata.get("jsonl_mapping") {
        None => Ok(None),
        Some(raw) => {
            let mapping = serde_json::from_str::<fm_semantic_conversion::JsonlFieldMapping>(raw)
                .map_err(|_| "ingestion metadata `jsonl_mapping` is not a valid mapping")?;
            mapping.validate().map_err(|detail| {
                format!("ingestion metadata `jsonl_mapping` is invalid: {detail}")
            })?;
            Ok(Some(mapping))
        }
    }
}

/// Reads the optional JSON Lines window metadata. Either every key is present
/// and consistent, or none is.
pub(crate) fn parse_jsonl_window(
    metadata: &std::collections::BTreeMap<String, String>,
    media_type: &str,
    occurrence_id: &str,
) -> Result<Option<JsonlWindowSet>, String> {
    let Some(set_id) = metadata.get("jsonl_set") else {
        return Ok(None);
    };
    let number = |key: &str| -> Result<u64, String> {
        metadata
            .get(key)
            .and_then(|value| value.parse::<u64>().ok())
            .ok_or_else(|| format!("ingestion metadata `{key}` is required and numeric"))
    };
    let index = u32::try_from(number("jsonl_window")?)
        .map_err(|_| "ingestion metadata `jsonl_window` is out of range".to_owned())?;
    let count = u32::try_from(number("jsonl_windows")?)
        .map_err(|_| "ingestion metadata `jsonl_windows` is out of range".to_owned())?;
    let line = number("jsonl_line")?;
    let byte_offset = number("jsonl_byte_offset")?;
    if media_type != "application/x-ndjson"
        || set_id.is_empty()
        || count == 0
        || index >= count
        || line == 0
        || occurrence_id != JsonlWindowSet::occurrence_id(set_id, index)
    {
        return Err("ingestion metadata describes an inconsistent JSON Lines window".into());
    }
    let mapping = parse_jsonl_mapping(metadata)?;
    Ok(Some(JsonlWindowSet {
        set_id: set_id.clone(),
        index,
        count,
        line,
        byte_offset,
        mapping,
    }))
}

impl WorkerIngestionBackend for PipelineIngestionBackend {
    fn enqueue(
        &self,
        input: WorkerIngestionInput,
        cancellation: CancellationToken,
    ) -> Result<String, String> {
        fn required(
            metadata: &std::collections::BTreeMap<String, String>,
            key: &'static str,
        ) -> Result<String, String> {
            metadata
                .get(key)
                .filter(|value| !value.is_empty())
                .cloned()
                .ok_or_else(|| format!("ingestion metadata `{key}` is required"))
        }

        if let Some(manifest) = &self.library_manifest {
            self.coordinator
                .catalog
                .register_library(&input.tenant_id, &input.library_id, manifest)
                .map_err(|error| error.to_string())?;
        }
        let occurrence_id = required(&input.metadata, "occurrence_id")?;
        let source_id = required(&input.metadata, "source_id")?;
        let root_id = required(&input.metadata, "root_id")?;
        let modified_at_ms = input
            .metadata
            .get("modified_at_ms")
            .map_or(Ok(0), |value| {
                value
                    .parse::<i64>()
                    .map_err(|_| "ingestion metadata `modified_at_ms` is invalid".to_owned())
            })?;
        let requested_pdf_image_page_budget = input
            .metadata
            .get("pdf_image_page_budget")
            .map(|value| {
                value
                    .parse::<u32>()
                    .ok()
                    .filter(|budget| *budget > 0)
                    .ok_or_else(|| {
                        "ingestion metadata `pdf_image_page_budget` is invalid".to_owned()
                    })
            })
            .transpose()?;
        if requested_pdf_image_page_budget.is_some() && !input.pdf_images_consented {
            return Err("PDF image budget requires host-authorized image consent".into());
        }
        let jsonl_mapping = parse_jsonl_mapping(&input.metadata)?;
        if jsonl_mapping.is_some() && input.media_type != "application/x-ndjson" {
            return Err("ingestion metadata `jsonl_mapping` requires JSON Lines content".into());
        }
        let jsonl_window = parse_jsonl_window(&input.metadata, &input.media_type, &occurrence_id)?;
        let jsonl_mapping = jsonl_window
            .as_ref()
            .and_then(|window| window.mapping.clone())
            .or(jsonl_mapping);
        let document = IngestionDocument {
            job_id: input.job_id.clone(),
            tenant_id: input.tenant_id,
            library_id: input.library_id,
            document_id: input.document_id,
            occurrence_id,
            source_id,
            title: input
                .metadata
                .get("title")
                .filter(|value| !value.is_empty())
                .cloned(),
            root_id,
            workspace_id: input
                .metadata
                .get("workspace_id")
                .filter(|value| !value.is_empty())
                .cloned(),
            media_type: input.media_type,
            pdf_images_consented: input.pdf_images_consented,
            pdf_image_page_budget: requested_pdf_image_page_budget,
            modified_at_ms,
            bytes: input.content,
            jsonl_window,
            jsonl_mapping,
            stat_stamp: input
                .metadata
                .get(fm_semantic_protocol::STAT_STAMP_METADATA_KEY)
                .filter(|value| !value.is_empty())
                .cloned(),
            #[cfg(feature = "experimental-large-pdf")]
            pdf_text: input.pdf_text,
        };
        if let Some(job) = self
            .coordinator
            .catalog
            .job(&document.job_id)
            .map_err(|_| "semantic ingestion catalog unavailable".to_owned())?
        {
            if job.tenant_id.as_deref() != Some(document.tenant_id.as_str())
                || job.library_id.as_deref() != Some(document.library_id.as_str())
                || job.document_id.as_deref() != Some(document.document_id.as_str())
            {
                return Err("ingestion job identity belongs to a different scope".into());
            }
            if !matches!(job.stage.as_str(), "failed" | "paused" | "cancelled") {
                return Ok(document.job_id);
            }
        }
        self.coordinator
            .catalog
            .register_job(
                &document.job_id,
                &document.tenant_id,
                &document.library_id,
                &document.document_id,
            )
            .map_err(|_| "semantic ingestion catalog unavailable".to_owned())?;
        if input
            .metadata
            .get(fm_semantic_protocol::STAT_PROBE_METADATA_KEY)
            .is_some_and(|value| value == "1")
        {
            // A probe carries no content: it only asks whether the stamp is current. It never
            // converts or publishes anything.
            let unchanged = self
                .coordinator
                .unchanged_by_stat(&document)
                .map_err(|error| error.to_string())?;
            let (stage, detail) = if unchanged {
                (
                    IngestionStage::Complete,
                    fm_semantic_protocol::STAT_UNCHANGED_DETAIL,
                )
            } else {
                (
                    IngestionStage::Skipped,
                    fm_semantic_protocol::STAT_CHANGED_DETAIL,
                )
            };
            self.coordinator
                .transition(&document, stage, 1, Some(detail), 1, 1)
                .map_err(|error| error.to_string())?;
            return Ok(document.job_id);
        }
        let coordinator = Arc::clone(&self.coordinator);
        let job_id = document.job_id.clone();
        std::thread::spawn(move || {
            let _ = coordinator.ingest(&document, &cancellation);
        });
        Ok(job_id)
    }

    fn job(
        &self,
        tenant_id: &str,
        library_id: &str,
        job_id: &str,
    ) -> Result<Option<WorkerIngestionJob>, String> {
        let Some(job) = self
            .coordinator
            .catalog
            .job(job_id)
            .map_err(|_| "semantic ingestion catalog unavailable".to_owned())?
        else {
            return Ok(None);
        };
        if job.tenant_id.as_deref() != Some(tenant_id)
            || job.library_id.as_deref() != Some(library_id)
        {
            return Ok(None);
        }
        let state = match job.stage.as_str() {
            "discovered" | "paused" => IngestionState::Pending,
            "complete" => IngestionState::Completed,
            "failed" => IngestionState::Failed,
            "cancelled" => IngestionState::Cancelled,
            "skipped" => IngestionState::Skipped,
            _ => IngestionState::Running,
        };
        let error = (state == IngestionState::Failed || state == IngestionState::Skipped)
            .then(|| job.detail.clone())
            .flatten();
        let coverage_detail = (state == IngestionState::Completed)
            .then(|| job.detail.clone())
            .flatten();
        let invalid_facet_counts = self
            .coordinator
            .catalog
            .job_facet_errors(job_id)
            .map_err(|_| "semantic ingestion facet diagnostics unavailable".to_owned())?;
        Ok(Some(WorkerIngestionJob {
            document_id: job.document_id.unwrap_or_default(),
            state,
            phase: job.stage,
            completed: job.completed,
            total: job.total,
            error,
            coverage_detail,
            invalid_facet_counts,
        }))
    }
}
