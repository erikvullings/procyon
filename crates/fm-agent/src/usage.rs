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

/// Whether a prompt of `prompt_tokens` takes more than [`COMPACT_AT_PERCENT`] of `window`
/// tokens: the same threshold as [`needs_compaction`](crate::needs_compaction), on the
/// provider's own count.
#[must_use]
pub fn needs_compaction_by_tokens(prompt_tokens: u64, window: u64) -> bool {
    window > 0 && prompt_tokens > window / 100 * COMPACT_AT_PERCENT as u64
}

/// What a model call costs, from a per-profile price table (units per million tokens; the
/// currency is the person's).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct PriceTable {
    /// Per million input tokens that were not cached.
    pub input_per_million: f64,
    /// Per million output tokens.
    pub output_per_million: f64,
    /// Per million cached input tokens; `None` charges them as input.
    pub cached_per_million: Option<f64>,
}

impl PriceTable {
    /// The cost of `usage`.
    #[must_use]
    pub fn cost(&self, usage: TokenUsage) -> f64 {
        let cached = usage.cached.min(usage.input);
        let cached_rate = self.cached_per_million.unwrap_or(self.input_per_million);
        let per_million = 1_000_000.0;
        ((usage.input - cached) as f64 * self.input_per_million
            + cached as f64 * cached_rate
            + usage.output as f64 * self.output_per_million)
            / per_million
    }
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
    fn the_price_table_charges_cached_input_at_its_own_rate() {
        let table = PriceTable {
            input_per_million: 3.0,
            output_per_million: 15.0,
            cached_per_million: Some(0.3),
        };
        let usage = TokenUsage {
            input: 1_000_000,
            output: 100_000,
            cached: 500_000,
        };
        assert!((table.cost(usage) - (1.5 + 0.15 + 1.5)).abs() < 1e-9);
    }
}
