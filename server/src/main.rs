use godot_bridge_mcp::cli::{parse_args, run_cli, run_doctor, Command};
use godot_bridge_mcp::mcp::McpServer;
use godot_bridge_mcp::ws_client::{resolve_bridge_url, resolve_timeout, WsClient};
use std::io::Write;
use tokio::io::BufReader;

#[tokio::main]
async fn main() {
    let cmd = match parse_args(std::env::args()) {
        Ok(cmd) => cmd,
        Err(err) => {
            eprintln!("Error: {err}");
            std::process::exit(2);
        }
    };

    match cmd {
        Command::Serve => {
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
        Command::Doctor { url, json } => {
            let report = run_doctor(url.as_deref()).await;
            if json {
                let formatted = serde_json::to_string_pretty(&report).unwrap_or_else(|e| {
                    format!(
                        r#"{{"ok":false,"url":"{}","error":"Failed to serialize report: {e}"}}"#,
                        report.url
                    )
                });
                println!("{formatted}");
                let _ = std::io::stdout().flush();
            } else if report.ok {
                println!(
                    "Connected to Godot Bridge at {} ({}ms)",
                    report.url,
                    report.latency_ms.unwrap_or(0)
                );
                if let Some(ref ver) = report.godot_version {
                    println!("  Godot version: {ver}");
                }
                if let Some(ref proj) = report.project_name {
                    println!("  Project:       {proj}");
                }
                if let Some(ref scene) = report.active_scene {
                    println!("  Active scene:  {scene}");
                }
                if let Some(ref rt) = report.runtime_state {
                    println!("  Runtime state: {rt}");
                }
            } else {
                eprintln!(
                    "Godot Bridge unreachable at {}: {}",
                    report.url,
                    report.error.as_deref().unwrap_or("unknown error")
                );
            }
            if !report.ok {
                std::process::exit(1);
            }
        }
        Command::Test { params } => {
            let env = godot_bridge_mcp::testing::Env::from_process();
            let mut ws = WsClient::with_timeout(resolve_bridge_url(), resolve_timeout());
            let editor = match godot_bridge_mcp::testing::run::fetch_editor_info(&mut ws).await {
                Ok(e) => e,
                Err(err) => {
                    eprintln!("Error: {err}");
                    std::process::exit(2);
                }
            };
            match godot_bridge_mcp::testing::run::run_tests(&params, &env, editor.as_ref()).await {
                Ok(report) => {
                    let text = serde_json::to_string(&report)
                        .unwrap_or_else(|e| format!(r#"{{"ok":false,"error":"{e}"}}"#));
                    println!("{text}");
                    let _ = std::io::stdout().flush();
                    if !report.ok {
                        std::process::exit(1);
                    }
                }
                Err(err) => {
                    eprintln!("Error: {err}");
                    std::process::exit(2);
                }
            }
        }
        Command::Check { params } => {
            let env = godot_bridge_mcp::testing::Env::from_process();
            let mut ws = WsClient::with_timeout(resolve_bridge_url(), resolve_timeout());
            let editor = match godot_bridge_mcp::testing::run::fetch_editor_info(&mut ws).await {
                Ok(e) => e,
                Err(err) => {
                    eprintln!("Error: {err}");
                    std::process::exit(2);
                }
            };
            match godot_bridge_mcp::checking::run_check(&params, &env, editor.as_ref()).await {
                Ok(report) => {
                    let text = serde_json::to_string(&report)
                        .unwrap_or_else(|e| format!(r#"{{"ok":false,"error":"{e}"}}"#));
                    println!("{text}");
                    let _ = std::io::stdout().flush();
                    if !report.ok {
                        std::process::exit(1);
                    }
                }
                Err(err) => {
                    eprintln!("Error: {err}");
                    std::process::exit(2);
                }
            }
        }
        Command::Profile { params } => {
            let env = godot_bridge_mcp::testing::Env::from_process();
            let mut ws = WsClient::with_timeout(resolve_bridge_url(), resolve_timeout());
            let res = if params.mode == Some(godot_bridge_mcp::profiling::ProfileMode::Live) {
                godot_bridge_mcp::profiling::run_profile(&params, &env, None, Some(&mut ws)).await
            } else {
                let editor = match godot_bridge_mcp::testing::run::fetch_editor_info(&mut ws).await
                {
                    Ok(e) => e,
                    Err(err) => {
                        eprintln!("Error: {err}");
                        std::process::exit(2);
                    }
                };
                godot_bridge_mcp::profiling::run_profile(&params, &env, editor.as_ref(), None).await
            };
            match res {
                Ok(report) => {
                    let text = serde_json::to_string(&report)
                        .unwrap_or_else(|e| format!(r#"{{"ok":false,"error":"{e}"}}"#));
                    println!("{text}");
                    let _ = std::io::stdout().flush();
                    if !report.ok {
                        std::process::exit(1);
                    }
                }
                Err(err) => {
                    eprintln!("Error: {err}");
                    std::process::exit(2);
                }
            }
        }
        other => {
            if let Err(err) = run_cli(other) {
                eprintln!("Error: {err}");
                std::process::exit(1);
            }
        }
    }
}
