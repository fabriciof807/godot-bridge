# Godot 4 Live Bridge MCP

A lightweight, real-time **Model Context Protocol (MCP)** bridge between AI coding agents and a **live Godot 4 Editor** + **running debug game instance**.

Instead of spawning `godot --headless` or editing `.tscn` files blindly on disk, `godot-bridge` connects directly to the open Godot 4.2+ Editor over a local WebSocket (`127.0.0.1:6080`) and forwards runtime commands over Godot's native `EngineDebugger` channel.

---

## Architecture

1. **Thin MCP Proxy (`server/`):** Single Rust binary (`godot-bridge-mcp`) communicating via `stdio` JSON-RPC 2.0 (NDJSON) and lazily connecting to the Godot Editor via WebSocket. Starts cleanly even when Godot is closed.
2. **Godot `EditorPlugin` (`addons/godot_bridge/`):** Hosts a localhost-only `TCPServer` + `WebSocketPeer` on `127.0.0.1:6080`, creates and mutates scenes atomically through `EditorUndoRedoManager` (preserving `Ctrl+Z`, with inline/path `Resource` authoring via `$new`, `$res`, `res://...`, and `uid://...`), provides an `editor_eval` GDScript escape hatch, and forwards `runtime.*` commands via `EditorDebuggerPlugin`.
3. **Runtime Probe (`addons/godot_bridge/runtime/`):** Debug-only Autoload (`GodotBridgeProbe`) guarded by `OS.is_debug_build() and EngineDebugger.is_active()` for UI and 3D/2D spatial node inspection (`mode: "all"`), synthetic input injection, live `Expression` evaluation and zero-argument `Callable` method invocation, viewport screenshots, and incremental log collection.

---

## Requirements

- **Godot Engine:** 4.2 or newer (4.2 / 4.3 / 4.4 / 4.5+)
- **Rust toolchain:** `cargo` and `rustc` (to build `godot-bridge-mcp`)

---

## Installation

### 1. Install `godot-bridge-mcp`

Install the single binary directly from GitHub via Cargo:

```bash
cargo install --git https://github.com/fabriciof807/godot-bridge godot-bridge-mcp
```

<details>
<summary>Alternative: build from a local clone</summary>

```bash
cargo build --release --manifest-path server/Cargo.toml
# Binary is produced at: server/target/release/godot-bridge-mcp
```

</details>

### 2. Install & Enable the Addon in Your Godot 4 Project

Run `install-addon` against your Godot project directory (the folder containing `project.godot`). The addon files are embedded directly in `godot-bridge-mcp`, so you don't need to keep the git clone around:

```bash
godot-bridge-mcp install-addon /path/to/your-godot-project
```

This copies `addons/godot_bridge/` into your project and enables it under `[editor_plugins]` in `project.godot` (idempotent; pass `--force` to overwrite locally modified addon files).

When enabled in the Godot 4 Editor, the plugin:
- Starts a local WebSocket server bound strictly to `127.0.0.1:6080` (port configurable in `EditorSettings` / UI).
- Registers the `GodotBridgeProbe` autoload (`res://addons/godot_bridge/runtime/runtime_probe.gd`), which is active only in debug sessions attached to the editor debugger.
- Adds a **Godot Bridge** bottom panel (also accessible via **Project → Tools → Godot Bridge**) showing bridge/runtime status, live connected MCP agents, recent command activity, a quick reference, and one-click agent detection/installation.

---

## Connecting to Your MCP Client

### 3. Install & Connect via the Godot Editor UI (Recommended) or CLI

In the Godot Editor, open **Project → Tools → Godot Bridge** (or the **Godot Bridge** bottom panel) and switch to **Agentes & Instalar** to detect installed agents (`Claude Code`, `Cursor`, `Codex CLI`, `OpenCode`, `Pi`, `Antigravity CLI`, `Antigravity Desktop`), install/remove configs at project or global scope, and run `doctor` connectivity checks.

From the CLI, print the MCP config snippet for your client (using the absolute path to `godot-bridge-mcp`), or pass `--write <dir>` to merge it directly into your config file without overwriting other servers:

