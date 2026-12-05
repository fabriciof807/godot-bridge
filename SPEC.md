# Especificação Técnica — Godot 4 Live Bridge MCP (`SPEC.md`)

> **Status:** Rascunho para revisão arquitetural  
> **Alvo:** Godot Engine 4.2+ (compatível com 4.3 / 4.4 / 4.5+)  
> **Escopo:** Ponte MCP em tempo real entre agentes de IA e o Editor vivo da Godot 4 + instância do jogo em execução.

---

## 1. Visão Geral e Princípios Arquiteturais

O **Godot 4 Live Bridge** substitui fluxos tradicionais baseados em `godot --headless`, manipulação frágil de `.tscn` em disco e frameworks externos de teste (como GUT ou GdUnit4) por uma ponte direta, enxuta e bidirecional com o **Editor da Godot aberto** e com o **jogo rodando em modo debug**.

### Princípios Obrigatórios

1. **Zero Headless / Zero GUT:**
   - Toda inspeção de árvore de cena, mutação de nós/propriedades, execução do projeto, interação com UI e validação de estado ocorre ao vivo no editor aberto e na instância em execução.
   - O servidor MCP não dispara `godot --headless` para inspeção, edição ou execução do projeto. A única exceção é `godot_run_tests` (12ª tool; ver `docs/specs/godot_run_tests.md`), que inicia processos filhos isolados e com limite de tempo, nunca usa `--import`/`--editor` e não escreve em `.godot/`.
2. **Anti-Overengineering e Extensibilidade:**
   - O núcleo de transporte (JSON-RPC `stdio` ↔ WebSocket local ↔ `EngineDebugger`) é pequeno, agnóstico ao domínio e desacoplado dos comandos.
   - Todos os comandos são despachados via **Registry Pattern**: adicionar uma nova tool no futuro exige apenas registrar a definição da tool no proxy MCP e o handler correspondente em GDScript, sem tocar na camada de rede ou framing.
3. **Economia de Contexto (Surface Mínima):**
   - Expor **12 tools MCP** atômicas e bem tipadas (dentro da janela de 8–12).
   - Payloads JSON compactos: campos vazios, nulos ou valores padrão triviais são omitidos; retângulos usam tuplas inteiras `[x, y, w, h]`; árvores possuem `max_depth` e filtros; capturas de imagem em pixels são sob demanda.

---

## 2. Arquitetura em 3 Camadas e Escolha de Stack

O sistema é dividido em três camadas desacopladas com responsabilidades estritas:

```
┌───────────────────────────┐
│   Agente / Cliente MCP    │  (IDE, CLI, Claude/Cursor/Antigravity)
└─────────────┬─────────────┘
              │ JSON-RPC 2.0 (stdio / NDJSON)
┌─────────────▼─────────────┐
│  Camada 1: Thin MCP Proxy │  Binário Rust único (tokio + tokio-tungstenite)
│  (stdio ↔ ws://127.0.0.1) │  Sem SDK pesado; lazy WebSocket connect
└─────────────┬─────────────┘
              │ WebSocket Local (ws://127.0.0.1:6080, Text Frames JSON)
┌─────────────▼─────────────┐
│  Camada 2: EditorPlugin   │  GDScript no Editor vivo (Main Thread)
│  - TCPServer + WebSocket  │  EditorInterface + EditorUndoRedoManager
│  - EditorDebuggerPlugin   │  Ponte transparente para comandos runtime.*
└─────────────┬─────────────┘
              │ Canal Nativo EngineDebugger ("bridge:*")
┌─────────────▼─────────────┐
│  Camada 3: Runtime Probe  │  Autoload (ativo apenas em debug + debugger)
│  - Visão Estrutural (UI)  │  Control walker, Framebuffer PNG,
│  - Input / Eval / Logs    │  Input.parse_input_event(), Expression
└───────────────────────────┘
```

### 2.1 Camada 1 — Thin MCP Server (`stdio` ↔ WebSocket Local)

- **Stack Escolhida:** **Binário único em Rust** usando apenas crates mínimos e maduros: `tokio` (runtime async + `stdio`), `tokio-tungstenite` (cliente WebSocket), `serde` / `serde_json` (JSON-RPC e payloads) e `base64` (codificação de `ImageContent`), sem depender de SDKs MCP pesados.
- **Justificativa da Escolha:**
  - **Binário único portátil:** Compila para um único executável (`godot-bridge-mcp`), eliminando dependência de Python/venv, Node/`node_modules` ou problemas de `PATH` na configuração do cliente MCP.
  - **Baixíssimo footprint e robustez:** Consome ~2–5 MB de RAM em idle, oferece tipagem forte para envelopes JSON-RPC/WebSocket, timeouts determinísticos e cancelamento limpo via `tokio::select!`.
  - **Framing nativo via WebSocket:** Cada mensagem é um frame WebSocket distinto (sem necessidade de buffers manuais de `\n` no lado Godot) e mantém a porta aberta para frames binários no futuro, se necessário.
- **Ciclo de Vida e Conexão Preguiçosa (Lazy Connect):**
  - O servidor MCP **sempre** inicia limpo via `stdio`, respondendo imediatamente a `initialize`, `notifications/initialized` e `tools/list` mesmo quando o Editor da Godot estiver fechado.
  - A conexão WebSocket com `ws://127.0.0.1:6080` (configurável via `GODOT_BRIDGE_URL` ou `GODOT_BRIDGE_HOST` + `GODOT_BRIDGE_PORT`) é aberta sob demanda em `tools/call` (ou reutilizada se já ativa).
  - Se o handshake WebSocket/TCP falhar ou a conexão cair sem reconexão imediata, o proxy retorna erro estruturado `EDITOR_UNREACHABLE` no formato MCP (`isError: true`), sem derrubar o servidor MCP.

### 2.2 Camada 2 — Godot `EditorPlugin` (Controle do Editor Vivo)

