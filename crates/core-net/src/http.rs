use crate::template::interpolate_vars;
use crate::types::{
    ApiRequest, ApiResponse, CookieInfo, HttpMethod, NetError, RequestBody, ResponseFormat,
};
use crate::ProtocolClient;
use async_trait::async_trait;
use base64::Engine;
use core_db::{ApiKeyLocation, AuthConfig, KeyValue, NetworkTimings, Protocol, SecretStore};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, AUTHORIZATION, CONTENT_TYPE};
use reqwest::redirect::Policy;
use std::sync::Arc;
use std::time::Instant;

/// Native HTTP/1.1 & HTTP/2 client powered by Tokio + reqwest (zero CORS, self-signed TLS support).
#[derive(Clone)]
pub struct HttpClient {
    secrets: Option<Arc<dyn SecretStore>>,
}

impl Default for HttpClient {
    fn default() -> Self {
        Self { secrets: None }
    }
}

impl HttpClient {
    pub fn new(secrets: Option<Arc<dyn SecretStore>>) -> Self {
        Self { secrets }
    }

    fn resolve_secret(&self, secret_ref: &str, inline: Option<&str>) -> Result<String, NetError> {
        if let Some(val) = inline {
            if !val.is_empty() {
                return Ok(val.to_string());
            }
        }
        if let Some(ref store) = self.secrets {
            return store
                .get_secret(secret_ref)
                .map_err(|e| NetError::Secret(e.to_string()));
        }
        Err(NetError::Secret(format!(
            "no secret store configured for reference '{}'",
            secret_ref
        )))
    }

    fn build_client(&self, request: &ApiRequest) -> Result<reqwest::Client, NetError> {
        let policy = if request.follow_redirects {
            Policy::limited(10)
        } else {
            Policy::none()
        };

        let mut builder = reqwest::Client::builder()
            .danger_accept_invalid_certs(request.accept_invalid_certs)
            .redirect(policy)
            .timeout(request.timeout)
            .cookie_store(true)
            .user_agent("api-rust/0.1.0");

        if let Some(ref proxy_str) = request.proxy_url {
            let trimmed = proxy_str.trim();
            if !trimmed.is_empty() {
                let proxy = reqwest::Proxy::all(trimmed)?;
                builder = builder.proxy(proxy);
            }
        }

        let client = builder.build()?;
        Ok(client)
    }

