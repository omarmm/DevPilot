//! Summaries of `ccusage … --json`. Missing cost is reported as unavailable, never zero.

use serde::Serialize;
use serde_json::{Map, Value};

use crate::error::{CoreError, CoreResult};

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UsageSummary {
    pub rows: usize,
    pub tokens: Map<String, Value>,
    /// `None` = the source returned no cost field (unavailable, not zero).
    pub cost_usd: Option<f64>,
    pub unpriced_models: Vec<String>,
    /// Per-period rows for charts: (label, total tokens, cost if reported).
    pub series: Vec<UsagePoint>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UsagePoint {
    pub label: String,
    pub total_tokens: f64,
    pub cost_usd: Option<f64>,
}

const TOKEN_KEYS: &[&str] = &[
    "inputTokens",
    "outputTokens",
    "cacheCreationTokens",
    "cacheReadTokens",
    "totalTokens",
];
const COST_KEYS: &[&str] = &["totalCost", "costUSD", "cost"];

/// Find the first JSON object in output that may be preceded by warnings.
fn first_object(payload: &str) -> Option<Map<String, Value>> {
    payload
        .char_indices()
        .filter(|(_, c)| *c == '{')
        .find_map(|(i, _)| {
            let mut stream = serde_json::Deserializer::from_str(&payload[i..]).into_iter::<Value>();
            match stream.next() {
                Some(Ok(Value::Object(map))) => Some(map),
                _ => None,
            }
        })
}

fn number(map: &Map<String, Value>, keys: &[&str]) -> Option<f64> {
    keys.iter()
        .find_map(|k| map.get(*k).and_then(Value::as_f64))
}

pub fn summarize(payload: &str) -> CoreResult<UsageSummary> {
    let data = first_object(payload)
        .ok_or_else(|| CoreError::invalid("ccusage did not return a JSON object."))?;
    let mut rows: Vec<Map<String, Value>> = Vec::new();
    for key in [
        "daily", "weekly", "monthly", "session", "sessions", "blocks",
    ] {
        match data.get(key) {
            Some(Value::Array(items)) => {
                rows.extend(items.iter().filter_map(|v| v.as_object().cloned()))
            }
            Some(Value::Object(map)) => rows.push(map.clone()),
            _ => {}
        }
    }
    let totals = data
        .get("totals")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_else(|| {
            let mut sum = Map::new();
            for row in &rows {
                for key in TOKEN_KEYS.iter().chain(COST_KEYS) {
                    if let Some(v) = row.get(*key).and_then(Value::as_f64) {
                        let prev = sum.get(*key).and_then(Value::as_f64).unwrap_or(0.0);
                        sum.insert((*key).into(), Value::from(prev + v));
                    }
                }
            }
            sum
        });
    let tokens = TOKEN_KEYS
        .iter()
        .filter_map(|k| {
            totals
                .get(*k)
                .filter(|v| v.is_number())
                .map(|v| ((*k).to_string(), v.clone()))
        })
        .collect();
    let series = rows
        .iter()
        .map(|row| UsagePoint {
            label: ["date", "week", "month", "sessionId", "period"]
                .iter()
                .find_map(|k| row.get(*k).and_then(Value::as_str))
                .unwrap_or("—")
                .to_string(),
            total_tokens: number(row, &["totalTokens"]).unwrap_or_else(|| {
                [
                    "inputTokens",
                    "outputTokens",
                    "cacheCreationTokens",
                    "cacheReadTokens",
                ]
                .iter()
                .filter_map(|k| row.get(*k).and_then(Value::as_f64))
                .sum()
            }),
            cost_usd: number(row, COST_KEYS),
        })
        .collect();
    let unpriced = ["unpricedModels", "unknownModels"]
        .iter()
        .find_map(|k| {
            data.get("metadata")
                .and_then(|m| m.get(*k))
                .or_else(|| data.get(*k))
                .and_then(Value::as_array)
        })
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    Ok(UsageSummary {
        rows: rows.len(),
        tokens,
        cost_usd: number(&totals, COST_KEYS),
        unpriced_models: unpriced,
        series,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_tokens_cost_and_series() {
        let s = summarize(r#"{"daily":[{"date":"2026-12-01","inputTokens":10,"outputTokens":5,"totalCost":0.5}],"totals":{"inputTokens":10,"outputTokens":5,"totalTokens":15,"totalCost":0.5}}"#).unwrap();
        assert_eq!(s.rows, 1);
        assert_eq!(s.tokens["totalTokens"], 15);
        assert_eq!(s.cost_usd, Some(0.5));
        assert_eq!(s.series[0].label, "2026-12-01");
        assert_eq!(s.series[0].total_tokens, 15.0);
    }

    #[test]
    fn missing_cost_is_unavailable_not_zero() {
        let s = summarize(r#"{"daily":[{"inputTokens":3}]}"#).unwrap();
        assert_eq!(s.cost_usd, None);
        assert_eq!(s.tokens["inputTokens"], 3.0);
    }

    #[test]
    fn accepts_warnings_before_json_and_rejects_garbage() {
        let s =
            summarize("WARN codex: skipped 2 inputs {broken\n{\"daily\":[{\"totalTokens\":7}]}")
                .unwrap();
        assert_eq!(s.rows, 1);
        assert!(summarize("no json here").is_err());
    }
}
