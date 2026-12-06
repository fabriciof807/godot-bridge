use crate::checking::{self, CheckParams};
use crate::profiling::{self, ProfileMode, ProfileParams};
use crate::testing::{run, Env, RunParams};
use crate::ws_client::{BridgeError, WsClient};
use base64::Engine;
use serde::Serialize;
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ContentBlock {
    Text {
        text: String,
    },
    Image {
        data: String,
        #[serde(rename = "mimeType")]
        mime_type: String,
    },
}

pub type PostProcessFuture =
    Pin<Box<dyn Future<Output = Result<Vec<ContentBlock>, BridgeError>> + Send>>;

pub type PostProcessFn = fn(&Value, Value) -> PostProcessFuture;

pub type LocalFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<ContentBlock>, BridgeError>> + Send + 'a>>;

/// Handler executed inside the proxy instead of forwarding a wire command.
pub type LocalHandlerFn = for<'a> fn(&'a mut WsClient, Value) -> LocalFuture<'a>;

pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub input_schema: Value,
    pub wire_cmd: &'static str,
    pub post_process: Option<PostProcessFn>,
    pub local: Option<LocalHandlerFn>,
}

pub struct ToolRegistry {
    tools: Vec<ToolSpec>,
}

impl Default for ToolRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self {
            tools: vec![
                ToolSpec {
                    name: "godot_status",
                    description: "Checks connectivity with the live Godot editor, open scene, unsaved changes, and running game state.",
                    input_schema: json!({
                        "type": "object",
                        "properties": {},
                        "additionalProperties": false
                    }),
                    wire_cmd: "godot.status",
                    post_process: None,
                    local: None,
                },
                ToolSpec {
                    name: "editor_scene_tree",
                    description: "Returns a compact hierarchical tree of the currently edited scene in the Godot editor.",
                    input_schema: json!({
                        "type": "object",
                        "properties": {
                            "root_path": {
                                "type": "string",
                                "description": "Relative path from edited scene root (default: '.')"
                            },
                            "max_depth": {
                                "type": "integer",
                                "minimum": 0,
                                "maximum": 16,
                                "description": "Maximum tree depth (default: 4, max: 16)"
                            },
                            "include_props": {
                                "type": "array",
                                "items": { "type": "string" },
                                "description": "Explicit list of properties to include per node"
                            }
                        }
                    }),
                    wire_cmd: "editor.scene_tree",
                    post_process: None,
                    local: None,
                },
                ToolSpec {
                    name: "editor_mutate_scene",
                    description: "Applies an atomic batch of scene mutations in the editor using EditorUndoRedoManager (single Ctrl+Z). Resource properties accept 'res://...' / 'uid://...' strings, {\"$res\": \"res://...\"}, or inline {\"$new\": \"BoxMesh\", \"props\": {...}}.",
                    input_schema: json!({
                        "type": "object",
                        "required": ["ops"],
                        "properties": {
                            "action_name": {
                                "type": "string",
                                "description": "Label shown in Godot Undo/Redo history (default: 'MCP: Mutate Scene')"
                            },
                            "save": {
                                "type": "boolean",
                                "description": "Save scene to disk after commit_action() succeeds (default: false)"
                            },
                            "ops": {
                                "type": "array",
                                "minItems": 1,
                                "description": "Ordered mutation operations. Unknown keys in any op are rejected with INVALID_PARAMS. Required/optional keys by op: add_node (req: op + type|scene_path; opt: parent_path='.', name, props), remove_node (req: op, node_path), set_property (req: op, node_path, property, value), reparent_node (req: op, node_path, new_parent_path; opt: index=-1), rename_node (req: op, node_path, new_name). Example: {\"op\":\"add_node\",\"parent_path\":\".\",\"type\":\"Node3D\",\"name\":\"Player\"}. Resource values support 'res://'/'uid://' strings, {'$res': 'res://...'}, and inline {'$new': 'BoxMesh', 'props': {...}}.",
                                "items": {
                                    "type": "object",
                                    "additionalProperties": false,
                                    "required": ["op"],
                                    "properties": {
                                        "op": {
                                            "type": "string",
                                            "enum": ["add_node", "remove_node", "set_property", "reparent_node", "rename_node"],
                                            "description": "Operation type (all ops)"
                                        },
                                        "parent_path": {
                                            "type": "string",
                                            "description": "Parent node path relative to scene root (add_node; default: '.')"
                                        },
                                        "type": {
                                            "type": "string",
                                            "description": "Godot Node class name to instantiate (add_node; required unless scene_path is set)"
                                        },
                                        "scene_path": {
                                            "type": "string",
                                            "description": "PackedScene resource path to instantiate (add_node; required unless type is set)"
                                        },
                                        "name": {
                                            "type": "string",
                                            "description": "Optional node name override (add_node)"
                                        },
                                        "props": {
                                            "type": "object",
                                            "description": "Optional initial property map (add_node)"
                                        },
                                        "node_path": {
                                            "type": "string",
                                            "description": "Target node path relative to scene root (remove_node, set_property, reparent_node, rename_node)"
                                        },
                                        "property": {
                                            "type": "string",
                                            "description": "Property name to set (set_property)"
                                        },
                                        "value": {
                                            "description": "New property value, any JSON type or resource object (set_property)"
                                        },
                                        "new_parent_path": {
                                            "type": "string",
                                            "description": "Destination parent node path relative to scene root (reparent_node)"
                                        },
                                        "index": {
                                            "type": "integer",
                                            "description": "Target child index under new_parent_path (reparent_node; default: -1)"
                                        },
                                        "new_name": {
                                            "type": "string",
                                            "description": "New non-empty name for the target node (rename_node)"
                                        }
                                    }
                                }
                            }
                        }
                    }),
                    wire_cmd: "editor.mutate_scene",
                    post_process: None,
                    local: None,
                },
                ToolSpec {
                    name: "editor_scene_file",
                    description: "Creates, opens, saves, or lists open scenes in the Godot editor.",
                    input_schema: json!({
                        "type": "object",
                        "required": ["action"],
                        "properties": {
                            "action": {
                                "type": "string",
                                "enum": ["new", "open", "save", "save_as", "list_open"]
                            },
                            "path": {
                                "type": "string",
                                "description": "Scene path (e.g. 'res://scenes/main.tscn'), required for 'new', 'open', and 'save_as'"
                            },
                            "root_type": {
                                "type": "string",
                                "description": "Root node class for 'new' action (default: 'Node3D')"
                            },
                            "root_name": {
                                "type": "string",
                                "description": "Root node name for 'new' action (default: 'Main')"
                            }
                        }
                    }),
                    wire_cmd: "editor.scene_file",
                    post_process: None,
                    local: None,
                },
                ToolSpec {
                    name: "editor_run",
                    description: "Starts the main scene or a specific scene in the editor, or stops the running game instance.",
                    input_schema: json!({
                        "type": "object",
                        "required": ["action"],
                        "properties": {
                            "action": {
                                "type": "string",
                                "enum": ["play_main", "play_scene", "stop"]
                            },
                            "scene_path": {
                                "type": "string",
                                "description": "Scene path, required when action is 'play_scene'"
                            },
                            "wait_ready_ms": {
                                "type": "integer",
                                "minimum": 0,
                                "description": "Max ms to wait for RuntimeProbe bridge:ready handshake (default: 3000)"
                            }
                        }
                    }),
                    wire_cmd: "editor.run",
                    post_process: None,
                    local: None,
                },
                ToolSpec {
                    name: "editor_eval",
                    description: "Evaluates a GDScript expression or short block inside the live EditorPlugin context with editor (EditorInterface) and root (edited scene root) injected.",
                    input_schema: json!({
                        "type": "object",
                        "required": ["code"],
                        "properties": {
                            "code": {
                                "type": "string",
                                "description": "GDScript expression or short block to execute in editor context"
                            },
                            "read_only": {
                                "type": "boolean",
                                "description": "Skip EditorInterface.mark_scene_as_unsaved() after execution (default: false)"
                            }
                        }
                    }),
                    wire_cmd: "editor.eval",
                    post_process: None,
                    local: None,
                },
                ToolSpec {
                    name: "runtime_ui_tree",
                    description: "Returns a token-efficient structural view of Control nodes (or Node3D/Node2D/Control with mode='all') in the running game.",
                    input_schema: json!({
                        "type": "object",
                        "properties": {
                            "root_path": {
                                "type": "string",
                                "description": "Runtime root node path (default: '/root')"
                            },
                            "mode": {
                                "type": "string",
                                "enum": ["ui", "all"],
                                "description": "'ui' for Control nodes (default), 'all' for Node3D/Node2D/Control with global_position"
                            },
                            "max_depth": {
                                "type": "integer",
                                "minimum": 0,
                                "maximum": 32,
                                "description": "Maximum traversal depth (default: 8 in 'all' mode)"
                            },
                            "include_hidden": {
                                "type": "boolean",
                                "description": "Include hidden or zero-area controls (default: false)"
                            },
                            "max_nodes": {
                                "type": "integer",
                                "minimum": 1,
                                "description": "Maximum number of nodes returned (default: 150)"
                            },
                            "text_filter": {
                                "type": "string",
                                "description": "Case-insensitive substring filter on node name or text"
                            }
                        }
                    }),
                    wire_cmd: "runtime.ui_tree",
                    post_process: None,
                    local: None,
                },
                ToolSpec {
                    name: "runtime_screenshot",
                    description: "Captures a PNG screenshot directly from the running viewport framebuffer.",
                    input_schema: json!({
                        "type": "object",
                        "properties": {
                            "max_width": {
                                "type": "integer",
                                "minimum": 0,
                                "description": "Proportionally resize if width exceeds limit; 0 disables resizing (default: 1280)"
                            },
                            "region": {
                                "type": "array",
                                "items": { "type": "integer" },
                                "minItems": 4,
                                "maxItems": 4,
                                "description": "Crop rectangle [x, y, w, h] before resizing"
                            },
                            "include_image": {
                                "type": "boolean",
                                "description": "Include base64 PNG ImageContent block in MCP response (default: true)"
                            }
                        }
                    }),
                    wire_cmd: "runtime.screenshot",
                    post_process: Some(post_process_screenshot),
                    local: None,
                },
                ToolSpec {
                    name: "runtime_input",
                    description: "Synthesizes real input events (click, move, drag, key, type_text, action) in the running game.",
                    input_schema: json!({
                        "type": "object",
                        "required": ["steps"],
                        "properties": {
                            "steps": {
                                "type": "array",
                                "minItems": 1,
                                "description": "Sequence of input steps executed in order",
                                "items": {
                                    "type": "object",
                                    "required": ["type"],
                                    "properties": {
                                        "type": {
                                            "type": "string",
                                            "enum": ["click", "move", "drag", "key", "type_text", "action"]
                                        }
                                    }
                                }
                            },
                            "wait_frames": {
                                "type": "integer",
                                "minimum": 0,
                                "description": "Frames to wait after executing steps (default: 2)"
                            }
                        }
                    }),
                    wire_cmd: "runtime.input",
                    post_process: None,
                    local: None,
                },
                ToolSpec {
                    name: "runtime_eval",
                    description: "Reads properties or evaluates a GDScript Expression on a live node with optional assertions.",
                    input_schema: json!({
                        "type": "object",
                        "properties": {
                            "node_path": {
                                "type": "string",
                                "description": "Target node path (default: '/root')"
                            },
                            "expr": {
                                "type": "string",
                                "description": "GDScript Expression to evaluate on the target node"
                            },
                            "properties": {
                                "type": "array",
                                "items": { "type": "string" },
                                "description": "List of node properties to read directly; zero-argument Callable methods (such as is_on_floor) are automatically invoked"
                            },
                            "assert_eq": {
                                "description": "Expected value to compare against expr or single property result"
                            },
                            "assert_truthy": {
                                "type": "boolean",
                                "description": "Assert that the evaluated result is truthy"
                            }
                        }
                    }),
                    wire_cmd: "runtime.eval",
                    post_process: None,
                    local: None,
                },
                ToolSpec {
                    name: "runtime_logs",
                    description: "Retrieves runtime logs, warnings, and errors incrementally using a since_id cursor.",
                    input_schema: json!({
                        "type": "object",
                        "properties": {
                            "since_id": {
                                "type": "integer",
                                "minimum": 0,
                                "description": "Return only entries with id > since_id (default: 0)"
                            },
                            "levels": {
                                "type": "array",
                                "items": {
                                    "type": "string",
                                    "enum": ["info", "warn", "error"]
                                },
                                "description": "Filter by log level"
                            },
                            "limit": {
                                "type": "integer",
                                "minimum": 1,
                                "maximum": 200,
                                "description": "Maximum entries to return (default: 50, max: 200)"
                            },
                            "clear": {
                                "type": "boolean",
                                "description": "Clear log buffer after reading (default: false)"
                            }
                        }
                    }),
                    wire_cmd: "runtime.logs",
                    post_process: None,
                    local: None,
                },
                ToolSpec {
                    name: "godot_run_tests",
                    description: "Runs the project's tests locally (dotnet, GdUnit-free GDScript, scene tests) and returns a compact JSON report. Works with the Godot editor closed.",
                    input_schema: json!({
                        "type": "object",
                        "properties": {
                            "suite": {
                                "type": "string",
                                "enum": ["dotnet", "gdscript", "scene", "all"],
                                "description": "Suite to run (default: all)"
                            },
                            "filter": { "type": "string", "description": "Test name filter" },
                            "paths": {
                                "type": "array",
                                "items": { "type": "string" },
                                "description": "Restrict to these test files or directories"
                            },
                            "timeout_ms": {
                                "type": "integer",
                                "minimum": 1000,
                                "description": "Overall timeout per suite in milliseconds"
                            },
                            "fail_fast": { "type": "boolean", "description": "Stop after the first failing suite" },
                            "include_logs": { "type": "boolean", "description": "Include engine log output in the report" },
                            "render": { "type": "boolean", "description": "Run Godot with rendering enabled" },
                            "build": {
                                "type": "string",
                                "enum": ["auto", "always", "never"],
                                "description": "Whether to build .NET projects before testing (default: auto)"
                            },
                            "strict_warnings": {
                                "type": "boolean",
                                "description": "Fail on engine or script warnings (overrides gates.strict_warnings in godot-bridge.json)"
                            }
                        },
                        "additionalProperties": false
                    }),
                    wire_cmd: "",
                    post_process: None,
                    local: Some(local_run_tests),
                },
                ToolSpec {
                    name: "godot_check",
                    description: "Runs static integrity checks locally (.tscn/.tres/project.godot paths and UIDs, batch GDScript parse in one Godot process, optional C# build) and returns a compact JSON report. Works with the Godot editor closed.",
                    input_schema: json!({
                        "type": "object",
                        "properties": {
                            "checks": {
                                "type": "array",
                                "items": {
                                    "type": "string",
                                    "enum": ["resources", "gdscript", "csharp"]
                                },
                                "description": "Subset of checks to run (default: all three)"
                            },
                            "paths": {
                                "type": "array",
                                "items": { "type": "string" },
                                "description": "Restrict checks to these files or directories"
                            },
                            "build": {
                                "type": "string",
                                "enum": ["auto", "always", "never"],
                                "description": "Whether to run dotnet build for C# projects (default: auto)"
                            },
                            "timeout_ms": {
                                "type": "integer",
                                "minimum": 1000,
                                "description": "Timeout per external check process in milliseconds"
                            }
                        },
                        "additionalProperties": false
                    }),
                    wire_cmd: "",
                    post_process: None,
                    local: Some(local_check),
                },
                ToolSpec {
                    name: "godot_profile",
                    description: "Runs a controlled smoke run or Performance/RenderingServer benchmark (mode='isolated' in a child process without editor, or mode='live' via RuntimeProbe) and returns a compact JSON report with percentiles, bottleneck classification, log/leak gates, and optional budget violations.",
                    input_schema: json!({
                        "type": "object",
                        "properties": {
                            "mode": {
                                "type": "string",
                                "enum": ["isolated", "live"],
                                "description": "'isolated' runs a scene in a child process (default); 'live' samples the currently running editor game"
                            },
                            "scene": {
                                "type": "string",
                                "description": "Target scene path (isolated mode; defaults to profile.scene or project.godot main_scene)"
                            },
                            "smoke_only": {
                                "type": "boolean",
                                "description": "Short smoke run with log/leak gates and bounded pacing (default: false)"
                            },
                            "render": {
                                "type": "boolean",
                                "description": "Run isolated Godot with rendering enabled instead of --headless (default: false)"
                            },
                            "unbounded": {
                                "type": "boolean",
                                "description": "Disable VSync and FPS cap for repeatable benchmarking (default: true unless smoke_only)"
                            },
                            "seed": {
                                "type": "integer",
                                "minimum": 0,
                                "description": "Fixed RNG seed for repeatable runs (default: 42)"
                            },
                            "warmup_frames": {
                                "type": "integer",
                                "minimum": 0,
                                "description": "Frames discarded before sampling (default: 60, or 10 in smoke_only)"
                            },
                            "sample_frames": {
                                "type": "integer",
                                "minimum": 1,
                                "description": "Frames sampled for statistics (default: 180, or 30 in smoke_only)"
                            },
                            "timeout_ms": {
                                "type": "integer",
                                "minimum": 1000,
                                "description": "Overall timeout in milliseconds (default: 60000)"
                            },
                            "strict_warnings": {
                                "type": "boolean",
                                "description": "Fail on any engine/script warning (overrides gates.strict_warnings)"
                            }
                        },
                        "additionalProperties": false
                    }),
                    wire_cmd: "",
                    post_process: None,
                    local: Some(local_profile),
                },
            ],
        }
    }

    pub fn list(&self) -> &[ToolSpec] {
        &self.tools
    }

    pub fn get(&self, name: &str) -> Option<&ToolSpec> {
        self.tools.iter().find(|t| t.name == name)
    }
}

