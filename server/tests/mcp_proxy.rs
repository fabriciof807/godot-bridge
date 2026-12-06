use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use godot_bridge_mcp::mcp::McpServer;
use godot_bridge_mcp::ws_client::WsClient;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::Message;

async fn unused_ws_url() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    format!("ws://{addr}")
}

#[derive(Debug)]
struct CapturedWsCall {
    id: String,
    cmd: String,
    params: Value,
}

async fn spawn_mock_ws_server<F>(handler: F) -> (String, mpsc::UnboundedReceiver<CapturedWsCall>)
where
    F: Fn(&str, &Value) -> Result<Value, Value> + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    let url = format!("ws://{addr}");
    let (tx, rx) = mpsc::unbounded_channel();
    let handler = std::sync::Arc::new(handler);

    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let tx = tx.clone();
            let handler = handler.clone();
            tokio::spawn(async move {
                let mut ws = match accept_async(stream).await {
                    Ok(ws) => ws,
                    Err(_) => return,
                };
                while let Some(Ok(msg)) = ws.next().await {
                    if let Message::Text(text) = msg {
                        let req: Value = serde_json::from_str(&text).unwrap();
                        let id = req["id"].as_str().unwrap().to_string();
                        let cmd = req["cmd"].as_str().unwrap().to_string();
                        let params = req["params"].clone();

                        let _ = tx.send(CapturedWsCall {
                            id: id.clone(),
                            cmd: cmd.clone(),
                            params: params.clone(),
                        });

                        let resp = match handler(&cmd, &params) {
                            Ok(result) => json!({
                                "id": id,
                                "ok": true,
                                "result": result
                            }),
                            Err(error) => json!({
                                "id": id,
                                "ok": false,
                                "error": error
                            }),
                        };
                        if ws
                            .send(Message::Text(serde_json::to_string(&resp).unwrap().into()))
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                }
            });
        }
    });

    (url, rx)
}

#[tokio::test]
async fn initialize_and_tools_list_work_when_godot_closed() {
    let url = unused_ws_url().await;
    let mut server = McpServer::new(WsClient::new(url));

    let init_resp = server
        .handle_line(
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {},
                    "clientInfo": { "name": "test-client", "version": "1.0" }
                }
            })
            .to_string(),
        )
        .await
        .expect("initialize must return a response");

    let init_json: Value = serde_json::from_str(&init_resp).unwrap();
    assert_eq!(init_json["id"], 1);
    assert_eq!(init_json["result"]["protocolVersion"], "2024-11-05");
    assert_eq!(
        init_json["result"]["serverInfo"]["name"],
        "godot-bridge-mcp"
    );

    // notifications/initialized must produce no response.
    let notif_resp = server
        .handle_line(
            &json!({
                "jsonrpc": "2.0",
                "method": "notifications/initialized"
            })
            .to_string(),
        )
        .await;
    assert!(notif_resp.is_none());

    // tools/list must list all 12 tools without connecting to WebSocket.
    let list_resp = server
        .handle_line(
            &json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/list"
            })
            .to_string(),
        )
        .await
        .expect("tools/list must return a response");

    let list_json: Value = serde_json::from_str(&list_resp).unwrap();
    let tools = list_json["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 14);

    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        vec![
            "godot_status",
            "editor_scene_tree",
            "editor_mutate_scene",
            "editor_scene_file",
            "editor_run",
            "editor_eval",
            "runtime_ui_tree",
            "runtime_screenshot",
            "runtime_input",
            "runtime_eval",
            "runtime_logs",
            "godot_run_tests",
            "godot_check",
            "godot_profile",
        ]
    );
    let rt = tools
        .iter()
        .find(|t| t["name"] == "godot_run_tests")
        .unwrap();
    let schema = &rt["inputSchema"];
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(
        schema["properties"]["suite"]["enum"],
        json!(["dotnet", "gdscript", "scene", "all"])
    );
    assert_eq!(
        schema["properties"]["build"]["enum"],
        json!(["auto", "always", "never"])
    );
    assert_eq!(schema["properties"]["timeout_ms"]["minimum"], 1000);
    assert_eq!(schema["properties"]["paths"]["items"]["type"], "string");
    for k in ["fail_fast", "include_logs", "render"] {
        assert_eq!(schema["properties"][k]["type"], "boolean");
    }
    assert!(!server.ws_client().is_connected());
}