- Executa dentro do processo do Editor (`@tool`), hospedando um `TCPServer` escutando **exclusivamente em `127.0.0.1:6080`** que promove conexões aceitas para `WebSocketPeer` via `ws.accept_stream(tcp_peer)`.
- O `TCPServer` e os `WebSocketPeer` ativos são pollados de forma não-bloqueante no `_process()` da main thread do editor: isso garante segurança total ao acessar `EditorInterface`, `SceneTree` editada e `EditorUndoRedoManager`, evitando race conditions entre threads.
- **Mutação Segura:** Toda alteração de cena, nó ou propriedade **deve** passar pelo `EditorUndoRedoManager` (`create_action`, `add_do_*`, `add_undo_*`, `add_do_reference`, `commit_action`), preservando `Ctrl+Z` nativo e evitando dessincronia com o arquivo `.tscn` no disco.
- **Persistência de Nós:** Ao adicionar novos nós na cena editada, `node.owner` deve ser explicitamente atribuído a `EditorInterface.get_edited_scene_root()` dentro do passo `do` para que o nó seja serializado ao salvar.
- **Ponte de Execução:** Hospeda um `EditorDebuggerPlugin` registrado no editor. Qualquer comando cujo prefixo seja `runtime.` é encaminhado automaticamente à sessão de debug ativa sem lógica específica por tool no `EditorPlugin`.

### 2.3 Camada 3 — Runtime Probe (Autoload de Debug)

- Registrado automaticamente pelo plugin como Autoload (`GodotBridgeProbe`), mas com guarda estrita no `_enter_tree()` / `_ready()`:
  ```gdscript
  if not (OS.is_debug_build() and EngineDebugger.is_active()):
      set_process(false)
      set_physics_process(false)
      return
  ```
  Em builds de release ou execução fora do editor, o custo em runtime é nulo.
- **Transporte via `EngineDebugger`:**
  - Usa `EngineDebugger.register_message_capture("bridge", ...)` no jogo e `EditorDebuggerPlugin` no editor.
  - **Vantagens sobre socket extra no jogo:** zero portas TCP adicionais, nenhuma colisão ao reiniciar o jogo rapidamente (`F5` / `F8`), descoberta automática da sessão ativa e notificação nativa de início/fim de sessão (`_setup_session`, `session.started`, `session.stopped`).
- **Estratégia de Telemetria Compatível (Godot 4.2–4.5+):**
  - Mantém um *ring buffer* limitado (padrão: 200 entradas) alimentado por:
    1. Leitura incremental por offset de bytes do arquivo `user://logs/godot.log` (funciona de forma confiável desde a Godot 4.2 sem sequestrar mensagens do painel Output/Debugger do editor).
    2. `OS.add_logger(...)` quando disponível (Godot 4.5+, detectado via `OS.has_method("add_logger")` ou checagem de API em runtime) para captura imediata sem latência de flush em disco.
    3. Eventos explícitos enviados via `EngineDebugger.send_message("bridge:log", ...)` para erros capturados diretamente pelo probe.

---

## 3. Diagrama de Comunicação e Protocolo de Fio

### 3.1 Diagrama de Sequência End-to-End

```mermaid
sequenceDiagram
    participant Agent as Agente / Cliente MCP
    participant Proxy as Thin MCP Proxy (Rust stdio)
    participant Editor as Godot EditorPlugin (ws://127.0.0.1:6080)
    participant Debug as EditorDebuggerPlugin
    participant Game as RuntimeProbe (Autoload)

    Note over Agent,Proxy: Inicialização (funciona mesmo com Godot fechada)
    Agent->>Proxy: JSON-RPC initialize / tools/list
    Proxy-->>Agent: Lista das 12 tools + schemas

    Note over Agent,Editor: Fluxo 1 - Tool de Editor (ex.: editor_scene_tree)
    Agent->>Proxy: tools/call("editor_scene_tree", params)
    Proxy->>Editor: WS Text {"id":"1","cmd":"editor.scene_tree","params":{...}}
    Editor->>Editor: CommandRegistry.dispatch("editor.scene_tree")
    Editor-->>Proxy: WS Text {"id":"1","ok":true,"result":{...}}
    Proxy-->>Agent: MCP CallToolResult (JSON compacto)

    Note over Agent,Game: Fluxo 2 - Execução e Handshake (editor_run)
    Agent->>Proxy: tools/call("editor_run", {"action":"play_main"})
    Proxy->>Editor: WS Text {"id":"2","cmd":"editor.run","params":{...}}
    Editor->>Editor: EditorInterface.play_main_scene()
    Game->>Debug: EngineDebugger.send_message("bridge:ready", [session_info])
    Debug-->>Editor: Sinaliza runtime pronto
    Editor-->>Proxy: WS Text {"id":"2","ok":true,"result":{"state":"running",...}}
    Proxy-->>Agent: MCP CallToolResult

    Note over Agent,Game: Fluxo 3 - Tool de Runtime (ex.: runtime_ui_tree / input / screenshot)
    Agent->>Proxy: tools/call("runtime_ui_tree", params)
    Proxy->>Editor: WS Text {"id":"3","cmd":"runtime.ui_tree","params":{...}}
    Editor->>Debug: session.send_message("bridge:req", ["3", "runtime.ui_tree", json_params])
    Debug->>Game: on_bridge_message("req", ...)
    Game->>Game: CommandRegistry.dispatch("runtime.ui_tree")
    Game->>Debug: EngineDebugger.send_message("bridge:res", ["3", ok, json_payload])
    Debug-->>Editor: Resolve pending request "3"
    Editor-->>Proxy: WS Text {"id":"3","ok":true,"result":{...}}
    Proxy-->>Agent: MCP CallToolResult (texto JSON ou ImageContent se screenshot)
```

### 3.2 Contrato do Protocolo de Fio (WebSocket Text Frames)

Cada mensagem trocada entre o **Thin MCP Proxy (Rust)** e o **EditorPlugin (`WebSocketPeer`)** é enviada como um único **WebSocket Text Frame UTF-8** contendo um objeto JSON compacto. O framing nativo do WebSocket delimita as mensagens sem exigir parsing manual de quebras de linha, mantendo extensibilidade futura para frames binários caso necessário. Limite máximo recomendado por mensagem (`inbound_buffer_size` / `outbound_buffer_size` na Godot): 4 MiB.

