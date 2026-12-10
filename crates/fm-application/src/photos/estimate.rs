//! The estimate shown before a first full photo run (task 0425).
//!
//! A dry listing counts the photos of a folder and how many are already done (unchanged and
//! every needed stage finished). The time per photo comes from the stage timings of earlier
//! jobs; when a stage has none, up to a few pending photos are put through the stages for real
//! (outputs discarded, so nothing is stored) and timed. Nothing is written to the index and no
//! job starts; the person confirms before [`super::job::PhotoAnnotationService::start`].

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fm_domain::{EntryKind, Location};
use tokio_util::sync::CancellationToken;

use super::job::{JobContext, PhotoJobOptions, UnavailableStage, list_folder};
use super::scan::{ListedPhoto, match_photos};
use super::stage::{AnnotationStage, PhotoTarget, StageContext, StageError};
use super::store::StageHistory;

/// Most photos a dry listing counts before it stops and reports `truncated`.
pub const MAX_ESTIMATE_PHOTOS: u64 = 50_000;

/// Where the time per photo came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EstimateBasis {
    /// Stage timings of earlier jobs.
    PreviousRuns,
    /// A few photos were run through the stages and timed just now.
    Sample,
    /// Nothing to measure from (no earlier job, nothing pending, or no sample asked for).
    Unknown,
}

/// What a run over a folder would take.
#[derive(Debug, Clone, PartialEq)]
pub struct PhotoEstimate {
    /// Folders listed.
    pub folders: u64,
    /// Photos found.
    pub photos: u64,
    /// Photos with nothing left to do.
    pub already_done: u64,
    /// Photos a run would process.
    pub pending: u64,
    /// The listing stopped at [`MAX_ESTIMATE_PHOTOS`].
    pub truncated: bool,
    /// Expected speed, once there is a measurement.
    pub photos_per_hour: Option<f64>,
    /// Expected time for the pending photos.
    pub estimated: Option<Duration>,
    /// Where the speed came from.
    pub basis: EstimateBasis,
    /// Stages that cannot run (found while sampling).
    pub unavailable_stages: Vec<UnavailableStage>,
}

/// Seconds of wall time one photo takes: the stage means added up and spread over the
/// concurrency the job runs with.
fn seconds_per_photo(means: &[Duration], concurrency: usize) -> f64 {
    means.iter().map(Duration::as_secs_f64).sum::<f64>() / concurrency.max(1) as f64
}