```bash
# Supported clients: claude, cursor, codex, opencode, pi, antigravity-cli, antigravity-desktop, gemini, generic
godot-bridge-mcp mcp-config claude --write /path/to/your-godot-project

# Optional flags: --scope project|global, --port <PORT>, --remove
godot-bridge-mcp mcp-config pi --write /path/to/your-godot-project --scope global
godot-bridge-mcp agents detect --project /path/to/your-godot-project --json
godot-bridge-mcp doctor --json
```

Client config targets (`project` / `global`):
- `claude` → `.mcp.json` / `~/.claude.json`
- `cursor` → `.cursor/mcp.json` / `~/.cursor/mcp.json`
- `codex` → `.codex/config.toml` / `~/.codex/config.toml`
- `opencode` → `opencode.json` / `~/.config/opencode/opencode.json`
- `pi` → `.pi/mcp.json` / `~/.pi/agent/mcp.json`
- `antigravity-cli` → *(global only)* `~/.gemini/config/mcp_config.json`
- `antigravity-desktop` → *(global only)* `~/.gemini/antigravity/mcp_config.json` or `~/.gemini/config/mcp_config.json`
- `gemini` *(legacy)* → `.gemini/settings.json` / `~/.gemini/settings.json`
- `generic` → `.mcp.json` / *(none)*

Running `godot-bridge-mcp` with no arguments starts the `stdio` MCP proxy (for example in manual configs):

```json
{
  "mcpServers": {
    "godot-bridge": {
      "command": "/path/to/godot-bridge-mcp",
      "args": []
    }
  }
}
```

### Environment Variables (Optional)

| Variable | Default | Description |
| :--- | :--- | :--- |
| `GODOT_BRIDGE_URL` | *(unset)* | Full WebSocket URL override (e.g. `ws://127.0.0.1:6080`). |
| `GODOT_BRIDGE_HOST` | `127.0.0.1` | Host used when `GODOT_BRIDGE_URL` is not set. |
| `GODOT_BRIDGE_PORT` | `6080` | Port used when `GODOT_BRIDGE_URL` is not set. |
| `GODOT_BRIDGE_TIMEOUT_MS` | `15000` | Request timeout in milliseconds. |

---

## Usage Workflow

1. Open your Godot project in the editor with the **Godot Bridge** plugin enabled.
2. Call `godot_status` from your agent to verify connectivity, Godot version, and the currently open scene.
3. Create scenes from scratch with `editor_scene_file` (`new`), or inspect and edit the open scene with `editor_scene_tree`, `editor_mutate_scene` (supporting inline/path `Resource` values via `$new`, `$res`, `"res://..."`, and `"uid://..."`), and the `editor_eval` escape hatch (every mutation batch is recorded as a single `Ctrl+Z` action).
4. Launch the game with `editor_run` (`{"action": "play_main"}`), wait for the `bridge:ready` handshake, then inspect UI controls or 3D/2D nodes (`runtime_ui_tree` with `mode: "ui"` or `"all"`), inject input (`runtime_input`), assert state or invoke zero-argument `Callable` methods (`runtime_eval`), check logs (`runtime_logs`), or capture a framebuffer PNG (`runtime_screenshot`).

---

## Available MCP Tools (14)