#[tokio::test]
async fn unreachable_editor_returns_structured_mcp_error_without_crashing() {
    let url = unused_ws_url().await;
    let mut server = McpServer::new(WsClient::with_timeout(url, Duration::from_millis(500)));

    let call_resp = server
        .handle_line(
            &json!({
                "jsonrpc": "2.0",
                "id": 10,
                "method": "tools/call",
                "params": {
                    "name": "godot_status",
                    "arguments": {}
                }
            })
            .to_string(),
        )
        .await
        .expect("tools/call must return a response");

    let call_json: Value = serde_json::from_str(&call_resp).unwrap();
    assert_eq!(call_json["id"], 10);
    assert_eq!(call_json["result"]["isError"], true);
    let err_text = call_json["result"]["content"][0]["text"].as_str().unwrap();
    let err_payload: Value = serde_json::from_str(err_text).unwrap();
    assert_eq!(err_payload["code"], "EDITOR_UNREACHABLE");

    // Server must still respond to subsequent requests.
    let ping_resp = server
        .handle_line(r#"{"jsonrpc":"2.0","id":11,"method":"ping"}"#)
        .await
        .unwrap();
    let ping_json: Value = serde_json::from_str(&ping_resp).unwrap();
    assert_eq!(ping_json["id"], 11);
    assert_eq!(ping_json["result"], json!({}));
}

#[tokio::test]
async fn all_tools_forward_wire_commands_and_reuse_connection() {
    let (url, mut rx) = spawn_mock_ws_server(|cmd, params| {
        Ok(json!({
            "echo_cmd": cmd,
            "echo_params": params
        }))
    })
    .await;

    let mut server = McpServer::new(WsClient::new(url));
    assert!(!server.ws_client().is_connected());

    let cases = vec![
        ("godot_status", "godot.status", json!({})),
        (
            "editor_scene_tree",
            "editor.scene_tree",
            json!({ "max_depth": 3 }),
        ),
        (
            "editor_mutate_scene",
            "editor.mutate_scene",
            json!({ "ops": [{ "op": "remove_node", "node_path": "UI/Old" }] }),
        ),
        (
            "editor_scene_file",
            "editor.scene_file",
            json!({ "action": "list_open" }),
        ),
        ("editor_run", "editor.run", json!({ "action": "play_main" })),
        (
            "editor_eval",
            "editor.eval",
            json!({ "code": "root.name", "read_only": true }),
        ),
        (
            "runtime_ui_tree",
            "runtime.ui_tree",
            json!({ "max_nodes": 50 }),
        ),
        (
            "runtime_screenshot",
            "runtime.screenshot",
            json!({ "include_image": false }),
        ),
        (
            "runtime_input",
            "runtime.input",
            json!({ "steps": [{ "type": "action", "name": "ui_accept" }] }),
        ),
        (
            "runtime_eval",
            "runtime.eval",
            json!({ "node_path": "/root", "expr": "1 + 1" }),
        ),
        ("runtime_logs", "runtime.logs", json!({ "since_id": 5 })),
    ];

    for (idx, (tool_name, expected_cmd, args)) in cases.into_iter().enumerate() {
        let resp_str = server
            .handle_line(
                &json!({
                    "jsonrpc": "2.0",
                    "id": idx + 1,
                    "method": "tools/call",
                    "params": {
                        "name": tool_name,
                        "arguments": args
                    }
                })
                .to_string(),
            )
            .await
            .unwrap();

        assert!(server.ws_client().is_connected());

        let resp_json: Value = serde_json::from_str(&resp_str).unwrap();
        assert!(resp_json["result"].get("isError").is_none());

        let text = resp_json["result"]["content"][0]["text"].as_str().unwrap();
        let body: Value = serde_json::from_str(text).unwrap();
        assert_eq!(body["echo_cmd"], expected_cmd);
        assert_eq!(body["echo_params"], args);

        let captured = rx.recv().await.unwrap();
        assert_eq!(captured.cmd, expected_cmd);
        assert_eq!(captured.params, args);
        assert!(!captured.id.is_empty());
    }
}

#[tokio::test]
async fn runtime_screenshot_attaches_base64_image_content_when_include_image_true() {
    let temp_dir = std::env::temp_dir();
    let shot_path = temp_dir.join(format!("godot_bridge_test_shot_{}.png", std::process::id()));
    // Minimal PNG-like bytes for testing base64 encoding
    let fake_png: Vec<u8> = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3, 4];
    tokio::fs::write(&shot_path, &fake_png).await.unwrap();
    let shot_path_str = shot_path.to_string_lossy().to_string();
    let shot_path_for_server = shot_path_str.clone();

    let (url, _rx) = spawn_mock_ws_server(move |cmd, _params| {
        assert_eq!(cmd, "runtime.screenshot");
        Ok(json!({
            "path": shot_path_for_server,
            "width": 1280,
            "height": 720
        }))
    })
    .await;

    let mut server = McpServer::new(WsClient::new(url));

    // Default include_image (omitted -> true)
    let resp_str = server
        .handle_line(
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {
                    "name": "runtime_screenshot",
                    "arguments": {}
                }
            })
            .to_string(),
        )
        .await
        .unwrap();

    let resp_json: Value = serde_json::from_str(&resp_str).unwrap();
    let content = resp_json["result"]["content"].as_array().unwrap();
    assert_eq!(content.len(), 2);
    assert_eq!(content[0]["type"], "text");
    let text_json: Value = serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(text_json["path"], shot_path_str);
    assert_eq!(text_json["width"], 1280);
    assert_eq!(text_json["height"], 720);

    assert_eq!(content[1]["type"], "image");
    assert_eq!(content[1]["mimeType"], "image/png");
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(content[1]["data"].as_str().unwrap())
        .unwrap();
    assert_eq!(decoded, fake_png);

    // With include_image: false, only the text block is returned
    let resp_no_img = server
        .handle_line(
            &json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {
                    "name": "runtime_screenshot",
                    "arguments": { "include_image": false }
                }
            })
            .to_string(),
        )
        .await
        .unwrap();
    let resp_no_img_json: Value = serde_json::from_str(&resp_no_img).unwrap();
    let content_no_img = resp_no_img_json["result"]["content"].as_array().unwrap();
    assert_eq!(content_no_img.len(), 1);
    assert_eq!(content_no_img[0]["type"], "text");

    let _ = tokio::fs::remove_file(&shot_path).await;
}

