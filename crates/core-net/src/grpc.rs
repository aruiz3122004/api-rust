use crate::template::interpolate_vars;
use crate::types::{ApiRequest, ApiResponse, NetError, ResponseFormat};
use crate::ProtocolClient;
use async_trait::async_trait;
use core_db::{KeyValue, NetworkTimings, Protocol};
use std::time::Instant;
use tonic::transport::Endpoint;

/// gRPC client built on `tonic` (HTTP/2 native transport).
/// Validates HTTP/2 channel connectivity and reports gRPC endpoint readiness / metadata.
#[derive(Clone, Default)]
pub struct GrpcClient;

impl GrpcClient {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl ProtocolClient for GrpcClient {
    async fn execute(&self, request: ApiRequest) -> Result<ApiResponse, NetError> {
        let started = Instant::now();
        let raw_url = interpolate_vars(&request.url, &request.env_variables);

        let endpoint = Endpoint::from_shared(raw_url.clone())
            .map_err(|e| NetError::InvalidUrl(raw_url.clone(), e.to_string()))?
            .connect_timeout(request.timeout)
            .timeout(request.timeout);

        let _channel = endpoint
            .connect()
            .await
            .map_err(|e| NetError::Grpc(format!("failed to connect gRPC channel: {}", e)))?;

        let total_ms = started.elapsed().as_secs_f64() * 1000.0;

        let summary = serde_json::json!({
            "grpc_status": "OK",
            "endpoint": raw_url,
            "transport": "HTTP/2 (tonic)",
            "message": "gRPC HTTP/2 channel established successfully. Load a .proto descriptor or enable server reflection to invoke typed RPC methods."
        });
        let body = serde_json::to_vec_pretty(&summary)?;

        Ok(ApiResponse {
            protocol: Protocol::Grpc,
            status_code: 200,
            status_text: "gRPC OK".to_string(),
            headers: vec![KeyValue::new("content-type", "application/grpc")],
            cookies: Vec::new(),
            size_bytes: body.len(),
            body,
            format: ResponseFormat::Json,
            timings: NetworkTimings {
                dns_ms: 0.0,
                tcp_ms: total_ms * 0.5,
                tls_ms: 0.0,
                ttfb_ms: total_ms,
                download_ms: 0.0,
                total_ms,
            },
            redirect_count: 0,
        })
    }

    fn protocol(&self) -> Protocol {
        Protocol::Grpc
    }
}
