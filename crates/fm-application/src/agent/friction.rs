//! Where the agent's tool calls lose time (task 0408): the content-free [`TurnSignal`]s of every
//! turn, counted per tool and model profile in a small versioned JSON file under app data, over a
//! rolling window, and ranked into a report.
//!
//! The file holds names and counts only: the tool's name, the model profile's name, and stable
//! category codes. It is read, merged and written back (temporary file, then rename) for each
//! finished turn under an advisory file lock, so two processes on the same folder (the app and
//! `fm-cli`) take turns and neither loses a turn to the other. Editing a tool's description or schema from what the report shows stays a manual,
//! reviewed step.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use fm_transport_dto::{
    AgentFrictionCategoryDto, AgentFrictionProbeDto, AgentFrictionProbeKindDto,
    AgentFrictionProfileDto, AgentFrictionReportDto, AgentToolFrictionDto, AgentTurnEndCountDto,
};
use sendril_agent::{
    Repair, TurnSignal, WEIGHT_DENIAL, WEIGHT_FAILURE, WEIGHT_REPAIR, WEIGHT_REPEAT,
};
use serde::{Deserialize, Serialize};

/// The file's name inside the folder it is kept in.
pub(crate) const FILE_NAME: &str = "agent-friction.json";

/// The format of the file; a newer one is left alone.
const VERSION: u32 = 1;

/// How many days of counts are kept and reported.
pub(crate) const WINDOW_DAYS: u32 = 30;

/// Most model profiles counted per day; the rest are counted as [`OVERFLOW`].
const MAX_PROFILES: usize = 16;
/// Most tools counted per profile and day.
const MAX_TOOLS: usize = 256;
/// Most failure categories counted per tool, profile and day.
const MAX_CATEGORIES: usize = 32;
/// Longest name kept, in characters; a longer one is cut.
const MAX_NAME_CHARS: usize = 80;
/// What names past a cap are counted as.
const OVERFLOW: &str = "other";
/// The model profile of a host that does not know its model.
pub(crate) const UNKNOWN_PROFILE: &str = "unknown";
/// Most failure categories a report lists per tool.
const TOP_ERRORS: usize = 5;

/// Most made-up names and aliases counted per profile and day (task 0423).
const MAX_PROBES: usize = 64;
/// Most of them a report lists.
const TOP_PROBES: usize = 20;
/// How a probe's kind and name are one key in the file.
const UNKNOWN_KEY: &str = "tool ";
const ALIAS_KEY: &str = "argument ";

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct ToolCounts {
    ok: u32,
    repaired_alias: u32,
    repaired_json: u32,
    schema_rejected: u32,
    tool_errors: u32,
    policy_denied: u32,
    person_denied: u32,
    repeated: u32,
    errors: BTreeMap<String, u32>,
}

impl ToolCounts {
    fn calls(&self) -> u32 {
        self.ok + self.schema_rejected + self.tool_errors + self.policy_denied + self.person_denied
    }

    fn denied(&self) -> u32 {
        self.policy_denied + self.person_denied
    }

    fn weighted(&self) -> f64 {
        WEIGHT_FAILURE * f64::from(self.schema_rejected + self.tool_errors)
            + WEIGHT_REPEAT * f64::from(self.repeated)
            + WEIGHT_REPAIR * f64::from(self.repaired_alias + self.repaired_json)
            + WEIGHT_DENIAL * f64::from(self.denied())
    }

    fn score(&self) -> f64 {
        match self.calls() {
            0 => 0.0,
            calls => self.weighted() / f64::from(calls),
        }
    }

    fn add(&mut self, other: &Self) {
        self.ok += other.ok;
        self.repaired_alias += other.repaired_alias;
        self.repaired_json += other.repaired_json;
        self.schema_rejected += other.schema_rejected;
        self.tool_errors += other.tool_errors;
        self.policy_denied += other.policy_denied;
        self.person_denied += other.person_denied;
        self.repeated += other.repeated;
        for (category, count) in &other.errors {
            *self.errors.entry(category.clone()).or_default() += count;
        }
    }

