use godot_bridge_mcp::cli::{parse_args, run_cli, Command};
use godot_bridge_mcp::mcp::McpServer;
use godot_bridge_mcp::ws_client::WsClient;
use std::time::Duration;
use tokio::io::BufReader;

fn resolve_bridge_url() -> String {
    if let Ok(url) = std::env::var("GODOT_BRIDGE_URL") {
        let trimmed = url.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }

    let host = std::env::var("GODOT_BRIDGE_HOST")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "127.0.0.1".to_string());

    let port = std::env::var("GODOT_BRIDGE_PORT")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "6080".to_string());

    format!("ws://{host}:{port}")
}

fn resolve_timeout() -> Duration {
    std::env::var("GODOT_BRIDGE_TIMEOUT_MS")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|&ms| ms > 0)
        .map(Duration::from_millis)
        .unwrap_or_else(|| Duration::from_millis(15_000))
}

#[tokio::main]
async fn main() {
    let cmd = match parse_args(std::env::args()) {
        Ok(cmd) => cmd,
        Err(err) => {
            eprintln!("Error: {err}");
            std::process::exit(2);
        }
    };

    if cmd != Command::Serve {
        if let Err(err) = run_cli(cmd) {
            eprintln!("Error: {err}");
            std::process::exit(1);
        }
        return;
    }

    let url = resolve_bridge_url();
    let timeout = resolve_timeout();
    let ws_client = WsClient::with_timeout(url, timeout);
    let mut server = McpServer::new(ws_client);

    let stdin = BufReader::new(tokio::io::stdin());
    let stdout = tokio::io::stdout();

    if let Err(err) = server.run_stdio(stdin, stdout).await {
        eprintln!("godot-bridge-mcp stdio error: {err}");
        std::process::exit(1);
    }
}
