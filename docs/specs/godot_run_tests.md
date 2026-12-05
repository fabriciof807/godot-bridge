# Spec — `godot_run_tests` (runner de testes nativo do godot-bridge)

> **Status:** Revisão 3. Decisões da §10 aprovadas em 2026-12-04; ajustes finais (espera pós-teste, staleness com `ProjectReference`, display/foco, scanner de `extends`) incorporados. Pendente: OK final.
> **Alvo:** Godot 4.5+ (validado em 4.7.x, incluindo builds .NET). A atribuição de erros a testes depende de `Logger` / `OS.add_logger` (4.5+).
> **Relação com o `SPEC.md`:** acrescenta a 12ª tool e emenda o Princípio 1 ("Zero Headless") e o non-goal "Execução Headless" (D1).

---

## 1. Problema e resultado esperado

Agentes que usam o godot-bridge hoje não têm como rodar testes do projeto e receber um resultado estruturado. A alternativa é instalar um framework de terceiros (GUT, GdUnit4) e ler stdout bruto, o que custa muitos tokens e obriga cada projeto a montar a própria cola.

**Resultado:** uma tool MCP `godot_run_tests` (e o subcomando CLI equivalente `godot-bridge-mcp test`, com paridade total entre agente, terminal e CI) que:

- roda testes **.NET** (`dotnet test`, VSTest ou Microsoft.Testing.Platform), testes de **GDScript** puro e **checks de cena**, com renderização real opcional;
- devolve **um único JSON compacto e determinístico**: resumo, contagem por suíte e só os detalhes das falhas;
- funciona em qualquer projeto Godot 4 sem configuração. Detecta o stack sozinha e aceita overrides;
- não exige GUT nem .NET quando o projeto não usa C#.

## 2. Princípios de genericidade (requisitos, não sugestões)

1. **Nenhum path fixo.** Nada de `core/`, `tests/Core.Tests/`, `game/`, `sandboxes/` ou `scene_checks/` no código. Tudo é detectado (§5, §6) e pode ser sobrescrito por parâmetro (`paths`) ou pelo arquivo de configuração `godot-bridge.json`.
2. **Detecção do stack.** Em projeto 100% GDScript o bridge não falha nem exige `dotnet`. A suíte `dotnet` só roda se houver projeto de testes .NET detectado/configurado, ou se o usuário pedir `suite: "dotnet"` explicitamente. Nesse caso, a ausência é reportada como falha estruturada `not_detected`.
3. **Nomes de suíte neutros:** `dotnet`, `gdscript`, `scene`, `all`. Não existe suíte `core`.
4. **Nenhuma regra de domínio no bridge.** Validação de JSON Schema, balanceamento ou dados específicos de um jogo ficam em `tools/` (ou nos próprios testes) do projeto. O bridge só **descobre e roda testes** e **captura erros de runtime, script e shader da Godot**.

## 3. Interface

### 3.1 Tool MCP `godot_run_tests`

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

| Campo | Tipo | Padrão | Semântica |
| :--- | :--- | :--- | :--- |
| `suite` | `"dotnet" \| "gdscript" \| "scene" \| "all"` | `"all"` | `all` roda, em ordem fixa `dotnet → gdscript → scene`, apenas as suítes detectadas/configuradas. |
| `filter` | string | — | Substring case-sensitive aplicada ao id do teste: `<arquivo>::<teste>` em GDScript, `FullyQualifiedName` no .NET (mapeamento por runner em §5.1). |
| `paths` | string[] | — | Override de descoberta: `.csproj`/`.sln`/`.slnx` (dotnet), arquivos `.gd` ou diretórios (gdscript/scene). Paths relativos à raiz do workspace ou `res://`. |
| `timeout_ms` | integer ≥ 1000 | config, senão `60000` | Orçamento de wall-clock **por suíte**. Quando passado na chamada, vale para todas as suítes e prevalece sobre a config (§6.2). |
| `fail_fast` | boolean | `false` | Para no primeiro teste que falhar. Testes e suítes restantes viram `not_run`. |
| `include_logs` | boolean | `false` | Inclui saída capturada das falhas e warnings de engine (§4.3). Nunca inclui saída de testes que passaram. |
| `render` | boolean | config, senão `false` | Só para a suíte `scene`: roda **sem** `--headless`, com renderização real na GPU (§5.4). |
| `build` | `"auto" \| "always" \| "never"` | config, senão `"auto"` | Build do `.csproj` do jogo antes de `gdscript`/`scene` (§5.5). |

Parâmetros inválidos geram erro MCP `INVALID_PARAMS`, como nas demais tools. **Teste falhando não é erro de tool:** o resultado vem com `isError: false` e `ok: false`.

### 3.2 Subcomando CLI

```bash
godot-bridge-mcp test [--suite all|dotnet|gdscript|scene] [--filter X] [--path P]... \
                      [--timeout-ms N] [--fail-fast] [--include-logs] [--render] \
                      [--build auto|always|never] [--project DIR]
```