#### Envelope de Requisição
```json
{
  "id": "req_01",
  "cmd": "editor.scene_tree",
  "params": {
    "max_depth": 4
  }
}
```

#### Envelope de Resposta (Sucesso)
```json
{
  "id": "req_01",
  "ok": true,
  "result": {
    "scene_path": "res://scenes/main.tscn",
    "root": { "path": ".", "type": "Node2D" }
  }
}
```

#### Envelope de Resposta (Erro)
```json
{
  "id": "req_01",
  "ok": false,
  "error": {
    "code": "NODE_NOT_FOUND",
    "message": "Nó não encontrado na cena editada: UI/PlayButton",
    "details": { "path": "UI/PlayButton" }
  }
}
```

#### Canal Interno `EngineDebugger` (`EditorDebuggerPlugin` ↔ `RuntimeProbe`)

O `EngineDebugger` transporta arrays de `Variant` com prefixo de captura `"bridge"`:
- `"bridge:ready"` (`RuntimeProbe → Editor`): `[{ "scene": "res://...", "viewport": [1152, 648], "pid": 12345 }]`
- `"bridge:req"` (`Editor → RuntimeProbe`): `[req_id: String, cmd: String, params_json: String]`
- `"bridge:res"` (`RuntimeProbe → Editor`): `[req_id: String, ok: bool, payload_json: String]`
- `"bridge:log"` (`RuntimeProbe → Editor`, opcional assíncrono): `[level: String, ts_ms: int, msg: String, src: String]`

> **Regra de Resiliência:** Se a sessão de debug encerrar (`stopped`) ou exceder timeout (padrão: `10000 ms`, configurável por requisição) enquanto houver requisições `runtime.*` pendentes no `EditorPlugin`, todas devem ser rejeitadas imediatamente com `RUNTIME_NOT_RUNNING` ou `TIMEOUT`, nunca deixando o proxy preso esperando resposta.

### 3.3 Códigos de Erro Padronizados

| Código | Origem | Significado |
| :--- | :--- | :--- |
| `EDITOR_UNREACHABLE` | Proxy MCP | Conexão `ws://127.0.0.1:6080` recusada, falhou handshake ou fechou durante a chamada. |
| `RUNTIME_NOT_RUNNING` | EditorPlugin | Comando `runtime.*` chamado sem sessão de jogo ativa ou jogo fechou durante a execução. |
| `INVALID_PARAMS` | Editor / Runtime | Parâmetros obrigatórios ausentes, tipo inválido ou operação desconhecida. |
| `SCENE_NOT_OPEN` | EditorPlugin | Nenhuma cena aberta no editor para inspeção ou mutação. |
| `NODE_NOT_FOUND` | Editor / Runtime | `node_path` informado não resolve para um nó existente. |
| `UNDO_FAILED` | EditorPlugin | Falha ao construir/aplicar ação no `EditorUndoRedoManager`. |
| `EVAL_ERROR` | RuntimeProbe | Erro de parse ou execução em `Expression` na tool `runtime_eval`. |
| `TIMEOUT` | Proxy / Editor | Tempo limite excedido aguardando resposta do editor ou handshake `bridge:ready`. |
| `UNKNOWN_COMMAND` | Editor / Runtime | Comando não registrado no `CommandRegistry`. |
| `INTERNAL_ERROR` | Qualquer camada | Exceção inesperada ou falha de serialização/I/O. |

### 3.4 Padrão Zero-Bloat para Screenshots

Para evitar serializar megabytes de base64 dentro da main thread do GDScript e do canal `EngineDebugger`:
1. O `RuntimeProbe` salva o PNG em arquivo temporário (`OS.get_user_data_dir() + "/bridge_tmp/shot_<ts>.png"` ou `/tmp`), retornando apenas `{ "path": "...", "width": 1280, "height": 720 }` no JSON.
2. Quando `include_image: true` (padrão), o **Proxy Rust** lê esse arquivo PNG do disco local via `tokio::fs::read`, codifica em base64 fora da Godot e devolve um bloco MCP `ImageContent` (`mimeType: "image/png"`) acompanhado do bloco JSON compacto com dimensões e caminho.

---

## 4. Catálogo de Tools (12 Tools — v1.1 + `godot_run_tests`)

Todas as 12 tools respeitam o limite máximo (8–12) e cobrem o ciclo completo **Inspeção → Edição → Execução → Visão de UI/Cena → Interação → Asserção → Telemetria**.

---

### 1. `godot_status` (`godot.status`)
- **Descrição curta:** Verifica conectividade com o editor, cena aberta, modificações não salvas e estado da instância do jogo em execução.
- **Schema de Entrada:** `{}` (objeto vazio; sem parâmetros obrigatórios).
- **Resposta Compacta:**
```json
{
  "godot_version": "4.4.1",
  "project_name": "MeuJogo",
  "active_scene": "res://scenes/main.tscn",
  "scene_dirty": true,
  "runtime_state": "running",
  "viewport": [1152, 648]
}
```
*(Se `runtime_state` for `"stopped"`, `viewport` é omitido).*

---

### 2. `editor_scene_tree` (`editor.scene_tree`)
- **Descrição curta:** Retorna a árvore hierárquica enxuta da cena atualmente aberta no editor, com controle de profundidade e propriedades pontuais.
- **Schema de Entrada:**
  - `root_path` (`string`, opcional, padrão `"."`): caminho relativo à raiz da cena editada.
  - `max_depth` (`integer`, opcional, padrão `4`, máx `16`): profundidade máxima da árvore.
  - `include_props` (`string[]`, opcional, padrão `[]`): lista explícita de propriedades a incluir por nó (ex.: `["position", "text", "visible"]`).
- **Resposta Compacta:**
```json
{
  "scene_path": "res://scenes/main.tscn",
  "truncated": false,
  "root": {
    "path": ".",
    "name": "Main",
    "type": "Node2D",
    "script": "res://scripts/main.gd",
    "children": [
      {
        "path": "UI/StartButton",
        "name": "StartButton",
        "type": "Button",
        "props": { "text": "Iniciar" }
      }
    ]
  }
}
```

