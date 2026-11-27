use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fmt;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};

type WsStream = WebSocketStream<MaybeTlsStream<TcpStream>>;

const DEFAULT_TIMEOUT: Duration = Duration::from_millis(15_000);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BridgeError {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

impl BridgeError {
    pub fn editor_unreachable(message: impl Into<String>, details: Option<Value>) -> Self {
        Self {
            code: "EDITOR_UNREACHABLE".to_string(),
            message: message.into(),
            details,
        }
    }

    pub fn timeout(message: impl Into<String>, details: Option<Value>) -> Self {
        Self {
            code: "TIMEOUT".to_string(),
            message: message.into(),
            details,
        }
    }

    pub fn internal(message: impl Into<String>, details: Option<Value>) -> Self {
        Self {
            code: "INTERNAL_ERROR".to_string(),
            message: message.into(),
            details,
        }
    }

    pub fn to_json_string(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| {
            format!(
                r#"{{"code":"{}","message":"{}"}}"#,
                self.code,
                self.message.replace('"', "\\\"")
            )
        })
    }
}

impl fmt::Display for BridgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}", self.code, self.message)
    }
}

impl std::error::Error for BridgeError {}

#[derive(Debug, Serialize)]
struct WsRequest<'a> {
    id: &'a str,
    cmd: &'a str,
    params: &'a Value,
}

#[derive(Debug, Deserialize)]
struct WsResponse {
    id: String,
    ok: bool,
    #[serde(default)]
    result: Option<Value>,
    #[serde(default)]
    error: Option<BridgeError>,
}

pub struct WsClient {
    url: String,
    timeout: Duration,
    stream: Option<WsStream>,
    next_id: u64,
}

impl WsClient {
    pub fn new(url: impl Into<String>) -> Self {
        Self::with_timeout(url, DEFAULT_TIMEOUT)
    }

    pub fn with_timeout(url: impl Into<String>, timeout: Duration) -> Self {
        Self {
            url: url.into(),
            timeout,
            stream: None,
            next_id: 1,
        }
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn is_connected(&self) -> bool {
        self.stream.is_some()
    }

    async fn ensure_connected(&mut self) -> Result<&mut WsStream, BridgeError> {
        if self.stream.is_none() {
            let connect_res = tokio::time::timeout(self.timeout, connect_async(&self.url)).await;
            match connect_res {
                Ok(Ok((ws, _))) => {
                    self.stream = Some(ws);
                }
                Ok(Err(err)) => {
                    return Err(BridgeError::editor_unreachable(
                        format!("Failed to connect to Godot editor at {}: {err}", self.url),
                        Some(json!({ "url": self.url })),
                    ));
                }
                Err(_) => {
                    return Err(BridgeError::editor_unreachable(
                        format!(
                            "Timed out connecting to Godot editor at {} after {}ms",
                            self.url,
                            self.timeout.as_millis()
                        ),
                        Some(json!({ "url": self.url, "timeout_ms": self.timeout.as_millis() })),
                    ));
                }
            }
        }
        Ok(self.stream.as_mut().expect("stream initialized above"))
    }

    pub async fn call(&mut self, cmd: &str, params: &Value) -> Result<Value, BridgeError> {
        let req_id = format!("req_{}", self.next_id);
        self.next_id += 1;

        let req = WsRequest {
            id: &req_id,
            cmd,
            params,
        };
        let payload = serde_json::to_string(&req).map_err(|e| {
            BridgeError::internal(format!("Failed to serialize WebSocket request: {e}"), None)
        })?;

        let was_connected = self.stream.is_some();
        let send_result = {
            let stream = self.ensure_connected().await?;
            stream.send(Message::Text(payload.clone().into())).await
        };

        if let Err(first_err) = send_result {
            self.stream = None;
            if !was_connected {
                return Err(BridgeError::editor_unreachable(
                    format!("Failed to send command '{cmd}': {first_err}"),
                    Some(json!({ "url": self.url, "cmd": cmd })),
                ));
            }
            // Transparently reconnect once if an existing cached connection dropped.
            let stream = self.ensure_connected().await?;
            if let Err(retry_err) = stream.send(Message::Text(payload.into())).await {
                self.stream = None;
                return Err(BridgeError::editor_unreachable(
                    format!("Failed to send command '{cmd}' after reconnect: {retry_err}"),
                    Some(json!({ "url": self.url, "cmd": cmd })),
                ));
            }
        }

        match tokio::time::timeout(self.timeout, self.read_response(&req_id)).await {
            Ok(res) => res,
            Err(_) => {
                // Drop the stream so a late response does not desynchronize subsequent calls.
                self.stream = None;
                Err(BridgeError::timeout(
                    format!(
                        "Timed out waiting for response to '{cmd}' after {}ms",
                        self.timeout.as_millis()
                    ),
                    Some(json!({
                        "cmd": cmd,
                        "id": req_id,
                        "timeout_ms": self.timeout.as_millis()
                    })),
                ))
            }
        }
    }

    async fn read_response(&mut self, expected_id: &str) -> Result<Value, BridgeError> {
        loop {
            let next_msg = {
                let stream = self.stream.as_mut().ok_or_else(|| {
                    BridgeError::editor_unreachable("WebSocket stream unavailable", None)
                })?;
                stream.next().await
            };

            match next_msg {
                Some(Ok(Message::Text(text))) => {
                    let resp: WsResponse = serde_json::from_str(&text).map_err(|e| {
                        BridgeError::internal(
                            format!("Invalid JSON response from Godot editor: {e}"),
                            None,
                        )
                    })?;

                    if resp.id != expected_id {
                        continue;
                    }

                    if resp.ok {
                        return Ok(resp.result.unwrap_or_else(|| json!({})));
                    }

                    return Err(resp.error.unwrap_or_else(|| {
                        BridgeError::internal("Editor returned ok=false without error payload", None)
                    }));
                }
                Some(Ok(Message::Ping(data))) => {
                    if let Some(stream) = self.stream.as_mut() {
                        let _ = stream.send(Message::Pong(data)).await;
                    }
                }
                Some(Ok(Message::Pong(_)))
                | Some(Ok(Message::Binary(_)))
                | Some(Ok(Message::Frame(_))) => continue,
                Some(Ok(Message::Close(_))) | None => {
                    self.stream = None;
                    return Err(BridgeError::editor_unreachable(
                        "WebSocket connection closed by Godot editor",
                        Some(json!({ "url": self.url })),
                    ));
                }
                Some(Err(err)) => {
                    self.stream = None;
                    return Err(BridgeError::editor_unreachable(
                        format!("WebSocket read error: {err}"),
                        Some(json!({ "url": self.url })),
                    ));
                }
            }
        }
    }
}
