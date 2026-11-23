use serde::{Deserialize, Serialize};

use super::schema::EvidenceCase;
use crate::diagnostics::logging::current_timestamp;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceManifest {
    pub schema_version: u32,
    pub generated_at: String,
    pub case_count: usize,
    pub cases: Vec<EvidenceCaseSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceCaseSummary {
    pub case_id: String,
    pub source: String,
    pub endpoint: String,
    pub outcome: String,
    pub captured_at: String,
    pub error_code: Option<String>,
}

impl EvidenceManifest {
    pub fn from_cases(cases: &[EvidenceCase]) -> Self {
        Self {
            schema_version: 1,
            generated_at: current_timestamp(),
            case_count: cases.len(),
            cases: cases
                .iter()
                .map(|case| EvidenceCaseSummary {
                    case_id: case.case_id.clone(),
                    source: case.source.clone(),
                    endpoint: case.endpoint.clone(),
                    outcome: case.outcome.clone(),
                    captured_at: case.captured_at.clone(),
                    error_code: case.error_code.clone(),
                })
                .collect(),
        }
    }
}
