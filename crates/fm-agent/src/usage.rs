//! Token accounting for agent turns (task 0398): what each model call used, as the provider
//! reported it or, failing that, estimated; the totals of a turn; and whether the conversation
//! has outgrown its context window.

use serde::{Deserialize, Serialize};

use crate::compact::COMPACT_AT_PERCENT;

/// Tokens one model call (or a sum of calls) used.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    /// Tokens sent to the model: the whole conversation, system prompt and tool list included.
    pub input: u64,
    /// Tokens the model wrote, reasoning included.
    pub output: u64,
    /// Of `input`, the tokens the provider served from its prompt cache (`0` when unreported).
    pub cached: u64,
}

impl TokenUsage {
    /// The sum of two usages.
    #[must_use]
    pub fn plus(self, other: Self) -> Self {
        Self {
            input: self.input.saturating_add(other.input),
            output: self.output.saturating_add(other.output),
            cached: self.cached.saturating_add(other.cached),
        }
    }

    /// Input plus output.
    #[must_use]
    pub fn total(self) -> u64 {
        self.input.saturating_add(self.output)
    }
}

/// A rough token count of `text`: one token per four bytes, rounded up. Good enough for a meter
/// when a provider reports nothing.
#[must_use]
pub fn estimate_tokens(text: &str) -> u64 {
    (text.len() as u64).div_ceil(4)
}

/// What a turn has used so far, reported after every model call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsageReport {
    /// The call that just finished.
    pub call: TokenUsage,
    /// All calls of this turn, this one included.
    pub turn: TokenUsage,
    /// `call` is the loop's own estimate of the output (the provider reported nothing), so
    /// `input` is `0` and unknown.
    pub estimated: bool,
}

/// What the model calls of one turn used, for the line shown with the answer: how many calls,
/// the tokens they used, and how full the context got at most.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UsageTally {
    /// Model calls so far.
    pub calls: u32,
    /// Their tokens, summed.
    pub total: TokenUsage,
    /// The largest conversation any call sent, as the provider counted it.
    pub peak_input: u64,
    /// Some call reported nothing, so `total` only estimates its output.
    pub estimated: bool,
}

impl UsageTally {
    /// Counts one more call.
    pub fn add(&mut self, report: &UsageReport) {
        self.calls += 1;
        self.total = report.turn;
        self.peak_input = self.peak_input.max(report.call.input);
        self.estimated |= report.estimated;
    }

    /// The summary line, or `None` when no call ran or the provider reported nothing. For example `Tokens: 12,340 in (9,000
    /// cached, cache hit 72 %), 410 out; 3 model calls, context up to 5,100`.
    #[must_use]
    pub fn line(&self) -> Option<String> {
        if self.calls == 0 {
            return None;
        }
        let calls = format!(
            "{} model call{}",
            self.calls,
            if self.calls == 1 { "" } else { "s" }
        );
        // Only the loop's own guess at the output: not worth a line.
        if self.total.input == 0 {
            return None;
        }
        let cached = if self.total.cached > 0 {
            format!(
                " ({} cached, cache hit {} %)",
                grouped(self.total.cached),
                self.total.cached.saturating_mul(100) / self.total.input
            )
        } else {
            String::new()
        };
        Some(format!(
            "Tokens: {} in{cached}, {} out; {calls}, context up to {}",
            grouped(self.total.input),
            grouped(self.total.output),
            grouped(self.peak_input)
        ))
    }
}

/// `12340` as `12,340`.
fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Whether a prompt of `prompt_tokens` takes more than [`COMPACT_AT_PERCENT`] of `window`
/// tokens: the same threshold as [`needs_compaction`](crate::compact::needs_compaction), on the
/// provider's own count.
#[must_use]
pub fn needs_compaction_by_tokens(prompt_tokens: u64, window: u64) -> bool {
    window > 0 && prompt_tokens > window / 100 * COMPACT_AT_PERCENT as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usages_add_and_estimates_round_up() {
        let a = TokenUsage {
            input: 10,
            output: 2,
            cached: 4,
        };
        assert_eq!(
            a.plus(a),
            TokenUsage {
                input: 20,
                output: 4,
                cached: 8
            }
        );
        assert_eq!(a.total(), 12);
        assert_eq!(estimate_tokens("abcde"), 2);
        assert_eq!(estimate_tokens(""), 0);
    }

    #[test]
    fn compaction_follows_the_providers_count_against_the_window() {
        assert!(!needs_compaction_by_tokens(7_999, 10_000));
        assert!(needs_compaction_by_tokens(8_001, 10_000));
        assert!(!needs_compaction_by_tokens(9_999, 0));
    }

    #[test]
    fn the_tally_reads_as_one_line() {
        let mut tally = UsageTally::default();
        assert_eq!(tally.line(), None);
        let first = TokenUsage {
            input: 5_100,
            output: 40,
            cached: 0,
        };
        let second = TokenUsage {
            input: 7_240,
            output: 370,
            cached: 5_000,
        };
        tally.add(&UsageReport {
            call: first,
            turn: first,
            estimated: false,
        });
        tally.add(&UsageReport {
            call: second,
            turn: first.plus(second),
            estimated: false,
        });
        assert_eq!(
            tally.line().unwrap(),
            "Tokens: 12,340 in (5,000 cached, cache hit 40 %), 410 out; 2 model calls, context up to 7,240"
        );
        let mut guessed = UsageTally::default();
        let out = TokenUsage {
            input: 0,
            output: 12,
            cached: 0,
        };
        guessed.add(&UsageReport {
            call: out,
            turn: out,
            estimated: true,
        });
        assert_eq!(guessed.line(), None);
    }
}