#[tokio::test]
async fn godot_error_and_timeout_map_to_is_error_true() {
    let (url, _rx) = spawn_mock_ws_server(|_cmd, _params| {
        Err(json!({
            "code": "NODE_NOT_FOUND",
            "message": "Node not found: UI/Missing",
            "details": { "path": "UI/Missing" }
        }))
    })
    .await;

    let mut server = McpServer::new(WsClient::new(url));
    let resp_str = server
        .handle_line(
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {
                    "name": "editor_scene_tree",
                    "arguments": { "root_path": "UI/Missing" }
                }
            })
            .to_string(),
        )
        .await
        .unwrap();
    let resp_json: Value = serde_json::from_str(&resp_str).unwrap();
    assert_eq!(resp_json["result"]["isError"], true);
    let err: Value =
        serde_json::from_str(resp_json["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(err["code"], "NODE_NOT_FOUND");

    // Now test timeout with a silent mock server
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let silent_url = format!("ws://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        if let Ok((stream, _)) = listener.accept().await {
            let mut ws = accept_async(stream).await.unwrap();
            while let Some(Ok(_)) = ws.next().await {
                // Intentionally never reply
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        }
    });

    let mut timeout_server = McpServer::new(WsClient::with_timeout(
        silent_url,
        Duration::from_millis(100),
    ));
    let timeout_resp = timeout_server
        .handle_line(
            &json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {
                    "name": "godot_status",
                    "arguments": {}
                }
            })
            .to_string(),
        )
        .await
        .unwrap();
    let timeout_json: Value = serde_json::from_str(&timeout_resp).unwrap();
    assert_eq!(timeout_json["result"]["isError"], true);
    let err: Value = serde_json::from_str(
        timeout_json["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(err["code"], "TIMEOUT");
}

#[tokio::test]
async fn stdio_ndjson_loop_processes_multiple_messages() {
    let (url, _rx) = spawn_mock_ws_server(|_cmd, _params| {
        Ok(json!({ "godot_version": "4.4.1", "runtime_state": "stopped" }))
    })
    .await;

    let (client_in, server_in) = tokio::io::duplex(4096);
    let (server_out, client_out) = tokio::io::duplex(4096);

    let mut server = McpServer::new(WsClient::new(url));
    let server_task = tokio::spawn(async move {
        server
            .run_stdio(BufReader::new(server_in), server_out)
            .await
            .unwrap();
    });

    let mut writer = client_in;
    let mut reader = BufReader::new(client_out);

    writer
        .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n")
        .await
        .unwrap();
    writer
        .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n")
        .await
        .unwrap();
    writer
        .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"godot_status\",\"arguments\":{}}}\n")
        .await
        .unwrap();
    writer.shutdown().await.unwrap();

    let mut line1 = String::new();
    reader.read_line(&mut line1).await.unwrap();
    let j1: Value = serde_json::from_str(&line1).unwrap();
    assert_eq!(j1["id"], 1);
    assert_eq!(j1["result"]["serverInfo"]["name"], "godot-bridge-mcp");

    let mut line2 = String::new();
    reader.read_line(&mut line2).await.unwrap();
    let j2: Value = serde_json::from_str(&line2).unwrap();
    assert_eq!(j2["id"], 2);
    let text: Value =
        serde_json::from_str(j2["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(text["godot_version"], "4.4.1");

    server_task.await.unwrap();
}

#[tokio::test]
async fn v1_1_schemas_and_forwarding_support_new_actions_resources_and_modes() {
    let (url, mut rx) = spawn_mock_ws_server(|cmd, params| {
        Ok(json!({
            "echo_cmd": cmd,
            "echo_params": params
        }))
    })
    .await;

    let mut server = McpServer::new(WsClient::new(url));

    // Verify v1.1 tool schemas via tools/list.
    let list_resp = server
        .handle_line(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }).to_string())
        .await
        .unwrap();
    let list_json: Value = serde_json::from_str(&list_resp).unwrap();
    let tools = list_json["result"]["tools"].as_array().unwrap();
    let find_tool = |name: &str| -> &Value {
        tools
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("missing tool {name}"))
    };

    let editor_eval = find_tool("editor_eval");
    assert_eq!(editor_eval["inputSchema"]["required"], json!(["code"]));
    assert_eq!(
        editor_eval["inputSchema"]["properties"]["read_only"]["type"],
        "boolean"
    );

    let scene_file = find_tool("editor_scene_file");
    assert_eq!(
        scene_file["inputSchema"]["properties"]["action"]["enum"],
        json!(["new", "open", "save", "save_as", "list_open"])
    );
    assert_eq!(
        scene_file["inputSchema"]["properties"]["root_type"]["type"],
        "string"
    );
    assert_eq!(
        scene_file["inputSchema"]["properties"]["root_name"]["type"],
        "string"
    );

    let ui_tree = find_tool("runtime_ui_tree");
    assert_eq!(
        ui_tree["inputSchema"]["properties"]["mode"]["enum"],
        json!(["ui", "all"])
    );
    assert_eq!(
        ui_tree["inputSchema"]["properties"]["max_depth"]["maximum"],
        32
    );

    let runtime_eval = find_tool("runtime_eval");
    assert!(
        runtime_eval["inputSchema"]["properties"]["properties"]["description"]
            .as_str()
            .unwrap()
            .contains("Callable")
    );

    // Verify forwarding of v1.1 payloads.
    let v1_1_cases = vec![
        (
            "editor_scene_file",
            "editor.scene_file",
            json!({
                "action": "new",
                "path": "res://scenes/main.tscn",
                "root_type": "Node3D",
                "root_name": "Main"
            }),
        ),
        (
            "editor_mutate_scene",
            "editor.mutate_scene",
            json!({
                "ops": [
                    {
                        "op": "add_node",
                        "parent_path": ".",
                        "type": "MeshInstance3D",
                        "name": "Box",
                        "props": {
                            "mesh": { "$new": "BoxMesh", "props": { "size": [1.0, 2.0, 1.0] } },
                            "material_override": { "$res": "res://materials/wood.tres" }
                        }
                    },
                    {
                        "op": "set_property",
                        "node_path": "Box/Collision",
                        "property": "shape",
                        "value": { "$new": "BoxShape3D", "props": { "size": [1.0, 2.0, 1.0] } }
                    }
                ]
            }),
        ),
        (
            "runtime_ui_tree",
            "runtime.ui_tree",
            json!({ "mode": "all", "max_depth": 6 }),
        ),
    ];

    for (idx, (tool_name, expected_cmd, args)) in v1_1_cases.into_iter().enumerate() {
        let resp_str = server
            .handle_line(
                &json!({
                    "jsonrpc": "2.0",
                    "id": idx + 10,
                    "method": "tools/call",
                    "params": {
                        "name": tool_name,
                        "arguments": args
                    }
                })
                .to_string(),
            )
            .await
            .unwrap();
        let resp_json: Value = serde_json::from_str(&resp_str).unwrap();
        assert!(resp_json["result"].get("isError").is_none());

        let captured = rx.recv().await.unwrap();
        assert_eq!(captured.cmd, expected_cmd);
        assert_eq!(captured.params, args);
    }
}