Imprime o mesmo JSON da tool, gerado pelo mesmo código. Exit code: `0` se `ok`, `1` se `!ok`, `2` para erro de uso ou de configuração.

## 4. Contrato de saída

### 4.1 Forma

```json
{
  "ok": false,
  "suite": "all",
  "summary": { "total": 48, "passed": 46, "failed": 2, "skipped": 0, "not_run": 0, "duration_ms": 612 },
  "suites": [
    { "name": "dotnet",   "status": "passed", "passed": 42, "failed": 0, "duration_ms": 210 },
    { "name": "gdscript", "status": "not_detected" },
    { "name": "scene",    "status": "failed", "passed": 4, "failed": 2, "duration_ms": 402 }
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

- `suites[].status`: `passed | failed | timeout | crashed | not_detected | not_run`. Campos de contagem são omitidos quando `status` é `not_detected`/`not_run`.
- `failures[].kind`: `assertion | exception | engine_error | compile_error | timeout | crash | no_tests_run | not_detected | infra`.
- `failures[].test` é opcional (ausente em `compile_error`/`infra`/`no_tests_run`). `file`/`line` são opcionais e best-effort.
- **Paths** em `test`/`file` são **relativos à raiz do workspace**, para o agente abrir o arquivo direto. `res://` é convertido pelo proxy.

### 4.2 Regra de `ok`

`ok == true` **se e somente se** `failed == 0`, nenhuma suíte terminou em `timeout`/`crashed`, não houve `compile_error`/`infra`, e `total > 0`.

Execução com zero testes dá `ok: false` com uma falha `kind: "no_tests_run"`. A `message` diz por quê, para o agente distinguir de falha de asserção e corrigir o filtro ou path:

```json
{ "suite": "gdscript", "kind": "no_tests_run",
  "message": "0 de 37 testes descobertos casaram com filter 'sword_wav'" }
```

Variações da mensagem: nada descoberto nos diretórios X; paths informados não existem; filtro não casou.

### 4.3 Economia de tokens e determinismo

- Com `include_logs: false`: nenhum stdout/stderr, nenhuma stack trace. Cada falha traz `message` (truncada em 500 caracteres), `file`/`line` derivados do topo relevante da stack e até 10 `engine_errors`, sem duplicatas.
- Com `include_logs: true`: cada falha ganha `logs` (saída capturada durante aquele teste, últimas 50 linhas) e `stack` (até 20 frames). Falhas `crash`/`infra` sempre trazem as últimas 20 linhas de saída do processo, porque sem elas o diagnóstico é impossível.
- `failures` é limitado a 50 entradas, mais `"failures_truncated": <n>` quando houver corte.
- **Determinismo:** a ordem é suíte (ordem fixa) → arquivo/projeto (ordem lexicográfica) → ordem de declaração do teste. As linhas de `engine_errors` são normalizadas sem timestamp/uptime (`"E 0:00:01:0240 …"` vira `"ERROR …"`). O único campo variável entre execuções idênticas é `duration_ms`.
- Campos vazios, nulos ou default são omitidos, seguindo o padrão Zero-Bloat do `SPEC.md`.

## 5. Comportamento por suíte

### 5.0 Arquitetura comum

`godot_run_tests` é **orquestrada no proxy Rust** e **roda os testes em processos filhos isolados**. Ela nunca roda dentro do editor nem dentro de um jogo já em execução (D2).

- **Editor conectado é opcional.** Quando há conexão, o proxy a usa só para descobrir o executável da Godot (`OS.get_executable_path()`) e o diretório do projeto (`godot.status` ganha esses dois campos). Nenhuma suíte exige o editor aberto.
- **Limpeza.** Cada filho roda em um grupo de processos próprio (process group/`setsid` no Unix, Job Object no Windows). Em timeout ou cancelamento, o grupo inteiro é morto (SIGKILL), incluindo `testhost`, nós do MSBuild e Godot. O MSBuild roda com `-nodeReuse:false` para não deixar nós órfãos.
- **Não mexer em `.godot/`.** Os processos Godot filhos **nunca** recebem `--import`, `--editor` ou equivalentes. O bridge não apaga, reconstrói nem reimporta nada em `.godot/`, para não competir com um editor aberto no mesmo projeto. Projeto sem import prévio vira falha `infra` (§5.5).
- **Registry.** `ToolSpec` passa a aceitar um handler local no lugar de `wire_cmd`. Os detalhes ficam a cargo da implementação; o contrato é que `mcp.rs` e `ws_client.rs` não ganhem lógica específica de testes.
- **Timeout do WebSocket.** `GODOT_BRIDGE_TIMEOUT_MS` (15 s) **não** se aplica a esta tool. Vale só o timeout por suíte.
- **Descoberta e classificação** de testes são feitas no proxy (Rust), que entrega ao runner Godot um manifesto com a lista exata de arquivos. Isso mantém a lógica testável sem Godot.

### 5.1 `dotnet`

