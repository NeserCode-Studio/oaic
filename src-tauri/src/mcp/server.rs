use serde_json::{json, Value};

use crate::evidence::store::EvidenceStore;

use super::{resources::McpResources, tools::McpTools};

#[derive(Debug)]
pub struct McpServer {
    tools: McpTools,
    resources: McpResources,
}

impl McpServer {
    pub fn new(store: EvidenceStore, max_output_bytes: usize) -> Self {
        Self {
            tools: McpTools::new(store.clone(), max_output_bytes),
            resources: McpResources::new(store, max_output_bytes),
        }
    }

    pub fn handle_message(&self, message: Value) -> Option<Value> {
        let id = message.get("id").cloned();
        let method = message.get("method").and_then(Value::as_str)?;

        if id.is_none() && method.starts_with("notifications/") {
            return None;
        }

        let result = self.dispatch(method, message.get("params").cloned());
        let response = match result {
            Ok(result) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": result
            }),
            Err(error) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {
                    "code": -32601,
                    "message": error
                }
            }),
        };
        Some(response)
    }

    fn dispatch(&self, method: &str, params: Option<Value>) -> Result<Value, String> {
        match method {
            "initialize" => Ok(json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {
                    "tools": { "listChanged": false },
                    "resources": { "listChanged": false }
                },
                "serverInfo": {
                    "name": "oaic-evidence-mcp",
                    "version": env!("CARGO_PKG_VERSION")
                }
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(McpTools::definitions()),
            "tools/call" => {
                let params = params.ok_or("tools/call requires params")?;
                let name = params
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or("tool name is required")?;
                let arguments = params.get("arguments").cloned();
                Ok(self.tools.call(name, arguments))
            }
            "resources/list" => self.resources.list(),
            "resources/read" => {
                let params = params.ok_or("resources/read requires params")?;
                let uri = params
                    .get("uri")
                    .and_then(Value::as_str)
                    .ok_or("resource uri is required")?;
                self.resources.read(uri)
            }
            _ => Err(format!("unknown method: {}", method)),
        }
    }
}
