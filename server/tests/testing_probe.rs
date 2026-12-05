//! Editor probe used by `godot_run_tests` to learn the Godot executable and project dir.
//! A slow editor must never be mistaken for a closed one (silent fallback to another project).

use futures_util::{SinkExt, StreamExt};
use godot_bridge_mcp::testing::run::probe_editor;
use godot_bridge_mcp::ws_client::WsClient;
use serde_json::json;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::Message;

/// Mock editor answering `godot.status` after `delay`; `None` means never answer.
async fn mock_editor(delay: Option<Duration>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let Ok(mut ws) = accept_async(stream).await else {
                    return;
                };
                while let Some(Ok(Message::Text(text))) = ws.next().await {
                    let req: serde_json::Value = serde_json::from_str(&text).unwrap();
                    let Some(delay) = delay else { continue };
                    tokio::time::sleep(delay).await;
                    let resp = json!({
                        "id": req["id"], "ok": true,
                        "result": {"executable_path": "/usr/bin/godot", "project_dir": "/p/game"}
                    });
                    let _ = ws.send(Message::Text(resp.to_string().into())).await;
                }
            });
        }
    });
    url
}

#[tokio::test]
async fn closed_editor_is_none() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", l.local_addr().unwrap());
    drop(l);
    let mut ws = WsClient::with_timeout(url, Duration::from_secs(1));
    let got = probe_editor(&mut ws, Duration::from_millis(300)).await;
    assert_eq!(got.unwrap(), None);
}

#[tokio::test]
async fn slow_editor_within_budget_is_used() {
    // Slower than the old fixed 500 ms budget scaled down: 400 ms reply vs 300 ms "old" budget.
    let url = mock_editor(Some(Duration::from_millis(400))).await;
    let mut ws = WsClient::with_timeout(url, Duration::from_secs(5));
    let info = probe_editor(&mut ws, Duration::from_secs(2))
        .await
        .unwrap()
        .expect("editor info");
    assert_eq!(info.project_dir.unwrap().to_str().unwrap(), "/p/game");
    assert_eq!(info.executable.unwrap().to_str().unwrap(), "/usr/bin/godot");
}

#[tokio::test]
async fn connected_but_silent_editor_is_an_error_not_none() {
    let url = mock_editor(None).await;
    let mut ws = WsClient::with_timeout(url, Duration::from_secs(5));
    let err = probe_editor(&mut ws, Duration::from_millis(300))
        .await
        .expect_err("must not silently fall back to another project");
    assert!(err.contains("did not answer"), "{err}");
}