fn post_process_screenshot(args: &Value, result: Value) -> PostProcessFuture {
    let include_image = args
        .get("include_image")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    Box::pin(async move {
        let text = serde_json::to_string(&result).map_err(|e| {
            BridgeError::internal(format!("Failed to serialize screenshot result: {e}"), None)
        })?;
        let mut blocks = vec![ContentBlock::Text { text }];

        if include_image {
            let path = result.get("path").and_then(|v| v.as_str()).ok_or_else(|| {
                BridgeError::internal(
                    "runtime_screenshot response missing 'path' field",
                    Some(result.clone()),
                )
            })?;

            let png_bytes = tokio::fs::read(path).await.map_err(|e| {
                BridgeError::internal(
                    format!("Failed to read screenshot file '{path}': {e}"),
                    Some(json!({ "path": path })),
                )
            })?;

            let encoded = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
            blocks.push(ContentBlock::Image {
                data: encoded,
                mime_type: "image/png".to_string(),
            });
        }

        Ok(blocks)
    })
}

fn local_run_tests(ws: &mut WsClient, args: Value) -> LocalFuture<'_> {
    Box::pin(async move {
        let params =
            RunParams::from_json(&args).map_err(|m| BridgeError::invalid_params(m, None))?;
        let editor = run::fetch_editor_info(ws)
            .await
            .map_err(|m| BridgeError::internal(m, None))?;
        let report = run::run_tests(&params, &Env::from_process(), editor.as_ref())
            .await
            .map_err(|m| BridgeError::internal(m, None))?;
        let text = serde_json::to_string(&report).map_err(|e| {
            BridgeError::internal(format!("Failed to serialize test report: {e}"), None)
        })?;
        Ok(vec![ContentBlock::Text { text }])
    })
}

