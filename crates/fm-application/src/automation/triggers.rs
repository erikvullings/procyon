//! When a rule fires: files that have settled, schedule times, and loop protection. Pure; the
//! engine feeds in the clock.

use std::collections::{HashMap, VecDeque};

use chrono::{DateTime, Datelike as _, Duration, NaiveTime, TimeZone, Utc};
use fm_domain::Location;
use fm_transport_dto::RuleScheduleDto;

/// How long size and date must stay the same before a file counts as written.
pub(crate) fn settle_time() -> Duration {
    Duration::seconds(2)
}
/// Events for a file a rule wrote itself are ignored this long. Longer than the engine's rescan
/// interval, because a file no watcher reported is only seen at the next rescan.
fn own_output_window() -> Duration {
    Duration::seconds(75)
}
const MAX_FIRES_PER_MINUTE: usize = 30;

/// What says a file changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Version {
    pub(crate) size: Option<u64>,
    pub(crate) modified: Option<DateTime<Utc>>,
}

#[derive(Debug)]
enum Seen {
    Growing {
        version: Version,
        since: DateTime<Utc>,
    },
    Handled(Version),
}

/// Follows a folder's files until each new or changed one stops growing.
#[derive(Debug, Default)]
pub(crate) struct Settler {
    seen: Option<HashMap<Location, Seen>>,
}

impl Settler {
    /// Takes the folder's current files and returns those that have just settled. What is already
    /// there on the first call is taken as known.
    pub(crate) fn observe(
        &mut self,
        files: &[(Location, Version)],
        now: DateTime<Utc>,
    ) -> Vec<Location> {
        let Some(seen) = &mut self.seen else {
            self.seen = Some(
                files
                    .iter()
                    .map(|(location, version)| (location.clone(), Seen::Handled(*version)))
                    .collect(),
            );
            return Vec::new();
        };
        let mut next = HashMap::with_capacity(files.len());
        let mut settled = Vec::new();
        for (location, version) in files {
            let state = match seen.remove(location) {
                Some(Seen::Handled(known)) if known == *version => Seen::Handled(known),
                Some(Seen::Growing {
                    version: before,
                    since,
                }) if before == *version => {
                    if now - since >= settle_time() {
                        settled.push(location.clone());
                        Seen::Handled(before)
                    } else {
                        Seen::Growing {
                            version: before,
                            since,
                        }
                    }
                }
                _ => Seen::Growing {
                    version: *version,
                    since: now,
                },
            };
            next.insert(location.clone(), state);
        }
        *seen = next;
        settled
    }

    pub(crate) fn pending(&self) -> bool {
        self.seen.as_ref().is_some_and(|seen| {
            seen.values()
                .any(|state| matches!(state, Seen::Growing { .. }))
        })
    }
}

/// Keeps a rule from feeding on its own results.
#[derive(Debug, Default)]
pub(crate) struct LoopGuard {
    written: HashMap<Location, DateTime<Utc>>,
    fired: VecDeque<DateTime<Utc>>,
}

impl LoopGuard {
    pub(crate) fn wrote(&mut self, location: Location, now: DateTime<Utc>) {
        self.written.insert(location, now + own_output_window());
    }

    pub(crate) fn is_own(&mut self, location: &Location, now: DateTime<Utc>) -> bool {
        self.written.retain(|_, until| *until > now);
        self.written.contains_key(location)
    }

    /// Counts a firing; false once the rule has fired too often within a minute.
    pub(crate) fn fire(&mut self, now: DateTime<Utc>) -> bool {
        while self
            .fired
            .front()
            .is_some_and(|at| now - *at >= Duration::minutes(1))
        {
            self.fired.pop_front();
        }
        self.fired.push_back(now);
        self.fired.len() <= MAX_FIRES_PER_MINUTE
    }
}

pub(crate) fn parse_time(time: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(time, "%H:%M").ok()
}

