use crate::native_format::ExportError;
use chrono::Utc;
use core_db::{AuthConfig, KeyValue, Protocol, SavedRequest};
use uuid::Uuid;

/// Export a `SavedRequest` as a POSIX-compatible `curl` command.
pub fn to_curl(req: &SavedRequest) -> String {
    let mut parts = vec![format!("curl -X {}", req.method.to_ascii_uppercase())];
    parts.push(format!("'{}'", escape_single_quotes(&req.url)));

    for header in req.headers.iter().filter(|h| h.enabled && !h.key.is_empty()) {
        parts.push(format!(
            "-H '{}: {}'",
            escape_single_quotes(&header.key),
            escape_single_quotes(&header.value)
        ));
    }

    if let Some(body) = &req.body {
        if let Ok(text) = std::str::from_utf8(body) {
            if !text.is_empty() {
                parts.push(format!("--data-raw '{}'", escape_single_quotes(text)));
            }
        }
    }

    parts.join(" \\\n  ")
}

/// Parse a `curl` command string into a `SavedRequest`.
pub fn from_curl(command: &str) -> Result<SavedRequest, ExportError> {
    let tokens = tokenize_shell(command);
    if tokens.is_empty() {
        return Err(ExportError::InvalidFormat("empty curl command".into()));
    }

    let mut method: Option<String> = None;
    let mut url: Option<String> = None;
    let mut headers: Vec<KeyValue> = Vec::new();
    let mut body: Option<Vec<u8>> = None;

    let mut i = 0;
    while i < tokens.len() {
        let tok = &tokens[i];
        if i == 0 && tok.eq_ignore_ascii_case("curl") {
            i += 1;
            continue;
        }
        match tok.as_str() {
            "-X" | "--request" => {
                if let Some(m) = tokens.get(i + 1) {
                    method = Some(m.to_ascii_uppercase());
                    i += 2;
                    continue;
                }
            }
            "-H" | "--header" => {
                if let Some(h) = tokens.get(i + 1) {
                    if let Some((k, v)) = h.split_once(':') {
                        headers.push(KeyValue::new(k.trim(), v.trim()));
                    }
                    i += 2;
                    continue;
                }
            }
            "-d" | "--data" | "--data-raw" | "--data-binary" => {
                if let Some(d) = tokens.get(i + 1) {
                    body = Some(d.as_bytes().to_vec());
                    if method.is_none() {
                        method = Some("POST".to_string());
                    }
                    i += 2;
                    continue;
                }
            }
            s if s.starts_with("http://") || s.starts_with("https://") => {
                url = Some(s.to_string());
            }
            _ => {}
        }
        i += 1;
    }

    let url = url.ok_or_else(|| ExportError::InvalidFormat("no URL found in curl command".into()))?;
    let method = method.unwrap_or_else(|| "GET".to_string());

    Ok(SavedRequest {
        id: Uuid::new_v4().to_string(),
        collection_id: None,
        name: format!("{} {}", method, url),
        protocol: Protocol::Http,
        method,
        url,
        headers,
        auth_config: AuthConfig::None,
        body,
        updated_at: Utc::now().timestamp(),
    })
}

fn escape_single_quotes(input: &str) -> String {
    input.replace('\'', "'\"'\"'")
}

fn tokenize_shell(input: &str) -> Vec<String> {
    let cleaned = input.replace("\\\r\n", " ").replace("\\\n", " ");
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = cleaned.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '\\' if in_double => {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            c if c.is_whitespace() && !in_single && !in_double => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            other => current.push(other),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}