| Tool | Wire Command | Description |
| :--- | :--- | :--- |
| `godot_status` | `godot.status` | Checks editor connectivity, Godot version, project name, active scene, dirty flag, and runtime state. |
| `editor_scene_tree` | `editor.scene_tree` | Returns a compact scene hierarchy (`root_path`, `max_depth`, `include_props`) from the open editor scene. |
| `editor_mutate_scene` | `editor.mutate_scene` | Applies an atomic batch of scene mutations (`add_node`, `remove_node`, `set_property`, `reparent_node`, `rename_node`) via `EditorUndoRedoManager`, with optional `save`. Supports Resource values via `"res://..."` / `"uid://..."` strings, `{"$res": "res://..."}`, or inline `{"$new": "BoxMesh", "props": {...}}` (via `variant_codec.gd`). |
| `editor_scene_file` | `editor.scene_file` | Creates (`new` with optional `root_type`, `root_name`), opens (`open`), saves (`save`, `save_as`), or lists open scenes (`list_open`) in the editor. |
| `editor_run` | `editor.run` | Starts (`play_main`, `play_scene`) or stops (`stop`) the game in the editor, awaiting `bridge:ready`. |
| `editor_eval` | `editor.eval` | Evaluates a GDScript expression or short block in the live `EditorPlugin` context with `editor` (`EditorInterface`) and `root` (edited scene root) injected (`read_only` skips `mark_scene_as_unsaved()`). |
| `runtime_ui_tree` | `runtime.ui_tree` | Lists `Control` nodes (`mode: "ui"`, default) with viewport `[x, y, w, h]` rects, text, focus, disabled state, and values, or `Node3D`/`Node2D`/`Control` nodes with `global_position` (`mode: "all"`, `max_depth`). |
| `runtime_screenshot` | `runtime.screenshot` | Captures a post-draw viewport PNG (`RenderingServer.frame_post_draw`) with optional `region` and `max_width`, returning MCP `image/png` content when `include_image` is true. |
| `runtime_input` | `runtime.input` | Synthesizes real input steps (`click`, `move`, `drag`, `key`, `type_text`, `action`) via `Input.parse_input_event()`, resolving `node_path` targets automatically. |
| `runtime_eval` | `runtime.eval` | Reads node properties (automatically invoking zero-argument `Callable` methods such as `is_on_floor`) or evaluates a GDScript `Expression` on a live node, with optional `assert_eq` / `assert_truthy` checks. |
| `runtime_logs` | `runtime.logs` | Incrementally fetches runtime logs (`since_id`, `levels`, `limit`, `clear`) from a bounded ring buffer. |
| `godot_run_tests` | *(local)* | Runs the project's tests (.NET, GDScript, scene checks) in isolated child processes with full stdout/stderr log, warning, orphan-node, and shutdown-leak gates. Does not need the editor open. See [Running project tests](#running-project-tests). |
| `godot_check` | *(local)* | Runs static integrity checks locally (`.tscn`/`.tres`/`project.godot` `res://` & `uid://` references, batch GDScript parse in a single Godot process, optional C# build). Works with the editor closed. |
| `godot_profile` | *(local / `runtime.profile`)* | Runs a controlled smoke run or `Performance`/`RenderingServer` benchmark (`mode: "isolated"` or `"live"`) and returns a compact JSON report with percentiles, bottleneck diagnosis, log/leak gates, and optional budget checks. |

---

## v1.1 Examples (3D Scenes, Inline Resources & Eval)

### Create a New 3D Scene (`editor_scene_file`)

```json
{
  "action": "new",
  "path": "res://scenes/main.tscn",
  "root_type": "Node3D",
  "root_name": "Main"
}
```

### Add 3D Nodes with Inline & Path Resources (`editor_mutate_scene`)

```json
{
  "ops": [
    {
      "op": "add_node",
      "parent_path": ".",
      "type": "MeshInstance3D",
      "name": "FloorMesh",
      "props": {
        "mesh": {
          "$new": "BoxMesh",
          "props": {
            "size": [4.0, 1.0, 4.0],
            "material": {
              "$new": "StandardMaterial3D",
              "props": { "albedo_color": "#4b8bbe" }
            }
          }
        }
      }
    },
    {
      "op": "add_node",
      "parent_path": ".",
      "type": "CollisionShape3D",
      "name": "FloorCollider",
      "props": {
        "shape": { "$new": "BoxShape3D", "props": { "size": [4.0, 1.0, 4.0] } }
      }
    },
    {
      "op": "set_property",
      "node_path": "FloorMesh",
      "property": "material_override",
      "value": { "$res": "res://materials/floor.tres" }
    }
  ],
  "save": true
}
```

### Editor GDScript Escape Hatch (`editor_eval`)

```json
{
  "code": "return root.get_child_count()",
  "read_only": true
}
```

### 3D/2D Runtime Inspection & Zero-Arg Method Calls (`runtime_ui_tree`, `runtime_eval`)

```json
{
  "mode": "all",
  "max_depth": 6
}
```

```json
{
  "node_path": "Player",
  "properties": ["is_on_floor"]
}
```

---

## Running project tests

`godot_run_tests` runs the project's own tests and returns a single compact, deterministic JSON report (summary, per-suite counts, and only the failure details). It is orchestrated by the Rust proxy in isolated, time-limited child processes (never inside the editor or a running game), works with the editor closed, and never passes `--import`/`--editor` to Godot or writes to `.godot/`. It needs neither GUT nor .NET unless the project uses them.

Call `godot_run_tests` with no arguments to run everything that is detected. Suites (run in this fixed order for `all`, only those detected/configured): `dotnet` (`dotnet test`, VSTest or Microsoft.Testing.Platform, results via TRX), `gdscript` (plain `test_*.gd` scripts, always headless) and `scene` (`test_*.gd` that need a SceneTree).

```json
{
  "suite": "all",
  "filter": "sword_wave",
  "paths": ["game/tests/scene_checks/test_vfx_sandbox.gd"],
  "timeout_ms": 60000,
  "fail_fast": false,
  "include_logs": false,
  "render": false,
  "build": "auto"
}
```

All fields are optional. A failing test is **not** a tool error: the result has `isError: false` and `ok: false`. Example result:

```json
{
  "ok": false,
  "suite": "all",
  "summary": { "total": 48, "passed": 46, "failed": 2, "skipped": 0, "not_run": 0, "duration_ms": 612 },
  "suites": [
    { "name": "dotnet", "status": "passed", "passed": 42, "failed": 0, "duration_ms": 210 },
    { "name": "gdscript", "status": "not_detected" },
    { "name": "scene", "status": "failed", "passed": 4, "failed": 2, "duration_ms": 402 }
  ],
  "failures": [
    {
      "suite": "scene",
      "kind": "engine_error",
      "test": "game/tests/scene_checks/test_vfx_sandbox.gd::test_sword_wave_spawns_without_errors",
      "message": "Shader compilation error in sword_wave.gdshader:14",
      "file": "game/presentation/vfx/shaders/sword_wave.gdshader",
      "line": 14,
      "engine_errors": ["ERROR shader_compile: Unknown identifier 'qi_color'"]
    }
  ]
}
```

`ok` is true only when nothing failed, no suite timed out or crashed, there was no compile/infra error, and at least one test ran (zero tests gives a `no_tests_run` failure explaining why).

### Writing GDScript tests

Files named `test_*.gd`, anywhere inside the Godot project (not under `addons/`, `.godot/` or hidden dirs). Every `test_*` method runs in declaration order and may `await`. `before_each`/`after_each` are optional. Assertions are recorded without aborting the test; any engine error (`push_error`, script error, shader error) raised during a test fails it as `engine_error`.

```gdscript
# test_inventory.gd
const Assert = preload("res://addons/godot_bridge/testing/assert.gd")

func test_stack_merges() -> void:
	var inv := Inventory.new()
	inv.add("potion", 2)
	Assert.eq(inv.count("potion"), 2)
```

Available assertions: `Assert.eq`, `Assert.approx`, `Assert.is_true`, `Assert.not_null`, `Assert.no_errors`.

Classification is by the top-level `extends`: none, `RefCounted`, `Object` or `Resource` goes to `gdscript`; `SceneTree`/`MainLoop` scripts (legacy `-s` style) are ignored; anything else (`Node`, `Control`, a custom class, `extends "res://..."`) goes to `scene`. Directories set in `godot-bridge.json` override this.

### Configuration (`godot-bridge.json`)

Optional, in the workspace root (searched from the cwd upwards to the git root). All keys are optional and unknown keys are rejected.

```json
{
  "godot_project_dir": "game",
  "godot_executable": "/opt/godot/godot-mono",
  "timeout_ms": 60000,
  "build": "auto",
  "dotnet_runner": "auto",
  "gates": {
    "ignore_error_patterns": ["ALSA lib", "PulseAudio"],
    "strict_warnings": false,
    "critical_warning_patterns": ["Integer division"],
    "check_orphans": true,
    "check_shutdown_leaks": true
  },
  "profile": {
    "scene": "res://scenes/main.tscn",
    "render": false,
    "unbounded": true,
    "seed": 42,
    "warmup_frames": 60,
    "sample_frames": 180,
    "budgets": {
      "frame_ms_p95": 16.6,
      "draw_calls_p95": 500,
      "max_orphan_nodes": 0
    }
  },
  "tests": {
    "dotnet":   { "projects": ["tests/Core.Tests/Core.Tests.csproj"], "timeout_ms": 180000 },
    "gdscript": { "dirs": ["game/tests/unit"] },
    "scene":    { "dirs": ["game/tests/scene_checks"], "render": false, "timeout_ms": 90000,
                  "render_command_prefix": ["env", "-u", "WAYLAND_DISPLAY", "xvfb-run", "-a"],
                  "godot_args": ["--rendering-driver", "opengl3"] }
  }
}
```

The Godot executable is resolved from `godot_executable`, then `GODOT_BIN`, then the connected editor, then `PATH` (`godot`, `godot4`, `godot-mono`). Suite timeout precedence: call, then `tests.<suite>.timeout_ms`, then global `timeout_ms`, then 60000 ms. `GODOT_BRIDGE_TIMEOUT_MS` does not apply to this tool.

### Rendering, shaders and .NET builds

- `render: true` (scene suite only) runs Godot without `--headless`, so shaders are really compiled on the GPU. To keep it off your desktop (or in CI), set `render_command_prefix` to `["env", "-u", "WAYLAND_DISPLAY", "xvfb-run", "-a"]`; unsetting `WAYLAND_DISPLAY` stops Godot from opening a window in the real Wayland compositor.
- Xvfb has no DRI3 and cannot present Vulkan (Forward+). Use `"godot_args": ["--rendering-driver", "opengl3"]` with it. Pipeline errors specific to Vulkan/Forward+ only show up on a real display.
- `build` (`auto`, `always`, `never`) controls building the game's `.csproj` before `gdscript`/`scene` runs on .NET Godot projects.
- Long suites: raise the tool-call timeout in your MCP client, since the call blocks until the suite finishes (or hits its own timeout).

### CLI: `test`, `check`, and `profile`

Same engines and JSON reports as `godot_run_tests`, `godot_check`, and `godot_profile`, for terminals and CI:

```bash
godot-bridge-mcp test [--suite all|dotnet|gdscript|scene] [--filter <S>] [--path <P>]... \
                      [--timeout-ms <N>] [--fail-fast] [--include-logs] [--render] \
                      [--build auto|always|never] [--strict-warnings] [--project <DIR>]

godot-bridge-mcp check [--only resources|gdscript|csharp]... [--path <P>]... \
                       [--build auto|always|never] [--timeout-ms <N>] [--project <DIR>]

godot-bridge-mcp profile [--mode isolated|live] [--scene <RES>] [--smoke-only] \
                         [--render] [--unbounded | --bounded] [--seed <N>] \
                         [--warmup-frames <N>] [--sample-frames <N>] \
                         [--timeout-ms <N>] [--strict-warnings] [--project <DIR>]
```

Exit codes: `0` when `ok`, `1` when not `ok`, `2` on usage or configuration error (message on stderr).

### Agent Audit Skill (`skills/godot-audit/SKILL.md`)

A ready-to-use Agent Skill is included at [`skills/godot-audit/SKILL.md`](skills/godot-audit/SKILL.md) to orchestrate `godot_check`, `godot_run_tests`, `godot_profile`, and live `runtime_*` tools in staged verification profiles (`quick`, `perf`, `full`) with anti-false-positive rules.

---

## Running Tests

Run the Rust proxy integration tests (uses a mocked WebSocket server):

```bash
cargo test --manifest-path server/Cargo.toml
```

Opt-in tests that need a real Godot (`godot_runner`) or `dotnet` plus NuGet access and Xvfb (`e2e_testing`) are `#[ignore]`d by default:

```bash
cargo test --manifest-path server/Cargo.toml --test godot_runner --test e2e_testing -- --ignored
```

Run the Godot headless validation tests:

```bash
godot --headless --path tests/fixtures -s res://tests/test_mutate_ops_schema.gd
godot --headless --path tests/fixtures -s res://tests/test_peer_tracker.gd
```

A minimal Godot 4 fixture project is included under `tests/fixtures/` for manual and end-to-end testing in the Godot editor.

---

## License

Licensed under the **Apache License, Version 2.0**. See [LICENSE](LICENSE) for details.