#[tokio::test]
async fn editor_mutate_scene_schema_documents_op_fields() {
    let (url, _rx) = spawn_mock_ws_server(|_cmd, _params| Ok(json!({}))).await;
    let mut server = McpServer::new(WsClient::new(url));

    let list_resp = server
        .handle_line(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }).to_string())
        .await
        .unwrap();
    let list_json: Value = serde_json::from_str(&list_resp).unwrap();
    let tools = list_json["result"]["tools"].as_array().unwrap();
    let mutate = tools
        .iter()
        .find(|t| t["name"] == "editor_mutate_scene")
        .expect("missing tool editor_mutate_scene");

    let ops = &mutate["inputSchema"]["properties"]["ops"];
    let ops_desc = ops["description"].as_str().unwrap();
    assert!(
        ops_desc.contains("parent_path") && ops_desc.contains("node_path"),
        "ops description must document parent_path and node_path: {ops_desc}"
    );

    let items = &ops["items"];
    assert_eq!(items["additionalProperties"], json!(false));
    assert_eq!(items["required"], json!(["op"]));

    let props = items["properties"].as_object().unwrap();
    let mut actual_keys: Vec<&str> = props.keys().map(String::as_str).collect();
    actual_keys.sort_unstable();
    let mut expected_keys = vec![
        "op",
        "parent_path",
        "type",
        "scene_path",
        "name",
        "props",
        "node_path",
        "property",
        "value",
        "new_parent_path",
        "index",
        "new_name",
    ];
    expected_keys.sort_unstable();
    assert_eq!(actual_keys, expected_keys);

    assert_eq!(props["parent_path"]["type"], "string");
    assert_eq!(props["props"]["type"], "object");
    assert_eq!(props["index"]["type"], "integer");
    assert!(
        props["value"].get("type").is_none(),
        "value must accept any JSON type"
    );
}