---

### 3. `editor_mutate_scene` (`editor.mutate_scene`)
- **Descrição curta:** Aplica um lote atômico de mutações na cena aberta usando `EditorUndoRedoManager` (um único `Ctrl+Z` desfaz o lote inteiro).
- **Schema de Entrada:**
  - `action_name` (`string`, opcional, padrão `"MCP: Mutate Scene"`): rótulo exibido no histórico Undo/Redo da Godot.
  - `save` (`boolean`, opcional, padrão `false`): salva a cena em disco após o `commit_action()` se tudo tiver sucesso.
  - `ops` (`array`, obrigatório, mín. 1 item): operações ordenadas entre os tipos:
    - `add_node`: `{ "op": "add_node", "parent_path": ".", "type": "Button", "name": "PlayBtn", "props": { "text": "Jogar" } }` *(também aceita `"scene_path": "res://..."` para instanciar `PackedScene` no lugar de `type`)*.
    - `remove_node`: `{ "op": "remove_node", "node_path": "UI/OldBtn" }`.
    - `set_property`: `{ "op": "set_property", "node_path": "UI/PlayBtn", "property": "disabled", "value": false }`.
    - `reparent_node`: `{ "op": "reparent_node", "node_path": "PlayBtn", "new_parent_path": "UI", "index": -1 }`.
    - `rename_node`: `{ "op": "rename_node", "node_path": "UI/PlayBtn", "new_name": "StartButton" }`.
- **Regras de Validação:**
  - Todas as operações são pré-validadas antes de chamar `commit_action()`. Se qualquer chave desconhecida, nó alvo ou tipo de classe falhar, nenhuma alteração é aplicada.
  - Chaves desconhecidas em qualquer operação são rejeitadas com `INVALID_PARAMS` antes de qualquer mutação, retornando `details.key`, `details.op`, `details.allowed` e, quando houver alias comum conhecido, `details.suggestion`.
  - **Chaves permitidas por operação:**

| Operação | Obrigatórias | Opcionais (padrão) |
|---|---|---|
| `add_node` | `op`, `type` ou `scene_path` | `parent_path` (`"."`), `name`, `props` |
| `remove_node` | `op`, `node_path` | — |
| `set_property` | `op`, `node_path`, `property`, `value` | — |
| `reparent_node` | `op`, `node_path`, `new_parent_path` | `index` (`-1`) |
| `rename_node` | `op`, `node_path`, `new_name` | — |

  - Propriedades tipadas (`Vector2`, `Vector3`, `Color`, `Rect2`) aceitam formatos JSON compactos (`[x, y]`, `"#rrggbbaa"` ou `[r, g, b, a]`, `[x, y, w, h]`) convertidos pelo `variant_codec.gd` compartilhado quando o tipo da propriedade no nó exigir.
  - Propriedades de `Resource` (`TYPE_OBJECT`) aceitam strings `"res://..."` / `"uid://..."`, `{"$res": "res://..."}` ou descritores inline `{"$new": "BoxMesh", "props": {...}}` (instanciados recursivamente via `ClassDB` e validados contra o tipo esperado da propriedade).
- **Resposta Compacta:**
```json
{
  "applied": 2,
  "action_name": "MCP: Add StartButton",
  "saved": true,
  "created_paths": ["UI/StartButton"]
}
```

---

### 4. `editor_scene_file` (`editor.scene_file`)
- **Descrição curta:** Cria, abre, salva ou lista cenas abertas no editor sem tocar arquivos manualmente fora da API do editor.
- **Schema de Entrada:**
  - `action` (`enum`: `"new" | "open" | "save" | "save_as" | "list_open"`, obrigatório).
  - `path` (`string`, opcional): obrigatório para `"new"`, `"open"` e `"save_as"` (ex.: `"res://scenes/main.tscn"`).
  - `root_type` (`string`, opcional, padrão `"Node3D"`): classe do nó raiz para `action == "new"`.
  - `root_name` (`string`, opcional, padrão `"Main"`): nome do nó raiz para `action == "new"`.
- **Resposta Compacta:**
```json
{
  "active_scene": "res://scenes/menu.tscn",
  "open_scenes": ["res://scenes/main.tscn", "res://scenes/menu.tscn"],
  "saved": true
}
```

---

### 5. `editor_run` (`editor.run`)
- **Descrição curta:** Inicia a cena principal ou uma cena específica no editor, ou encerra a execução atual, aguardando o handshake `bridge:ready` do Runtime Probe.
- **Schema de Entrada:**
  - `action` (`enum`: `"play_main" | "play_scene" | "stop"`, obrigatório).
  - `scene_path` (`string`, opcional): obrigatório quando `action == "play_scene"`.
  - `wait_ready_ms` (`integer`, opcional, padrão `3000`): tempo máximo aguardando o `RuntimeProbe` ficar pronto após iniciar o jogo.
- **Resposta Compacta:**
```json
{
  "state": "running",
  "scene": "res://scenes/main.tscn",
  "viewport": [1152, 648]
}
```

---

### 6. `editor_eval` (`editor.eval`)
- **Descrição curta:** Avalia uma expressão ou bloco curto GDScript diretamente no contexto do `EditorPlugin` vivo, com `editor` (`EditorInterface`) e `root` (raiz da cena editada) injetados.
- **Schema de Entrada:**
  - `code` (`string`, obrigatório): expressão ou bloco curto GDScript executado no contexto do editor.
  - `read_only` (`boolean`, opcional, padrão `false`): se `true`, evita chamar `EditorInterface.mark_scene_as_unsaved()` após a execução.
- **Resposta Compacta:**
```json
{
  "value": "Main"
}
```

---