    fn error(&mut self, category: &str) {
        let key = if self.errors.contains_key(category) || self.errors.len() < MAX_CATEGORIES {
            category
        } else {
            OVERFLOW
        };
        *self.errors.entry(key.to_owned()).or_default() += 1;
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct ProfileDay {
    tools: BTreeMap<String, ToolCounts>,
    turn_ends: BTreeMap<String, u32>,
    /// Names the model made up and argument aliases it used (task 0423).
    probes: BTreeMap<String, u32>,
}

impl ProfileDay {
    /// Counts a probe; past the cap, new names are dropped.
    fn probe(&mut self, key: String) {
        if self.probes.contains_key(&key) || self.probes.len() < MAX_PROBES {
            *self.probes.entry(key).or_default() += 1;
        }
    }
}

/// The file: counts per day (days since the Unix epoch, UTC), model profile and tool.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Store {
    version: u32,
    days: BTreeMap<u32, BTreeMap<String, ProfileDay>>,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            version: VERSION,
            days: BTreeMap::new(),
        }
    }
}

impl Store {
    /// Forgets the days outside the window that ends on `today`.
    fn prune(&mut self, today: u32) {
        let first = today.saturating_sub(WINDOW_DAYS - 1);
        self.days.retain(|day, _| (first..=today).contains(day));
    }

    fn record(&mut self, day: u32, profile: &str, signals: &[TurnSignal]) {
        let profiles = self.days.entry(day).or_default();
        let name = profile_name(profile);
        let profile = capped(
            name,
            profiles.contains_key(name),
            profiles.len(),
            MAX_PROFILES,
        );
        let counts = profiles.entry(profile).or_default();
        for signal in signals {
            match signal {
                TurnSignal::TurnEnd { kind } => {
                    *counts.turn_ends.entry((*kind).to_owned()).or_default() += 1;
                }
                // Counted with the turn ends, which the report lists by name (task 0471).
                TurnSignal::Nudged { kind } => {
                    *counts.turn_ends.entry(format!("nudge:{kind}")).or_default() += 1;
                }
                TurnSignal::NudgeFollowed { kind } => {
                    *counts
                        .turn_ends
                        .entry(format!("nudge_followed:{kind}"))
                        .or_default() += 1;
                }
                TurnSignal::UnknownName { name } => {
                    counts.probe(format!("{UNKNOWN_KEY}{name}"));
                }
                TurnSignal::ArgumentAlias { tool, written } => {
                    counts.probe(format!("{ALIAS_KEY}{}.{written}", tool_name(tool)));
                }
                other => {
                    let Some(tool) = other.tool() else { continue };
                    let name = tool_name(tool);
                    let name = capped(
                        &name,
                        counts.tools.contains_key(&name),
                        counts.tools.len(),
                        MAX_TOOLS,
                    );
                    count(counts.tools.entry(name).or_default(), other);
                }
            }
        }
    }
}

fn count(tool: &mut ToolCounts, signal: &TurnSignal) {
    match signal {
        TurnSignal::Ok { .. } => tool.ok += 1,
        TurnSignal::Repaired {
            kind: Repair::Alias,
            ..
        } => tool.repaired_alias += 1,
        TurnSignal::Repaired {
            kind: Repair::Json, ..
        } => tool.repaired_json += 1,
        TurnSignal::SchemaRejected { category, .. } => {
            tool.schema_rejected += 1;
            tool.error(category);
        }
        TurnSignal::ToolError { category, .. } => {
            tool.tool_errors += 1;
            tool.error(category);
        }
        TurnSignal::PolicyDenied { .. } => tool.policy_denied += 1,
        TurnSignal::PersonDenied { .. } => tool.person_denied += 1,
        TurnSignal::RepeatedCall { .. } => tool.repeated += 1,
        TurnSignal::Nudged { .. }
        | TurnSignal::NudgeFollowed { .. }
        | TurnSignal::TurnEnd { .. } => {}
        _ => {}
    }
}

fn profile_name(profile: &str) -> &str {
    if profile.trim().is_empty() {
        UNKNOWN_PROFILE
    } else {
        profile
    }
}

fn tool_name(tool: &str) -> String {
    tool.chars().take(MAX_NAME_CHARS).collect()
}