pub(crate) async fn estimate(
    context: &Arc<JobContext>,
    root: &Location,
    sample: usize,
    options: PhotoJobOptions,
    cancellation: &CancellationToken,
) -> Result<PhotoEstimate, String> {
    let stages: Vec<Arc<dyn AnnotationStage>> = context
        .stages
        .iter()
        .filter(|stage| options.captions || !stage.deferred())
        .cloned()
        .collect();
    let mut result = PhotoEstimate {
        folders: 0,
        photos: 0,
        already_done: 0,
        pending: 0,
        truncated: false,
        photos_per_hour: None,
        estimated: None,
        basis: EstimateBasis::Unknown,
        unavailable_stages: Vec::new(),
    };
    let mut pending_photos: Vec<ListedPhoto> = Vec::new();
    let mut stack = vec![root.clone()];
    let mut visited: HashSet<String> = HashSet::new();
    while let Some(folder) = stack.pop() {
        if cancellation.is_cancelled() || result.truncated {
            break;
        }
        if !visited.insert(folder.uri.clone()) || !context.consent.allows(&folder) {
            continue;
        }
        let Some(listing) = list_folder(&context.providers, &folder, cancellation).await? else {
            break;
        };
        result.folders += 1;
        stack.extend(
            listing
                .entries
                .iter()
                .filter(|entry| entry.kind == EntryKind::Directory)
                .map(|entry| entry.location.clone()),
        );
        for photo in match_photos(&listing.entries, &listing.revisions) {
            if result.photos >= MAX_ESTIMATE_PHOTOS {
                result.truncated = true;
                break;
            }
            result.photos += 1;
            if is_done(context, &stages, &photo) {
                result.already_done += 1;
            } else {
                result.pending += 1;
                if pending_photos.len() < sample {
                    pending_photos.push(photo);
                }
            }
        }
    }
    if result.pending == 0 {
        return Ok(result);
    }

    let history = context.store.stage_history().map_err(|e| e.to_string())?;
    let mut means: Vec<(&'static str, Option<Duration>)> = stages
        .iter()
        .map(|stage| (stage.id(), mean_of(&history, stage.id())))
        .collect();
    let missing = means.iter().any(|(_, mean)| mean.is_none());
    if !missing {
        result.basis = EstimateBasis::PreviousRuns;
    } else if !pending_photos.is_empty() {
        let lacking: Vec<&str> = means
            .iter()
            .filter(|(_, mean)| mean.is_none())
            .map(|(stage, _)| *stage)
            .collect();
        let sampled =
            sample_stages(context, &stages, &pending_photos, &lacking, cancellation).await;
        for (stage, mean) in &mut means {
            if mean.is_none() {
                *mean = sampled
                    .means
                    .iter()
                    .find(|(id, _)| id == stage)
                    .map(|(_, m)| *m);
            }
        }
        result.unavailable_stages = sampled.unavailable;
        result.basis = EstimateBasis::Sample;
    }
    // Stages found unavailable do not run, so they cost nothing.
    let usable: Vec<Duration> = means
        .iter()
        .filter(|(stage, _)| {
            !result
                .unavailable_stages
                .iter()
                .any(|unavailable| unavailable.stage == *stage)
        })
        .filter_map(|(_, mean)| *mean)
        .collect();
    let measured = means
        .iter()
        .filter(|(stage, _)| {
            !result
                .unavailable_stages
                .iter()
                .any(|unavailable| unavailable.stage == *stage)
        })
        .all(|(_, mean)| mean.is_some());
    let per_photo = seconds_per_photo(&usable, context.config.concurrency);
    if measured && !usable.is_empty() && per_photo > 0.0 {
        result.photos_per_hour = Some(3600.0 / per_photo);
        result.estimated = Some(Duration::from_secs_f64(per_photo * result.pending as f64));
    } else {
        result.basis = EstimateBasis::Unknown;
    }
    Ok(result)
}

fn mean_of(history: &[StageHistory], stage: &str) -> Option<Duration> {
    history
        .iter()
        .find(|entry| entry.stage == stage && entry.runs > 0)
        .map(|entry| entry.total.div_f64(entry.runs as f64))
}

/// Whether a run would find nothing to do for `photo`: indexed with the same change key and
/// every stage that is still needed finished.
fn is_done(context: &JobContext, stages: &[Arc<dyn AnnotationStage>], photo: &ListedPhoto) -> bool {
    let Ok(Some(record)) = context.store.record(&photo.location) else {
        return false;
    };
    if record.change_key != photo.key {
        return false;
    }
    stages.iter().all(|stage| {
        context
            .store
            .is_stage_done(&photo.location, stage.id())
            .unwrap_or(false)
            || !stage.is_needed(&record)
    })
}

struct Sampled {
    means: Vec<(&'static str, Duration)>,
    unavailable: Vec<UnavailableStage>,
}

/// Runs every stage on the sample photos, discarding the outputs, and times each.
async fn sample_stages(
    context: &Arc<JobContext>,
    stages: &[Arc<dyn AnnotationStage>],
    photos: &[ListedPhoto],
    only: &[&str],
    cancellation: &CancellationToken,
) -> Sampled {
    let mut timings: Vec<(&'static str, Duration, u32)> = Vec::new();
    let mut unavailable: Vec<UnavailableStage> = Vec::new();
    let empty_record = |photo: &ListedPhoto| super::model::PhotoRecord {
        location: photo.location.clone(),
        change_key: photo.key.clone(),
        description: None,
        tags: Vec::new(),
        hierarchical_tags: Vec::new(),
        persons: Vec::new(),
        faces: Vec::new(),
        rating: None,
        tag_origins: Vec::new(),
        description_origin: None,
    };
    for photo in photos {
        let target = PhotoTarget {
            location: photo.location.clone(),
            sidecar: photo.sidecar.clone(),
            modified_at_ms: photo.modified_at_ms,
            size_bytes: photo.size_bytes,
        };
        let record = context
            .store
            .record(&photo.location)
            .ok()
            .flatten()
            .unwrap_or_else(|| empty_record(photo));
        for stage in stages {
            if cancellation.is_cancelled()
                || !only.contains(&stage.id())
                || unavailable.iter().any(|u| u.stage == stage.id())
                || !stage.is_needed(&record)
            {
                continue;
            }
            let started = Instant::now();
            let outcome = stage
                .run(&StageContext {
                    providers: &context.providers,
                    photo: &target,
                    record: &record,
                    temp_dir: &context.config.temp_dir,
                    cancellation,
                })
                .await;
            match outcome {
                Ok(_) => {
                    let elapsed = started.elapsed();
                    match timings.iter_mut().find(|(id, _, _)| *id == stage.id()) {
                        Some((_, total, runs)) => {
                            *total += elapsed;
                            *runs += 1;
                        }
                        None => timings.push((stage.id(), elapsed, 1)),
                    }
                }
                Err(StageError::Unavailable(reason)) => unavailable.push(UnavailableStage {
                    stage: stage.id().to_owned(),
                    reason,
                }),
                Err(StageError::Cancelled | StageError::Failed(_)) => {}
            }
        }
    }
    Sampled {
        means: timings
            .into_iter()
            .map(|(id, total, runs)| (id, total / runs.max(1)))
            .collect(),
        unavailable,
    }
}