### 7. `runtime_ui_tree` (`runtime.ui_tree`)
- **Descrição curta:** Visão estrutural barata em tokens da UI (ou de toda a árvore espacial/UI em execução): lista nós `Control` (padrão) ou `Node3D`/`Node2D`/`Control` (`mode: "all"`) com coordenadas reais.
- **Schema de Entrada:**
  - `root_path` (`string`, opcional, padrão `"/root"`).
  - `mode` (`enum`: `"ui" | "all"`, opcional, padrão `"ui"`): `"ui"` para nós `Control`; `"all"` para `Node3D`/`Node2D`/`Control` com `global_position`.
  - `max_depth` (`integer`, opcional, `0..32`, padrão `8` no modo `"all"`): profundidade máxima de travessia.
  - `include_hidden` (`boolean`, opcional, padrão `false`): se `false`, poda subárvores onde `is_visible_in_tree()` é `false` ou `rect` tem área `0`.
  - `max_nodes` (`integer`, opcional, padrão `150`): teto de nós retornados para proteger o contexto.
  - `text_filter` (`string`, opcional): filtra nós cujo `name`, `type` ou `text` contenha a substring (case-insensitive).
- **Campos Extraídos por Nó `Control` (omitindo vazios/falsos triviais):**
  - `path` (`string`): caminho absoluto em runtime (ex.: `"/root/Main/UI/StartButton"`).
  - `type` (`string`): classe Godot (`"Button"`, `"Label"`, `"LineEdit"`, etc.).
  - `name` (`string`): nome do nó.
  - `rect` (`[int, int, int, int]`): `[x, y, width, height]` derivados de `get_global_rect()`.
  - `visible` (`bool`): sempre `true` quando `include_hidden=false`.
  - `text` (`string`, opcional): extraído se o nó possuir `text` não vazio (ou `placeholder_text` em `LineEdit`/`TextEdit` se `text` vazio).
  - `disabled` (`bool`, opcional): incluído apenas quando `true`.
  - `focused` (`bool`, opcional): incluído apenas quando `has_focus() == true`.
  - `value` (`number|bool`, opcional): `button_pressed` (em `BaseButton` toggle) ou `value` (em `Range`/`Slider`/`ProgressBar`/`SpinBox`).
- **Resposta Compacta:**
```json
{
  "viewport": [1152, 648],
  "truncated": false,
  "nodes": [
    {
      "path": "/root/Main/UI/TitleLabel",
      "type": "Label",
      "name": "TitleLabel",
      "text": "Menu Principal",
      "rect": [420, 120, 312, 48],
      "visible": true
    },
    {
      "path": "/root/Main/UI/StartButton",
      "type": "Button",
      "name": "StartButton",
      "text": "Iniciar",
      "rect": [476, 280, 200, 44],
      "visible": true,
      "focused": true
    }
  ]
}
```

---

### 8. `runtime_screenshot` (`runtime.screenshot`)
- **Descrição curta:** Captura sob demanda uma imagem PNG direta do framebuffer interno do viewport em execução (funciona mesmo sem foco de janela ou sob Wayland).
- **Schema de Entrada:**
  - `max_width` (`integer`, opcional, padrão `1280`): redimensiona proporcionalmente caso a largura exceda esse limite (`0` desativa redimensionamento).
  - `region` (`[int, int, int, int]`, opcional): recorte `[x, y, w, h]` antes do redimensionamento.
  - `include_image` (`boolean`, opcional, padrão `true`): quando `true`, o proxy retorna também bloco MCP `image/png`.
- **Implementação Obrigatória no Runtime:** Aguardar `await RenderingServer.frame_post_draw` antes de chamar `get_viewport().get_texture().get_image()` para garantir frame completo renderizado.
- **Resposta Compacta:**
  - Bloco de texto JSON: `{ "path": "/tmp/godot_bridge_1732734.png", "width": 1152, "height": 648 }`
  - Bloco `ImageContent` (se `include_image: true`): PNG codificado em base64 pelo proxy Rust.

---

### 9. `runtime_input` (`runtime.input`)
- **Descrição curta:** Sintetiza eventos reais de entrada (`InputEventMouseButton`, `InputEventMouseMotion`, `InputEventKey`, `InputEventAction`) via `Input.parse_input_event()` para interagir com a UI e gameplay rodando.
- **Schema de Entrada:**
  - `steps` (`array`, obrigatório): sequência de passos executados em ordem, aguardando frames entre passos:
    - `click`: `{ "type": "click", "node_path": "/root/Main/UI/StartButton", "button": "left", "double": false }` *(ou `"pos": [x, y]` em coordenadas de viewport; quando `node_path` é informado, resolve o centro de `get_global_rect()`)*.
    - `move`: `{ "type": "move", "pos": [500, 300] }` *(ou `"node_path"`)*.
    - `drag`: `{ "type": "drag", "from": [100, 100], "to": [400, 100], "button": "left", "steps_count": 8 }` *(`from`/`to` aceitam `[x, y]` ou `node_path`)*.
    - `key`: `{ "type": "key", "keycode": "ENTER", "pressed": true, "shift": false, "ctrl": false, "alt": false }` *(se `pressed` omitido, envia press + release)*.
    - `type_text`: `{ "type": "type_text", "text": "Jogador1" }` *(envia eventos de teclado com `unicode` por caractere para campos `LineEdit`/`TextEdit`)*.
    - `action`: `{ "type": "action", "name": "ui_accept", "pressed": true }` *(emite `InputEventAction`; se `pressed` omitido, envia press + release)*.
  - `wait_frames` (`integer`, opcional, padrão `2`): frames aguardados após a sequência antes de responder.
- **Resposta Compacta:**
```json
{
  "executed_steps": 2,
  "resolved_targets": {
    "/root/Main/UI/StartButton": [576, 302]
  }
}
```

---

### 10. `runtime_eval` (`runtime.eval`)
- **Descrição curta:** Inspeciona propriedades ou avalia uma expressão GDScript (`Expression`) em um nó vivo, com suporte a asserções leves embutidas.
- **Schema de Entrada:**
  - `node_path` (`string`, opcional, padrão `"/root"`): nó usado como instância-base de avaliação.
  - `expr` (`string`, opcional): expressão GDScript segura via classe `Expression` (ex.: `"score > 0 and is_alive()"` ou `"get_child_count()"`).
  - `properties` (`string[]`, opcional): lista de propriedades a ler diretamente do nó (ex.: `["text", "disabled", "position"]`); métodos `Callable` sem argumentos (como `is_on_floor`) são invocados automaticamente.
  - `assert_eq` (`any`, opcional): se fornecido, compara o resultado de `expr` (ou da única propriedade solicitada) com este valor esperado.
  - `assert_truthy` (`boolean`, opcional): se `true`, valida que o resultado avaliado é truthy.