**Detecção** (a partir da raiz do workspace, §6): `*.csproj` que referenciem `Microsoft.NET.Test.Sdk`, `xunit.v3`, `MSTest.Sdk` ou declarem `<IsTestProject>true</IsTestProject>`, ignorando `bin/`, `obj/`, `.godot/`, `addons/`, `node_modules/` e diretórios ocultos. Nenhum encontrado → `not_detected` (e `dotnet` não precisa estar instalado). `dotnet` ausente com projeto detectado → falha `infra` com mensagem clara.

**Modo do runner** (`dotnet_runner`: `auto | vstest | mtp`, padrão `auto`). Em `auto`, procura o `global.json` mais próximo, do diretório do projeto de testes para cima. `"test": { "runner": "Microsoft.Testing.Platform" }` → `mtp`; qualquer outra coisa → `vstest`.

**Resultado sempre via TRX** (XML). O proxy nunca parseia texto de console para contar testes.

| | VSTest | MTP |
| :--- | :--- | :--- |
| Comando base | `dotnet test <proj> --nologo --verbosity minimal --results-directory <tmp> --logger "trx;LogFileName=<n>.trx"` | `dotnet test --project <proj> --results-directory <tmp> --report-trx --report-trx-filename <n>.trx` |
| `filter` | `--filter "FullyQualifiedName~<filter>"` (com escape dos caracteres especiais do VSTest) | Mapeamento por framework detectado (ex.: `--filter` para MSTest/NUnit, `--filter-method`/`--filter-class` com wildcard para xUnit v3). |
| Exit codes | `0` ok, `1` falhas; resto = build/infra | Mapear os exit codes documentados do MTP (ex.: "zero testes executados" → `no_tests_run`). |

- **Filtro não suportado no MTP:** se o framework detectado não tem mapeamento de `filter`, a suíte retorna `infra` ("filter não suportado para <framework> em MTP"). Ela **nunca** roda tudo em silêncio ignorando o filtro.
- **TRX no MTP depende da extensão** `Microsoft.Testing.Extensions.TrxReport`, que alguns SDKs e meta-pacotes já incluem. Se o runner rejeitar `--report-trx`, a suíte retorna `infra` com a ação concreta (adicionar o pacote, ou forçar `dotnet_runner: "vstest"` quando o framework permitir).
- **Formato do id:** `<proj relativo>::<FullyQualifiedName>`. Projetos rodam em ordem lexicográfica.

**Erros de compilação:** linhas `arquivo(linha,col): error CSxxxx: msg [proj]` da saída do build viram falhas `compile_error` com `file`, `line` e `message` (`CSxxxx: msg`), sem duplicatas (o MSBuild repete erros). Warnings de compilação nunca são devolvidos. Exit de build sem TRX e sem erro parseável → `infra` com o tail da saída.

**Independe do editor:** funciona com a Godot fechada.

### 5.2 Runner GDScript embutido (compartilhado por `gdscript` e `scene`)

Novos arquivos no addon (o `install-addon` já embute o diretório inteiro):

- `addons/godot_bridge/testing/runner.tscn` + `runner.gd`: execução dos testes do manifesto, captura de erros e emissão de eventos.
- `addons/godot_bridge/testing/assert.gd`: asserções.
- `addons/godot_bridge/testing/error_capture.gd`: `Logger` registrado via `OS.add_logger`. Reaproveita a abordagem de `runtime/log_collector.gd`.

**Invocação:** o proxy executa `<godot> --path <projeto> [--headless] res://addons/godot_bridge/testing/runner.tscn -- --gb-manifest=<tmp>/manifest.json`. Usar a cena como main scene (em vez de `--script`) garante que os **autoloads do projeto** estejam carregados.

**Protocolo runner → proxy:** o runner grava eventos NDJSON em arquivo (`suite_start`, `test_start`, `test_end`, `suite_end`), com flush a cada evento. Se o processo for morto, o proxy ainda sabe **qual teste estava em execução** e o reporta como `kind: "timeout"`. Os testes seguintes ficam `not_run`.

**Atribuição de erros ao teste:**

- O `Logger` do runner captura `_log_error` e `_log_message(error=true)` **dentro do processo**. Cada erro fica associado ao teste ativo naquele momento.
- O stderr do filho **não** é parseado para atribuição. Ele é só a rede de segurança para crash nativo e erro de boot (antes do primeiro `test_start`), e alimenta o tail de falhas `crash`/`infra`.
- Qualquer erro em nível *error* dentro da janela do teste (`push_error`, erro de script, acesso a nulo, erro de shader) reprova o teste como `engine_error`.
- A janela do teste fecha depois do `after_each` mais a espera pós-teste:
  - **headless (`gdscript` e `scene` padrão):** 2 × `process_frame`, e **nunca** `RenderingServer.frame_post_draw`. Sem janela desenhável, o ciclo de draw não roda e esse sinal pode nunca disparar, o que travaria cada teste até o timeout.
  - **`render: true`:** `process_frame` + `RenderingServer.frame_post_draw`.
  - O runner escolhe a espera pelo modo declarado no manifesto, não por detecção em runtime. O mesmo vale para o código do próprio runner: nenhum `await frame_post_draw` fora do modo `render`.
