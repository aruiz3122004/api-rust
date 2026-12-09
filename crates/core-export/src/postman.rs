use crate::native_format::ExportError;
use chrono::Utc;
use core_db::{AuthConfig, Collection, KeyValue, Protocol, SavedRequest};
use serde::Deserialize;
use uuid::Uuid;

#[derive(Debug, Deserialize)]
struct PostmanCollection {
    info: PostmanInfo,
    #[serde(default)]
    item: Vec<PostmanItem>,
}

#[derive(Debug, Deserialize)]
struct PostmanInfo {
    name: String,
}

#[derive(Debug, Deserialize)]
struct PostmanItem {
    name: String,
    #[serde(default)]
    item: Vec<PostmanItem>,
    request: Option<PostmanRequest>,
}

#[derive(Debug, Deserialize)]
struct PostmanRequest {
    method: Option<String>,
    #[serde(default)]
    header: Vec<PostmanHeader>,
    url: Option<PostmanUrl>,
    body: Option<PostmanBody>,
}

#[derive(Debug, Deserialize)]
struct PostmanHeader {
    key: String,
    value: String,
    #[serde(default)]
    disabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum PostmanUrl {
    Raw(String),
    Object { raw: Option<String> },
}

#[derive(Debug, Deserialize)]
struct PostmanBody {
    raw: Option<String>,
}

/// Import a Postman Collection v2.1 JSON string into a native `Collection` and `SavedRequest` list.
pub fn import_postman_json(raw_json: &str) -> Result<(Collection, Vec<SavedRequest>), ExportError> {
    let parsed: PostmanCollection = serde_json::from_str(raw_json)?;
    let now = Utc::now().timestamp();
    let collection_id = Uuid::new_v4().to_string();

    let collection = Collection {
        id: collection_id.clone(),
        name: parsed.info.name,
        created_at: now,
    };

    let mut requests = Vec::new();
    collect_items(&parsed.item, &collection_id, now, &mut requests);
    Ok((collection, requests))
}

fn collect_items(
    items: &[PostmanItem],
    collection_id: &str,
    now: i64,
    out: &mut Vec<SavedRequest>,
) {
    for item in items {
        if let Some(ref req) = item.request {
            let url = match &req.url {
                Some(PostmanUrl::Raw(u)) => u.clone(),
                Some(PostmanUrl::Object { raw }) => raw.clone().unwrap_or_default(),
                None => String::new(),
            };
            let method = req
                .method
                .clone()
                .unwrap_or_else(|| "GET".to_string())
                .to_ascii_uppercase();
            let headers = req
                .header
                .iter()
                .map(|h| KeyValue {
                    key: h.key.clone(),
                    value: h.value.clone(),
                    enabled: !h.disabled,
                })
                .collect();
            let body = req
                .body
                .as_ref()
                .and_then(|b| b.raw.as_ref())
                .map(|s| s.as_bytes().to_vec());

            out.push(SavedRequest {
                id: Uuid::new_v4().to_string(),
                collection_id: Some(collection_id.to_string()),
                name: item.name.clone(),
                protocol: Protocol::Http,
                method,
                url,
                headers,
                auth_config: AuthConfig::None,
                body,
                updated_at: now,
            });
        }
        if !item.item.is_empty() {
            collect_items(&item.item, collection_id, now, out);
        }
    }
}