/// The first firing after `after`, in `after`'s time zone.
pub(crate) fn next_fire<Zone: TimeZone>(
    schedule: &RuleScheduleDto,
    after: &DateTime<Zone>,
) -> Option<DateTime<Zone>> {
    let (time, weekday) = match schedule {
        RuleScheduleDto::EveryHours { hours } => {
            return after
                .clone()
                .checked_add_signed(Duration::hours(i64::from((*hours).max(1))));
        }
        RuleScheduleDto::Daily { time } => (parse_time(time)?, None),
        RuleScheduleDto::Weekly { weekday, time } => (parse_time(time)?, Some(*weekday)),
    };
    // Eight days always reach the next weekly time; a time skipped by a clock change is passed by.
    (0..9).find_map(|ahead| {
        let date = after
            .date_naive()
            .checked_add_days(chrono::Days::new(ahead))?;
        if weekday.is_some_and(|day| date.weekday().num_days_from_monday() != u32::from(day)) {
            return None;
        }
        after
            .timezone()
            .from_local_datetime(&date.and_time(time))
            .earliest()
            .filter(|candidate| candidate > after)
    })
}

#[cfg(test)]
mod tests {
    use fm_transport_dto::LocationDto;

    use super::*;

    fn at(day: u32, hour: u32, minute: u32, second: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, day, hour, minute, second)
            .single()
            .expect("date")
    }

    fn file(name: &str, size: u64) -> (Location, Version) {
        (
            Location::from(LocationDto {
                provider_id: "local".into(),
                uri: format!("mem:///{name}"),
            }),
            Version {
                size: Some(size),
                modified: None,
            },
        )
    }

    #[test]
    fn a_new_file_fires_once_after_it_stops_growing() {
        let mut settler = Settler::default();
        let old = file("old", 1);
        assert!(
            settler
                .observe(std::slice::from_ref(&old), at(1, 0, 0, 0))
                .is_empty()
        );

        let step = |settler: &mut Settler, size, second| {
            settler.observe(&[old.clone(), file("new", size)], at(1, 0, 0, second))
        };
        assert!(step(&mut settler, 1, 1).is_empty());
        assert!(step(&mut settler, 2, 2).is_empty(), "still growing");
        assert!(step(&mut settler, 2, 3).is_empty());
        assert_eq!(step(&mut settler, 2, 4), vec![file("new", 2).0]);
        assert!(step(&mut settler, 2, 9).is_empty(), "only once");
        assert!(!settler.pending());
    }

    #[test]
    fn own_results_are_ignored_and_a_runaway_rule_is_stopped() {
        let mut guard = LoopGuard::default();
        let (location, _) = file("out", 1);
        guard.wrote(location.clone(), at(1, 0, 0, 0));
        assert!(guard.is_own(&location, at(1, 0, 0, 9)));
        assert!(!guard.is_own(&location, at(1, 0, 1, 16)));

        let allowed = (0..31).filter(|_| guard.fire(at(1, 0, 1, 0))).count();
        assert_eq!(allowed, 30);
        assert!(guard.fire(at(1, 0, 2, 1)));
    }

    #[test]
    fn schedules_give_the_next_time() {
        let next = |schedule, after| next_fire(&schedule, &after);
        let daily = RuleScheduleDto::Daily {
            time: "09:30".into(),
        };
        assert_eq!(next(daily.clone(), at(28, 8, 0, 0)), Some(at(28, 9, 30, 0)));
        assert_eq!(next(daily, at(28, 9, 30, 0)), Some(at(29, 9, 30, 0)));
        // 28 December 2026 is a Monday.
        let weekly = RuleScheduleDto::Weekly {
            weekday: 0,
            time: "07:00".into(),
        };
        assert_eq!(
            next(weekly, at(28, 8, 0, 0)),
            Utc.with_ymd_and_hms(2027, 1, 4, 7, 0, 0).single()
        );
        let hours = RuleScheduleDto::EveryHours { hours: 3 };
        assert_eq!(next(hours, at(28, 8, 0, 0)), Some(at(28, 11, 0, 0)));
    }
}