- **Comportamento de Asserção:** Se uma asserção falhar, a tool retorna `ok: true` com `assertion.passed: false` (para o agente inspecionar `expected` vs `actual` sem confundir com erro de transporte), ou erro `EVAL_ERROR` se a expressão for sintaticamente inválida.
- **Resposta Compacta:**
```json
{
  "node_path": "/root/Main/HUD/ScoreLabel",
  "props": { "text": "100" },
  "value": "100",
  "assertion": {
    "passed": true,
    "expected": "100",
    "actual": "100"
  }
}
```

---

### 11. `runtime_logs` (`runtime.logs`)
- **Descrição curta:** Recupera erros, warnings e logs do runtime de forma incremental (cursor `since_id`), sem executar CLI ou ler arquivos manualmente.
- **Schema de Entrada:**
  - `since_id` (`integer`, opcional, padrão `0`): retorna apenas entradas com `id > since_id`.
  - `levels` (`string[]`, opcional): filtro entre `"info" | "warn" | "error"`.
  - `limit` (`integer`, opcional, padrão `50`, máx `200`).
  - `clear` (`boolean`, opcional, padrão `false`): limpa o buffer após leitura.
- **Resposta Compacta:**
```json
{
  "next_id": 42,
  "dropped": 0,
  "entries": [
    { "id": 41, "ts_ms": 18240, "level": "info", "msg": "Jogo iniciado" },
    { "id": 42, "ts_ms": 18512, "level": "error", "msg": "Invalid get index 'hp'", "src": "player.gd:34" }
  ]
}
```

### 12. `godot_run_tests` (handler local, sem `wire_cmd`)
- **Descrição curta:** Roda os testes do projeto (.NET, GDScript, checks de cena) em processos filhos isolados e devolve um único JSON compacto. Funciona com o editor fechado. Especificação completa: [`docs/specs/godot_run_tests.md`](docs/specs/godot_run_tests.md).
- **Schema de Entrada (todos opcionais):** `suite` (`"dotnet" | "gdscript" | "scene" | "all"`, padrão `all`), `filter` (`string`), `paths` (`string[]`), `timeout_ms` (`integer`, mín. 1000), `fail_fast`, `include_logs`, `render` (`boolean`), `build` (`"auto" | "always" | "never"`).
- **Resposta Compacta:** `ok`, `suite`, `summary`, `suites[]` e `failures[]`. Teste falhando não é erro de tool (`isError: false`, `ok: false`); parâmetros inválidos dão `INVALID_PARAMS`.
- **CLI equivalente:** `godot-bridge-mcp test [flags]` imprime o mesmo JSON; exit code `0` (ok), `1` (não ok), `2` (uso/configuração). Configuração opcional em `godot-bridge.json`.
```json
{
  "ok": false,
  "suite": "gdscript",
  "summary": { "total": 3, "passed": 2, "failed": 1, "skipped": 0, "not_run": 0, "duration_ms": 120 },
  "suites": [ { "name": "gdscript", "status": "failed", "passed": 2, "failed": 1, "duration_ms": 120 } ],
  "failures": [ { "suite": "gdscript", "kind": "assertion", "test": "tests/test_inventory.gd::test_stack_merges", "message": "expected 2, got 3" } ]
}
```

---

## 5. Protocolo de Extensão (Registry Pattern)

A arquitetura foi desenhada para que adicionar uma nova tool no futuro exija **zero alterações** no loop MCP `stdio`, no servidor WebSocket do `EditorPlugin` ou no canal `EngineDebugger`.

### Contrato em 2 Pontos

1. **No lado Godot (`CommandRegistry`):**
   - Cada camada (`EditorPlugin` e `RuntimeProbe`) instancia um objeto `CommandRegistry` simples (`Dictionary` mapeando `cmd: String -> Callable`).
   - Assinatura padronizada do handler: `func(params: Dictionary, respond: Callable) -> void` (permite handlers síncronos e assíncronos, como `await RenderingServer.frame_post_draw`, chamando `respond.call(true, result)` ou `respond.call(false, error_dict)`).
   - **Roteamento automático no `EditorPlugin`:**
     - Se `cmd.begins_with("runtime.")`, o `EditorPlugin` encaminha automaticamente via `EditorDebuggerPlugin` sem precisar registrar nada no editor.
     - Caso contrário (`godot.*` ou `editor.*`), despacha no `CommandRegistry` local do editor.

2. **No lado Rust (`ToolRegistry`):**
   - Cada tool MCP é declarada como um registro `ToolSpec` em `server/src/tools.rs`:
     - `name`: nome exposto no MCP (ex.: `"runtime_fps"`).
     - `description`: descrição curta para o LLM.
     - `input_schema`: `serde_json::Value` com JSON Schema compacto.
     - `wire_cmd`: comando enviado no frame WebSocket (ex.: `"runtime.fps"`).
     - `post_process` *(opcional)*: transformador para casos especiais (ex.: ler o PNG e anexar `ImageContent` na `runtime_screenshot`).

### Exemplo Concreto de Extensão (Adicionando `runtime_fps`)

Para expor uma nova métrica de FPS em runtime, seriam necessários apenas estes dois blocos:

**1) Em `addons/godot_bridge/runtime/runtime_probe.gd`:**
```gdscript
registry.register("runtime.fps", func(_params: Dictionary, respond: Callable) -> void:
    respond.call(true, {
        "fps": Engine.get_frames_per_second(),
        "frame_time_ms": snappedf(Performance.get_monitor(Performance.TIME_PROCESS) * 1000.0, 0.01)
    })
)
```