/// `name` (cut to the longest allowed), or [`OVERFLOW`] when it is new and `held` has no room.
fn capped(name: &str, known: bool, held: usize, most: usize) -> String {
    let name: String = name.chars().take(MAX_NAME_CHARS).collect();
    if known || held < most {
        name
    } else {
        OVERFLOW.to_owned()
    }
}

/// The day number (days since the Unix epoch, UTC) now.
fn today() -> u32 {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    u32::try_from(seconds / 86_400).unwrap_or(u32::MAX)
}

/// The friction counts of one app data folder.
pub(crate) struct FrictionStats {
    path: PathBuf,
    /// Serialises the read-merge-write of this process.
    write: Mutex<()>,
}

impl FrictionStats {
    /// The statistics kept in `directory`.
    pub(crate) fn in_directory(directory: impl Into<PathBuf>) -> Self {
        Self {
            path: directory.into().join(FILE_NAME),
            write: Mutex::new(()),
        }
    }

    /// Adds the signals of one finished turn made with the model profile `profile`.
    pub(crate) fn record_turn(&self, profile: &str, signals: &[TurnSignal]) {
        self.record_turn_on(today(), profile, signals);
    }

    fn record_turn_on(&self, day: u32, profile: &str, signals: &[TurnSignal]) {
        if signals.is_empty() {
            return;
        }
        let _write = self.write.lock().unwrap_or_else(PoisonError::into_inner);
        // Another process on the same folder (the app and `fm-cli`) takes turns with this one;
        // without the lock the later write would drop the earlier one's turn.
        let _locked = match self.lock() {
            Ok(locked) => locked,
            Err(error) => {
                tracing::warn!(%error, "the agent friction counts could not be locked");
                return;
            }
        };
        let mut store = match self.load() {
            Loaded::Store(store) => store,
            Loaded::Missing => Store::default(),
            Loaded::Newer => {
                tracing::warn!("the agent friction file is from a newer version; not updated");
                return;
            }
        };
        store.prune(day);
        store.record(day, profile, signals);
        if let Err(error) = self.save(&store) {
            tracing::warn!(%error, "the agent friction counts could not be saved");
        }
    }

    /// The ranked report over the window that ends today. `collecting` says whether new calls are
    /// being counted, for the reader.
    pub(crate) fn report(&self, collecting: bool) -> AgentFrictionReportDto {
        self.report_on(today(), collecting)
    }

    fn report_on(&self, day: u32, collecting: bool) -> AgentFrictionReportDto {
        let mut store = match self.load() {
            Loaded::Store(store) => store,
            Loaded::Missing | Loaded::Newer => Store::default(),
        };
        store.prune(day);
        build_report(&store, collecting)
    }

    fn load(&self) -> Loaded {
        let Ok(json) = std::fs::read_to_string(&self.path) else {
            return Loaded::Missing;
        };
        // A file that is not ours, or damaged, is replaced rather than kept forever.
        let Ok(store) = serde_json::from_str::<Store>(&json) else {
            return Loaded::Missing;
        };
        match store.version {
            VERSION => Loaded::Store(store),
            version if version > VERSION => Loaded::Newer,
            _ => Loaded::Missing,
        }
    }

    /// An advisory lock on a file beside the counts, held until the guard is dropped. The lock
    /// file is never replaced, unlike the counts, so every process locks the same file.
    fn lock(&self) -> std::io::Result<LockGuard> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.path.with_extension("lock"))?;
        fs2::FileExt::lock_exclusive(&file)?;
        Ok(LockGuard(file))
    }

    fn save(&self, store: &Store) -> std::io::Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let temporary = self.path.with_extension("json.tmp");
        std::fs::write(&temporary, serde_json::to_vec(store)?)?;
        std::fs::rename(&temporary, &self.path)
    }
}

/// Unlocks the friction file when the read-merge-write is over.
struct LockGuard(std::fs::File);

impl Drop for LockGuard {
    fn drop(&mut self) {
        // Closing the file releases the lock as well; an error here has nothing to act on.
        let _ = fs2::FileExt::unlock(&self.0);
    }
}

enum Loaded {
    Store(Store),
    Missing,
    Newer,
}

