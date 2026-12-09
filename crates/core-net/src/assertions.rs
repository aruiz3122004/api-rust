use crate::types::ApiResponse;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Comparison operator for post-response assertions (Postman/Bruno style).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssertionOp {
    Equals,
    NotEquals,
    Contains,
    LessThan,
    Exists,
}

/// Declarative post-response test rule.
/// Examples:
/// - target: `status`, op: `Equals`, expected: `200`
/// - target: `latency_ms`, op: `LessThan`, expected: `500`
/// - target: `body.status`, op: `Equals`, expected: `ok`
/// - target: `header.content-type`, op: `Contains`, expected: `json`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssertionRule {
    pub target: String,
    pub op: AssertionOp,
    pub expected: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssertionResult {
    pub rule: AssertionRule,
    pub passed: bool,
    pub actual: String,
}

/// Extracts a value from a JSON response (using `$.a.b.0.c` or `a.b.c` path)
/// and writes it into an environment variable for request chaining.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VariableExtractor {
    pub json_path: String,
    pub env_var: String,
}

/// Extract a scalar string from a JSON value using dot-path syntax (`$.data.token` or `data.items.0.id`).
pub fn extract_json_path(value: &serde_json::Value, path: &str) -> Option<String> {
    let cleaned = path.trim().trim_start_matches('$').trim_start_matches('.');
    if cleaned.is_empty() {
        return Some(json_scalar_to_string(value));
    }

    let mut current = value;
    for segment in cleaned.split('.') {
        if segment.is_empty() {
            continue;
        }
        if let Ok(idx) = segment.parse::<usize>() {
            current = current.get(idx)?;
        } else {
            current = current.get(segment)?;
        }
    }
    Some(json_scalar_to_string(current))
}

fn json_scalar_to_string(val: &serde_json::Value) -> String {
    match val {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Null => "null".to_string(),
        other => other.to_string(),
    }
}

/// Evaluate all declarative assertions against an `ApiResponse`.
pub fn evaluate_assertions(resp: &ApiResponse, rules: &[AssertionRule]) -> Vec<AssertionResult> {
    let parsed_json: Option<serde_json::Value> = serde_json::from_slice(&resp.body).ok();

    rules
        .iter()
        .map(|rule| {
            let target = rule.target.trim();
            let actual_opt: Option<String> = if target.eq_ignore_ascii_case("status") {
                Some(resp.status_code.to_string())
            } else if target.eq_ignore_ascii_case("latency_ms") {
                Some(format!("{:.0}", resp.timings.total_ms))
            } else if let Some(header_name) = target
                .strip_prefix("header.")
                .or_else(|| target.strip_prefix("HEADER."))
            {
                resp.headers
                    .iter()
                    .find(|h| h.key.eq_ignore_ascii_case(header_name))
                    .map(|h| h.value.clone())
            } else if let Some(path) = target
                .strip_prefix("body.")
                .or_else(|| target.strip_prefix("$."))
            {
                parsed_json
                    .as_ref()
                    .and_then(|json| extract_json_path(json, path))
            } else if target.eq_ignore_ascii_case("body") {
                std::str::from_utf8(&resp.body).ok().map(|s| s.to_string())
            } else {
                parsed_json
                    .as_ref()
                    .and_then(|json| extract_json_path(json, target))
            };

            let passed = match (&rule.op, &actual_opt) {
                (AssertionOp::Exists, Some(v)) => !v.is_empty(),
                (AssertionOp::Exists, None) => false,
                (AssertionOp::Equals, Some(v)) => v == &rule.expected,
                (AssertionOp::NotEquals, Some(v)) => v != &rule.expected,
                (AssertionOp::Contains, Some(v)) => v
                    .to_ascii_lowercase()
                    .contains(&rule.expected.to_ascii_lowercase()),
                (AssertionOp::LessThan, Some(v)) => {
                    match (v.parse::<f64>(), rule.expected.parse::<f64>()) {
                        (Ok(a), Ok(b)) => a < b,
                        _ => false,
                    }
                }
                _ => false,
            };

            AssertionResult {
                rule: rule.clone(),
                passed,
                actual: actual_opt.unwrap_or_else(|| "<missing>".to_string()),
            }
        })
        .collect()
}

/// Apply JSON variable extractors from a response into an environment variable map.
/// Returns list of `(env_var, extracted_value)` pairs that were updated.
pub fn apply_extractors(
    resp: &ApiResponse,
    extractors: &[VariableExtractor],
    env_vars: &mut BTreeMap<String, String>,
) -> Vec<(String, String)> {
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&resp.body) else {
        return Vec::new();
    };
    let mut updated = Vec::new();
    for ext in extractors {
        if ext.env_var.trim().is_empty() || ext.json_path.trim().is_empty() {
            continue;
        }
        if let Some(val) = extract_json_path(&json, &ext.json_path) {
            env_vars.insert(ext.env_var.trim().to_string(), val.clone());
            updated.push((ext.env_var.trim().to_string(), val));
        }
    }
    updated
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ResponseFormat;
    use core_db::{KeyValue, NetworkTimings, Protocol};

    fn sample_response() -> ApiResponse {
        ApiResponse {
            protocol: Protocol::Http,
            status_code: 200,
            status_text: "OK".into(),
            headers: vec![KeyValue::new("content-type", "application/json; charset=utf-8")],
            cookies: vec![],
            body: br#"{"status":"ok","auth":{"token":"jwt-xyz-999"},"items":[{"id":42}]}"#.to_vec(),
            format: ResponseFormat::Json,
            size_bytes: 66,
            timings: NetworkTimings {
                total_ms: 145.0,
                ..Default::default()
            },
            redirect_count: 0,
        }
    }

    #[test]
    fn evaluates_assertions_and_extracts_variables() {
        let resp = sample_response();
        let rules = vec![
            AssertionRule {
                target: "status".into(),
                op: AssertionOp::Equals,
                expected: "200".into(),
            },
            AssertionRule {
                target: "body.status".into(),
                op: AssertionOp::Equals,
                expected: "ok".into(),
            },
            AssertionRule {
                target: "latency_ms".into(),
                op: AssertionOp::LessThan,
                expected: "500".into(),
            },
            AssertionRule {
                target: "header.content-type".into(),
                op: AssertionOp::Contains,
                expected: "json".into(),
            },
        ];

        let results = evaluate_assertions(&resp, &rules);
        assert!(results.iter().all(|r| r.passed));

        let mut env = BTreeMap::new();
        let updated = apply_extractors(
            &resp,
            &[
                VariableExtractor {
                    json_path: "$.auth.token".into(),
                    env_var: "access_token".into(),
                },
                VariableExtractor {
                    json_path: "$.items.0.id".into(),
                    env_var: "first_id".into(),
                },
            ],
            &mut env,
        );
        assert_eq!(updated.len(), 2);
        assert_eq!(env.get("access_token").unwrap(), "jwt-xyz-999");
        assert_eq!(env.get("first_id").unwrap(), "42");
    }
}