**2) Em `server/src/tools.rs`:**
```rust
ToolSpec {
    name: "runtime_fps",
    description: "Retorna o FPS atual e o tempo de frame do jogo em execução.",
    input_schema: serde_json::json!({ "type": "object", "properties": {} }),
    wire_cmd: "runtime.fps",
    post_process: None,
}
```
Nenhuma outra camada (`mcp.rs`, `ws_client.rs`, `plugin.gd`, `debugger_bridge.gd`) é modificada.

---

## 6. Estrutura de Diretórios Proposta e Invariantes Críticos da Godot 4

### Estrutura de Arquivos Alvo

```text
godot-bridge/
├── SPEC.md
├── server/                          # Crate Rust -> binário único `godot-bridge-mcp`
│   ├── Cargo.toml                   # tokio, tokio-tungstenite, serde, serde_json, base64
│   ├── src/
│   │   ├── main.rs                  # Entrypoint stdio MCP + leitura de env (GODOT_BRIDGE_URL)
│   │   ├── mcp.rs                   # Loop JSON-RPC 2.0 (initialize, tools/list, tools/call)
│   │   ├── ws_client.rs             # Cliente WebSocket (tokio-tungstenite) com lazy connect + timeout
│   │   ├── tools.rs                 # ToolRegistry declarativo (as 12 tools + post_process)
│   │   └── testing/                 # godot_run_tests: config, descoberta, dotnet, godot, run, report
│   └── tests/
│       └── mcp_proxy.rs             # Testes unitários/integração com servidor WebSocket mockado
├── addons/
│   └── godot_bridge/
│       ├── plugin.cfg
│       ├── plugin.gd                # EditorPlugin: TCPServer + WebSocketPeer + EditorRegistry + Play/Stop
│       ├── debugger_bridge.gd       # EditorDebuggerPlugin: ponte "bridge:*" e timeouts
│       ├── testing/                     # runner.tscn/.gd, assert.gd, error_capture.gd (godot_run_tests)
│       ├── shared/
│       │   ├── command_registry.gd  # Registry pattern compartilhado (Editor e Runtime)
│       │   └── variant_codec.gd     # Conversão segura JSON <-> Vector2/Color/Rect2/NodePath
│       └── runtime/
│           ├── runtime_probe.gd     # Autoload de debug + guarda is_debug_build()
│           ├── ui_inspector.gd      # Walker de Control para runtime.ui_tree
│           ├── input_injector.gd    # Síntese de InputEvent para runtime.input
│           └── log_collector.gd     # Tail godot.log + OS.add_logger (4.5+) + ring buffer
└── tests/
    └── fixtures/                    # Cena mínima Godot 4 para testes manuais/e2e dos milestones
```

### Invariantes Críticos da Godot 4 (Checklist para Implementação)

1. **Ciclo de Vida do `WebSocketPeer` no Editor:** No `_process()` de `plugin.gd`, ao receber `tcp_server.is_connection_available()`, chamar `var tcp := tcp_server.take_connection()` e `ws.accept_stream(tcp)`. Em todo frame ativo, chamar `ws.poll()` antes de inspecionar `ws.get_ready_state()` e drenar todos os pacotes em loop `while ws.get_available_packet_count() > 0:` (garantindo múltiplos comandos no mesmo frame sem backlog).
2. **`owner` e UndoRedo ao criar nós:** Ao executar `add_node` via `EditorUndoRedoManager`, sempre chamar `undo_redo.add_do_method(parent, "add_child", node, true)`, `undo_redo.add_do_property(node, "owner", scene_root)` e `undo_redo.add_do_reference(node)`. Sem `add_do_reference`, nós removidos ou desfeitos vazam memória ou falham no Redo; sem `owner = scene_root`, o nó some ao salvar o `.tscn`.
3. **Captura de Framebuffer Pós-Draw:** Em `runtime_screenshot`, chamar obrigatoriamente `await RenderingServer.frame_post_draw` antes de `get_viewport().get_texture().get_image()`, evitando imagens pretas ou desatualizadas.
4. **Espaço de Coordenadas de Input:** `Control.get_global_rect().get_center()` retorna coordenadas no espaço de canvas do Viewport, que é exatamente o espaço esperado por `InputEventMouseButton.position` e `InputEventMouseMotion.position` passados a `Input.parse_input_event()`. Para `mouse_button`, enviar `pressed = true`, aguardar 1 frame (ou processar no mesmo ciclo conforme necessário para UI) e enviar `pressed = false` garante que `Button.pressed` e estados hover/focus disparem fielmente.
5. **Limpeza de Requisições Pendentes:** Se o usuário apertar Stop no editor ou o jogo crashar durante um `runtime_screenshot` ou `runtime_eval`, `_on_session_stopped` no `EditorDebuggerPlugin` deve imediatamente resolver todas as requisições pendentes daquela sessão com `RUNTIME_NOT_RUNNING`.
6. **Segurança Localhost:** O `TCPServer` deve fazer bind estrito em `"127.0.0.1"`, nunca em `"0.0.0.0"` ou `"*"`.

---

## 7. Milestones de Implementação (Fatias Verticais Testáveis)

### Milestone 1 — Transporte Core & Orientação do Editor
**Objetivo:** Estabelecer a comunicação ponta a ponta (Cliente MCP ↔ Proxy Rust ↔ WebSocket EditorPlugin) e inspecionar o editor vivo sem alterar arquivos.

- **Entregáveis:**
  - `server/` (`Cargo.toml`, `src/main.rs`, `src/mcp.rs`, `src/ws_client.rs`, `src/tools.rs`, `tests/mcp_proxy.rs`).
  - `addons/godot_bridge/` (`plugin.cfg`, `plugin.gd` com `TCPServer` + `WebSocketPeer`, `shared/command_registry.gd`, `shared/variant_codec.gd`).
  - Tools ativas: `godot_status` (`godot.status`), `editor_scene_tree` (`editor.scene_tree`).