- Warnings não reprovam testes; só aparecem com `include_logs`.

**Contrato do script de teste:**

```gdscript
# test_inventory.gd  (qualquer diretório do projeto Godot; o nome é que importa)
const Assert = preload("res://addons/godot_bridge/testing/assert.gd")

func before_each() -> void: pass          # opcional
func after_each() -> void: pass           # opcional, roda mesmo se o teste falhar

func test_stack_merges() -> void:
	var inv := Inventory.new()
	inv.add("potion", 2)
	Assert.eq(inv.count("potion"), 2)

func test_async_works() -> void:
	await Engine.get_main_loop().process_frame
	Assert.is_true(true)
```

- Cada arquivo `test_*.gd` é instanciado uma vez. Todos os métodos `test_*` são executados em ordem de declaração, com `await` (síncronos e corrotinas funcionam).
- **Asserções:** `Assert.eq(a, b, msg := "")`, `Assert.approx(a, b, eps := 1e-5, msg := "")`, `Assert.is_true(v, msg := "")`, `Assert.not_null(v, msg := "")`, `Assert.no_errors(msg := "")`. Elas registram a falha **sem abortar** o teste nem o processo. A primeira falha define `message`/`line`. `Assert.no_errors()` é um checkpoint explícito no meio do teste; o fim do teste já verifica erros de qualquer forma.
- `Assert` é acessado via `preload` (sem `class_name` global), para não poluir o namespace de classes do projeto do usuário.
- **Erro de parse** em um `test_*.gd` vira `compile_error` daquele arquivo. Os demais continuam.

### 5.3 Classificação `gdscript` × `scene`

Sem `dirs` configurado para a suíte, o proxy lê o `extends` **de topo** do script. Regras do scanner:

- Aceita BOM UTF-8 e CRLF.
- Pula linhas em branco, comentários (`#` e `##`) e anotações de topo (`@tool`, `@icon("…")`, `@static_unload`), inclusive várias na mesma linha.
- Aceita `class_name X` e `extends Y` em linhas separadas, em qualquer ordem, ou na mesma linha (`class_name X extends Y`).
- Remove comentário à direita (`extends RefCounted # base`), sem confundir `#` dentro de string em `extends "res://a#b.gd"`.
- Para no primeiro statement que não seja `extends`, `class_name` ou anotação de topo. Um `extends` depois desse ponto (por exemplo `class Inner extends Node:`) não conta, e o script é tratado como "sem `extends`".

Resultado da classificação:

| `extends` | Suíte |
| :--- | :--- |
| ausente (RefCounted implícito), `RefCounted`, `Object`, `Resource` | `gdscript` |
| `SceneTree`, `MainLoop` | **ignorado** (script legado estilo `-s`, como `tests/fixtures/tests/*.gd` deste repo) |
| **qualquer outra coisa**: `Node`, `Node3D`, `Control`, classe custom (`BaseCombatTest`), `extends "res://…"` | `scene` |

A regra é invertida de propósito: só é `gdscript` o que é comprovadamente não-`Node`. Classificar errado para o lado de `scene` é inofensivo (o teste ganha uma SceneTree); errar para `gdscript` quebraria o teste. Também são ignorados scripts sem métodos `test_*`.

**Descoberta:** `test_*.gd` sob a raiz do projeto Godot, ignorando `addons/`, `.godot/` e diretórios ocultos. Com `tests.<suite>.dirs` configurado, tudo em `dirs` pertence àquela suíte e a tabela acima não se aplica a ela.

### 5.4 `gdscript` e `scene`

