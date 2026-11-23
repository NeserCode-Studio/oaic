use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::evidence::{schema::EvidenceCase, store::EvidenceStore};

pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 1024 * 1024;

#[derive(Debug)]
pub struct McpTools {
    store: EvidenceStore,
    max_output_bytes: usize,
}

impl McpTools {
    pub fn new(store: EvidenceStore, max_output_bytes: usize) -> Self {
        Self {
            store,
            max_output_bytes: max_output_bytes.max(64),
        }
    }

    pub fn definitions() -> Value {
        json!([
            tool(
                "list_providers",
                "List providers represented in the evidence store.",
                json!({}),
                &[]
            ),
            tool(
                "list_capabilities",
                "List evidence-backed endpoints, optionally filtered by provider.",
                json!({
                    "provider": { "type": "string" }
                }),
                &[]
            ),
            tool(
                "search_evidence",
                "Search sanitized evidence case summaries.",
                json!({
                    "query": { "type": "string" },
                    "provider": { "type": "string" },
                    "endpoint": { "type": "string" },
                    "outcome": { "type": "string", "enum": ["success", "failure"] },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100 }
                }),
                &[]
            ),
            tool(
                "get_evidence_case",
                "Return one sanitized evidence case.",
                json!({
                    "case_id": { "type": "string" },
                    "include_request": { "type": "boolean" },
                    "include_response": { "type": "boolean" }
                }),
                &["case_id"]
            ),
            tool(
                "get_endpoint_summary",
                "Summarize cases for one provider endpoint.",
                json!({
                    "provider": { "type": "string" },
                    "endpoint": { "type": "string" }
                }),
                &["provider", "endpoint"]
            ),
            tool(
                "diff_evidence_versions",
                "Compare response paths between two evidence cases.",
                json!({
                    "left_case_id": { "type": "string" },
                    "right_case_id": { "type": "string" }
                }),
                &["left_case_id", "right_case_id"]
            ),
            tool(
                "extract_json_paths",
                "Extract JSON paths from one evidence response shape.",
                json!({
                    "case_id": { "type": "string" },
                    "prefix": { "type": "string" },
                    "max_depth": { "type": "integer", "minimum": 1, "maximum": 16 }
                }),
                &["case_id"]
            )
        ])
    }

    pub fn call(&self, name: &str, arguments: Option<Value>) -> Value {
        let result = self.dispatch(name, arguments.unwrap_or_else(|| json!({})));
        match result {
            Ok(value) => self.text_result(value),
            Err(error) => self.error_result(error),
        }
    }

    fn dispatch(&self, name: &str, arguments: Value) -> Result<Value, String> {
        match name {
            "list_providers" => self.list_providers(),
            "list_capabilities" => self.list_capabilities(arguments),
            "search_evidence" => self.search_evidence(arguments),
            "get_evidence_case" => self.get_evidence_case(arguments),
            "get_endpoint_summary" => self.get_endpoint_summary(arguments),
            "diff_evidence_versions" => self.diff_evidence_versions(arguments),
            "extract_json_paths" => self.extract_json_paths(arguments),
            _ => Err(format!("unknown tool: {}", name)),
        }
    }

    fn list_providers(&self) -> Result<Value, String> {
        let cases = self.store.load_all().map_err(|e| e.to_string())?;
        let mut providers: BTreeMap<String, Value> = BTreeMap::new();

        for case in cases {
            let entry = providers
                .entry(case.source.clone())
                .or_insert_with(|| json!({ "source": case.source, "case_count": 0 }));
            let count = entry
                .get("case_count")
                .and_then(Value::as_u64)
                .unwrap_or_default();
            entry["case_count"] = json!(count + 1);
            let latest = entry
                .get("latest_captured_at")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if case.captured_at.as_str() > latest {
                entry["latest_captured_at"] = json!(case.captured_at);
            }
        }

        Ok(json!({
            "providers": providers.into_values().collect::<Vec<_>>()
        }))
    }

    fn list_capabilities(&self, arguments: Value) -> Result<Value, String> {
        let provider = arguments.get("provider").and_then(Value::as_str);
        let cases = self.store.load_all().map_err(|e| e.to_string())?;
        let endpoints: Vec<Value> = cases
            .iter()
            .filter(|case| provider.is_none_or(|value| case.source == value))
            .map(|case| {
                json!({
                    "source": case.source,
                    "endpoint": case.endpoint,
                    "outcome": case.outcome,
                    "case_id": case.case_id
                })
            })
            .collect();

        let matrix = self
            .store
            .read_capability_matrix()
            .unwrap_or_else(|_| "capability matrix unavailable".to_string());

        Ok(json!({
            "provider": provider,
            "evidence_endpoints": endpoints,
            "capability_matrix": matrix
        }))
    }

    fn search_evidence(&self, arguments: Value) -> Result<Value, String> {
        let query = arguments
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_lowercase();
        let provider = arguments.get("provider").and_then(Value::as_str);
        let endpoint = arguments.get("endpoint").and_then(Value::as_str);
        let outcome = arguments.get("outcome").and_then(Value::as_str);
        let limit = arguments
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(20)
            .min(100) as usize;

        let cases = self.store.load_all().map_err(|e| e.to_string())?;
        let results: Vec<Value> = cases
            .iter()
            .filter(|case| provider.is_none_or(|value| case.source == value))
            .filter(|case| endpoint.is_none_or(|value| case.endpoint == value))
            .filter(|case| outcome.is_none_or(|value| case.outcome == value))
            .filter(|case| {
                query.is_empty()
                    || case.case_id.to_lowercase().contains(&query)
                    || case.source.to_lowercase().contains(&query)
                    || case.endpoint.to_lowercase().contains(&query)
                    || case.outcome.to_lowercase().contains(&query)
                    || case
                        .error_code
                        .as_deref()
                        .unwrap_or_default()
                        .to_lowercase()
                        .contains(&query)
                    || case.notes.to_lowercase().contains(&query)
            })
            .take(limit)
            .map(case_summary)
            .collect();

        Ok(json!({ "results": results }))
    }

    fn get_evidence_case(&self, arguments: Value) -> Result<Value, String> {
        let case_id = arguments
            .get("case_id")
            .and_then(Value::as_str)
            .ok_or("case_id is required")?;
        let include_request = arguments
            .get("include_request")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let include_response = arguments
            .get("include_response")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let case = self.store.load_case(case_id).map_err(|e| e.to_string())?;
        let mut value = serde_json::to_value(&case).map_err(|e| e.to_string())?;
        if !include_request {
            if let Some(map) = value.as_object_mut() {
                map.remove("request");
            }
        }
        if !include_response {
            if let Some(map) = value.as_object_mut() {
                map.remove("response");
            }
        }
        Ok(value)
    }

    fn get_endpoint_summary(&self, arguments: Value) -> Result<Value, String> {
        let provider = arguments
            .get("provider")
            .and_then(Value::as_str)
            .ok_or("provider is required")?;
        let endpoint = arguments
            .get("endpoint")
            .and_then(Value::as_str)
            .ok_or("endpoint is required")?;
        let cases = self.store.load_all().map_err(|e| e.to_string())?;
        let cases: Vec<&EvidenceCase> = cases
            .iter()
            .filter(|case| case.source == provider && case.endpoint == endpoint)
            .collect();

        if cases.is_empty() {
            return Err("no evidence cases for endpoint".to_string());
        }

        let total = cases.len();
        let success = cases
            .iter()
            .filter(|case| case.outcome == "success")
            .count();
        let failure = total - success;
        let latencies: Vec<u64> = cases.iter().map(|case| case.latency_ms).collect();
        let min_latency = latencies.iter().copied().min().unwrap_or_default();
        let max_latency = latencies.iter().copied().max().unwrap_or_default();
        let avg_latency = if latencies.is_empty() {
            0
        } else {
            latencies.iter().sum::<u64>() / latencies.len() as u64
        };

        Ok(json!({
            "provider": provider,
            "endpoint": endpoint,
            "case_count": total,
            "success_count": success,
            "failure_count": failure,
            "latency_ms": {
                "min": min_latency,
                "max": max_latency,
                "average": avg_latency
            },
            "case_ids": cases.iter().map(|case| case.case_id.clone()).collect::<Vec<_>>()
        }))
    }

    fn diff_evidence_versions(&self, arguments: Value) -> Result<Value, String> {
        let left_id = arguments
            .get("left_case_id")
            .and_then(Value::as_str)
            .ok_or("left_case_id is required")?;
        let right_id = arguments
            .get("right_case_id")
            .and_then(Value::as_str)
            .ok_or("right_case_id is required")?;
        let left = self.store.load_case(left_id).map_err(|e| e.to_string())?;
        let right = self.store.load_case(right_id).map_err(|e| e.to_string())?;
        let left_paths = json_paths_map(&left.response.body_shape, "", 0, 16);
        let right_paths = json_paths_map(&right.response.body_shape, "", 0, 16);

        let mut only_left = Vec::new();
        let mut only_right = Vec::new();
        let mut type_changed = Vec::new();

        for (path, kind) in &left_paths {
            match right_paths.get(path) {
                Some(right_kind) if right_kind != kind => {
                    type_changed.push(json!({
                        "path": path,
                        "left": kind,
                        "right": right_kind
                    }));
                }
                Some(_) => {}
                None => only_left.push(json!(path)),
            }
        }
        for path in right_paths.keys() {
            if !left_paths.contains_key(path) {
                only_right.push(json!(path));
            }
        }

        Ok(json!({
            "left_case_id": left.case_id,
            "right_case_id": right.case_id,
            "only_left": only_left,
            "only_right": only_right,
            "type_changed": type_changed
        }))
    }

    fn extract_json_paths(&self, arguments: Value) -> Result<Value, String> {
        let case_id = arguments
            .get("case_id")
            .and_then(Value::as_str)
            .ok_or("case_id is required")?;
        let prefix = arguments
            .get("prefix")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let max_depth = arguments
            .get("max_depth")
            .and_then(Value::as_u64)
            .unwrap_or(6)
            .min(16) as usize;
        let case = self.store.load_case(case_id).map_err(|e| e.to_string())?;
        let paths = json_paths_map(&case.response.body_shape, "", 0, max_depth);
        let selected: BTreeMap<String, Value> = paths
            .into_iter()
            .filter(|(path, _)| prefix.is_empty() || path.starts_with(prefix))
            .map(|(path, kind)| (path, json!(kind)))
            .collect();

        Ok(json!({ "paths": selected }))
    }

    fn text_result(&self, value: Value) -> Value {
        let text = serde_json::to_string_pretty(&value).unwrap_or_default();
        if text.len() > self.max_output_bytes {
            return self.error_result(format!(
                "tool output exceeds {} bytes",
                self.max_output_bytes
            ));
        }
        json!({
            "content": [{ "type": "text", "text": text }],
            "isError": false
        })
    }

    fn error_result(&self, message: String) -> Value {
        json!({
            "content": [{ "type": "text", "text": message }],
            "isError": true
        })
    }
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    let required: Vec<&str> = required.to_vec();
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": true
        }
    })
}

fn case_summary(case: &EvidenceCase) -> Value {
    json!({
        "case_id": case.case_id,
        "source": case.source,
        "endpoint": case.endpoint,
        "method": case.method,
        "outcome": case.outcome,
        "captured_at": case.captured_at,
        "error_code": case.error_code
    })
}

fn json_paths_map(
    value: &Value,
    path: &str,
    depth: usize,
    max_depth: usize,
) -> BTreeMap<String, String> {
    let mut output = BTreeMap::new();
    if depth > max_depth {
        return output;
    }

    match value {
        Value::Object(map) => {
            for (key, child) in map {
                let child_path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{}.{}", path, key)
                };
                output.extend(json_paths_map(child, &child_path, depth + 1, max_depth));
            }
        }
        Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                let child_path = format!("{}[{}]", path, index);
                output.extend(json_paths_map(child, &child_path, depth + 1, max_depth));
            }
        }
        Value::String(kind) => {
            output.insert(path.to_string(), kind.clone());
        }
        _ => {
            output.insert(path.to_string(), value_kind(value));
        }
    }
    output
}

fn value_kind(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(_) => "boolean".to_string(),
        Value::Number(_) => "number".to_string(),
        _ => "unknown".to_string(),
    }
}