- **Critérios de Aceite:**
  1. `cargo build --release` gera binário único `godot-bridge-mcp` sem dependências de runtime externas.
  2. Binário Rust responde a `initialize` e `tools/list` via `stdio` mesmo com a Godot fechada.
  3. Chamadas a `godot_status` com a Godot fechada retornam erro estruturado `EDITOR_UNREACHABLE` sem derrubar o servidor MCP.
  4. Com o Editor da Godot aberto e o plugin habilitado, `godot_status` retorna versão, nome do projeto e cena aberta.
  5. `editor_scene_tree` retorna árvore compacta respeitando `max_depth` e `include_props`.
  6. Testes automatizados (`cargo test` em `server/tests/mcp_proxy.rs`) passam simulando servidor WebSocket mockado via `tokio-tungstenite`.

---

### Milestone 2 — Edição Viva com UndoRedo & Ciclo de Execução
**Objetivo:** Permitir criar/alterar nós com `Ctrl+Z` nativo, gerenciar arquivos de cena e controlar Play/Stop com handshake do Runtime Probe.

- **Entregáveis:**
  - Handlers de mutação com `EditorUndoRedoManager` e I/O de cena em `plugin.gd`.
  - `debugger_bridge.gd` (`EditorDebuggerPlugin`) e esqueleto do Autoload `runtime_probe.gd` enviando `"bridge:ready"`.
  - Tools ativas: `editor_mutate_scene`, `editor_scene_file`, `editor_run`.
- **Critérios de Aceite:**
  1. `editor_mutate_scene` adiciona um `Button`, define `text` e posiciona em uma única ação; um único `Ctrl+Z` no editor reverte toda a operação e `Ctrl+Y` reaplica.
  2. Nós adicionados possuem `owner == edited_scene_root` e permanecem presentes após `editor_scene_file(action="save")` e reabertura da cena.
  3. Operação inválida no meio de um batch `ops` aborta todo o lote antes do `commit_action()` (atomicidade).
  4. `editor_run(action="play_main")` inicia o jogo e só retorna `"state": "running"` após receber `"bridge:ready"`; `editor_run(action="stop")` encerra a instância limpa.
  5. `RuntimeProbe` não executa lógica ativa quando `EngineDebugger.is_active()` é `false`.

---

### Milestone 3 — Visão Estrutural de UI & Telemetria Viva
**Objetivo:** Permitir que o agente enxergue a UI rodando (sem screenshots) e acompanhe erros/logs em tempo real.

- **Entregáveis:**
  - Encaminhamento genérico `runtime.*` no `debugger_bridge.gd` com timeout e cleanup em crash/stop.
  - `runtime/ui_inspector.gd` e `runtime/log_collector.gd`.
  - Tools ativas: `runtime_ui_tree`, `runtime_logs`.
- **Critérios de Aceite:**
  1. `runtime_ui_tree` retorna apenas `Control` visíveis com `rect` inteiro `[x, y, w, h]`, `text`, `disabled`, `focused` e respeita `max_nodes` e `text_filter`.
  2. Nós ocultos ou dentro de containers com `visible = false` são podados por padrão (`include_hidden=false`).
  3. `runtime_logs` captura `print()`, `push_warning()` e `push_error()` gerados durante o jogo, mantendo cursor incremental `since_id` sem duplicar leituras subsequentes.
  4. Fechar a janela do jogo manualmente enquanto há chamada `runtime.*` em voo retorna `RUNTIME_NOT_RUNNING` imediatamente (sem travar até o timeout).

---

### Milestone 4 — Interação Viva, Asserções & Pixels sob Demanda
**Objetivo:** Fechar o loop completo de teste E2E ao vivo: clicar/digitar na UI real, validar estado interno via `Expression` e capturar framebuffer PNG sob demanda.

- **Entregáveis:**
  - `runtime/input_injector.gd`, avaliador `Expression` e captura `RenderingServer.frame_post_draw` em `runtime_probe.gd`.
  - Pós-processamento no proxy Rust (`server/src/tools.rs`) para ler o PNG em disco e emitir MCP `ImageContent` em `runtime_screenshot`.
  - Tools ativas: `runtime_input`, `runtime_eval`, `runtime_screenshot`.
- **Critérios de Aceite:**
  1. Em uma cena de teste com `LineEdit`, `Button` e `Label`, o agente descobre as coordenadas via `runtime_ui_tree`, digita texto via `runtime_input(type_text)` e clica no botão via `runtime_input(click, node_path=...)`.
  2. Sinais nativos da Godot (`pressed`, `text_changed`) disparam normalmente em resposta aos eventos injetados.
  3. `runtime_eval` valida o texto atualizado do `Label` (ou variável de estado do nó) usando `assert_eq` e retorna `assertion.passed: true`.
  4. `runtime_screenshot` captura o framebuffer da janela do jogo mesmo quando ela está desfocada ou minimizada/atrás de outra janela (Wayland-safe), entregando `ImageContent` válido ao cliente MCP.

---

## 8. Fora de Escopo (Non-Goals v1)

Para manter a ponte enxuta e evitar expansão desnecessária de escopo na v1, ficam explicitamente **fora de escopo**:

- **LSP / DAP Customizado:** Nada de breakpoints, step-over, call stack frame inspection ou Language Server próprio (usar o LSP nativo da Godot quando necessário).
- **Gravação de Vídeo / Streaming Contínuo:** Sem captura contínua de frames, WebRTC, GIF ou MJPEG; a visão em pixels é estritamente sob demanda (`runtime_screenshot`).
- **Autoria Complexa de Recursos Binários e Shaders:** Sem editores visuais/estruturados para `ShaderMaterial`, `AnimationTree`, `TileMapLayer` painting, geração de meshes 3D ou importação de assets binários.
- **Execução Headless / Integração GUT ou GdUnit4:** Proibido por princípio arquitetural, restrito a GUT/GdUnit4 (frameworks de terceiros). O runner nativo de `godot_run_tests` (processos filhos isolados) é a exceção aprovada; ver `docs/specs/godot_run_tests.md`.
- **Rede Remota / Autenticação / Multi-Instância:** Bind restrito a `127.0.0.1` sem TLS/OAuth; v1 controla uma única instância de editor e sua sessão ativa de debug.
- **Refatoração Semântica de GDScript:** A ponte lê/escreve propriedades e cenas; edição de código `.gd` continua sendo feita diretamente nos arquivos do workspace pelas ferramentas padrão do agente.
