use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::tools::{get_gpu_status, get_pc_specs, run_shell_command};

pub const SERVER_NAME: &str = "Remote-PC-Bridge";
pub const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const PROTOCOL_VERSION: &str = "2024-11-05";

#[derive(Debug, Clone, Deserialize)]
pub struct JsonRpcRequest {
    pub jsonrpc: String,
    #[serde(default)]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcError {
    pub code: i64,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl JsonRpcResponse {
    pub fn ok(id: Option<Value>, result: Value) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: Option<Value>, code: i64, message: impl Into<String>) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: None,
            error: Some(JsonRpcError {
                code,
                message: message.into(),
                data: None,
            }),
        }
    }
}

#[derive(Debug, Clone)]
pub struct McpHandler {
    pub command_timeout_secs: u64,
}

impl Default for McpHandler {
    fn default() -> Self {
        Self {
            command_timeout_secs: 30,
        }
    }
}

impl McpHandler {
    pub fn new(command_timeout_secs: u64) -> Self {
        Self {
            command_timeout_secs,
        }
    }

    pub async fn handle_raw_json(&self, raw: &str) -> Option<JsonRpcResponse> {
        let req: JsonRpcRequest = match serde_json::from_str(raw) {
            Ok(r) => r,
            Err(e) => {
                return Some(JsonRpcResponse::err(
                    None,
                    -32700,
                    format!("Parse error: {e}"),
                ));
            }
        };
        self.handle_request(req).await
    }

    pub async fn handle_request(&self, req: JsonRpcRequest) -> Option<JsonRpcResponse> {
        if req.jsonrpc != "2.0" {
            return Some(JsonRpcResponse::err(
                req.id,
                -32600,
                "Invalid Request: jsonrpc must be \"2.0\"",
            ));
        }

        // Notifications have no id and expect no response.
        let is_notification = req.id.is_none();

        match req.method.as_str() {
            "initialize" => {
                let result = json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {
                        "tools": {}
                    },
                    "serverInfo": {
                        "name": SERVER_NAME,
                        "version": SERVER_VERSION
                    }
                });
                Some(JsonRpcResponse::ok(req.id, result))
            }
            "notifications/initialized" | "notifications/cancelled" => None,
            "ping" => {
                if is_notification {
                    None
                } else {
                    Some(JsonRpcResponse::ok(req.id, json!({})))
                }
            }
            "tools/list" => {
                let tools = json!({
                    "tools": [
                        {
                            "name": "get_pc_specs",
                            "description": "원격 컴퓨터의 CPU, RAM, 디스크 및 OS 사양을 반환합니다.",
                            "inputSchema": {
                                "type": "object",
                                "properties": {},
                                "additionalProperties": false
                            }
                        },
                        {
                            "name": "get_gpu_status",
                            "description": "원격 컴퓨터의 NVIDIA GPU 모델명, 사용률(%), VRAM(MB), 온도(°C)를 반환합니다.",
                            "inputSchema": {
                                "type": "object",
                                "properties": {},
                                "additionalProperties": false
                            }
                        },
                        {
                            "name": "run_command",
                            "description": "원격 컴퓨터에서 쉘 명령어를 실행하고 결과를 반환합니다.",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "command": {
                                        "type": "string",
                                        "description": "실행할 쉘 명령어"
                                    }
                                },
                                "required": ["command"],
                                "additionalProperties": false
                            }
                        }
                    ]
                });
                Some(JsonRpcResponse::ok(req.id, tools))
            }
            "tools/call" => {
                let params = req.params.unwrap_or_else(|| json!({}));
                let name = match params.get("name").and_then(Value::as_str) {
                    Some(n) => n,
                    None => {
                        return Some(JsonRpcResponse::err(
                            req.id,
                            -32602,
                            "Invalid params: missing tool name",
                        ));
                    }
                };
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));

                let tool_result = match name {
                    "get_pc_specs" => {
                        let specs = get_pc_specs().await;
                        let text = serde_json::to_string(&specs).unwrap_or_default();
                        json!({
                            "content": [{ "type": "text", "text": text }],
                            "isError": false
                        })
                    }
                    "get_gpu_status" => {
                        let gpu = get_gpu_status().await;
                        let text = serde_json::to_string(&gpu).unwrap_or_default();
                        json!({
                            "content": [{ "type": "text", "text": text }],
                            "isError": false
                        })
                    }
                    "run_command" => {
                        let command = match args.get("command").and_then(Value::as_str) {
                            Some(c) => c,
                            None => {
                                return Some(JsonRpcResponse::err(
                                    req.id,
                                    -32602,
                                    "Invalid params: missing 'command' string argument",
                                ));
                            }
                        };
                        let output = run_shell_command(command, self.command_timeout_secs).await;
                        json!({
                            "content": [{ "type": "text", "text": output }],
                            "isError": false
                        })
                    }
                    unknown => {
                        return Some(JsonRpcResponse::err(
                            req.id,
                            -32602,
                            format!("Unknown tool: {unknown}"),
                        ));
                    }
                };

                Some(JsonRpcResponse::ok(req.id, tool_result))
            }
            other => {
                if is_notification {
                    None
                } else {
                    Some(JsonRpcResponse::err(
                        req.id,
                        -32601,
                        format!("Method not found: {other}"),
                    ))
                }
            }
        }
    }
}
