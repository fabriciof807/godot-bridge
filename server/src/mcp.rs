use crate::tools::{ContentBlock, ToolRegistry};
use crate::ws_client::{BridgeError, WsClient};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};

const DEFAULT_PROTOCOL_VERSION: &str = "2024-11-05";

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    #[serde(default)]
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Option<Value>,
}

#[derive(Debug, Serialize)]
struct CallToolResult {
    content: Vec<ContentBlock>,
    #[serde(rename = "isError", skip_serializing_if = "std::ops::Not::not")]
    is_error: bool,
}

pub struct McpServer {
    registry: ToolRegistry,
    ws_client: WsClient,
}

impl McpServer {
    pub fn new(ws_client: WsClient) -> Self {
        Self {
            registry: ToolRegistry::new(),
            ws_client,
        }
    }

    pub fn registry(&self) -> &ToolRegistry {
        &self.registry
    }

    pub fn ws_client(&self) -> &WsClient {
        &self.ws_client
    }

    pub async fn run_stdio<R, W>(&mut self, mut reader: R, mut writer: W) -> std::io::Result<()>
    where
        R: AsyncBufRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let mut line = String::new();
        loop {
            line.clear();
            let bytes = reader.read_line(&mut line).await?;
            if bytes == 0 {
                break;
            }

            if let Some(resp) = self.handle_line(&line).await {
                writer.write_all(resp.as_bytes()).await?;
                writer.write_all(b"\n").await?;
                writer.flush().await?;
            }
        }
        Ok(())
    }

    pub async fn handle_line(&mut self, line: &str) -> Option<String> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return None;
        }

        let req: JsonRpcRequest = match serde_json::from_str(trimmed) {
            Ok(req) => req,
            Err(err) => {
                return Some(json_rpc_error(
                    Value::Null,
                    -32700,
                    &format!("Parse error: {err}"),
                ));
            }
        };

        let id = req.id.clone();

        match req.method.as_str() {
            "initialize" => {
                let req_id = id?;
                let protocol_version = req
                    .params
                    .as_ref()
                    .and_then(|p| p.get("protocolVersion"))
                    .and_then(|v| v.as_str())
                    .unwrap_or(DEFAULT_PROTOCOL_VERSION);

                let result = json!({
                    "protocolVersion": protocol_version,
                    "capabilities": {
                        "tools": {
                            "listChanged": false
                        }
                    },
                    "serverInfo": {
                        "name": "godot-bridge-mcp",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                });
                Some(json_rpc_ok(req_id, result))
            }
            "notifications/initialized" => None,
            m if m.starts_with("notifications/") && id.is_none() => None,
            "ping" => {
                let req_id = id?;
                Some(json_rpc_ok(req_id, json!({})))
            }
            "tools/list" => {
                let req_id = id?;
                let tools: Vec<Value> = self
                    .registry
                    .list()
                    .iter()
                    .map(|t| {
                        json!({
                            "name": t.name,
                            "description": t.description,
                            "inputSchema": t.input_schema
                        })
                    })
                    .collect();
                Some(json_rpc_ok(req_id, json!({ "tools": tools })))
            }
            "tools/call" => {
                let req_id = id?;
                let resp = self.handle_tool_call(req_id, req.params).await;
                Some(resp)
            }
            other => {
                let req_id = id?;
                Some(json_rpc_error(
                    req_id,
                    -32601,
                    &format!("Method not found: {other}"),
                ))
            }
        }
    }

    async fn handle_tool_call(&mut self, req_id: Value, params: Option<Value>) -> String {
        let Some(params_obj) = params.as_ref().and_then(|v| v.as_object()) else {
            return json_rpc_error(req_id, -32602, "Invalid params: expected object");
        };

        let Some(tool_name) = params_obj.get("name").and_then(|v| v.as_str()) else {
            return json_rpc_error(req_id, -32602, "Invalid params: missing tool 'name'");
        };

        let Some(spec) = self.registry.get(tool_name) else {
            return json_rpc_error(req_id, -32602, &format!("Unknown tool: {tool_name}"));
        };

        let wire_cmd = spec.wire_cmd;
        let post_process = spec.post_process;
        let args = match params_obj.get("arguments") {
            Some(Value::Null) | None => json!({}),
            Some(v) => v.clone(),
        };

        let call_result = match self.ws_client.call(wire_cmd, &args).await {
            Ok(result) => {
                let content_res = if let Some(post_fn) = post_process {
                    post_fn(&args, result).await
                } else {
                    serde_json::to_string(&result)
                        .map(|text| vec![ContentBlock::Text { text }])
                        .map_err(|e| {
                            BridgeError::internal(
                                format!("Failed to serialize tool result: {e}"),
                                None,
                            )
                        })
                };

                match content_res {
                    Ok(content) => CallToolResult {
                        content,
                        is_error: false,
                    },
                    Err(err) => error_call_result(&err),
                }
            }
            Err(err) => error_call_result(&err),
        };

        let value = serde_json::to_value(call_result).unwrap_or_else(|e| {
            json!({
                "content": [{ "type": "text", "text": format!(r#"{{"code":"INTERNAL_ERROR","message":"{e}"}}"#) }],
                "isError": true
            })
        });
        json_rpc_ok(req_id, value)
    }
}

fn error_call_result(err: &BridgeError) -> CallToolResult {
    CallToolResult {
        content: vec![ContentBlock::Text {
            text: err.to_json_string(),
        }],
        is_error: true,
    }
}

fn json_rpc_ok(id: Value, result: Value) -> String {
    serde_json::to_string(&json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    }))
    .unwrap_or_else(|_| r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32603,"message":"Internal serialization error"}}"#.to_string())
}

fn json_rpc_error(id: Value, code: i64, message: &str) -> String {
    serde_json::to_string(&json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message
        }
    }))
    .unwrap_or_else(|_| r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32603,"message":"Internal serialization error"}}"#.to_string())
}
