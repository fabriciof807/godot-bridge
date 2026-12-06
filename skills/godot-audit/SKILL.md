---
name: godot-audit
description: Audita projetos Godot 4 em degraus (estático -> estabilidade/leaks -> profiling com baseline -> playtest sob demanda) usando godot-bridge. Suporta os perfis quick, perf e full.
---

# Godot Audit & Verification Workflow (`godot-bridge`)

Orquestre a verificação de projetos Godot 4 sempre em **degraus** (do mais rápido e determinístico ao mais custoso), mantendo o contexto enxuto. **Pare e corrija** antes de avançar se um degrau crítico falhar — não faça profiling sobre build quebrado ou cena com erros de runtime.

## Perfis de Execução

Escolha o perfil conforme o objetivo da tarefa (padrão: `quick` após mudanças comuns de código):

| Perfil | Etapas executadas | Quando usar |
| :--- | :--- | :--- |
| **`quick`** | Etapa 0 → Etapa 1 → Etapa 2 | Validação padrão após edições em scripts, cenas ou recursos. |
| **`perf`** | Etapa 0 → Etapa 3 (baseline **antes** → alteração → medição **depois**) | Otimização de FPS/frame time, draw calls ou memória. |
| **`full`** | Etapa 0 → Etapa 1 → Etapa 2 → Etapa 3 → Etapa 4 | Auditoria completa, investigação de regressões, soft-locks ou fechamento de milestone. |

---

## Etapa 0 — Reconhecimento Rápido
1. Chame `godot_status` (se o editor estiver aberto) e verifique se existe `godot-bridge.json` na raiz do workspace.
2. Identifique se o projeto usa GDScript puro ou C#/.NET (e se há testes de arquitetura `ArchUnitNET`/`NetArchTest` na suíte `dotnet`, ou cenas de benchmark configuradas em `profile.scene`).

## Etapa 1 — Integridade Estática e Arquitetura (Rápido)
- **Tools:**
  1. `godot_check` (ou CLI `godot-bridge-mcp check`) — valida referências `res://`/`uid://` em `.tscn`/`.tres`/`project.godot`, parse GDScript em lote (em 1 único processo Godot) e build C# (`build: "auto"`).
  2. Se houver projetos `.NET` de teste/arquitetura: `godot_run_tests(suite="dotnet")`.
- **Gate:** `ok == true` e `0` erros de compilação, parse ou referência quebrada.

## Etapa 2 — Estabilidade, Testes e Leaks
- **Tools:**
  1. `godot_run_tests(suite="all", fail_fast=false)` — executa `dotnet`, `gdscript` e `scene` com log gate completo em stdout/stderr, gate de warnings críticos, detecção de *orphan nodes* pós-teardown e leaks de shutdown (`ObjectDB`/`RID`/`Orphan StringName`). Use `render: true` quando precisar validar compilação de shaders na GPU.
  2. Smoke run controlado: `godot_profile(mode="isolated", smoke_only=true, seed=42)` (passando `scene` se quiser alvo diferente da `main_scene`). Valida boot, execução curta, teardown explícito (`orphan_nodes_after_teardown == 0`), ausência de erros no stdout/stderr e ausência de leaks no shutdown.
  3. *(Projetos com GUT/GdUnit4 externos)*: se detectados, execute via CLI do projeto e aplique o mesmo gate rigoroso de logs no output.
- **Gate:** `ok == true`, `logs.errors == 0`, `logs.critical_warnings == 0`, `leaks.orphan_nodes_after_teardown == 0` e `leaks.shutdown_leaks == []`.

## Etapa 3 — Desempenho e Profiler (Baseline Repetível)
- **Tool:**
  - Padrão isolado: `godot_profile(mode="isolated", render=true, unbounded=true, seed=42, warmup_frames=60, sample_frames=180)` (ou `--headless` apenas para CPU/física/memória).
  - Estado complexo de gameplay já alcançado no editor: `godot_profile(mode="live", warmup_frames=30, sample_frames=180)`.