#[tokio::test]
async fn initialize_sets_identity_and_sends_bridge_hello_on_first_tool_call() {
    let (url, mut rx) = spawn_mock_ws_server(|cmd, _params| {
        if cmd == "bridge.hello" {
            Ok(json!({ "accepted": true }))
        } else {
            Ok(json!({ "godot_version": "4.4.1" }))
        }
    })
    .await;

    let mut server = McpServer::new(WsClient::new(url));

    // Verify extract_client_identity fallback chain without mutating process env
    let fallback_env = McpServer::extract_client_identity(None, Some("pi-custom"));
    assert_eq!(fallback_env.client_name, "pi-custom");
    assert_eq!(fallback_env.client_version, None);

    let fallback_default = McpServer::extract_client_identity(Some(&json!({})), Some("  "));
    assert_eq!(fallback_default.client_name, "mcp-client");

    // initialize must NOT connect to WS
    let init_resp = server
        .handle_line(
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2024-11-05",
                    "clientInfo": { "name": "claude-code", "version": "2.1.0" }
                }
            })
            .to_string(),
        )
        .await
        .unwrap();
    let init_json: Value = serde_json::from_str(&init_resp).unwrap();
    assert_eq!(init_json["id"], 1);
    assert!(!server.ws_client().is_connected());

    // First tool call connects, sends bridge.hello, then sends godot.status
    let call_resp = server
        .handle_line(
            &json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": { "name": "godot_status", "arguments": {} }
            })
            .to_string(),
        )
        .await
        .unwrap();
    let call_json: Value = serde_json::from_str(&call_resp).unwrap();
    assert!(call_json["result"].get("isError").is_none());

    let hello = rx.recv().await.unwrap();
    assert_eq!(hello.cmd, "bridge.hello");
    assert!(hello.id.starts_with("hello_"));
    assert_eq!(hello.params["client_name"], "claude-code");
    assert_eq!(hello.params["client_version"], "2.1.0");
    assert_eq!(hello.params["proxy_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(hello.params["pid"], std::process::id());
    assert!(hello.params["cwd"].as_str().is_some());

    let status = rx.recv().await.unwrap();
    assert_eq!(status.cmd, "godot.status");

    // Subsequent call reuses existing connection without re-sending bridge.hello
    let _ = server
        .handle_line(
            &json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": { "name": "godot_status", "arguments": {} }
            })
            .to_string(),
        )
        .await
        .unwrap();
    let status2 = rx.recv().await.unwrap();
    assert_eq!(status2.cmd, "godot.status");
}

