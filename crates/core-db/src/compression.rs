use thiserror::Error;

/// Default maximum uncompressed body size stored in history (5 MiB).
pub const DEFAULT_MAX_HISTORY_BODY_BYTES: usize = 5 * 1024 * 1024;
/// Zstd compression level (3 is fast and achieves 80-90% reduction on JSON).
pub const DEFAULT_ZSTD_LEVEL: i32 = 3;

#[derive(Debug, Error)]
pub enum CompressionError {
    #[error("zstd compression/decompression failed: {0}")]
    Io(#[from] std::io::Error),
}

/// Compress a response body with Zstd, truncating if it exceeds `max_uncompressed_bytes`.
pub fn compress_body(
    data: &[u8],
    max_uncompressed_bytes: usize,
) -> Result<Vec<u8>, CompressionError> {
    let slice = if data.len() > max_uncompressed_bytes {
        &data[..max_uncompressed_bytes]
    } else {
        data
    };
    let compressed = zstd::bulk::compress(slice, DEFAULT_ZSTD_LEVEL)?;
    Ok(compressed)
}

/// Decompress a Zstd-compressed response body from SQLite.
pub fn decompress_body(compressed: &[u8]) -> Result<Vec<u8>, CompressionError> {
    if compressed.is_empty() {
        return Ok(Vec::new());
    }
    let decoded = zstd::stream::decode_all(compressed)?;
    Ok(decoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_json_compression_ratio() {
        let json = serde_json::json!({
            "users": (0..100).map(|i| serde_json::json!({
                "id": i,
                "name": format!("User Number {}", i),
                "email": format!("user{}@example.com", i),
                "active": true
            })).collect::<Vec<_>>()
        })
        .to_string();

        let raw = json.as_bytes();
        let compressed = compress_body(raw, DEFAULT_MAX_HISTORY_BODY_BYTES).unwrap();
        assert!(
            compressed.len() < raw.len() / 3,
            "expected strong zstd compression ratio"
        );
        let decompressed = decompress_body(&compressed).unwrap();
        assert_eq!(decompressed, raw);
    }

    #[test]
    fn truncates_body_above_limit() {
        let data = vec![b'A'; 1024];
        let compressed = compress_body(&data, 128).unwrap();
        let decompressed = decompress_body(&compressed).unwrap();
        assert_eq!(decompressed.len(), 128);
    }
}