- **`gdscript`:** roda sempre com `--headless`.
- **`scene`, padrão (`render: false`):** roda com `--headless`. Os testes têm uma SceneTree completa, carregam cenas, avançam frames e disparam ações. Não precisa de display. Serve para checks lógicos de cena: nós nulos, erros de script, `push_error`, sinais.
- **`scene` com `render: true`:** roda **sem** `--headless`, para que o pipeline de shader seja compilado na GPU quando o material entra em cena.
  - **Janela discreta:** `--windowed --resolution 320x180`. Logo no boot, o runner marca a janela como não focável (`DisplayServer.WINDOW_FLAG_NO_FOCUS`). **Nunca minimiza:** janela minimizada para de desenhar, e `frame_post_draw` trava do mesmo jeito que em headless.
  - **Display virtual opcional:** `tests.scene.render_command_prefix` na config prefixa o comando da Godot. Isso serve para CI e também no desktop, para não roubar foco nem bagunçar layout de gerenciadores de janela tiling.
    - **Xvfb exige OpenGL:** o Xvfb não tem DRI3, então o Vulkan (Forward+) não consegue apresentar ("None of the devices supports both graphics and present queues"). Com Xvfb, use `tests.scene.godot_args: ["--rendering-driver", "opengl3"]` (Compatibility via llvmpipe; validado em 4.7.2: o erro de shader aparece e `frame_post_draw` dispara). Erros específicos do pipeline Vulkan/Forward+ só aparecem com display real.
    - **Exemplo recomendado:** `["env", "-u", "WAYLAND_DISPLAY", "xvfb-run", "-a"]`. O `xvfb-run` exporta um `DISPLAY` X11 virtual, mas não remove `WAYLAND_DISPLAY`. Num desktop Wayland, uma Godot configurada para usar ou preferir o driver Wayland abriria a janela no compositor real e ignoraria o Xvfb. A alternativa é forçar o driver X11 com `--display-driver x11` via `tests.scene.godot_args`.
    - **Opaco para o proxy:** o prefixo é executado como está. O proxy não injeta flags nem mexe no ambiente por conta própria, porque o prefixo pode ser outro (por exemplo um compositor Wayland headless).
  - **`tests.scene.godot_args`** (string[], opcional): argumentos extras repassados à Godot, antes do `--`. Vale em qualquer modo.
  - **Sem display:**
    - **Checagem antes de iniciar:** a checagem roda **somente** se `render_command_prefix` estiver vazio ou ausente. Com prefixo, ela é pulada, porque o display virtual só existe depois que o prefixo sobe (por exemplo em CI sem servidor gráfico). Sem prefixo, no Linux, se nem `DISPLAY` nem `WAYLAND_DISPLAY` estiverem definidos, a suíte falha com `infra` **antes** de iniciar a Godot. A mensagem sugere `render_command_prefix` ou `render: false`.
    - **Falha no boot:** se a Godot sair antes de `suite_start` com erro de criação de janela ou DisplayServer, isso também é mapeado para `infra`, não para `crash`.
- **Por que o modo `render` existe:** o renderizador dummy do `--headless` não compila o pipeline na GPU. Erros que só aparecem quando o material é usado escapam no modo padrão. Se o dummy pega ou não erros de sintaxe de `.gdshader` ainda precisa ser confirmado (§11). A spec não depende disso: checagem de shader deve usar `render: true`.
- **Isolamento entre testes de cena:** o runner adiciona cada instância de teste como filho de um nó-container. Ao fim de cada teste, mesmo após falha, todos os filhos do container recebem `queue_free()` e o runner aguarda 1 frame antes do próximo.

```gdscript
# game/tests/scene_checks/test_vfx_sandbox.gd
extends Node
const Assert = preload("res://addons/godot_bridge/testing/assert.gd")

func test_sword_wave_spawns_without_errors() -> void:
	var sandbox := (load("res://sandboxes/vfx_sandbox.tscn") as PackedScene).instantiate()
	add_child(sandbox)
	sandbox.call("trigger", "sword_wave")
	for i in 10:
		await get_tree().process_frame
	Assert.no_errors()
```

### 5.5 Pré-condições de projetos Godot .NET (`gdscript`/`scene`)

**Build do `.csproj` do jogo** (`build`: `auto | always | never`):

- Só existe se houver um `.csproj` na raiz do projeto Godot. Projeto sem C# nunca faz build e nunca chama `dotnet`. A suíte `dotnet` sozinha também não dispara esse build.
- `auto` (padrão): faz build **só se** o assembly do jogo (em `.godot/mono/temp/bin/`) não existir ou for mais velho que qualquer entrada do build. Testes rápidos de script sem mudança em C# não pagam o custo. Entradas do build:
  - o `.csproj` do jogo e todos os `.cs` sob o diretório dele;
  - **o fecho transitivo de `<ProjectReference>`**: para cada projeto referenciado (por exemplo um `Core.csproj` fora de `game/`), seu `.csproj` e seus `.cs`;
  - `Directory.Build.props`/`.targets`, `Directory.Packages.props` e `global.json` encontrados do diretório de cada projeto para cima até a raiz do workspace.
- **Diretórios excluídos** na coleta de `.cs`, para o jogo e para **cada** projeto referenciado: `bin/`, `obj/` e `.godot/`, em qualquer profundidade, além de diretórios ocultos. O compilador e os source generators da Godot escrevem `.cs` em `obj/` (`*.g.cs`, `*.AssemblyAttributes.cs`) durante o próprio build, com mtime igual ou posterior ao assembly. Se entrassem na comparação, todo `auto` viraria rebuild.
- **Percurso do grafo:** a varredura de `<ProjectReference>` guarda o **caminho canônico** (resolvendo symlinks e `..`) de cada `.csproj` visitado. Um projeto referenciado por vários caminhos (diamante) é varrido uma vez, e um ciclo acidental termina a varredura em vez de travar o proxy.
- **Na dúvida, faz build.** Isso cobre referência que não dá para resolver, `<Compile Include>` apontando para fora do diretório do projeto e erro de leitura. O `dotnet build` incremental é barato; rodar código velho não é.
- `always`: sempre roda `dotnet build <csproj> -nodeReuse:false` (incremental). `never`: nunca faz build.
- Erros de build viram `compile_error`, e a suíte não inicia a Godot.

