pub mod protocol;
#[cfg(windows)]
mod win_pipe;

use thiserror::Error;

pub use crate::protocol::{
    IpcOperation, IpcRequest, IpcResponse, MAX_MESSAGE_SIZE, PIPE_NAME, REGISTERED_FEATURES,
};
#[cfg(windows)]
pub use crate::win_pipe::{IpcClient, IpcServer, IpcServerHandle, ServerStopHandle};

#[derive(Debug, Error)]
pub enum IpcError {
    #[error(
        "Failed to connect. Make sure that Lenovo Legion Toolkit is running in background and CLI is enabled in Settings."
    )]
    ConnectFailed,
    #[error("{0}")]
    Remote(String),
    #[error("IPC message size {actual} exceeds maximum {max} bytes")]
    MessageTooLarge { actual: usize, max: usize },
    #[error("IPC operation timed out")]
    Timeout,
    #[error("IPC operation cancelled")]
    Cancelled,
    #[error("IPC stream ended before message completed")]
    UnexpectedEof,
    #[error("IPC serialization error: {0}")]
    Serialization(String),
    #[error("IPC transport error: {0}")]
    Io(String),
}

pub trait IpcHandler: Send + Sync {
    fn handle(&self, req: &IpcRequest) -> Result<Option<String>, String>;
}

#[cfg(all(test, windows))]
#[allow(clippy::panic)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use super::*;

    struct EchoHandler;

    impl IpcHandler for EchoHandler {
        fn handle(&self, req: &IpcRequest) -> Result<Option<String>, String> {
            match req.operation {
                Some(IpcOperation::ListFeatures) => Ok(Some("power-mode\nbattery".to_string())),
                Some(IpcOperation::GetFeatureValue) => match req.name.as_deref() {
                    Some("power-mode") => Ok(Some("balance".to_string())),
                    Some("utf8-chunk") => {
                        // 2500-byte multi-byte UTF-8 string crossing multiple 1024-byte read chunks
                        let repeated = "⚡日本語-LOQ-🚀-".repeat(140);
                        Ok(Some(repeated))
                    }
                    _ => Err("Invalid feature".to_string()),
                },
                Some(IpcOperation::SetFeatureValue) => {
                    if req.name.is_none() || req.value.is_none() {
                        Err("Invalid request".to_string())
                    } else {
                        Ok(None)
                    }
                }
                _ => Err("Invalid request".to_string()),
            }
        }
    }

    fn unique_pipe(tag: &str) -> String {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        format!("LLT-Test-{tag}-{nanos}")
    }

    #[test]
    fn json_wire_format_matches_newtonsoft_defaults() {
        let req = IpcRequest::with_name(IpcOperation::GetFeatureValue, "power-mode");
        let serialized =
            serde_json::to_string(&req).unwrap_or_else(|e| panic!("serialize failed: {e}"));
        assert_eq!(
            serialized,
            r#"{"Operation":4,"Name":"power-mode","Value":null}"#
        );

        let parsed: IpcRequest =
            serde_json::from_str(&serialized).unwrap_or_else(|e| panic!("deserialize failed: {e}"));
        assert_eq!(parsed, req);

        // Also accept string enum form just like Newtonsoft.Json
        let parsed_str: IpcRequest =
            serde_json::from_str(r#"{"Operation":"QuickAction","Name":"Boost"}"#)
                .unwrap_or_else(|e| panic!("deserialize string enum failed: {e}"));
        assert_eq!(parsed_str.operation, Some(IpcOperation::QuickAction));
        assert_eq!(parsed_str.name.as_deref(), Some("Boost"));
        assert_eq!(parsed_str.value, None);

        let resp = IpcResponse::ok(Some("balance".to_string()));
        assert_eq!(
            serde_json::to_string(&resp).unwrap_or_default(),
            r#"{"Success":true,"Message":"balance"}"#
        );
    }

    #[test]
    fn named_pipe_roundtrip_utf8_chunks_and_cancel_shutdown() {
        let pipe_name = unique_pipe("roundtrip");
        let server = IpcServer::start(&pipe_name, Arc::new(EchoHandler))
            .unwrap_or_else(|e| panic!("server start failed: {e}"));

        // Give server thread a brief moment to create pipe instance
        std::thread::sleep(Duration::from_millis(40));

        let client = IpcClient::new(&pipe_name);

        let features = client
            .send_query(&IpcRequest::new(IpcOperation::ListFeatures))
            .unwrap_or_else(|e| panic!("list features failed: {e}"));
        assert_eq!(features, "power-mode\nbattery");

        let mode = client
            .send_query(&IpcRequest::with_name(
                IpcOperation::GetFeatureValue,
                "power-mode",
            ))
            .unwrap_or_else(|e| panic!("get feature failed: {e}"));
        assert_eq!(mode, "balance");

        // Multi-byte UTF-8 across 1024-byte chunk boundaries (parity with PipePreservesUtf8AcrossReadBoundaries)
        let utf8_resp = client
            .send_query(&IpcRequest::with_name(
                IpcOperation::GetFeatureValue,
                "utf8-chunk",
            ))
            .unwrap_or_else(|e| panic!("utf8 chunk test failed: {e}"));
        assert_eq!(utf8_resp, "⚡日本語-LOQ-🚀-".repeat(140));

        // Remote error surfaces as IpcError::Remote
        let err = client.send_checked(&IpcRequest::with_name(
            IpcOperation::GetFeatureValue,
            "nope",
        ));
        assert!(matches!(err, Err(IpcError::Remote(ref m)) if m == "Invalid feature"));

        // Oversized payload is rejected client-side before sending
        let huge = "x".repeat(MAX_MESSAGE_SIZE + 16);
        let big_err = client.send(&IpcRequest::with_name(IpcOperation::QuickAction, huge));
        assert!(matches!(big_err, Err(IpcError::MessageTooLarge { .. })));

        // Idle server waiting for next client cancels cleanly (parity with IdlePipeWaitCanBeCancelled)
        let start = std::time::Instant::now();
        server.stop_and_join();
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "server shutdown stalled"
        );
    }
}
