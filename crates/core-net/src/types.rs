use core_db::{AuthConfig, KeyValue, NetworkTimings, Protocol};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum NetError {
    #[error("invalid URL '{0}': {1}")]
    InvalidUrl(String, String),
    #[error("unsupported protocol for this client: {0}")]
    UnsupportedProtocol(String),
    #[error("http client error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("websocket error: {0}")]
    WebSocket(String),
    #[error("grpc error: {0}")]
    Grpc(String),
    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),
    #[error("secret resolution error: {0}")]
    Secret(String),
    #[error("request timed out after {0} ms")]
    Timeout(u64),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HttpMethod {
    Get,
    Post,
    Put,
    Patch,
    Delete,
    Head,
    Options,
}

impl HttpMethod {
    pub fn as_str(&self) -> &'static str {
        match self {
            HttpMethod::Get => "GET",
            HttpMethod::Post => "POST",
            HttpMethod::Put => "PUT",
            HttpMethod::Patch => "PATCH",
            HttpMethod::Delete => "DELETE",
            HttpMethod::Head => "HEAD",
            HttpMethod::Options => "OPTIONS",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_uppercase().as_str() {
            "POST" => HttpMethod::Post,
            "PUT" => HttpMethod::Put,
            "PATCH" => HttpMethod::Patch,
            "DELETE" => HttpMethod::Delete,
            "HEAD" => HttpMethod::Head,
            "OPTIONS" => HttpMethod::Options,
            _ => HttpMethod::Get,
        }
    }

    pub fn all() -> &'static [HttpMethod] {
        &[
            HttpMethod::Get,
            HttpMethod::Post,
            HttpMethod::Put,
            HttpMethod::Patch,
            HttpMethod::Delete,
            HttpMethod::Head,
            HttpMethod::Options,
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RequestBody {
    #[default]
    None,
    Json(String),
    FormUrlEncoded(Vec<KeyValue>),
    FormData(Vec<KeyValue>),
    Raw {
        content_type: String,
        content: String,
    },
    Binary {
        content_type: String,
        data: Vec<u8>,
    },
    Graphql {
        query: String,
        variables: Option<String>,
        operation_name: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CookieInfo {
    pub name: String,
    pub value: String,
    pub domain: Option<String>,
    pub path: Option<String>,
    pub http_only: bool,
    pub secure: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResponseFormat {
    Json,
    Xml,
    Html,
    Text,
    EventStream,
    Binary,
}

impl ResponseFormat {
    pub fn label(&self) -> &'static str {
        match self {
            ResponseFormat::Json => "JSON",
            ResponseFormat::Xml => "XML",
            ResponseFormat::Html => "HTML",
            ResponseFormat::Text => "TEXT",
            ResponseFormat::EventStream => "SSE",
            ResponseFormat::Binary => "BIN",
        }
    }

    pub fn detect(content_type: Option<&str>, body: &[u8]) -> Self {
        if let Some(ct) = content_type {
            let ct = ct.to_ascii_lowercase();
            if ct.contains("json") {
                return ResponseFormat::Json;
            }
            if ct.contains("event-stream") {
                return ResponseFormat::EventStream;
            }
            if ct.contains("html") {
                return ResponseFormat::Html;
            }
            if ct.contains("xml") {
                return ResponseFormat::Xml;
            }
            if ct.starts_with("text/") {
                return ResponseFormat::Text;
            }
            if ct.starts_with("image/") || ct.starts_with("application/octet-stream") {
                return ResponseFormat::Binary;
            }
        }
        if let Ok(text) = std::str::from_utf8(body) {
            let trimmed = text.trim_start();
            if (trimmed.starts_with('{') || trimmed.starts_with('['))
                && serde_json::from_str::<serde_json::Value>(trimmed).is_ok()
            {
                return ResponseFormat::Json;
            }
            if trimmed.starts_with("<!DOCTYPE html") || trimmed.starts_with("<html") {
                return ResponseFormat::Html;
            }
            if trimmed.starts_with("<?xml") || trimmed.starts_with('<') {
                return ResponseFormat::Xml;
            }
            ResponseFormat::Text
        } else {
            ResponseFormat::Binary
        }
    }
}

/// Unified multi-protocol request structure passed to `ProtocolClient::execute`.
#[derive(Debug, Clone)]
pub struct ApiRequest {
    pub protocol: Protocol,
    pub method: HttpMethod,
    pub url: String,
    pub params: Vec<KeyValue>,
    pub headers: Vec<KeyValue>,
    pub auth: AuthConfig,
    /// Optional inline secret override (used when testing before saving to keyring).
    pub inline_secret: Option<String>,
    pub body: RequestBody,
    pub env_variables: BTreeMap<String, String>,
    pub timeout: Duration,
    /// Allow self-signed TLS certificates (essential for local dev APIs).
    pub accept_invalid_certs: bool,
    pub follow_redirects: bool,
    /// Optional HTTP/HTTPS/SOCKS proxy URL (e.g. `http://127.0.0.1:8888`).
    pub proxy_url: Option<String>,
}

impl Default for ApiRequest {
    fn default() -> Self {
        Self {
            protocol: Protocol::Http,
            method: HttpMethod::Get,
            url: String::new(),
            params: Vec::new(),
            headers: Vec::new(),
            auth: AuthConfig::None,
            inline_secret: None,
            body: RequestBody::None,
            env_variables: BTreeMap::new(),
            timeout: Duration::from_secs(30),
            accept_invalid_certs: true,
            follow_redirects: true,
            proxy_url: None,
        }
    }
}

/// Unified multi-protocol response structure.
#[derive(Debug, Clone)]
pub struct ApiResponse {
    pub protocol: Protocol,
    pub status_code: u16,
    pub status_text: String,
    pub headers: Vec<KeyValue>,
    pub cookies: Vec<CookieInfo>,
    pub body: Vec<u8>,
    pub format: ResponseFormat,
    pub size_bytes: usize,
    pub timings: NetworkTimings,
    pub redirect_count: usize,
}

impl ApiResponse {
    /// Return a pretty-printed UTF-8 representation of the body when possible.
    pub fn pretty_body(&self) -> String {
        if self.body.is_empty() {
            return String::new();
        }
        match std::str::from_utf8(&self.body) {
            Ok(text) => {
                if self.format == ResponseFormat::Json {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(text) {
                        if let Ok(pretty) = serde_json::to_string_pretty(&val) {
                            return pretty;
                        }
                    }
                }
                text.to_string()
            }
            Err(_) => format!("<Binary payload: {} bytes>", self.body.len()),
        }
    }
}
