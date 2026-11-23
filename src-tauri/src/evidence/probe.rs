use std::{io, path::Path};

use serde::Deserialize;
use serde_json::Value;

use super::{
    recorder::{EvidenceRecorder, RawEvidence},
    schema::EvidenceCase,
    store::EvidenceStore,
};

#[derive(Debug, Clone, Deserialize)]
pub struct ProbeInput {
    pub source: String,
    pub endpoint: String,
    pub auth_mode: String,
    pub reference_revision: String,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub request: ProbeRequestInput,
    #[serde(default)]
    pub response: ProbeResponseInput,
    pub latency_ms: u64,
    #[serde(default)]
    pub retry_count: u32,
    #[serde(default)]
    pub outcome: Option<String>,
    #[serde(default)]
    pub error_code: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub signing_inputs: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ProbeRequestInput {
    #[serde(default)]
    pub path: String,
    #[serde(default = "empty_object")]
    pub query: Value,
    #[serde(default = "empty_object")]
    pub body: Value,
    #[serde(default = "empty_object")]
    pub headers: Value,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ProbeResponseInput {
    #[serde(default)]
    pub status: u16,
    #[serde(default = "empty_object")]
    pub headers: Value,
    #[serde(default = "empty_object")]
    pub body: Value,
}

impl ProbeInput {
    pub fn validate(&self) -> Result<(), String> {
        for (name, value) in [
            ("source", self.source.as_str()),
            ("endpoint", self.endpoint.as_str()),
            ("auth_mode", self.auth_mode.as_str()),
            ("reference_revision", self.reference_revision.as_str()),
        ] {
            if value.trim().is_empty() {
                return Err(format!("{} cannot be empty", name));
            }
        }

        let method = self.method.as_deref().unwrap_or("POST");
        if !matches!(method.to_ascii_uppercase().as_str(), "GET" | "POST") {
            return Err(format!("unsupported probe method: {}", method));
        }

        let outcome = self.outcome.as_deref().unwrap_or("success");
        if !matches!(outcome, "success" | "failure") {
            return Err(format!("invalid outcome: {}", outcome));
        }

        Ok(())
    }

    pub fn into_raw(self) -> Result<RawEvidence, String> {
        self.validate()?;

        let mut raw = RawEvidence::new(
            self.source,
            self.endpoint,
            self.method.unwrap_or_else(|| "POST".to_string()),
            self.auth_mode,
            self.reference_revision,
        )
        .request(
            self.request.path,
            self.request.query,
            self.request.body,
            self.request.headers,
        )
        .response(
            self.response.status,
            self.response.headers,
            self.response.body,
        )
        .outcome(
            self.latency_ms,
            self.outcome.unwrap_or_else(|| "success".to_string()),
        );

        raw.retry_count = self.retry_count;
        raw.error_code = self.error_code;
        raw.notes = self.notes.unwrap_or_default();
        raw.signing_inputs = self.signing_inputs;
        Ok(raw)
    }
}

pub fn record_probe(root: impl AsRef<Path>, input: ProbeInput) -> io::Result<EvidenceCase> {
    let root = root.as_ref().to_path_buf();
    let store = EvidenceStore::new(root)?;
    let recorder = EvidenceRecorder::new(store);
    let raw = input.into_raw().map_err(io::Error::other)?;
    recorder.record(raw)
}

fn empty_object() -> Value {
    Value::Object(Default::default())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn test_root(name: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join(".agent")
            .join("tmp")
            .join("probe-tests")
            .join(name)
    }

    #[test]
    fn records_failure_and_redacts_sensitive_fields() {
        let root = test_root("failure-redaction");
        let _ = std::fs::remove_dir_all(&root);

        let input: ProbeInput = serde_json::from_value(json!({
            "source": "netease",
            "endpoint": "search",
            "auth_mode": "guest",
            "reference_revision": "npm-4.34.1",
            "request": {
                "path": "/weapi/cloudsearch/get/web",
                "headers": { "Cookie": "secret" }
            },
            "response": {
                "status": 403,
                "headers": { "Set-Cookie": "secret" },
                "body": { "code": 403, "url": "https://example.com/a?sign=secret" }
            },
            "latency_ms": 123,
            "outcome": "failure",
            "error_code": "HTTP_403"
        }))
        .expect("parse probe input");

        let case = record_probe(&root, input).expect("record probe");
        assert!(case.case_id.starts_with("netease-search-failure-"));
        assert_eq!(case.response.status, 403);
        assert_eq!(
            case.request.header_shape["Cookie"],
            json!("<redacted:cookie>")
        );
        assert_eq!(
            case.response.header_shape["Set-Cookie"],
            json!("<redacted:cookie>")
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_invalid_outcome_and_method() {
        let invalid_outcome: ProbeInput = serde_json::from_value(json!({
            "source": "qq",
            "endpoint": "search",
            "auth_mode": "guest",
            "reference_revision": "next-d05420b",
            "latency_ms": 1,
            "outcome": "timeout"
        }))
        .expect("parse probe input");
        assert!(invalid_outcome.validate().is_err());

        let invalid_method: ProbeInput = serde_json::from_value(json!({
            "source": "qq",
            "endpoint": "search",
            "auth_mode": "guest",
            "reference_revision": "next-d05420b",
            "latency_ms": 1,
            "method": "DELETE"
        }))
        .expect("parse probe input");
        assert!(invalid_method.validate().is_err());
    }
}
