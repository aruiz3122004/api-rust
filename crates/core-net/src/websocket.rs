use crate::template::interpolate_vars;
use crate::types::{ApiRequest, ApiResponse, NetError, RequestBody, ResponseFormat};
use crate::ProtocolClient;
use async_trait::async_trait;
use chrono::Utc;
use core_db::{KeyValue, NetworkTimings, Protocol};
use futures_util::{SinkExt, StreamExt};
use std::time::Instant;
use tokio_tungstenite::tungstenite::Message;

#[derive(Debug, Clone)]
pub enum WsDirection {
    Sent,
    Received,
    System,
}

#[derive(Debug, Clone)]
pub struct WsLogMessage {
    pub timestamp: i64,
    pub direction: WsDirection,
    pub payload: String,
}

/// Live bidirectional WebSocket session handle using `flume` channels.
pub struct WebSocketSession {
    pub tx_outgoing: flume::Sender<String>,
    pub rx_incoming: flume::Receiver<WsLogMessage>,
}

/// WebSocket client powered by `tokio-tungstenite`.
#[derive(Clone, Default)]
pub struct WebSocketClient;

impl WebSocketClient {
    pub fn new() -> Self {
        Self
    }

    /// Open a persistent bidirectional WebSocket connection for live messaging.
    pub async fn connect_live(&self, url: &str) -> Result<WebSocketSession, NetError> {
        let (ws_stream, _) = tokio_tungstenite::connect_async(url)
            .await
            .map_err(|e| NetError::WebSocket(e.to_string()))?;

        let (mut write, mut read) = ws_stream.split();
        let (tx_out, rx_out) = flume::unbounded::<String>();
        let (tx_in, rx_in) = flume::unbounded::<WsLogMessage>();

        let _ = tx_in.send(WsLogMessage {
            timestamp: Utc::now().timestamp_millis(),
            direction: WsDirection::System,
            payload: format!("Connected to {}", url),
        });

        let tx_in_writer = tx_in.clone();
        tokio::spawn(async move {
            while let Ok(msg) = rx_out.recv_async().await {
                if write.send(Message::Text(msg.clone())).await.is_err() {
                    break;
                }
                let _ = tx_in_writer.send(WsLogMessage {
                    timestamp: Utc::now().timestamp_millis(),
                    direction: WsDirection::Sent,
                    payload: msg,
                });
            }
        });

        tokio::spawn(async move {
            while let Some(item) = read.next().await {
                match item {
                    Ok(Message::Text(txt)) => {
                        let _ = tx_in.send(WsLogMessage {
                            timestamp: Utc::now().timestamp_millis(),
                            direction: WsDirection::Received,
                            payload: txt,
                        });
                    }
                    Ok(Message::Binary(bin)) => {
                        let _ = tx_in.send(WsLogMessage {
                            timestamp: Utc::now().timestamp_millis(),
                            direction: WsDirection::Received,
                            payload: format!("<binary {} bytes>", bin.len()),
                        });
                    }
                    Ok(Message::Close(_)) => {
                        let _ = tx_in.send(WsLogMessage {
                            timestamp: Utc::now().timestamp_millis(),
                            direction: WsDirection::System,
                            payload: "Connection closed by server".to_string(),
                        });
                        break;
                    }
                    Err(e) => {
                        let _ = tx_in.send(WsLogMessage {
                            timestamp: Utc::now().timestamp_millis(),
                            direction: WsDirection::System,
                            payload: format!("WebSocket error: {}", e),
                        });
                        break;
                    }
                    _ => {}
                }
            }
        });

        Ok(WebSocketSession {
            tx_outgoing: tx_out,
            rx_incoming: rx_in,
        })
    }
}

#[async_trait]
impl ProtocolClient for WebSocketClient {
    /// Performs a WebSocket handshake, optionally sends the request body as an initial message,
    /// and collects the first response message (or handshake summary) within timeout.
    async fn execute(&self, request: ApiRequest) -> Result<ApiResponse, NetError> {
        let started = Instant::now();
        let url = interpolate_vars(&request.url, &request.env_variables);

        let (mut ws_stream, http_resp) =
            tokio::time::timeout(request.timeout, tokio_tungstenite::connect_async(&url))
                .await
                .map_err(|_| NetError::Timeout(request.timeout.as_millis() as u64))?
                .map_err(|e| NetError::WebSocket(e.to_string()))?;

        let ttfb_ms = started.elapsed().as_secs_f64() * 1000.0;
        let status_code = http_resp.status().as_u16();
        let headers: Vec<KeyValue> = http_resp
            .headers()
            .iter()
            .map(|(k, v)| KeyValue::new(k.as_str(), v.to_str().unwrap_or("")))
            .collect();

        let mut transcript = Vec::new();
        transcript.push(format!("[CONNECTED] {}", url));

        let initial_msg = match &request.body {
            RequestBody::Json(s) => Some(s.clone()),
            RequestBody::Raw { content, .. } => Some(content.clone()),
            _ => None,
        };

        if let Some(msg) = initial_msg {
            if !msg.trim().is_empty() {
                ws_stream
                    .send(Message::Text(msg.clone()))
                    .await
                    .map_err(|e| NetError::WebSocket(e.to_string()))?;
                transcript.push(format!("[SENT] {}", msg));

                if let Ok(Some(Ok(reply))) =
                    tokio::time::timeout(std::time::Duration::from_secs(3), ws_stream.next()).await
                {
                    match reply {
                        Message::Text(t) => transcript.push(format!("[RECV] {}", t)),
                        Message::Binary(b) => {
                            transcript.push(format!("[RECV] <binary {} bytes>", b.len()))
                        }
                        other => transcript.push(format!("[RECV] {:?}", other)),
                    }
                }
            }
        }

        let _ = ws_stream.close(None).await;
        let body = transcript.join("\n").into_bytes();
        let total_ms = started.elapsed().as_secs_f64() * 1000.0;

        Ok(ApiResponse {
            protocol: Protocol::Ws,
            status_code,
            status_text: "Switching Protocols".to_string(),
            headers,
            cookies: Vec::new(),
            size_bytes: body.len(),
            body,
            format: ResponseFormat::Text,
            timings: NetworkTimings {
                dns_ms: 0.0,
                tcp_ms: ttfb_ms * 0.5,
                tls_ms: if url.starts_with("wss://") {
                    ttfb_ms * 0.5
                } else {
                    0.0
                },
                ttfb_ms,
                download_ms: (total_ms - ttfb_ms).max(0.0),
                total_ms,
            },
            redirect_count: 0,
        })
    }

    fn protocol(&self) -> Protocol {
        Protocol::Ws
    }
}
