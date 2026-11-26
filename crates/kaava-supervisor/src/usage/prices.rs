//! The pinned price table of QF4 (the quota forecaster plan): API list prices per million tokens,
//! used **only to compare agents and pace** ("≈ $ at API prices, est."), never as a bill.
//!
//! - **Source:** Anthropic's pricing page, [`SOURCE`], read on [`AS_OF`]. Update the table with
//!   each new model (and its date here); a model missing from it falls back to raw tokens, said so.
//! - **Ids:** a transcript's `message.model` as Claude Code writes it, matched after dropping a
//!   `[1m]` suffix and a date suffix (`claude-haiku-4-5-20251001` is `claude-haiku-4-5`).
//! - **Cache writes** are priced by their lifetime (`cache_creation.ephemeral_5m_input_tokens` and
//!   `_1h_`, Task 1's shapes); cache reads at each model's own rate (0.025x, 0.05x or 0.1x input).
//! - **Long prompts:** Claude Haiku 5.5 charges more for a request whose prompt (input, cache reads
//!   and cache writes) is over 100 000 tokens; every other model has one price for its whole
//!   context window. Fast mode and US-only inference (`usage.speed`, `usage.inference_geo`) are
//!   not priced: Task 1 found only `standard` and `global` in the user's transcripts.

/// The pricing page the table comes from.
pub const SOURCE: &str = "https://platform.claude.com/docs/en/about-claude/pricing";
/// When it was read.
pub const AS_OF: &str = "2026-11-26";

/// USD per million tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Price {
    pub input: f64,
    pub cache_write_5m: f64,
    pub cache_write_1h: f64,
    pub cache_read: f64,
    pub output: f64,
}

/// One model's row: its price, and for a model priced by prompt length, the prompt size above
/// which the second price applies.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Row {
    pub id: &'static str,
    pub price: Price,
    pub long: Option<(u64, Price)>,
}

const fn p(input: f64, cache_write_5m: f64, cache_write_1h: f64, cache_read: f64, output: f64) -> Price {
    Price { input, cache_write_5m, cache_write_1h, cache_read, output }
}

const fn row(id: &'static str, price: Price) -> Row {
    Row { id, price, long: None }
}

/// The table, as the pricing page lists it on [`AS_OF`].
pub const TABLE: &[Row] = &[
    row("claude-fable-5-2", p(8.0, 10.0, 16.0, 0.20, 40.0)),
    row("claude-mythos-5-2", p(8.0, 10.0, 16.0, 0.20, 40.0)),
    row("claude-fable-5-1", p(10.0, 12.50, 20.0, 0.25, 50.0)),
    row("claude-mythos-5-1", p(10.0, 12.50, 20.0, 0.25, 50.0)),
    row("claude-fable-5", p(10.0, 12.50, 20.0, 1.0, 50.0)),
    row("claude-mythos-5", p(10.0, 12.50, 20.0, 1.0, 50.0)),
    row("claude-opus-5-5", p(4.0, 5.0, 8.0, 0.20, 20.0)),
    row("claude-opus-5", p(5.0, 6.25, 10.0, 0.50, 25.0)),
    row("claude-opus-4-8", p(5.0, 6.25, 10.0, 0.50, 25.0)),
    row("claude-opus-4-7", p(5.0, 6.25, 10.0, 0.50, 25.0)),
    row("claude-opus-4-6", p(5.0, 6.25, 10.0, 0.50, 25.0)),
    row("claude-opus-4-5", p(5.0, 6.25, 10.0, 0.50, 25.0)),
    row("claude-opus-4-1", p(15.0, 18.75, 30.0, 1.50, 75.0)),
    row("claude-opus-4", p(15.0, 18.75, 30.0, 1.50, 75.0)),
    row("claude-sonnet-5-5", p(2.0, 2.50, 4.0, 0.10, 10.0)),
    row("claude-sonnet-5", p(2.0, 2.50, 4.0, 0.20, 10.0)),
    row("claude-sonnet-4-6", p(3.0, 3.75, 6.0, 0.30, 15.0)),
    row("claude-sonnet-4-5", p(3.0, 3.75, 6.0, 0.30, 15.0)),
    row("claude-sonnet-4", p(3.0, 3.75, 6.0, 0.30, 15.0)),
    Row { id: "claude-haiku-5-5", price: p(0.10, 0.125, 0.20, 0.01, 0.50), long: Some((100_000, p(0.50, 0.625, 1.0, 0.05, 2.50))) },
    row("claude-haiku-4-5", p(1.0, 1.25, 2.0, 0.10, 5.0)),
];

/// One request's tokens, as a transcript's `message.usage` gives them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    pub cache_write_5m: u64,
    pub cache_write_1h: u64,
    pub cache_read: u64,
}

impl Tokens {
    pub fn cache_write(&self) -> u64 {
        self.cache_write_5m + self.cache_write_1h
    }