fn build_report(store: &Store, collecting: bool) -> AgentFrictionReportDto {
    let mut tools: BTreeMap<&str, (ToolCounts, BTreeMap<&str, ToolCounts>)> = BTreeMap::new();
    let mut turn_ends: BTreeMap<&str, u32> = BTreeMap::new();
    for profiles in store.days.values() {
        for (profile, day) in profiles {
            for (kind, count) in &day.turn_ends {
                *turn_ends.entry(kind).or_default() += count;
            }
            for (tool, counts) in &day.tools {
                let entry = tools.entry(tool).or_default();
                entry.0.add(counts);
                entry.1.entry(profile).or_default().add(counts);
            }
        }
    }
    let mut rows: Vec<AgentToolFrictionDto> = tools
        .into_iter()
        .filter(|(_, (total, _))| total.calls() > 0)
        .map(|(tool, (total, by_profile))| tool_row(tool, &total, &by_profile))
        .collect();
    rows.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then(b.calls.cmp(&a.calls))
            .then_with(|| a.tool.cmp(&b.tool))
    });
    let mut turn_ends: Vec<AgentTurnEndCountDto> = turn_ends
        .into_iter()
        .map(|(kind, count)| AgentTurnEndCountDto {
            kind: kind.to_owned(),
            count,
        })
        .collect();
    turn_ends.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.kind.cmp(&b.kind)));
    AgentFrictionReportDto {
        window_days: WINDOW_DAYS,
        collecting,
        total_calls: rows.iter().map(|row| row.calls).sum(),
        tools: rows,
        turn_ends,
        probes: probes(store),
    }
}

/// The names each model reached for that no tool has, most frequent first.
fn probes(store: &Store) -> Vec<AgentFrictionProbeDto> {
    let mut counted: BTreeMap<(&str, &str), u32> = BTreeMap::new();
    for profiles in store.days.values() {
        for (profile, day) in profiles {
            for (key, count) in &day.probes {
                *counted.entry((profile, key)).or_default() += count;
            }
        }
    }
    let mut probes: Vec<AgentFrictionProbeDto> = counted
        .into_iter()
        .filter_map(|((profile, key), count)| {
            let (kind, name) = key
                .strip_prefix(UNKNOWN_KEY)
                .map(|name| (AgentFrictionProbeKindDto::UnknownTool, name))
                .or_else(|| {
                    key.strip_prefix(ALIAS_KEY)
                        .map(|name| (AgentFrictionProbeKindDto::ArgumentAlias, name))
                })?;
            Some(AgentFrictionProbeDto {
                profile: profile.to_owned(),
                kind,
                name: name.to_owned(),
                count,
            })
        })
        .collect();
    probes.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    probes.truncate(TOP_PROBES);
    probes
}

fn tool_row(
    tool: &str,
    total: &ToolCounts,
    by_profile: &BTreeMap<&str, ToolCounts>,
) -> AgentToolFrictionDto {
    let calls = total.calls();
    let mut top_errors: Vec<AgentFrictionCategoryDto> = total
        .errors
        .iter()
        .map(|(category, count)| AgentFrictionCategoryDto {
            category: category.clone(),
            count: *count,
        })
        .collect();
    top_errors.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.category.cmp(&b.category))
    });
    top_errors.truncate(TOP_ERRORS);
    let mut profiles: Vec<AgentFrictionProfileDto> = by_profile
        .iter()
        .filter(|(_, counts)| counts.calls() > 0)
        .map(|(profile, counts)| AgentFrictionProfileDto {
            profile: (*profile).to_owned(),
            calls: counts.calls(),
            score: counts.score(),
        })
        .collect();
    profiles.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.profile.cmp(&b.profile))
    });
    AgentToolFrictionDto {
        tool: tool.to_owned(),
        calls,
        ok: total.ok,
        repaired_alias: total.repaired_alias,
        repaired_json: total.repaired_json,
        schema_rejected: total.schema_rejected,
        tool_errors: total.tool_errors,
        policy_denied: total.policy_denied,
        person_denied: total.person_denied,
        repeated: total.repeated,
        non_ok_share: if calls == 0 {
            0.0
        } else {
            f64::from(calls - total.ok) / f64::from(calls)
        },
        score: total.score(),
        top_errors,
        profiles,
    }
}

#[cfg(test)]
mod tests;