**Projeto não importado:** sem `.godot/imported/`, a suíte falha com `infra`. Com o editor aberto, a mensagem sugere aguardar o import do editor; com o editor fechado, sugere `godot --headless --import`. O bridge não importa por conta própria (§5.0).

## 6. Resolução de raízes e configuração

### 6.1 Raízes

- **Raiz do workspace:** o diretório onde está `godot-bridge.json`, procurado do cwd do proxy para cima até a raiz do repositório git. Sem esse arquivo, usa o cwd. Via CLI: `--project`.
- **Projeto Godot:** `godot_project_dir` da config → caminho informado pelo editor conectado → busca de `project.godot` sob a raiz do workspace (profundidade ≤ 3). Mais de um candidato → erro de configuração listando os candidatos e sugerindo `godot_project_dir`.
- **Executável da Godot:** `godot_executable` da config → `GODOT_BIN` → editor conectado (`OS.get_executable_path()`) → `PATH` (`godot`, `godot4`, `godot-mono`). Não encontrado → `infra`. A falta da Godot **não** afeta a suíte `dotnet`.

### 6.2 `godot-bridge.json` (opcional, na raiz do workspace)

Todas as chaves são opcionais. Chaves desconhecidas são rejeitadas com erro claro.

```json
{
  "godot_project_dir": "game",
  "godot_executable": "/opt/godot/godot-mono",
  "timeout_ms": 60000,
  "build": "auto",
  "dotnet_runner": "auto",
  "tests": {
    "dotnet":   { "projects": ["tests/Core.Tests/Core.Tests.csproj"], "timeout_ms": 180000 },
    "gdscript": { "dirs": ["game/tests/unit"] },
    "scene":    { "dirs": ["game/tests/scene_checks"], "render": false, "timeout_ms": 90000,
                  "render_command_prefix": ["env", "-u", "WAYLAND_DISPLAY", "xvfb-run", "-a"],
                  "godot_args": ["--rendering-driver", "opengl3"] }
  }
}
```

**Precedência do timeout de cada suíte:** `timeout_ms` da chamada → `tests.<suite>.timeout_ms` → `timeout_ms` global da config → `60000`. `render` e `build` seguem o mesmo esquema: chamada → config → padrão.

**Restrição da Godot:** testes GDScript precisam estar **dentro** do projeto Godot (acessíveis via `res://`). `dirs` fora dele geram erro de configuração.

## 7. Critérios de aceite

1. `tools/list` expõe `godot_run_tests` com o schema de §3.1, e o proxy continua iniciando com a Godot fechada.
2. Projeto **só GDScript**, sem `dotnet` no `PATH`: `suite: "all"` roda `gdscript` e `scene`, reporta `dotnet` como `not_detected`, não tenta nenhum build e retorna `ok: true` quando todos passam.
3. `suite: "dotnet"` com a Godot fechada e um projeto de testes com 1 teste falhando: `ok: false`, `failures[0]` traz `kind: "assertion"`, `test` no formato `<proj>::<FQN>` e mensagem do assert, sem stdout bruto. Vale nos modos VSTest e MTP (detectado via `global.json`).
4. Erro de compilação C# → `compile_error` com `file`, `line` e `CSxxxx: msg`, sem duplicatas e sem o log do MSBuild.
5. MTP com framework sem mapeamento de `filter`, ou sem extensão TRX → `infra` com ação concreta. Nunca roda tudo em silêncio.
6. Teste GDScript com `while true: pass` e `timeout_ms: 5000`: a resposta chega em ≤ 5 s + margem pequena, `kind: "timeout"` aponta o teste exato, os seguintes ficam `not_run` e **nenhum processo Godot/dotnet sobra** depois da chamada.
7. Classificação:
   - Vão para `gdscript`: scripts com `extends` ausente, `RefCounted` ou `Resource`.
   - Vão para `scene`: `extends Node3D`, `extends Control`, `extends BaseCombatTest` (custom, herdando de `Node`) e `extends "res://base.gd"`.
   - O scanner resolve corretamente arquivos com BOM/CRLF, linhas em branco e comentários antes do `extends`, `@tool`/`@icon("…")` acima dele, `class_name X extends Y` na mesma linha, `class_name` e `extends` em linhas separadas nas duas ordens, `extends RefCounted # base` e `class Inner extends Node:` sem `extends` de topo (este vai para `gdscript`).
