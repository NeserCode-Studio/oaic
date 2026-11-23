use std::io;

use serde_json::Value;

use crate::diagnostics::{logging::current_timestamp, redaction};

use super::{
    sanitizer::sanitize,
    schema::{
        EvidenceCase, EvidenceRequest, EvidenceResponse, CAPTURE_TOOL_VERSION,
        EVIDENCE_SCHEMA_VERSION,
    },
    store::EvidenceStore,
};

#[derive(Debug, Clone)]
pub struct RawEvidence {
    pub source: String,
    pub endpoint: String,
    pub method: String,
    pub auth_mode: String,
    pub reference_revision: String,
    pub request_path: String,
    pub query: Value,
    pub body: Value,
    pub headers: Value,
    pub signing_inputs: Vec<String>,
    pub response_status: u16,
    pub response_headers: Value,
    pub response_body: Value,
    pub latency_ms: u64,
    pub retry_count: u32,
    pub outcome: String,
    pub error_code: Option<String>,
    pub notes: String,
}

impl RawEvidence {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        source: impl Into<String>,
        endpoint: impl Into<String>,
        method: impl Into<String>,
        auth_mode: impl Into<String>,
        reference_revision: impl Into<String>,
    ) -> Self {
        Self {
            source: source.into(),
            endpoint: endpoint.into(),
            method: method.into(),
            auth_mode: auth_mode.into(),
            reference_revision: reference_revision.into(),
            request_path: String::new(),
            query: Value::Object(Default::default()),
            body: Value::Object(Default::default()),
            headers: Value::Object(Default::default()),
            signing_inputs: Vec::new(),
            response_status: 0,
            response_headers: Value::Object(Default::default()),
            response_body: Value::Object(Default::default()),
            latency_ms: 0,
            retry_count: 0,
            outcome: "success".to_string(),
            error_code: None,
            notes: String::new(),
        }
    }

    pub fn request(
        mut self,
        path: impl Into<String>,
        query: Value,
        body: Value,
        headers: Value,
    ) -> Self {
        self.request_path = path.into();
        self.query = query;
        self.body = body;
        self.headers = headers;
        self
    }

    pub fn response(mut self, status: u16, headers: Value, body: Value) -> Self {
        self.response_status = status;
        self.response_headers = headers;
        self.response_body = body;
        self
    }

    pub fn outcome(mut self, latency_ms: u64, outcome: impl Into<String>) -> Self {
        self.latency_ms = latency_ms;
        self.outcome = outcome.into();
        self
    }
}

#[derive(Debug)]
pub struct EvidenceRecorder {
    store: EvidenceStore,
}

impl EvidenceRecorder {
    pub fn new(store: EvidenceStore) -> Self {
        Self { store }
    }

    pub fn store(&self) -> &EvidenceStore {
        &self.store
    }

    pub fn record(&self, raw: RawEvidence) -> io::Result<EvidenceCase> {
        let query = sanitize(&raw.query);
        let body = sanitize(&raw.body);
        let headers = sanitize(&raw.headers);
        let response_headers = sanitize(&raw.response_headers);
        let response_body = sanitize(&raw.response_body);

        let case = EvidenceCase {
            schema_version: EVIDENCE_SCHEMA_VERSION,
            case_id: self.next_case_id(&raw),
            captured_at: current_timestamp(),
            capture_tool_version: CAPTURE_TOOL_VERSION.to_string(),
            redaction_version: redaction::REDACTION_VERSION,
            source: raw.source,
            endpoint: raw.endpoint,
            method: raw.method,
            auth_mode: raw.auth_mode,
            reference_revision: raw.reference_revision,
            request: EvidenceRequest {
                path: raw.request_path,
                query_shape: query.value,
                body_shape: body.value,
                header_shape: headers.value,
                signing_inputs: raw.signing_inputs,
            },
            response: EvidenceResponse {
                status: raw.response_status,
                header_shape: response_headers.value,
                body_shape: response_body.value,
                array_samples: response_body.array_samples,
            },
            latency_ms: raw.latency_ms,
            retry_count: raw.retry_count,
            outcome: raw.outcome,
            error_code: raw.error_code,
            notes: redaction::redact_text(&raw.notes),
        };

        self.store.save(case.clone())?;
        Ok(case)
    }

    fn next_case_id(&self, raw: &RawEvidence) -> String {
        let prefix = format!(
            "{}-{}-{}",
            slug(&raw.source),
            slug(&raw.endpoint),
            slug(&raw.outcome)
        );
        let existing = self.store.load_all().unwrap_or_default();
        let count = existing
            .iter()
            .filter(|case| case.case_id.starts_with(&prefix))
            .count();
        format!("{}-{:06}", prefix, count + 1)
    }
}

fn slug(value: &str) -> String {
    value
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}