#[tokio::test]
async fn unknown_command_for_bridge_hello_is_ignored_silently() {
    let (url, mut rx) = spawn_mock_ws_server(|cmd, _params| {
        if cmd == "bridge.hello" {
            Err(json!({
                "code": "UNKNOWN_COMMAND",
                "message": "Unknown command: bridge.hello"
            }))
        } else {
            Ok(json!({ "godot_version": "4.3.0" }))
        }
    })
    .await;

    let mut server = McpServer::new(WsClient::new(url));
    server
        .handle_line(
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": { "clientInfo": { "name": "pi" } }
            })
            .to_string(),
        )
        .await
        .unwrap();

    let call_resp = server
        .handle_line(
            &json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": { "name": "godot_status", "arguments": {} }
            })
            .to_string(),
        )
        .await
        .unwrap();
    let call_json: Value = serde_json::from_str(&call_resp).unwrap();
    assert!(
        call_json["result"].get("isError").is_none(),
        "tool call must succeed despite UNKNOWN_COMMAND on bridge.hello: {call_json}"
    );
    assert!(server.ws_client().is_connected());

    let first = rx.recv().await.unwrap();
    assert_eq!(first.cmd, "bridge.hello");
    let second = rx.recv().await.unwrap();
    assert_eq!(second.cmd, "godot.status");
}

#[tokio::test]
async fn bridge_hello_socket_close_drops_stream_and_returns_error() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());

    tokio::spawn(async move {
        if let Ok((stream, _)) = listener.accept().await {
            let mut ws = accept_async(stream).await.unwrap();
            if let Some(Ok(Message::Text(_))) = ws.next().await {
                let _ = ws.close(None).await;
            }
        }
    });

    let mut client = WsClient::with_timeout(url, Duration::from_secs(2));
    client.set_client_identity(godot_bridge_mcp::ws_client::ClientIdentity {
        client_name: "test".to_string(),
        client_version: None,
        proxy_version: "0.1.0".to_string(),
        pid: 1,
        cwd: None,
    });
    let err = client.call("godot.status", &json!({})).await.unwrap_err();
    assert_eq!(err.code, "EDITOR_UNREACHABLE");
    assert!(!client.is_connected());
}