fn local_check(ws: &mut WsClient, args: Value) -> LocalFuture<'_> {
    Box::pin(async move {
        let params =
            CheckParams::from_json(&args).map_err(|m| BridgeError::invalid_params(m, None))?;
        let editor = run::fetch_editor_info(ws)
            .await
            .map_err(|m| BridgeError::internal(m, None))?;
        let report = checking::run_check(&params, &Env::from_process(), editor.as_ref())
            .await
            .map_err(|m| BridgeError::internal(m, None))?;
        let text = serde_json::to_string(&report).map_err(|e| {
            BridgeError::internal(format!("Failed to serialize check report: {e}"), None)
        })?;
        Ok(vec![ContentBlock::Text { text }])
    })
}

fn local_profile(ws: &mut WsClient, args: Value) -> LocalFuture<'_> {
    Box::pin(async move {
        let params =
            ProfileParams::from_json(&args).map_err(|m| BridgeError::invalid_params(m, None))?;
        let env = Env::from_process();
        let report = if params.mode == Some(ProfileMode::Live) {
            profiling::run_profile(&params, &env, None, Some(ws))
                .await
                .map_err(|m| BridgeError::internal(m, None))?
        } else {
            let editor = run::fetch_editor_info(ws)
                .await
                .map_err(|m| BridgeError::internal(m, None))?;
            profiling::run_profile(&params, &env, editor.as_ref(), None)
                .await
                .map_err(|m| BridgeError::internal(m, None))?
        };
        let text = serde_json::to_string(&report).map_err(|e| {
            BridgeError::internal(format!("Failed to serialize profile report: {e}"), None)
        })?;
        Ok(vec![ContentBlock::Text { text }])
    })
}
