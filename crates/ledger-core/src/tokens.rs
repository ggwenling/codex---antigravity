//! Exclusive token parts.
//!
//! When `completeness == full`, the parts are mutually exclusive and sum to `total_tokens`.
//! Cache hit rate is `cached_input / (uncached_input + cached_input + cache_write)`.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Completeness {
    Full,
    TotalOnly,
    ActivityOnly,
}

impl Completeness {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::TotalOnly => "total_only",
            Self::ActivityOnly => "activity_only",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "full" => Some(Self::Full),
            "total_only" => Some(Self::TotalOnly),
            "activity_only" => Some(Self::ActivityOnly),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NormalizedTokens {
    pub uncached_input: u64,
    pub cached_input: u64,
    pub cache_write: u64,
    pub visible_output: u64,
    pub reasoning_output: u64,
    pub total_tokens: u64,
    pub completeness: Completeness,
}

impl NormalizedTokens {
    pub fn zero(completeness: Completeness) -> Self {
        Self {
            uncached_input: 0,
            cached_input: 0,
            cache_write: 0,
            visible_output: 0,
            reasoning_output: 0,
            total_tokens: 0,
            completeness,
        }
    }

    pub fn activity() -> Self {
        Self::zero(Completeness::ActivityOnly)
    }

    pub fn component_sum(self) -> u64 {
        self.uncached_input
            .saturating_add(self.cached_input)
            .saturating_add(self.cache_write)
            .saturating_add(self.visible_output)
            .saturating_add(self.reasoning_output)
    }

    pub fn identity_holds(self) -> bool {
        self.component_sum() == self.total_tokens
    }

    pub fn input_total(self) -> u64 {
        self.uncached_input
            .saturating_add(self.cached_input)
            .saturating_add(self.cache_write)
    }

    pub fn output_total(self) -> u64 {
        self.visible_output.saturating_add(self.reasoning_output)
    }
}

/// Codex logs report inclusive counters: `input` contains cached and cache-write tokens,
/// and `output` contains reasoning tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodexInclusive {
    pub input: u64,
    pub cached: u64,
    pub cache_write: u64,
    pub output: u64,
    pub reasoning: u64,
    pub total: u64,
}

pub fn normalize_codex_inclusive(tokens: CodexInclusive) -> NormalizedTokens {
    let subsets_ok = tokens.cached <= tokens.input
        && tokens
            .cache_write
            .checked_add(tokens.cached)
            .is_some_and(|sum| sum <= tokens.input)
        && tokens.reasoning <= tokens.output;
    if !subsets_ok {
        // Inclusive numbers would double-count if stored in exclusive columns.
        // Keep the vendor total and omit the breakdown.
        return NormalizedTokens {
            total_tokens: tokens.total,
            completeness: if tokens.total > 0 {
                Completeness::TotalOnly
            } else {
                Completeness::ActivityOnly
            },
            ..NormalizedTokens::zero(Completeness::TotalOnly)
        };
    }
    let uncached = tokens.input - tokens.cached - tokens.cache_write;
    let visible = tokens.output - tokens.reasoning;
    let sum = uncached + tokens.cached + tokens.cache_write + visible + tokens.reasoning;
    let completeness = if sum == tokens.total {
        Completeness::Full
    } else {
        Completeness::TotalOnly
    };
    NormalizedTokens {
        uncached_input: uncached,
        cached_input: tokens.cached,
        cache_write: tokens.cache_write,
        visible_output: visible,
        reasoning_output: tokens.reasoning,
        total_tokens: tokens.total,
        completeness,
    }
}

pub fn cache_hit_rate(uncached: u64, cached: u64, cache_write: u64) -> Option<f64> {
    let denom = uncached.saturating_add(cached).saturating_add(cache_write);
    if denom == 0 {
        None
    } else {
        Some(cached as f64 / denom as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_split_preserves_the_vendor_total() {
        let tokens = normalize_codex_inclusive(CodexInclusive {
            input: 10_000,
            cached: 9_000,
            cache_write: 0,
            output: 500,
            reasoning: 20,
            total: 10_500,
        });
        assert_eq!(tokens.completeness, Completeness::Full);
        assert_eq!(tokens.uncached_input, 1_000);
        assert_eq!(tokens.cached_input, 9_000);
        assert_eq!(tokens.visible_output, 480);
        assert_eq!(tokens.reasoning_output, 20);
        assert!(tokens.identity_holds());
        assert!((cache_hit_rate(1_000, 9_000, 0).unwrap() - 0.9).abs() < 1e-12);
    }

    #[test]
    fn mismatched_total_is_not_rewritten_to_force_the_identity() {
        let tokens = normalize_codex_inclusive(CodexInclusive {
            input: 100,
            cached: 40,
            cache_write: 10,
            output: 20,
            reasoning: 5,
            total: 999,
        });
        assert_eq!(tokens.completeness, Completeness::TotalOnly);
        assert_eq!(tokens.total_tokens, 999);
        assert_eq!(tokens.uncached_input, 50);
        assert_eq!(tokens.visible_output, 15);
        assert!(!tokens.identity_holds());
    }

    #[test]
    fn overlapping_counters_drop_the_breakdown_and_keep_the_total() {
        let tokens = normalize_codex_inclusive(CodexInclusive {
            input: 10,
            cached: 12,
            cache_write: 0,
            output: 3,
            reasoning: 0,
            total: 40,
        });
        assert_eq!(tokens.completeness, Completeness::TotalOnly);
        assert_eq!(tokens.total_tokens, 40);
        assert_eq!(tokens.component_sum(), 0);
    }
}
