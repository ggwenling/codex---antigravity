//! Versioned list-price catalog. Cost is computed at read time and never stored.
//!
//! Rates are USD per million tokens, carried from the person `codex_usage` engine
//! (`openai-standard-2026-11-27`). A subscription session priced with this card is
//! an API-list equivalent estimate, not a billed amount. Unknown models return
//! no quote. A zero quote is only produced for a known model whose tokens cost nothing.

use chrono::DateTime;
use serde::Deserialize;

use crate::{Error, Result};

#[derive(Clone, Debug)]
pub struct Quote {
    pub usd: f64,
    pub complete: bool,
    pub price_version: String,
    pub basis: String,
    pub basis_label: String,
}

#[derive(Clone, Debug)]
struct Rate {
    id: String,
    effective_from_ms: i64,
    ordinal: u32,
    input_per_million: f64,
    cached_per_million: f64,
    output_per_million: f64,
}

#[derive(Clone, Debug)]
pub struct Catalog {
    price_version: String,
    basis: String,
    basis_label: String,
    threshold: i64,
    input_multiplier: f64,
    output_multiplier: f64,
    write_30m: f64,
    write_12h: f64,
    models: Vec<Rate>,
}

#[derive(Deserialize)]
struct File {
    price_version: String,
    basis: String,
    basis_label: String,
    long_context: LongContext,
    cache_write_multipliers: Multipliers,
    models: Vec<Model>,
}

#[derive(Deserialize)]
struct LongContext {
    input_token_threshold: i64,
    input_multiplier: f64,
    output_multiplier: f64,
}

#[derive(Deserialize)]
struct Multipliers {
    #[serde(rename = "30m")]
    half_hour: f64,
    #[serde(rename = "12h")]
    twelve_hours: f64,
}

#[derive(Deserialize)]
struct Model {
    id: String,
    effective_from: String,
    input_per_million: f64,
    cached_input_per_million: f64,
    output_per_million: f64,
}

impl Catalog {
    pub fn builtin() -> Result<Self> {
        Self::parse(include_str!("../pricing.builtin.json"))
    }

    pub fn parse(text: &str) -> Result<Self> {
        let file: File = serde_json::from_str(text)?;
        Self::from_file(file, 0)
    }

    fn from_file(file: File, ordinal_base: u32) -> Result<Self> {
        let mut models = Vec::with_capacity(file.models.len());
        for (index, model) in file.models.into_iter().enumerate() {
            let effective = DateTime::parse_from_rfc3339(&model.effective_from)
                .map_err(|error| Error::Pricing(format!("{} effective_from: {error}", model.id)))?;
            models.push(Rate {
                id: model.id,
                effective_from_ms: effective.timestamp_millis(),
                ordinal: ordinal_base + u32::try_from(index).unwrap_or(u32::MAX),
                input_per_million: model.input_per_million,
                cached_per_million: model.cached_input_per_million,
                output_per_million: model.output_per_million,
            });
        }
        Ok(Self {
            price_version: file.price_version,
            basis: file.basis,
            basis_label: file.basis_label,
            threshold: file.long_context.input_token_threshold,
            input_multiplier: file.long_context.input_multiplier,
            output_multiplier: file.long_context.output_multiplier,
            write_30m: file.cache_write_multipliers.half_hour,
            write_12h: file.cache_write_multipliers.twelve_hours,
            models,
        })
    }

    pub fn merge_override(&mut self, text: &str) -> Result<()> {
        let file: File = serde_json::from_str(text)?;
        let base = self
            .models
            .iter()
            .map(|rate| rate.ordinal)
            .max()
            .unwrap_or(0)
            + 1;
        let extra = Self::from_file(file, base)?;
        if !extra.price_version.is_empty() {
            self.price_version = extra.price_version;
        }
        self.models.extend(extra.models);
        Ok(())
    }

    pub fn price_version(&self) -> &str {
        &self.price_version
    }

    pub fn basis(&self) -> &str {
        &self.basis
    }

    pub fn basis_label(&self) -> &str {
        &self.basis_label
    }

