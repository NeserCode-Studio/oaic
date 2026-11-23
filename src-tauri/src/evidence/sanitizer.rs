use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::diagnostics::redaction;

pub const MAX_ARRAY_SAMPLES: usize = 20;
pub const MAX_STRING_PREVIEW: usize = 16;

#[derive(Debug, Clone, Default)]
pub struct SanitizedData {
    pub value: Value,
    pub array_samples: BTreeMap<String, usize>,
}

pub fn sanitize(value: &Value) -> SanitizedData {
    let mut array_samples = BTreeMap::new();
    let sanitized = sanitize_value(value, "", &mut array_samples);
    SanitizedData {
        value: sanitized,
        array_samples,
    }
}

fn sanitize_value(value: &Value, path: &str, samples: &mut BTreeMap<String, usize>) -> Value {
    match value {
        Value::Null => Value::String("null".to_string()),
        Value::Bool(_) => Value::String("boolean".to_string()),
        Value::Number(_) => Value::String("number".to_string()),
        Value::String(text) => {
            let redacted = redaction::redact_text(text);
            if redacted.len() > MAX_STRING_PREVIEW {
                Value::String(format!("string(length={})", text.len()))
            } else {
                Value::String("string".to_string())
            }
        }
        Value::Array(items) => {
            samples.insert(path.to_string(), items.len());
            let sampled: Vec<Value> = items
                .iter()
                .take(MAX_ARRAY_SAMPLES)
                .enumerate()
                .map(|(index, item)| sanitize_value(item, &array_path(path, index), samples))
                .collect();
            Value::Array(sampled)
        }
        Value::Object(map) => {
            let mut output = Map::new();
            for (key, item) in map {
                if let Some(kind) = redaction::redaction_kind(key) {
                    output.insert(key.clone(), Value::String(format!("<redacted:{}>", kind)));
                    continue;
                }

                let child_path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{}.{}", path, key)
                };
                output.insert(key.clone(), sanitize_value(item, &child_path, samples));
            }
            Value::Object(output)
        }
    }
}

fn array_path(path: &str, index: usize) -> String {
    if path.is_empty() {
        index.to_string()
    } else {
        format!("{}.{}", path, index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn preserves_shape_and_redacts_sensitive_values() {
        let value = json!({
            "code": 0,
            "cookie": "secret",
            "result": {
                "songs": [
                    { "id": 1, "name": "safe", "url": "https://example.com/a?sign=1" }
                ]
            }
        });

        let sanitized = sanitize(&value);

        assert_eq!(sanitized.value["code"], json!("number"));
        assert_eq!(sanitized.value["cookie"], json!("<redacted:cookie>"));
        assert_eq!(sanitized.value["result"]["songs"][0]["id"], json!("number"));
        assert_eq!(sanitized.array_samples.get("result.songs"), Some(&1));
    }
}