- **Fluxo `perf` (antes/depois):**
  1. Meça e registre o **baseline** antes de qualquer edição (`frame_ms` mean/p95/p99, `process_ms`, `physics_ms`, `render_cpu_ms`, `render_gpu_ms`, `draw_calls`, `memory_static_mb.delta`, `diagnosis.bottleneck`).
  2. Aplique uma mudança focada no gargalo apontado por `diagnosis.bottleneck`.
  3. Re-execute com exatamente os mesmos parâmetros (`scene`, `render`, `unbounded`, `seed`, `warmup_frames`, `sample_frames`) e compare os deltas.
- **Gate:** `ok == true` (logs limpos, zero leaks e zero `budget_violations` quando `profile.budgets` estiver configurado em `godot-bridge.json`).

## Etapa 4 — Inspeção de Estado / Playtest Leve (Sob Demanda)
Use apenas para reproduzir bugs, soft-locks ou alcançar estados específicos de gameplay:
1. `editor_run(action="play_main" | "play_scene")`
2. `runtime_ui_tree(mode="ui" | "all")` — prefira inspeção estrutural antes de qualquer imagem.
3. `runtime_eval` — leia estado estruturado (ex.: `get_debug_state`) e valide com `assert_eq` / `assert_truthy`.
4. `runtime_input` — injete o mínimo de passos necessários para reproduzir o fluxo.
5. `runtime_logs(since_id=...)` — confirme ausência de erros/warnings após cada interação.
6. `runtime_screenshot` — **apenas** como confirmação visual pontual de layout/renderização.
7. `editor_run(action="stop")` ao finalizar.

---

## Regras Anti-Falso-Positivo (Obrigatórias)
1. **Nunca confie em `exit code 0`:** valide sempre `ok == true`, `logs.errors == 0` e ausência de `SCRIPT ERROR`, `USER ERROR`, exceções .NET e `shutdown_leaks`.
2. **Separe erro de build/estático de regressão de runtime:** se a Etapa 1 falhar, corrija antes de rodar Etapas 2–3.
3. **Nunca otimize no chute:** exija um baseline medido antes da mudança e re-meça com os mesmos parâmetros depois.
4. **Respeite o ambiente de renderização reportado em `environment`:**
   - `renderer == "headless"` (`inconclusive_headless`): ignore/não tire conclusões sobre GPU, draw calls ou VRAM.
   - `software_renderer == true` (`inconclusive_software_gpu`, ex.: Xvfb + `llvmpipe`): draw calls e compilação de shaders são válidos, mas **não** use `render_gpu_ms` como proxy de GPU real.
   - `render_gpu_ms == null`: o renderer/driver não suporta medição real de tempo de GPU (ex.: OpenGL3/Compatibility); nunca interprete como `0ms`.
   - `bottleneck == "vsync_or_compositor_capped"`: o frame time está travado no refresh rate do compositor/VSync com CPU e GPU baixos; re-execute com `unbounded: true` ou desative o cap externo antes de diagnosticar gargalo.
5. **Leaks e memória:** confie em `orphan_nodes_after_teardown` (pós-unload + 3 frames) e `shutdown_leaks` (`ObjectDB`/`RID`); variações pontuais de `MEMORY_STATIC` durante boot não são leak por si só.
6. **Contexto enxuto:** mantenha `include_logs: false` por padrão em `godot_run_tests`; re-execute filtrado com `include_logs: true` apenas nas falhas.

---

## Relatório Final Padrão
Para cada etapa executada, reporte de forma concisa:
- **Perfil e Veredito:** `PASS` / `FAIL` / `SKIPPED` (com motivo).
- **Evidência objetiva:** tools executadas, contagens (`passed`/`failed`, `files_checked`), métricas-chave (`frame_ms` p95/p99, `bottleneck`, `orphan_nodes_after_teardown`, `budget_violations`) e lista acionável de falhas (`arquivo:linha`).
