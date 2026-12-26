//! Where a turn's time and tokens went, for each who worked on it: waiting for room on a machine,
//! the model generating, and the rest, which is tools and the person's approvals.

use std::collections::BTreeMap;
use std::time::Duration;

/// What one who worked has spent in a turn.
#[derive(Debug, Clone, Default)]
pub struct Times {
    /// The model asked last.
    pub model: String,
    /// Model calls.
    pub calls: u64,
    /// Waiting for room on the machine.
    pub queued: Duration,
    /// Calls on their way, prompt reading included.
    pub generating: Duration,
    /// Of that, while the reply arrived.
    pub replying: Duration,
    /// A member's jobs from start to end; nothing for the lead.
    pub jobs: Duration,
    /// Prompt tokens.
    pub input: u64,
    /// Of those, the server had cached.
    pub cached: u64,
    /// Reply tokens.
    pub output: u64,
}

/// A turn's times: the lead (or single model) under `None`.
pub type Turn = BTreeMap<Option<String>, Times>;

/// `1h02m`, `3m05s` or `12s`.
pub fn span(time: Duration) -> String {
    match time.as_secs() {
        s @ 3600.. => format!("{}h{:02}m", s / 3600, s % 3600 / 60),
        s @ 60.. => format!("{}m{:02}s", s / 60, s % 60),
        s => format!("{s}s"),
    }
}

/// `950`, `12.3k` or `1.2M`.
fn count(tokens: u64) -> String {
    match tokens {
        n @ 1_000_000.. => format!("{}.{}M", n / 1_000_000, n % 1_000_000 / 100_000),
        n @ 1_000.. => format!("{}.{}k", n / 1_000, n % 1_000 / 100),
        n => n.to_string(),
    }
}

/// The lines that tell where a turn of `wall` went, `delegated` of it with members at work.
pub fn summary(turn: &Turn, wall: Duration, delegated: Duration) -> Vec<String> {
    let (mut input, mut cached, mut output) = (0, 0, 0);
    let mut most: Option<(Duration, String)> = None;
    let mut lines = Vec::new();
    for (who, times) in turn {
        input += times.input;
        cached += times.cached;
        output += times.output;
        let name = who.as_deref().unwrap_or("lead");
        let asked = times.queued + times.generating;
        let (total, tools) = if who.is_some() {
            (times.jobs.max(asked), times.jobs.saturating_sub(asked))
        } else {
            (wall, wall.saturating_sub(asked + delegated))
        };
        for (time, what) in [
            (times.queued, "waiting for a machine"),
            (times.generating, "in the model"),
            (tools, "on tools and approvals"),
        ] {
            if most.as_ref().is_none_or(|(longest, _)| time > *longest) {
                most = Some((time, format!("{name} {what}")));
            }
        }
        let members = match delegated.as_secs() {
            1.. if who.is_none() => format!(", members at work {}", span(delegated)),
            _ => String::new(),
        };
        let replying = if times.replying.is_zero() {
            times.generating
        } else {
            times.replying
        };
        let speed = match replying.as_millis() {
            ms @ 100.. if times.output > 0 => {
                format!(", {} tok/s", u128::from(times.output) * 1000 / ms)
            }
            _ => String::new(),
        };
        lines.push(format!(
            "  {name} ({}): {} = waiting {}, model {}, tools and approvals {}{members} · {} call{}, \
             {} in, {} out{speed}",
            times.model,
            span(total),
            span(times.queued),
            span(times.generating),
            span(tools),
            times.calls,
            if times.calls == 1 { "" } else { "s" },
            count(times.input),
            count(times.output),
        ));
    }
    let most = most.map_or_else(String::new, |(time, what)| {
        format!(" Most of it: {what} ({}).", span(time))
    });
    lines.insert(
        0,
        format!(
            "Turn took {}, {} tokens in ({} cached), {} out.{most}",
            span(wall),
            count(input),
            count(cached),
            count(output)
        ),
    );
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_names_where_most_time_went_and_adds_up_the_tokens() {
        let seconds = Duration::from_secs;
        let lead = Times {
            model: "muse".into(),
            calls: 3,
            generating: seconds(30),
            input: 12_000,
            cached: 8_000,
            output: 900,
            ..Times::default()
        };
        let executor = Times {
            model: "nano".into(),
            calls: 9,
            queued: seconds(5),
            generating: seconds(100),
            replying: seconds(50),
            jobs: seconds(600),
            input: 1_500_000,
            output: 2_000,
            ..Times::default()
        };
        let turn = Turn::from([(None, lead), (Some("executor".to_owned()), executor)]);
        let lines = summary(&turn, seconds(700), seconds(600));
        assert_eq!(
            lines[0],
            "Turn took 11m40s, 1.5M tokens in (8.0k cached), 2.9k out. Most of it: executor on \
             tools and approvals (8m15s)."
        );
        assert_eq!(
            lines[1],
            "  lead (muse): 11m40s = waiting 0s, model 30s, tools and approvals 1m10s, members at \
             work 10m00s · 3 calls, 12.0k in, 900 out, 30 tok/s"
        );
        assert_eq!(
            lines[2],
            "  executor (nano): 10m00s = waiting 5s, model 1m40s, tools and approvals 8m15s · 9 \
             calls, 1.5M in, 2.0k out, 40 tok/s"
        );
    }
}
