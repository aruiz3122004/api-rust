use crate::assertions::{
    apply_extractors, evaluate_assertions, AssertionResult, AssertionRule, VariableExtractor,
};
use crate::types::{ApiRequest, ApiResponse, HttpMethod, RequestBody};
use crate::MultiProtocolClient;
use core_db::SavedRequest;
use std::collections::BTreeMap;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct RunnerStep {
    pub request: SavedRequest,
    pub assertions: Vec<AssertionRule>,
    pub extractors: Vec<VariableExtractor>,
}

#[derive(Debug, Clone)]
pub struct RunnerStepReport {
    pub name: String,
    pub method: String,
    pub url: String,
    pub status_code: Option<u16>,
    pub duration_ms: f64,
    pub error: Option<String>,
    pub assertions: Vec<AssertionResult>,
    pub extracted_vars: Vec<(String, String)>,
}

impl RunnerStepReport {
    pub fn passed(&self) -> bool {
        self.error.is_none() && self.assertions.iter().all(|a| a.passed)
    }
}

#[derive(Debug, Clone)]
pub struct CollectionRunReport {
    pub steps: Vec<RunnerStepReport>,
    pub total_duration_ms: f64,
    pub final_env: BTreeMap<String, String>,
}

impl CollectionRunReport {
    pub fn passed_count(&self) -> usize {
        self.steps.iter().filter(|s| s.passed()).count()
    }

    pub fn failed_count(&self) -> usize {
        self.steps.len() - self.passed_count()
    }
}

/// Execute a sequence of saved requests in order, chaining extracted variables from one step to the next.
pub async fn run_collection(
    client: &MultiProtocolClient,
    steps: &[RunnerStep],
    initial_env: BTreeMap<String, String>,
    timeout: Duration,
    accept_invalid_certs: bool,
    proxy_url: Option<String>,
) -> CollectionRunReport {
    let mut env = initial_env;
    let mut reports = Vec::with_capacity(steps.len());
    let mut total_ms = 0.0;

    for step in steps {
        let method = HttpMethod::from_str_lossy(&step.request.method);
        let body = match (&step.request.body, method) {
            (Some(bytes), m) if !matches!(m, HttpMethod::Get | HttpMethod::Head) => {
                match std::str::from_utf8(bytes) {
                    Ok(s) if !s.trim().is_empty() => RequestBody::Json(s.to_string()),
                    _ => RequestBody::None,
                }
            }
            _ => RequestBody::None,
        };

        let api_req = ApiRequest {
            protocol: step.request.protocol,
            method,
            url: step.request.url.clone(),
            params: Vec::new(),
            headers: step.request.headers.clone(),
            auth: step.request.auth_config.clone(),
            inline_secret: None,
            body,
            env_variables: env.clone(),
            timeout,
            accept_invalid_certs,
            follow_redirects: true,
            proxy_url: proxy_url.clone(),
        };

        match client.execute(api_req).await {
            Ok(resp) => {
                total_ms += resp.timings.total_ms;
                let assertions = evaluate_assertions(&resp, &step.assertions);
                let extracted_vars = apply_extractors(&resp, &step.extractors, &mut env);
                reports.push(RunnerStepReport {
                    name: step.request.name.clone(),
                    method: step.request.method.clone(),
                    url: step.request.url.clone(),
                    status_code: Some(resp.status_code),
                    duration_ms: resp.timings.total_ms,
                    error: None,
                    assertions,
                    extracted_vars,
                });
            }
            Err(err) => {
                reports.push(RunnerStepReport {
                    name: step.request.name.clone(),
                    method: step.request.method.clone(),
                    url: step.request.url.clone(),
                    status_code: None,
                    duration_ms: 0.0,
                    error: Some(err.to_string()),
                    assertions: Vec::new(),
                    extracted_vars: Vec::new(),
                });
            }
        }
    }

    CollectionRunReport {
        steps: reports,
        total_duration_ms: total_ms,
        final_env: env,
    }
}

/// Helper to summarize an `ApiResponse` into a single status line.
pub fn response_summary_line(resp: &ApiResponse) -> String {
    format!(
        "{} {} · {:.0} ms · {} B",
        resp.status_code, resp.status_text, resp.timings.total_ms, resp.size_bytes
    )
}
