//! Fragments of containers that index every sample (AVI, MP4).

use std::sync::Arc;

use super::{MAX_FRAGMENT_SAMPLES, RemuxError, Sample, TrackKind};

/// The samples of one track in decode order.
pub(super) struct TableTrack {
    pub(super) id: u32,
    pub(super) kind: TrackKind,
    pub(super) samples: Vec<Sample>,
}

pub(super) struct Index {
    pub(super) tracks: Vec<TableTrack>,
}

impl Index {
    /// Where each fragment starts: at keyframes of the first video track, or at any sample of
    /// the first other track when there are no pictures.
    pub(super) fn starts(&self) -> Vec<i64> {
        let lead = self
            .tracks
            .iter()
            .find(|track| track.kind == TrackKind::Video && !track.samples.is_empty())
            .or_else(|| {
                self.tracks
                    .iter()
                    .find(|track| track.kind == TrackKind::Audio)
            });
        let Some(lead) = lead else {
            return Vec::new();
        };
        let mut times: Vec<i64> = lead
            .samples
            .iter()
            .filter(|sample| sample.key)
            .map(|sample| sample.pts)
            .collect();
        times.sort_unstable();
        super::fragment_starts(times)
    }

    /// The samples from `start` up to `end` of each track in `ids`.
    pub(super) fn fragment(
        &self,
        number: usize,
        start: i64,
        end: Option<i64>,
        ids: &[u32],
    ) -> Result<Vec<Vec<Sample>>, RemuxError> {
        ids.iter()
            .map(|id| {
                let track = self
                    .tracks
                    .iter()
                    .find(|track| track.id == *id)
                    .ok_or(RemuxError::NotAvailable)?;
                // Pictures are cut at keyframes in decode order, everything else by time.
                let position = |time: i64| match track.kind {
                    TrackKind::Video => track
                        .samples
                        .iter()
                        .position(|sample| sample.key && sample.pts >= time)
                        .unwrap_or(track.samples.len()),
                    _ => track.samples.partition_point(|sample| sample.pts < time),
                };
                let from = if number == 0 { 0 } else { position(start) };
                let to = end.map_or(track.samples.len(), position).max(from);
                if to - from > MAX_FRAGMENT_SAMPLES {
                    return Err(RemuxError::TooLarge);
                }
                Ok(track.samples[from..to].to_vec())
            })
            .collect()
    }
}

/// The empty prefix shared by samples that have none.
pub(super) fn no_prefix() -> Arc<[u8]> {
    Arc::from(Vec::new())
}
