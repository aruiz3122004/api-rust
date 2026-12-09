use crate::native_format::ExportError;
use chrono::Utc;
use core_db::{AuthConfig, Collection, Protocol, SavedRequest};
use serde::Deserialize;
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Debug, Deserialize)]
struct OpenApiSpec {
    info: OpenApiInfo,
    #[serde(default)]
    servers: Vec<OpenApiServer>,
    #[serde(default)]
    paths: BTreeMap<String, BTreeMap<String, OpenApiOperation>>,
}

#[derive(Debug, Deserialize)]
struct OpenApiInfo {
    title: String,
}

#[derive(Debug, Deserialize)]
struct OpenApiServer {
    url: String,
}

#[derive(Debug, Deserialize)]
struct OpenApiOperation {
    summary: Option<String>,
    #[serde(rename = "operationId")]
    operation_id: Option<String>,
}

const HTTP_METHODS: &[&str] = &["get", "post", "put", "patch", "delete", "head", "options"];

/// Import an OpenAPI 3.x specification (JSON or YAML) into a native `Collection` and `SavedRequest` list.
pub fn import_openapi(raw: &str) -> Result<(Collection, Vec<SavedRequest>), ExportError> {
    let spec: OpenApiSpec = if raw.trim_start().starts_with('{') {
        serde_json::from_str(raw)?
    } else {
        serde_yaml::from_str(raw)?
    };

    let now = Utc::now().timestamp();
    let collection_id = Uuid::new_v4().to_string();
    let base_url = spec
        .servers
        .first()
        .map(|s| s.url.trim_end_matches('/').to_string())
        .unwrap_or_else(|| "http://localhost:8080".to_string());

    let collection = Collection {
        id: collection_id.clone(),
        name: spec.info.title,
        created_at: now,
    };

    let mut requests = Vec::new();
    for (path, ops) in &spec.paths {
        for (method, op) in ops {
            let m_lower = method.to_ascii_lowercase();
            if !HTTP_METHODS.contains(&m_lower.as_str()) {
                continue;
            }
            let method_upper = m_lower.to_ascii_uppercase();
            let name = op
                .summary
                .clone()
                .or_else(|| op.operation_id.clone())
                .unwrap_or_else(|| format!("{} {}", method_upper, path));

            requests.push(SavedRequest {
                id: Uuid::new_v4().to_string(),
                collection_id: Some(collection_id.clone()),
                name,
                protocol: Protocol::Http,
                method: method_upper,
                url: format!("{}{}", base_url, path),
                headers: Vec::new(),
                auth_config: AuthConfig::None,
                body: None,
                updated_at: now,
            });
        }
    }

    Ok((collection, requests))
}
