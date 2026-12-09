pub mod assertions;
pub mod graphql;
pub mod grpc;
pub mod http;
pub mod runner;
pub mod sse;
pub mod template;
pub mod types;
pub mod websocket;

use async_trait::async_trait;
use core_db::{Protocol, SecretStore};
use std::sync::Arc;

pub use assertions::{
    apply_extractors, evaluate_assertions, extract_json_path, AssertionOp, AssertionResult,
    AssertionRule, VariableExtractor,
};
pub use graphql::{GraphQlClient, INTROSPECTION_QUERY};
pub use grpc::GrpcClient;
pub use http::HttpClient;
pub use runner::{
    response_summary_line, run_collection, CollectionRunReport, RunnerStep, RunnerStepReport,
};
pub use sse::{SseClient, SseEvent};
pub use template::interpolate_vars;
pub use types::{
    ApiRequest, ApiResponse, CookieInfo, HttpMethod, NetError, RequestBody, ResponseFormat,
};
pub use websocket::{WebSocketClient, WebSocketSession, WsDirection, WsLogMessage};

/// Unified Strategy trait decoupling every network protocol from the UI layer.
#[async_trait]
pub trait ProtocolClient: Send + Sync {
    async fn execute(&self, request: ApiRequest) -> Result<ApiResponse, NetError>;
    fn protocol(&self) -> Protocol;
}

/// Dispatcher that routes any `ApiRequest` to the matching `ProtocolClient` strategy.
#[derive(Clone)]
pub struct MultiProtocolClient {
    http: HttpClient,
    graphql: GraphQlClient,
    ws: WebSocketClient,
    sse: SseClient,
    grpc: GrpcClient,
}

impl Default for MultiProtocolClient {
    fn default() -> Self {
        Self::new(None)
    }
}

impl MultiProtocolClient {
    pub fn new(secrets: Option<Arc<dyn SecretStore>>) -> Self {
        Self {
            http: HttpClient::new(secrets.clone()),
            graphql: GraphQlClient::new(secrets),
            ws: WebSocketClient::new(),
            sse: SseClient::new(),
            grpc: GrpcClient::new(),
        }
    }

    pub async fn execute(&self, request: ApiRequest) -> Result<ApiResponse, NetError> {
        match request.protocol {
            Protocol::Http => self.http.execute(request).await,
            Protocol::Graphql => self.graphql.execute(request).await,
            Protocol::Ws => self.ws.execute(request).await,
            Protocol::Sse => self.sse.execute(request).await,
            Protocol::Grpc => self.grpc.execute(request).await,
        }
    }

    pub fn graphql(&self) -> &GraphQlClient {
        &self.graphql
    }

    pub fn websocket(&self) -> &WebSocketClient {
        &self.ws
    }

    pub fn sse(&self) -> &SseClient {
        &self.sse
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_db::{AuthConfig, InMemorySecretStore, KeyValue};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn executes_local_http_get_with_bearer_from_keyring() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let n = socket.read(&mut buf).await.unwrap();
            let req_text = String::from_utf8_lossy(&buf[..n]);
            assert!(req_text
                .to_ascii_lowercase()
                .contains("authorization: bearer super-secret-token"));
            assert!(req_text.contains("GET /ping?ok=1 HTTP/1.1"));

            let body = r#"{"pong":true,"source":"local-rust"}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nSet-Cookie: sid=abc123; HttpOnly; Path=/\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(resp.as_bytes()).await.unwrap();
        });

        let secrets = Arc::new(InMemorySecretStore::new());
        secrets
            .set_secret("dev_token_ref", "super-secret-token")
            .unwrap();

        let client = MultiProtocolClient::new(Some(secrets));
        let req = ApiRequest {
            protocol: Protocol::Http,
            method: HttpMethod::Get,
            url: format!("http://{}/ping", addr),
            params: vec![KeyValue::new("ok", "1")],
            auth: AuthConfig::Bearer {
                secret_ref: "dev_token_ref".into(),
            },
            ..Default::default()
        };

        let resp = client.execute(req).await.unwrap();
        assert_eq!(resp.status_code, 200);
        assert_eq!(resp.format, ResponseFormat::Json);
        assert_eq!(resp.cookies.len(), 1);
        assert_eq!(resp.cookies[0].name, "sid");
        assert!(resp.cookies[0].http_only);
        assert!(resp.pretty_body().contains("\"pong\": true"));
    }

    #[tokio::test]
    async fn get_request_never_sends_body_or_content_length() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let n = socket.read(&mut buf).await.unwrap();
            let req_text = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
            assert!(!req_text.contains("content-length:"));
            assert!(!req_text.contains("content-type:"));
            assert!(!req_text.contains("hello"));

            let body = r#"{"status":"ok"}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(resp.as_bytes()).await.unwrap();
        });

        let client = MultiProtocolClient::default();
        let req = ApiRequest {
            protocol: Protocol::Http,
            method: HttpMethod::Get,
            url: format!("http://{}/api/health", addr),
            body: RequestBody::Json(r#"{"hello":"rust"}"#.into()),
            ..Default::default()
        };

        let resp = client.execute(req).await.unwrap();
        assert_eq!(resp.status_code, 200);
        assert!(resp.pretty_body().contains("\"status\": \"ok\""));
    }
}