    /// Every token, of every kind.
    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_write() + self.cache_read
    }

    /// The prompt's size: everything but the output.
    pub fn prompt(&self) -> u64 {
        self.input + self.cache_write() + self.cache_read
    }

    pub fn add(&mut self, o: &Tokens) {
        self.input += o.input;
        self.output += o.output;
        self.cache_write_5m += o.cache_write_5m;
        self.cache_write_1h += o.cache_write_1h;
        self.cache_read += o.cache_read;
    }
}

/// `model` without a `[1m]` suffix or a `-YYYYMMDD` date.
pub fn base_id(model: &str) -> &str {
    let m = model.strip_suffix("[1m]").unwrap_or(model);
    match m.rsplit_once('-') {
        Some((head, date)) if date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()) => head,
        _ => m,
    }
}

/// The model's row, if the table has it.
pub fn row_of(model: &str) -> Option<&'static Row> {
    let id = base_id(model);
    TABLE.iter().find(|r| r.id == id)
}

/// One request's cost at API list prices, in USD; `None` for a model the table lacks.
pub fn cost(model: &str, t: &Tokens) -> Option<f64> {
    let r = row_of(model)?;
    let p = match r.long {
        Some((over, long)) if t.prompt() > over => long,
        _ => r.price,
    };
    let per = |n: u64, usd: f64| n as f64 * usd / 1_000_000.0;
    Some(per(t.input, p.input) + per(t.cache_write_5m, p.cache_write_5m) + per(t.cache_write_1h, p.cache_write_1h) + per(t.cache_read, p.cache_read) + per(t.output, p.output))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn a_dated_or_1m_id_is_its_models_row() {
        assert_eq!(base_id("claude-haiku-4-5-20251001"), "claude-haiku-4-5");
        assert_eq!(base_id("claude-opus-4-5-20251101"), "claude-opus-4-5");
        assert_eq!(base_id("claude-opus-5-5[1m]"), "claude-opus-5-5");
        assert_eq!(base_id("claude-opus-4"), "claude-opus-4", "a version is not a date");
        assert_eq!(base_id("claude-opus-4-2025101"), "claude-opus-4-2025101", "seven digits are not a date");
        assert_eq!(row_of("claude-opus-4-20250514").unwrap().id, "claude-opus-4");
        assert!(row_of("<synthetic>").is_none() && row_of("claude-mythos-preview").is_none() && row_of("gpt-5").is_none());
    }

    #[test]
    fn a_requests_cost_is_each_kind_at_its_rate() {
        // Opus 5.5: $4 in, $5 / $8 cache writes (5 m / 1 h), $0.20 cache reads, $20 out.
        let t = Tokens { input: 1_000_000, output: 1_000_000, cache_write_5m: 1_000_000, cache_write_1h: 1_000_000, cache_read: 1_000_000 };
        assert!(close(cost("claude-opus-5-5", &t).unwrap(), 4.0 + 20.0 + 5.0 + 8.0 + 0.20));
        let t = Tokens { input: 6, output: 410, cache_write_1h: 12_000, cache_read: 18_000, ..Default::default() };
        assert!(close(cost("claude-opus-5-5", &t).unwrap(), (6.0 * 4.0 + 410.0 * 20.0 + 12_000.0 * 8.0 + 18_000.0 * 0.20) / 1e6));
        assert_eq!(cost("claude-unknown-9", &t), None);
    }

    #[test]
    fn haiku_5_5_charges_its_long_prompt_price_above_100_000_prompt_tokens_only() {
        let at = Tokens { input: 40_000, cache_read: 50_000, cache_write_5m: 10_000, output: 1_000_000, ..Default::default() };
        assert_eq!(at.prompt(), 100_000);
        assert!(close(cost("claude-haiku-5-5", &at).unwrap(), (40_000.0 * 0.10 + 50_000.0 * 0.01 + 10_000.0 * 0.125) / 1e6 + 0.50), "exactly 100 000: the short price");
        let over = Tokens { input: 40_001, ..at };
        assert!(close(cost("claude-haiku-5-5", &over).unwrap(), (40_001.0 * 0.50 + 50_000.0 * 0.05 + 10_000.0 * 0.625) / 1e6 + 2.50), "one more: the long price, for the whole request");
        let other = Tokens { input: 500_000, ..Default::default() };
        assert!(close(cost("claude-haiku-4-5", &other).unwrap(), 0.5), "no other model has a long price");
    }

    #[test]
    fn every_model_in_the_usage_fixtures_has_a_row() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-sessions");
        let mut seen = 0;
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let bytes = std::fs::read(e.path()).unwrap();
            for line in bytes.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
                let Ok(v) = serde_json::from_slice::<serde_json::Value>(line) else { continue };
                let Some(m) = v.pointer("/message/model").and_then(|m| m.as_str()) else { continue };
                if v.pointer("/message/usage").is_none() || m == "<synthetic>" {
                    continue;
                }
                seen += 1;
                assert!(row_of(m).is_some(), "{m} has no price row: add it from {SOURCE}");
            }
        }
        assert!(seen >= 10, "the usage fixtures were read ({seen} usage records)");
    }
}
