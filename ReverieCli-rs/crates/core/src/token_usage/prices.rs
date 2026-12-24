use crate::Result;
use chrono::Utc;
use rusqlite::{Connection, OpenFlags, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

#[derive(Serialize, Deserialize)]
pub(super) struct Price {
    pub currency: String,
    input: f64,
    cached_input: f64,
    output: f64,
    per_tokens: u64,
    updated_at: String,
}

impl Price {
    fn validate(&self) -> Result<()> {
        if !matches!(self.currency.as_str(), "USD" | "CNY") || self.per_tokens != 1_000_000 {
            return Err("Use USD or CNY per million tokens.".into());
        }
        if [self.input, self.cached_input, self.output]
            .iter()
            .any(|rate| !rate.is_finite() || *rate < 0.0)
        {
            return Err("Token prices must be finite, nonnegative numbers.".into());
        }
        Ok(())
    }

    pub(super) fn cost(&self, row: &super::Counters) -> f64 {
        let cached = row.cached.unwrap_or(0) as f64;
        let uncached = row.uncached() as f64;
        let output = row.output as f64;
        let unit = self.per_tokens as f64;
        let weighted = uncached * self.input + cached * self.cached_input + output * self.output;
        if weighted.is_infinite() {
            // A valid per-million amount may fit in f64 even when the
            // unscaled intermediate overflows. Preserve the ordinary
            // arithmetic path, including its rounding, whenever it fits.
            (uncached / unit) * self.input
                + (cached / unit) * self.cached_input
                + (output / unit) * self.output
        } else {
            weighted / unit
        }
    }
}

pub(super) fn save(app: &Path, payload: &Value) -> Result<(&'static str, Value)> {
    let key = crate::string(payload, "modelKey")?.trim();
    if key.is_empty() {
        return Err("Select a model before saving its prices.".into());
    }
    let input = &payload["price"];
    let rate = |field: &str| {
        input[field]
            .as_f64()
            .or_else(|| input[field].as_str()?.parse().ok())
            .ok_or("Expected input, cached input and output prices per million tokens.")
    };
    let price = Price {
        input: rate("input")?,
        cached_input: rate("cached_input")?,
        output: rate("output")?,
        currency: crate::string(input, "currency")?.to_ascii_uppercase(),
        per_tokens: 1_000_000,
        updated_at: Utc::now().to_rfc3339(),
    };
    price.validate()?;
    let dir = app.join(".reverie");
    std::fs::create_dir_all(&dir)?;
    let db = Connection::open_with_flags(
        dir.join("token_prices.sqlite3"),
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS prices(model_key TEXT PRIMARY KEY,payload TEXT NOT NULL)",
    )?;
    db.execute("INSERT INTO prices(model_key,payload) VALUES (?,?) ON CONFLICT(model_key) DO UPDATE SET payload=excluded.payload",
        params![key, serde_json::to_string(&price)?])?;
    Ok(("token.price", json!({"model_key":key,"price":price})))
}

pub(super) fn read(app: &Path) -> Result<BTreeMap<String, Price>> {
    let path = app.join(".reverie/token_prices.sqlite3");
    if !path.try_exists()? {
        return Ok(BTreeMap::new());
    }
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    let mut query = db.prepare("SELECT model_key,payload FROM prices")?;
    let mut cursor = query.query([])?;
    let mut prices = BTreeMap::new();
    while let Some(row) = cursor.next()? {
        let price: Price = serde_json::from_str(&row.get::<_, String>(1)?)?;
        price.validate()?;
        prices.insert(row.get(0)?, price);
    }
    Ok(prices)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn price(input: f64, cached_input: f64, output: f64) -> Price {
        Price {
            currency: "USD".to_owned(),
            input,
            cached_input,
            output,
            per_tokens: 1_000_000,
            updated_at: String::new(),
        }
    }

    fn counters(input: i64, cached: Option<i64>, output: i64) -> super::super::Counters {
        super::super::Counters {
            input,
            cached,
            reasoning: None,
            output,
            total: input + output,
            total_source: super::super::TotalSource::Derived,
        }
    }

    fn assert_nearly_equal(actual: f64, expected: f64) {
        assert!(
            actual.is_finite(),
            "expected finite {expected:e}, got {actual:e}"
        );
        assert!(
            (actual / expected - 1.0).abs() <= 4.0 * f64::EPSILON,
            "expected {expected:e}, got {actual:e}"
        );
    }

    #[test]
    fn finite_cost_survives_intermediate_multiplication_overflow() {
        let p = price(1.0e301, 0.0, 0.0);
        let row = counters(100_000_000, Some(0), 0);
        assert_nearly_equal(p.cost(&row), 1.0e303);
    }

    #[test]
    fn finite_cost_survives_intermediate_sum_overflow() {
        let half = f64::MAX / 2.0;
        let p = price(half, half, half);
        let row = counters(2, Some(1), 1);
        assert_nearly_equal(p.cost(&row), f64::MAX / 1_000_000.0 * 1.5);
    }

    #[test]
    fn finite_cached_only_cost_survives_intermediate_overflow() {
        let p = price(0.0, 1.0e301, 0.0);
        let row = counters(100_000_000, Some(100_000_000), 0);
        assert_nearly_equal(p.cost(&row), 1.0e303);
    }

    #[test]
    fn finite_output_only_cost_survives_intermediate_overflow() {
        let p = price(0.0, 0.0, 1.0e301);
        let row = counters(0, None, 100_000_000);
        assert_nearly_equal(p.cost(&row), 1.0e303);
    }

    #[test]
    fn truly_unrepresentable_final_cost_still_reports_overflow() {
        let p = price(f64::MAX, 0.0, 0.0);
        let row = counters(2_000_000, Some(0), 0);
        assert!(!p.cost(&row).is_finite());
    }

    #[test]
    fn true_total_overflow_of_multiple_scaled_costs_still_reports_overflow() {
        let p = price(f64::MAX, f64::MAX, 0.0);
        let row = counters(2_000_000, Some(1_000_000), 0);
        assert!(!p.cost(&row).is_finite());
    }

    #[test]
    fn ordinary_calculation_keeps_the_same_floating_point_result() {
        for (input, cached, output) in [
            (1000, Some(400), 200),
            (1000, None, 200),
            (1000, Some(0), 200),
            (1000, Some(1000), 0),
        ] {
            let p = price(2.17, 0.53, 8.23);
            let row = counters(input, cached, output);
            let before = (row.uncached() as f64 * p.input
                + row.cached.unwrap_or(0) as f64 * p.cached_input
                + row.output as f64 * p.output)
                / p.per_tokens as f64;
            assert_eq!(p.cost(&row).to_bits(), before.to_bits());
        }
    }

    #[test]
    fn measured_zero_cost_remains_zero_at_finite_rate_boundaries() {
        let p = price(f64::MAX, f64::MAX, f64::MAX);
        assert_eq!(p.cost(&counters(0, Some(0), 0)), 0.0);
        let free = price(0.0, 0.0, 0.0);
        assert_eq!(
            free.cost(&counters(100_000_000, Some(200), 100_000_000)),
            0.0
        );
    }
}