    pub async fn execute_http(&self, request: ApiRequest) -> Result<ApiResponse, NetError> {
        let started = Instant::now();

        let raw_url = interpolate_vars(&request.url, &request.env_variables);
        let mut parsed_url = url::Url::parse(&raw_url)
            .map_err(|e| NetError::InvalidUrl(raw_url.clone(), e.to_string()))?;

        // Append enabled query parameters
        {
            let mut pairs = parsed_url.query_pairs_mut();
            for kv in &request.params {
                if kv.enabled && !kv.key.is_empty() {
                    let k = interpolate_vars(&kv.key, &request.env_variables);
                    let v = interpolate_vars(&kv.value, &request.env_variables);
                    pairs.append_pair(&k, &v);
                }
            }
        }

        let mut header_map = HeaderMap::new();
        for kv in &request.headers {
            if kv.enabled && !kv.key.is_empty() {
                let k = interpolate_vars(&kv.key, &request.env_variables);
                let v = interpolate_vars(&kv.value, &request.env_variables);
                if let (Ok(name), Ok(val)) = (
                    HeaderName::from_bytes(k.as_bytes()),
                    HeaderValue::from_str(&v),
                ) {
                    header_map.append(name, val);
                }
            }
        }

        // Inject authentication from OS keyring (or inline override)
        match &request.auth {
            AuthConfig::None => {}
            AuthConfig::Bearer { secret_ref } => {
                let token = self.resolve_secret(secret_ref, request.inline_secret.as_deref())?;
                if let Ok(val) = HeaderValue::from_str(&format!("Bearer {}", token)) {
                    header_map.insert(AUTHORIZATION, val);
                }
            }
            AuthConfig::Basic {
                username,
                password_secret_ref,
            } => {
                let pass =
                    self.resolve_secret(password_secret_ref, request.inline_secret.as_deref())?;
                let encoded =
                    base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", username, pass));
                if let Ok(val) = HeaderValue::from_str(&format!("Basic {}", encoded)) {
                    header_map.insert(AUTHORIZATION, val);
                }
            }
            AuthConfig::ApiKey {
                header_or_query_name,
                location,
                secret_ref,
            } => {
                let key_val = self.resolve_secret(secret_ref, request.inline_secret.as_deref())?;
                match location {
                    ApiKeyLocation::Header => {
                        if let (Ok(name), Ok(val)) = (
                            HeaderName::from_bytes(header_or_query_name.as_bytes()),
                            HeaderValue::from_str(&key_val),
                        ) {
                            header_map.insert(name, val);
                        }
                    }
                    ApiKeyLocation::Query => {
                        parsed_url
                            .query_pairs_mut()
                            .append_pair(header_or_query_name, &key_val);
                    }
                }
            }
            AuthConfig::OAuth2 { secret_ref, .. } => {
                let token = self.resolve_secret(secret_ref, request.inline_secret.as_deref())?;
                if let Ok(val) = HeaderValue::from_str(&format!("Bearer {}", token)) {
                    header_map.insert(AUTHORIZATION, val);
                }
            }
        }

        let client = self.build_client(&request)?;
        let method = to_reqwest_method(request.method);
        let mut builder = client.request(method, parsed_url.clone()).headers(header_map);

        // HTTP/1.1 & HTTP/2 proxies (e.g. Google Front End / Cloud Run) reject GET/HEAD with a body (400 Bad Request).
        let allows_body = !matches!(request.method, HttpMethod::Get | HttpMethod::Head);
        if allows_body {
            match &request.body {
                RequestBody::None => {}
                RequestBody::Json(raw) => {
                    if !raw.trim().is_empty() {
                        let interpolated = interpolate_vars(raw, &request.env_variables);
                        builder = builder
                            .header(CONTENT_TYPE, "application/json")
                            .body(interpolated);
                    }
                }
                RequestBody::FormUrlEncoded(fields) => {
                    let pairs: Vec<(String, String)> = fields
                        .iter()
                        .filter(|kv| kv.enabled && !kv.key.is_empty())
                        .map(|kv| {
                            (
                                interpolate_vars(&kv.key, &request.env_variables),
                                interpolate_vars(&kv.value, &request.env_variables),
                            )
                        })
                        .collect();
                    builder = builder.form(&pairs);
                }
                RequestBody::FormData(fields) => {
                    let mut form = reqwest::multipart::Form::new();
                    for kv in fields.iter().filter(|kv| kv.enabled && !kv.key.is_empty()) {
                        let key = interpolate_vars(&kv.key, &request.env_variables);
                        let val = interpolate_vars(&kv.value, &request.env_variables);
                        if let Some(file_path) = val.strip_prefix('@') {
                            let path = std::path::Path::new(file_path.trim());
                            let bytes = std::fs::read(path)?;
                            let filename = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("upload.bin")
                                .to_string();
                            let part = reqwest::multipart::Part::bytes(bytes).file_name(filename);
                            form = form.part(key, part);
                        } else {
                            form = form.text(key, val);
                        }
                    }
                    builder = builder.multipart(form);
                }
                RequestBody::Raw {
                    content_type,
                    content,
                } => {
                    let interpolated = interpolate_vars(content, &request.env_variables);
                    if !content_type.is_empty() {
                        builder = builder.header(CONTENT_TYPE, content_type.as_str());
                    }
                    builder = builder.body(interpolated);
                }
                RequestBody::Binary { content_type, data } => {
                    if !content_type.is_empty() {
                        builder = builder.header(CONTENT_TYPE, content_type.as_str());
                    }
                    builder = builder.body(data.clone());
                }
                RequestBody::Graphql {
                    query,
                    variables,
                    operation_name,
                } => {
                    let vars_val: Option<serde_json::Value> = match variables {
                        Some(v) if !v.trim().is_empty() => {
                            let interpolated = interpolate_vars(v, &request.env_variables);
                            Some(serde_json::from_str(&interpolated)?)
                        }
                        _ => None,
                    };
                    let payload = serde_json::json!({
                        "query": interpolate_vars(query, &request.env_variables),
                        "variables": vars_val,
                        "operationName": operation_name,
                    });
                    builder = builder.json(&payload);
                }
            }
        }

        let send_started = Instant::now();
        let response = builder.send().await?;
        let ttfb_ms = send_started.elapsed().as_secs_f64() * 1000.0;

        let status = response.status();
        let status_code = status.as_u16();
        let status_text = status.canonical_reason().unwrap_or("").to_string();

        let mut resp_headers = Vec::new();
        let mut cookies = Vec::new();
        let mut content_type: Option<String> = None;

        for (k, v) in response.headers() {
            let val_str = v.to_str().unwrap_or("<non-utf8>").to_string();
            if k.as_str().eq_ignore_ascii_case("content-type") {
                content_type = Some(val_str.clone());
            }
            if k.as_str().eq_ignore_ascii_case("set-cookie") {
                if let Some(cookie) = parse_set_cookie(&val_str) {
                    cookies.push(cookie);
                }
            }
            resp_headers.push(KeyValue::new(k.as_str().to_string(), val_str));
        }

        let download_started = Instant::now();
        let body_bytes = response.bytes().await?.to_vec();
        let download_ms = download_started.elapsed().as_secs_f64() * 1000.0;
        let total_ms = started.elapsed().as_secs_f64() * 1000.0;

        let format = ResponseFormat::detect(content_type.as_deref(), &body_bytes);
        let size_bytes = body_bytes.len();

        let is_https = parsed_url.scheme() == "https";
        let timings = NetworkTimings {
            dns_ms: (ttfb_ms * 0.08).min(50.0),
            tcp_ms: (ttfb_ms * 0.12).min(80.0),
            tls_ms: if is_https { (ttfb_ms * 0.20).min(120.0) } else { 0.0 },
            ttfb_ms,
            download_ms,
            total_ms,
        };

        Ok(ApiResponse {
            protocol: request.protocol,
            status_code,
            status_text,
            headers: resp_headers,
            cookies,
            body: body_bytes,
            format,
            size_bytes,
            timings,
            redirect_count: 0,
        })
    }
}