    /// `input` is the inclusive input total (uncached + cached + cache write), matching
    /// the person quote() contract used by the ported pricing tests.
    #[allow(clippy::too_many_arguments)]
    pub fn quote_inclusive(
        &self,
        model: &str,
        at_utc_ms: i64,
        input: i64,
        cached: i64,
        write: i64,
        output: i64,
        ttl: Option<&str>,
    ) -> Option<Quote> {
        let uncached = input.checked_sub(cached)?.checked_sub(write)?;
        self.quote_exclusive(model, at_utc_ms, uncached, cached, write, output, ttl)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn quote_exclusive(
        &self,
        model: &str,
        at_utc_ms: i64,
        uncached: i64,
        cached: i64,
        write: i64,
        output: i64,
        ttl: Option<&str>,
    ) -> Option<Quote> {
        if uncached < 0 || cached < 0 || write < 0 || output < 0 {
            return None;
        }
        let rate = self.rate_at(model, at_utc_ms)?;
        let input_total = uncached + cached + write;
        let (input_multiplier, output_multiplier) = if input_total > self.threshold {
            (self.input_multiplier, self.output_multiplier)
        } else {
            (1.0, 1.0)
        };
        let write_rate = match ttl {
            Some("30m") => Some(self.write_30m * rate.input_per_million),
            Some("12h") => Some(self.write_12h * rate.input_per_million),
            _ => None,
        };
        let input_cost = uncached as f64 * rate.input_per_million
            + cached as f64 * rate.cached_per_million
            + write as f64 * write_rate.unwrap_or(0.0);
        let output_cost = output as f64 * rate.output_per_million;
        Some(Quote {
            usd: (input_cost * input_multiplier + output_cost * output_multiplier) / 1_000_000.0,
            complete: write == 0 || write_rate.is_some(),
            price_version: self.price_version.clone(),
            basis: self.basis.clone(),
            basis_label: self.basis_label.clone(),
        })
    }

    fn rate_at(&self, model: &str, at_utc_ms: i64) -> Option<&Rate> {
        self.models
            .iter()
            .filter(|rate| rate.id == model && rate.effective_from_ms <= at_utc_ms)
            .max_by_key(|rate| (rate.effective_from_ms, rate.ordinal))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: i64 = 1_796_083_200_000; // 2026-12-01T00:00:00Z, after effective_from

    fn quote(
        model: &str,
        input: i64,
        cached: i64,
        write: i64,
        output: i64,
        ttl: Option<&str>,
    ) -> Option<Quote> {
        Catalog::builtin()
            .unwrap()
            .quote_inclusive(model, AT, input, cached, write, output, ttl)
    }

    #[test]
    fn long_context_rate_uses_total_input_and_applies_to_the_full_request() {
        let short = quote("gpt-6.2-sol", 272_000, 270_000, 0, 1_000, None).unwrap();
        assert!(short.complete);
        assert!((short.usd - 0.041).abs() < 1e-12);

        let long = quote("gpt-6.2-sol", 272_001, 270_000, 0, 1_000, None).unwrap();
        assert!(long.complete);
        assert!((long.usd - 0.077004).abs() < 1e-12);
    }

    #[test]
    fn write_rates_replace_the_uncached_rate_and_require_a_known_lifetime() {
        let half_hour = quote("gpt-6.1-terra", 12_000, 4_000, 7_000, 100, Some("30m")).unwrap();
        let twelve_hours = quote("gpt-6.1-terra", 12_000, 4_000, 7_000, 100, Some("12h")).unwrap();
        let unknown = quote("gpt-6.1-terra", 12_000, 4_000, 7_000, 100, None).unwrap();
        assert!(half_hour.complete);
        assert!(twelve_hours.complete);
        assert!(!unknown.complete);
        assert!((half_hour.usd - 0.01045).abs() < 1e-12);
        assert!((twelve_hours.usd - 0.0192).abs() < 1e-12);
        assert!((unknown.usd - 0.0017).abs() < 1e-12);
    }

    #[test]
    fn unknown_models_and_invalid_counters_have_no_price() {
        assert!(quote("gpt-6.2-sol-fast", 100, 0, 0, 10, None).is_none());
        assert!(quote("gpt-6.2-sol", 10, 9, 2, 10, Some("30m")).is_none());
    }

    #[test]
    fn override_replaces_a_model_without_pricing_unknown_names_as_zero() {
        let mut catalog = Catalog::builtin().unwrap();
        catalog
            .merge_override(
                r#"{
                    "price_version":"override-test",
                    "basis":"api_list_equivalent",
                    "basis_label":"API 清单等价",
                    "long_context":{"input_token_threshold":272000,"input_multiplier":2.0,"output_multiplier":1.5},
                    "cache_write_multipliers":{"30m":1.25,"12h":2.5},
                    "models":[{
                        "id":"gpt-6.2-sol",
                        "effective_from":"2026-12-01T00:00:00Z",
                        "input_per_million":4.0,
                        "cached_input_per_million":0.2,
                        "output_per_million":20.0
                    }]
                }"#,
            )
            .unwrap();
        let quote = catalog
            .quote_inclusive("gpt-6.2-sol", AT, 1_000, 0, 0, 0, None)
            .unwrap();
        assert!((quote.usd - 0.004).abs() < 1e-12);
        assert_eq!(quote.price_version, "override-test");
        assert!(catalog
            .quote_inclusive("not-a-model", AT, 1_000, 0, 0, 0, None)
            .is_none());
    }
}
