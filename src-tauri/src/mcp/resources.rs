use std::collections::BTreeSet;

use serde_json::{json, Value};

use crate::evidence::store::EvidenceStore;

#[derive(Debug)]
pub struct McpResources {
    store: EvidenceStore,
    max_output_bytes: usize,
}

impl McpResources {
    pub fn new(store: EvidenceStore, max_output_bytes: usize) -> Self {
        Self {
            store,
            max_output_bytes: max_output_bytes.max(64),
        }
    }

    pub fn list(&self) -> Result<Value, String> {
        let manifest = self.store.read_manifest().map_err(|e| e.to_string())?;
        let mut resources = vec![
            resource("evidence://manifest", "Sanitized evidence manifest"),
            resource("capability://matrix", "Provider capability matrix"),
        ];

        let providers: BTreeSet<&str> = manifest
            .cases
            .iter()
            .map(|case| case.source.as_str())
            .collect();
        for provider in providers {
            resources.push(resource(
                &format!("evidence://provider/{}", provider),
                &format!("Sanitized evidence cases for {}", provider),
            ));
        }

        for summary in manifest.cases {
            resources.push(resource(
                &format!("evidence://case/{}", summary.case_id),
                &format!(
                    "Sanitized evidence case for {} {}",
                    summary.source, summary.endpoint
                ),
            ));
        }

        Ok(json!({ "resources": resources }))
    }

    pub fn read(&self, uri: &str) -> Result<Value, String> {
        if let Some(source) = uri.strip_prefix("evidence://provider/") {
            let cases: Vec<Value> = self
                .store
                .load_all()
                .map_err(|e| e.to_string())?
                .iter()
                .filter(|case| case.source == source)
                .map(serde_json::to_value)
                .collect::<Result<_, _>>()
                .map_err(|e| e.to_string())?;
            let content = serde_json::to_string_pretty(&cases).map_err(|e| e.to_string())?;
            return self.resource_result(uri, "application/json", content);
        }

        let content = match uri {
            "evidence://manifest" => {
                let manifest = self.store.read_manifest().map_err(|e| e.to_string())?;
                (
                    uri,
                    "application/json",
                    serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?,
                )
            }
            "capability://matrix" => {
                let matrix = self
                    .store
                    .read_capability_matrix()
                    .map_err(|e| e.to_string())?;
                (uri, "text/markdown", matrix)
            }
            _ => {
                let case_id = uri
                    .strip_prefix("evidence://case/")
                    .ok_or_else(|| format!("unknown resource: {}", uri))?;
                let case = self.store.load_case(case_id).map_err(|e| e.to_string())?;
                let content = serde_json::to_string_pretty(&case).map_err(|e| e.to_string())?;
                (uri, "application/json", content)
            }
        };

        self.resource_result(content.0, content.1, content.2)
    }

    fn resource_result(&self, uri: &str, mime_type: &str, text: String) -> Result<Value, String> {
        if text.len() > self.max_output_bytes {
            return Err(format!("resource exceeds {} bytes", self.max_output_bytes));
        }

        Ok(json!({
            "contents": [{
                "uri": uri,
                "mimeType": mime_type,
                "text": text
            }]
        }))
    }
}

fn resource(uri: &str, description: &str) -> Value {
    json!({
        "uri": uri,
        "name": uri,
        "description": description
    })
}