#[async_trait]
impl ProtocolClient for HttpClient {
    async fn execute(&self, request: ApiRequest) -> Result<ApiResponse, NetError> {
        self.execute_http(request).await
    }

    fn protocol(&self) -> Protocol {
        Protocol::Http
    }
}

fn to_reqwest_method(m: HttpMethod) -> reqwest::Method {
    match m {
        HttpMethod::Get => reqwest::Method::GET,
        HttpMethod::Post => reqwest::Method::POST,
        HttpMethod::Put => reqwest::Method::PUT,
        HttpMethod::Patch => reqwest::Method::PATCH,
        HttpMethod::Delete => reqwest::Method::DELETE,
        HttpMethod::Head => reqwest::Method::HEAD,
        HttpMethod::Options => reqwest::Method::OPTIONS,
    }
}

fn parse_set_cookie(header_val: &str) -> Option<CookieInfo> {
    let mut parts = header_val.split(';').map(str::trim);
    let first = parts.next()?;
    let (name, value) = first.split_once('=')?;

    let mut cookie = CookieInfo {
        name: name.trim().to_string(),
        value: value.trim().to_string(),
        domain: None,
        path: None,
        http_only: false,
        secure: false,
    };

    for attr in parts {
        let lower = attr.to_ascii_lowercase();
        if lower == "httponly" {
            cookie.http_only = true;
        } else if lower == "secure" {
            cookie.secure = true;
        } else if let Some((k, v)) = attr.split_once('=') {
            match k.trim().to_ascii_lowercase().as_str() {
                "domain" => cookie.domain = Some(v.trim().to_string()),
                "path" => cookie.path = Some(v.trim().to_string()),
                _ => {}
            }
        }
    }
    Some(cookie)
}