8. `scene` com `render: false` roda sem display e não trava: nenhum `await RenderingServer.frame_post_draw` acontece em modo headless. Teste de cena que dá `push_error` ou chama método em nulo → `engine_error` atribuído **àquele** teste, não ao seguinte.
9. `scene` com `render: true` e material com shader inválido → `engine_error` com a linha normalizada do erro de shader em `engine_errors`.
9a. `render: true` no Linux sem `DISPLAY`/`WAYLAND_DISPLAY`:
    - Sem `render_command_prefix` → `infra`, sem iniciar a Godot.
    - Com `render_command_prefix: ["env", "-u", "WAYLAND_DISPLAY", "xvfb-run", "-a"]` e `godot_args: ["--rendering-driver", "opengl3"]` → a pré-checagem é pulada e a suíte roda nesse mesmo ambiente.
    - Num desktop Wayland, o mesmo prefixo abre a janela no Xvfb, não no compositor real.
10. Teste de cena que falha no meio: a cena instanciada é liberada, e o teste seguinte não enxerga nós do anterior.
11. `filter` que não casa com nada → `ok: false`, `kind: "no_tests_run"`, com `message` citando o filtro e quantos testes foram descobertos.
12. `build: "auto"`:
    - **Não** chama `dotnet build` quando o assembly do jogo é mais novo que todas as entradas do build.
    - Chama quando muda um `.cs` do jogo, o `.csproj` do jogo, um `.cs` ou `.csproj` de projeto referenciado via `<ProjectReference>` (inclusive transitivo e fora da pasta do jogo) ou um `Directory.Build.props`.
    - Duas execuções seguidas sem mudança de código fazem **um** build no máximo: arquivos gerados em `obj/`, `bin/` e `.godot/` não disparam rebuild.
    - Grafo com diamante e com ciclo termina, e cada `.csproj` é varrido uma vez.
    - Projeto sem `.csproj` nunca chama.
13. Nenhum processo Godot iniciado pelo bridge recebe `--import`/`--editor`. Projeto não importado → `infra` com sugestão.
14. Com `include_logs: false`, a resposta de uma execução 100% verde não contém nenhuma linha de stdout/stderr. Duas execuções idênticas produzem JSON idêntico, exceto `duration_ms`.
15. `fail_fast: true` em `all` com falha em `dotnet`: `gdscript` e `scene` aparecem como `not_run`.
16. `godot-bridge-mcp test` imprime o mesmo JSON e sai com `0`/`1` conforme `ok`.
17. README e `SPEC.md` atualizados: tabela de tools (12), exemplo de chamada e retorno, `godot-bridge.json`, contrato do script de teste, modo `render` e emenda do Princípio 1/non-goals.

## 8. Estratégia de testes

- **Rust (`cargo test`, determinístico, sem Godot nem .NET):**
  - Parser de TRX com fixtures commitadas de VSTest e de MTP (pass, fail, skip, erro de setup).
  - Parser de erros do MSBuild com saída real commitada (duplicatas, paths Windows/Unix).
  - Seleção de runner e montagem de comando/filtro a partir de árvores temporárias com e sem `global.json` e com cada framework.
  - Descoberta de `.csproj`/`project.godot`, resolução de config e precedência de timeout/`render`/`build`.
  - Scanner de `extends` com um caso por regra de §5.3 (lista do critério 7).
  - Staleness do `build: auto` com mtimes controlados:
    - grafo de `ProjectReference` com projeto fora do diretório do jogo, referência transitiva, diamante (varrido uma vez), ciclo, symlink/`..` para o mesmo `.csproj` e referência quebrada (→ build);
    - `Directory.Build.props`;
    - `.g.cs` mais novo que o assembly em `obj/` de um projeto referenciado (→ **não** faz build).
  - Pré-checagem de display: roda sem prefixo e é pulada com prefixo. Montagem do comando com `render_command_prefix` e `godot_args`.
  - Agregação, `ok`, `no_tests_run`, ordenação, truncamento e normalização de `engine_errors` a partir de streams NDJSON sintéticos, incluindo stream cortado no meio (timeout/crash).
  - Kill do grupo de processos usando um filho fake que dispara um neto e trava; o teste verifica que nenhum dos dois sobrevive.
  - Schema da tool e parsing do subcomando `test`.
- **Godot (fixture headless, no padrão de `tests/fixtures/`):** um projeto fixture com testes conhecidos (passa, falha em assert, `push_error`, acesso a nulo, erro de parse, corrotina, `before_each`/`after_each`, teste de cena com limpeza). Um teste roda o runner com um manifesto fixo e compara o NDJSON emitido com o esperado, incluindo a atribuição de erros ao teste correto.
- **Integração opt-in (`#[ignore]`, documentada no README):** e2e real com `dotnet` (fixtures mínimas VSTest e MTP) e `scene` com `render: true` (exige display). Não fazem parte do `cargo test` padrão.

## 9. Fora de escopo

- Validação de dados, schemas ou balanceamento de qualquer jogo (fica em `tools/` do projeto).
- Rodar testes **dentro** do processo do editor ou de um jogo já em execução (D2).
- Importação de assets, reimportação ou qualquer escrita em `.godot/` pelo bridge.
- Compatibilidade com GUT/GdUnit4, mocks/spies, parametrização de testes, cobertura de código, watch mode e execução paralela.
- `render` por teste ou por tag (v1 decide por chamada ou por config da suíte `scene`).
- Instalação de .NET/Godot.

