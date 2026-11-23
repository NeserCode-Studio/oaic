use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const EVIDENCE_SCHEMA_VERSION: u32 = 1;
pub const CAPTURE_TOOL_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceCase {
    pub schema_version: u32,
    pub case_id: String,
    pub captured_at: String,
    pub capture_tool_version: String,
    pub redaction_version: u32,
    pub source: String,
    pub endpoint: String,
    pub method: String,
    pub auth_mode: String,
    pub reference_revision: String,
    pub request: EvidenceRequest,
    pub response: EvidenceResponse,
    pub latency_ms: u64,
    pub retry_count: u32,
    pub outcome: String,
    pub error_code: Option<String>,
    pub notes: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EvidenceRequest {
    pub path: String,
    pub query_shape: serde_json::Value,
    pub body_shape: serde_json::Value,
    pub header_shape: serde_json::Value,
    pub signing_inputs: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EvidenceResponse {
    pub status: u16,
    pub header_shape: serde_json::Value,
    pub body_shape: serde_json::Value,
    pub array_samples: BTreeMap<String, usize>,
}

impl EvidenceCase {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != EVIDENCE_SCHEMA_VERSION {
            return Err(format!(
                "unsupported schema version: {}",
                self.schema_version
            ));
        }
        if !is_safe_component(&self.case_id) {
            return Err(format!("unsafe case_id: {}", self.case_id));
        }
        if self.source.is_empty() || !is_safe_component(&self.source) {
            return Err("source must be a safe slug".to_string());
        }
        if self.endpoint.is_empty() {
            return Err("endpoint cannot be empty".to_string());
        }
        if self.method.is_empty() {
            return Err("method cannot be empty".to_string());
        }
        if self.outcome != "success" && self.outcome != "failure" {
            return Err(format!("invalid outcome: {}", self.outcome));
        }
        if self.latency_ms > 600_000 {
            return Err(format!("latency is implausible: {}", self.latency_ms));
        }
        Ok(())
    }
}

pub fn is_safe_component(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
}