#[tokio::test]
async fn run_stdio_proactively_connects_when_godot_open_and_stays_resilient_when_closed() {
    // 1. Godot open: notifications/initialized triggers bridge.hello immediately without any tools/call
    let (url, mut rx) = spawn_mock_ws_server(|cmd, _params| {
        if cmd == "bridge.hello" {
            Ok(json!({ "accepted": true }))
        } else {
            Ok(json!({}))
        }
    })
    .await;

    let (client_in, server_in) = tokio::io::duplex(4096);
    let (server_out, client_out) = tokio::io::duplex(4096);

    let mut server = McpServer::new(WsClient::new(url));
    let server_task = tokio::spawn(async move {
        server
            .run_stdio(BufReader::new(server_in), server_out)
            .await
            .unwrap();
    });

    let mut writer = client_in;
    let mut reader = BufReader::new(client_out);

    writer
        .write_all(
            b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"clientInfo\":{\"name\":\"pi\",\"version\":\"0.5\"}}}\n",
        )
        .await
        .unwrap();

    let mut init_line = String::new();
    reader.read_line(&mut init_line).await.unwrap();
    let init_json: Value = serde_json::from_str(&init_line).unwrap();
    assert_eq!(init_json["id"], 1);

    // No WS call should have happened on initialize alone
    assert!(rx.try_recv().is_err());

    writer
        .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n")
        .await
        .unwrap();

    // Expect proactive bridge.hello right after notifications/initialized
    let hello = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .expect("timed out waiting for proactive bridge.hello")
        .expect("channel closed");
    assert_eq!(hello.cmd, "bridge.hello");
    assert_eq!(hello.params["client_name"], "pi");
    assert_eq!(hello.params["client_version"], "0.5");

    writer.shutdown().await.unwrap();
    server_task.await.unwrap();

    // 2. Godot closed: run_stdio handles initialize + notifications/initialized + ping cleanly
    let closed_url = unused_ws_url().await;
    let (client_in2, server_in2) = tokio::io::duplex(4096);
    let (server_out2, client_out2) = tokio::io::duplex(4096);
    let mut closed_server = McpServer::new(WsClient::new(closed_url));
    let closed_task = tokio::spawn(async move {
        closed_server
            .run_stdio(BufReader::new(server_in2), server_out2)
            .await
            .unwrap();
    });

    let mut writer2 = client_in2;
    let mut reader2 = BufReader::new(client_out2);
    writer2
        .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n")
        .await
        .unwrap();
    writer2
        .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n")
        .await
        .unwrap();
    writer2
        .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n")
        .await
        .unwrap();
    writer2.shutdown().await.unwrap();

    let mut l1 = String::new();
    reader2.read_line(&mut l1).await.unwrap();
    let j1: Value = serde_json::from_str(&l1).unwrap();
    assert_eq!(j1["id"], 1);

    let mut l2 = String::new();
    reader2.read_line(&mut l2).await.unwrap();
    let j2: Value = serde_json::from_str(&l2).unwrap();
    assert_eq!(j2["id"], 2);
    assert_eq!(j2["result"], json!({}));

    closed_task.await.unwrap();
}

async fn call_tool(server: &mut McpServer, args: Value) -> Value {
    let resp = server
        .handle_line(
            &json!({"jsonrpc":"2.0","id":77,"method":"tools/call",
                "params":{"name":"godot_run_tests","arguments":args}})
            .to_string(),
        )
        .await
        .unwrap();
    serde_json::from_str(&resp).unwrap()
}

#[tokio::test]
async fn run_tests_invalid_params_returns_invalid_params_error() {
    let url = unused_ws_url().await;
    let mut server = McpServer::new(WsClient::with_timeout(url, Duration::from_millis(500)));
    let v = call_tool(&mut server, json!({"suite": "core"})).await;
    assert_eq!(v["result"]["isError"], true);
    let text = v["result"]["content"][0]["text"].as_str().unwrap();
    let e: Value = serde_json::from_str(text).unwrap();
    assert_eq!(e["code"], "INVALID_PARAMS");
}

#[tokio::test]
async fn run_tests_runs_locally_without_godot_and_reports_no_tests() {
    let url = unused_ws_url().await;
    let mut server = McpServer::new(WsClient::with_timeout(url, Duration::from_millis(500)));
    let dir = tempfile::tempdir().unwrap();
    let v = call_tool(&mut server, json!({"project": dir.path()})).await;
    assert!(v["result"].get("isError").is_none());
    let text = v["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("\"ok\":false"), "{text}");
    assert!(text.contains("no_tests_run"), "{text}");
}