## 10. Decisões (aprovadas na revisão de 2026-12-04)

- **D1 — Emenda ao Princípio "Zero Headless".** Aprovada. Inspeção e mutação continuam sempre ao vivo; `godot_run_tests` é a única tool que inicia processos filhos, isolados e com limite de tempo. GUT continua fora. A emenda inclui a regra de não mexer em `.godot/` (§5.0).
- **D2 — Processos isolados, nunca a instância aberta.** Aprovada. O custo de 1–3 s de cold start por suíte Godot compra isolamento real e SIGKILL confiável. Fica como evolução possível um `host: "running_game"` opt-in.
- **D3 — Classificação por `extends`.** Aprovada com ajuste: heurística invertida, só é `gdscript` o que é comprovadamente não-`Node` (§5.3). Override por `dirs` mantido.
- **D4 — `godot-bridge.json` na raiz do workspace.** Aprovada, com `godot_project_dir` para quando o `project.godot` não está na raiz.
- **D5 — Timeout de 60 s.** Aprovado como padrão global, sobrescrevível por suíte na config e por chamada da tool.
- **D6 — Build do `.csproj` do jogo.** Aprovado com ajuste: só quando há `.csproj` de jogo; `build: auto` pula quando o assembly está atualizado, considerando o fecho de `ProjectReference` e, na dúvida, faz build; `never` desliga (§5.5).
- **D7 — Shaders.** `scene` é headless por padrão e tem modo `render: true` para compilação real na GPU. A atribuição de erros é feita por `Logger` dentro do processo; o stderr é só rede de segurança. `frame_post_draw` só é aguardado em `render: true`. A janela é discreta e nunca minimizada, com display virtual opcional via `render_command_prefix` (§5.2, §5.4).
- **D9 — `render` só por chamada ou por config da suíte.** Aprovado: 1 suíte = 1 processo Godot, sem particionar nem mesclar resultados.
- **D10 — Descoberta e classificação no proxy Rust.** Aprovado: testável sem Godot.
- **D8 — `dotnet test` em .NET 10+.** Resultado sempre via TRX; runner detectado por `global.json` com override `dotnet_runner` (§5.1).

## 11. Riscos técnicos a verificar na implementação

- **Erros de shader assíncronos:** com compilação de pipeline em background (4.4+), o erro pode chegar depois de `frame_post_draw`. Validar em 4.7.x com Forward+ e Compatibility. Se acontecer, aumentar a janela pós-teste no modo `render` (por exemplo N frames configuráveis).
- **Formato das linhas de erro de shader:** confirmar se as linhas `SHADER ERROR:` com o detalhe chegam por `_log_message(error=true)` ou só pelo `_log_error` genérico "Shader compilation failed". Isso define de onde vêm `file`/`line`.
- **Renderizador dummy — confirmado em 4.7.2 (2026-12-04):** `--headless` reporta erros de **sintaxe** da linguagem de shader (`SHADER ERROR: Unknown identifier …` + `ERROR: Shader compilation failed.`). Erros de compilação/pipeline na GPU continuam exigindo `render: true`.
- **Xvfb — confirmado em 4.7.2 (2026-12-04):**
  - Vulkan falha por falta de DRI3; com `--rendering-driver opengl3`, renderiza via llvmpipe.
  - Com `env -u WAYLAND_DISPLAY`, a Godot não cai para o compositor real: o fallback do X11 para Wayland falha.
  - Uma Godot sem display falha com `Unable to create DisplayServer, all display drivers failed`, mensagem que vira `infra` (§5.4).
- **MTP:** confirmar os flags de filtro por framework (xUnit v3, MSTest v4, NUnit), a tabela de exit codes e quais SDKs já trazem a extensão TRX.
- **Caminho do assembly do jogo** para o `build: auto`: confirmar `.godot/mono/temp/bin/<Config>/<AssemblyName>.dll` em 4.7.x.
- **`WINDOW_FLAG_NO_FOCUS` aplicado no boot:** a janela pode ganhar foco antes de o runner aplicar o flag, e o comportamento varia entre X11, Wayland e gerenciadores tiling. Se o roubo de foco persistir, a recomendação documentada passa a ser `render_command_prefix` com display virtual.
- **Godot × Xvfb com projeto que prefere Wayland:** o caso padrão está confirmado acima. Falta confirmar um projeto com `display_server/driver.linuxbsd = wayland`.
- **`frame_post_draw` em `--headless` — confirmado em 4.7.2 (2026-12-04):** o sinal não dispara (um probe com 5 × `await RenderingServer.frame_post_draw` nunca terminou). Isso justifica a regra de §5.2 e o critério 8.
- **Godot < 4.5:** sem `OS.add_logger`, não há atribuição confiável por teste. A suíte roda, mas `engine_error` fica best-effort via tail de `godot.log`, e isso deve ser documentado.
- **Windows:** kill de árvore via Job Object e paths `\` no parser do MSBuild.
