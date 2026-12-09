use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Supported protocols in the local API client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    Http,
    Graphql,
    Ws,
    Sse,
    Grpc,
}

impl Protocol {
    pub fn as_str(&self) -> &'static str {
        match self {
            Protocol::Http => "http",
            Protocol::Graphql => "graphql",
            Protocol::Ws => "ws",
            Protocol::Sse => "sse",
            Protocol::Grpc => "grpc",
        }
    }

    pub fn display_label(&self) -> &'static str {
        match self {
            Protocol::Http => "HTTP",
            Protocol::Graphql => "GraphQL",
            Protocol::Ws => "WebSocket",
            Protocol::Sse => "SSE",
            Protocol::Grpc => "gRPC",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "graphql" | "gql" => Protocol::Graphql,
            "ws" | "websocket" | "wss" => Protocol::Ws,
            "sse" | "eventsource" => Protocol::Sse,
            "grpc" => Protocol::Grpc,
            _ => Protocol::Http,
        }
    }

    pub fn all() -> &'static [Protocol] {
        &[
            Protocol::Http,
            Protocol::Graphql,
            Protocol::Ws,
            Protocol::Sse,
            Protocol::Grpc,
        ]
    }
}

/// Key-value pair used for headers and query parameters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyValue {
    pub key: String,
    pub value: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

impl KeyValue {
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            value: value.into(),
            enabled: true,
        }
    }
}

/// Auth configuration stored in SQLite.
/// IMPORTANT: Never stores plaintext secrets — only `secret_ref` keys resolved via `keyring-rs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AuthConfig {
    #[default]
    None,
    Bearer {
        /// Reference key in OS keyring (never the raw token).
        secret_ref: String,
    },
    Basic {
        username: String,
        /// Reference key in OS keyring for the password.
        password_secret_ref: String,
    },
    ApiKey {
        header_or_query_name: String,
        /// Where to place the API key: "header" or "query".
        location: ApiKeyLocation,
        /// Reference key in OS keyring.
        secret_ref: String,
    },
    OAuth2 {
        token_url: String,
        client_id: String,
        /// Reference key in OS keyring for client_secret or access_token.
        secret_ref: String,
        scope: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApiKeyLocation {
    Header,
    Query,
}

/// Detailed network timing metrics (in milliseconds).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct NetworkTimings {
    pub dns_ms: f64,
    pub tcp_ms: f64,
    pub tls_ms: f64,
    pub ttfb_ms: f64,
    pub download_ms: f64,
    pub total_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collection {
    pub id: String,
    pub name: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Environment {
    pub id: String,
    pub name: String,
    /// Non-sensitive variables only (`{{key}}` -> value).
    pub variables: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedRequest {
    pub id: String,
    pub collection_id: Option<String>,
    pub name: String,
    pub protocol: Protocol,
    pub method: String,
    pub url: String,
    pub headers: Vec<KeyValue>,
    pub auth_config: AuthConfig,
    pub body: Option<Vec<u8>>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: String,
    pub protocol: Protocol,
    pub method: String,
    pub url: String,
    pub status_code: Option<i32>,
    pub duration_ms: Option<i64>,
    pub timings: Option<NetworkTimings>,
    pub response_size_bytes: Option<i64>,
    pub response_headers: Vec<KeyValue>,
    /// Uncompressed body bytes (compressed transparently with Zstd in SQLite).
    pub response_body: Option<Vec<u8>>,
    pub executed_at: i64,
}

/// Filter options for paginated history queries.
#[derive(Debug, Clone, Default)]
pub struct HistoryFilter {
    pub search: Option<String>,
    pub method: Option<String>,
    pub protocol: Option<Protocol>,
    pub status_min: Option<i32>,
    pub status_max: Option<i32>,
    pub from_ts: Option<i64>,
    pub to_ts: Option<i64>,
    pub page: usize,
    pub page_size: usize,
}

impl HistoryFilter {
    pub fn with_default_pagination() -> Self {
        Self {
            page: 0,
            page_size: 30,
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone)]
pub struct HistoryPage {
    pub items: Vec<HistoryEntry>,
    pub total_count: usize,
    pub page: usize,
    pub page_size: usize,
}

/// Lightweight suggestion returned by FTS5 autocomplete (< 2 ms).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrlSuggestion {
    pub url: String,
    pub method: String,
    pub protocol: Protocol,
    pub last_status: Option<i32>,
}
