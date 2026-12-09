use crate::template::interpolate_vars;
use crate::types::{ApiRequest, ApiResponse, NetError, ResponseFormat};
use crate::ProtocolClient;
use async_trait::async_trait;
use core_db::{KeyValue, NetworkTimings, Protocol};
use futures_util::StreamExt;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
    pub id: Option<String>,
}

/// Server-Sent Events (SSE) client built on Tokio + reqwest streaming.
#[derive(Clone, Default)]
pub struct SseClient;

impl SseClient {
    pub fn new() -> Self {
        Self
    }

    /// Connect to an SSE endpoint and forward parsed events into a `flume::Receiver`.
    pub async fn stream_events(
        &self,
        url: &str,
        accept_invalid_certs: bool,
    ) -> Result<flume::Receiver<SseEvent>, NetError> {
        let client = reqwest::Client::builder()
            .danger_accept_invalid_certs(accept_invalid_certs)
            .build()?;

        let response = client
            .get(url)
            .header("Accept", "text/event-stream")
            .send()
            .await?;

        let (tx, rx) = flume::unbounded();
        let mut stream = response.bytes_stream();

        tokio::spawn(async move {
            let mut buffer = String::new();
            while let Some(chunk) = stream.next().await {
                if let Ok(bytes) = chunk {
                    buffer.push_str(&String::from_utf8_lossy(&bytes));
                    while let Some(pos) = buffer.find("\n\n") {
                        let block = buffer[..pos].to_string();
                        buffer.drain(..pos + 2);
                        if let Some(ev) = parse_sse_block(&block) {
                            if tx.send(ev).is_err() {
                                return;
                            }
                        }
                    }
                } else {
                    break;
                }
            }
        });

        Ok(rx)
    }
}

#[async_trait]
impl ProtocolClient for SseClient {
    /// Connects to an SSE stream and captures incoming events for a bounded window (up to 3s or 20 events).
    async fn execute(&self, request: ApiRequest) -> Result<ApiResponse, NetError> {
        let started = Instant::now();
        let url = interpolate_vars(&request.url, &request.env_variables);

        let client = reqwest::Client::builder()
            .danger_accept_invalid_certs(request.accept_invalid_certs)
            .timeout(request.timeout)
            .build()?;

        let mut req_builder = client.get(&url).header("Accept", "text/event-stream");
        for kv in &request.headers {
            if kv.enabled && !kv.key.is_empty() {
                req_builder = req_builder.header(kv.key.as_str(), kv.value.as_str());
            }
        }

        let response = req_builder.send().await?;
        let ttfb_ms = started.elapsed().as_secs_f64() * 1000.0;
        let status = response.status();
        let headers: Vec<KeyValue> = response
            .headers()
            .iter()
            .map(|(k, v)| KeyValue::new(k.as_str(), v.to_str().unwrap_or("")))
            .collect();

        let mut stream = response.bytes_stream();
        let mut collected = String::new();
        let deadline = Instant::now() + Duration::from_secs(3);

        while Instant::now() < deadline && collected.len() < 256 * 1024 {
            match tokio::time::timeout(Duration::from_millis(500), stream.next()).await {
                Ok(Some(Ok(chunk))) => {
                    collected.push_str(&String::from_utf8_lossy(&chunk));
                }
                _ => break,
            }
        }

        let body = collected.into_bytes();
        let total_ms = started.elapsed().as_secs_f64() * 1000.0;

        Ok(ApiResponse {
            protocol: Protocol::Sse,
            status_code: status.as_u16(),
            status_text: status.canonical_reason().unwrap_or("OK").to_string(),
            headers,
            cookies: Vec::new(),
            size_bytes: body.len(),
            body,
            format: ResponseFormat::EventStream,
            timings: NetworkTimings {
                dns_ms: 0.0,
                tcp_ms: 0.0,
                tls_ms: 0.0,
                ttfb_ms,
                download_ms: (total_ms - ttfb_ms).max(0.0),
                total_ms,
            },
            redirect_count: 0,
        })
    }

    fn protocol(&self) -> Protocol {
        Protocol::Sse
    }
}

pub fn parse_sse_block(block: &str) -> Option<SseEvent> {
    let mut event = None;
    let mut id = None;
    let mut data_lines = Vec::new();

    for line in block.lines() {
        let line = line.trim_end_matches('\r');
        if line.starts_with(':') || line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("event:") {
            event = Some(rest.trim().to_string());
        } else if let Some(rest) = line.strip_prefix("id:") {
            id = Some(rest.trim().to_string());
        } else if let Some(rest) = line.strip_prefix("data:") {
            data_lines.push(rest.trim_start().to_string());
        }
    }

    if data_lines.is_empty() && event.is_none() {
        None
    } else {
        Some(SseEvent {
            event,
            data: data_lines.join("\n"),
            id,
        })
    }
}
