# braze — motor agéntico genérico en Rust (experimento)

> **Estado (2026-08-16):** MVP completo, reorientado a **"maestro en
> modelos pequeños"** — el harness como variable que compensa la escala
> del modelo (el encuadre ya tiene nombre de disciplina, "harness
> engineering", y desde jul-2026 hasta currículo externo — ver el paper
> § Related Work). **El manuscrito está CONGELADO para EMSE**: paquete
> compilado en `paper/submission-emse/`, tag
> `emse-submission-2026-07-29`, `/paper-match` lo confirmó STRONG FIT
> (ML 29,5% vs 6,0% del segundo); faltan solo dos acciones del autor
> (hacer público el repo + IDs de registro OSF). Auditorías **v1-v9**
> (v9, 2026-07-31: código sano — 1.117 tests, clippy limpio — y el
> riesgo en el *perímetro*; sus Paquetes 0-2 ya ejecutados: evidencia
> del Paper 2 al repo, procedencia de sweeps pre-metadata, capa
> env-only declarada con `metadata.local_env`). **LocalBackend
> completo** (Fases 1-3 + KV-quant; gpt-oss:20b por Harmony logró
> 57/57, el mejor número del proyecto). **Hallazgo del 2026-07-28**:
> hay caracteres que el modelo entiende y NO PUEDE EMITIR (`U+1D62`,
> `≈`, comillas anidadas en `format!`) → corrupción silenciosa que
> ningún gate caza y regiones *estructuralmente ineditables* por el
> agente; cinco arreglos de harness salieron de ahí, el principal
> verificado en vivo (deadlock de 20 rondas/25m → rechazo honesto en
> 4/7m31s) — ver `docs/roam-metrics-memoria-2026-07-28.md` y el párrafo
> nuevo del paper en Discussion. Tres palancas más medidas y muertas con
> nulos limpios (H2 verificación: piloto positivo era falso positivo,
> potenciado REJECT; stencil: empate ×3; **A/B edit-fence 2026-08-10:
> RECHAZADO pre-registrado** — para SLM tool-tuned el JSON es la
> modalidad entrenada, no un impuesto: los chicos emiten cero fences y
> pierden las tareas `edit`; ver
> `docs/sweep-json-tax-edit-fence-2026-08-10.md`). Suite **discriminante v2**
> (34 tareas, 2,9 pp/ítem) + piso de ruido medido. Línea nueva
> **round-economics** pre-registrada (¿manda la escala del modelo o el
> precio de la ronda?), con gate explícito hacia metaheurísticas.
> Creado 2026-07-03. Ver `PLAN.md` para la arquitectura y verificación
> por incremento.

**Wiki de referencia**: ver `wiki/index.md`

## Qué es

Un CLI agéntico genérico ("coding agent" al estilo OpenAI Codex / Claude
Code) construido desde cero en Rust, como **ejercicio de experimentación**
explícito — no es un compromiso de producto. El alcance del MVP favorece un
sistema pequeño y funcional sobre cobertura exhaustiva.

## El gap que llena

No es un fork de `openai/codex` ni de `google-gemini/gemini-cli`. Es un
diseño híbrido: la infraestructura que Codex ya resuelve bien (sandboxing,
cliente MCP, abstracción de proveedor de modelo) combinada con principios de
cómo opera Claude Code que no están explícitos en la estructura de crates de
Codex — carga diferida de herramientas (solo nombres en contexto, schema
completo bajo demanda), compactación diferencial de contexto (estado
durable vs. ventana táctica), ejecución en background con notificación push
(no polling), y un modelo de permisos de dos capas.

## Alcance MVP

Ver `PLAN.md` § "Alcance del MVP" para el detalle completo. Resumen:
loop de tool-calling funcionando contra **Anthropic** (proveedor
principal), **Ollama local** (segundo implementador de `ModelBackend`,
gratis) y **OpenRouter** (tercer implementador, agregado 2026-07-05 —
API OpenAI-compatible, da acceso a modelos de terceros vía una única
cuenta/key); herramientas locales + cliente MCP implementando el mismo
trait `ToolProvider`; carga diferida de herramientas end-to-end;
persistencia de sesión a disco con compactación diferencial simple; capa
mínima de confirmación de permisos (sin sandboxing de SO todavía).

Diferido a Fase 2: sandboxing Landlock/seccomp, multi-agente/grafo de
threads, observabilidad OTLP, paquetes de skills cargables, sistema de
hooks plugueable.

**TUI (`braze-tui`)**: completa con fases 2 y 3 incluidas (fase 3
"profesional", 2026-07-19 — ver PLAN.md § "Fase TUI 3") — `braze chat
--tui`, opt-in (promoverla a default sigue diferido). Viewport inline +
scrollback nativo, streaming markdown con gateo por fence, tool-call
cells, approval overlay, slash commands con popup (`/help`, `/model`,
`/skills`, `/permissions`, `/tasks`, `/quit`), @-menciones, `$skill`
picker, Ctrl+T (output completo de la última tool call), backtrack
Esc-Esc, temas (dark/light/high-contrast, ahora con **color `accent`**
de identidad: banner, marcador `>`, borde del composer, spinner y
nombres en popups; overlays de decisión en warning; **takeover de
pantalla al abrir** — banner arriba, composer al fondo, sin alternate
screen), **`/model` picker** para cambiar de backend/modelo a mitad de sesión, **`ask_user`
nativo**
(overlay de opciones 1-4/flechas; Esc = sin respuesta), celdas
`HarnessNote` (J-26) y `◈ skill cargada`, y barra de estado rica
(skills cargadas + tokens, con degradación `fit_right` en terminal
angosta). J-12 cerrado en el engine: las skills cargadas se rehidratan
del rollout log en `--resume` y tras el rebuild de `/model`.

**Palancas de confiabilidad para modelos chicos** (backlog 1-7,
2026-07-06 — cada una con su sección en PLAN.md): rescate textual de
tool calls por familia (`<tool_call>{json}` de qwen2.5, gramática XML
`<function=...>` de qwen3-coder, JSON desnudo); colapso ACI de
observaciones viejas a 1 línea salvo las últimas 5; guardrail `cargo
check` post-edit (errores de compilación de vuelta al modelo en el
mismo tool result; opt-out `disable_post_edit_check`); escalación
reactiva lead/worker estilo Goose (`--lead <backend>[:modelo]`,
decorator `EscalatingBackend` — compone con `--planner`); knobs de
sampling Ollama (`--top-p/--top-k/--repeat-penalty` en braze-bench);
hardening del ensamblaje de tool calls en streaming (escalera de
reparación de args compartida, remap de colisiones index/id, fragmentos
sin index — los wires nunca dropean una call en silencio); y
`--ollama-url` en chat/run para apuntar a un nodo de inferencia LAN.

## Arquitectura

Workspace de 15 crates (`crates/braze-*`, incluye `braze-tui`,
`braze-bench`, `braze-skills` — D′ del estudio consolidado: skills
locales explicit-only — y `braze-memory`, la memoria de proyecto
cross-sesión del Paper 2, agregado 2026-07-16), grafo de
dependencias en niveles — ver `PLAN.md` para el diagrama y las firmas de
los tres traits que actúan de contrato congelado: `ToolProvider`
(`braze-tools-core`), `ModelBackend` (`braze-model`),
`SessionStore`/`ContextCompactor` (`braze-session`).

**Desviaciones deliberadas de la convención del resto del ecosistema Rust
del autor** (datacube-rs, geostat-rs, swarm-abm son 100% sync + rayon):
- `tokio` en todo el workspace (dominio de I/O concurrente: streaming del
  modelo, cliente MCP, tareas en background).
- `tracing`/`tracing-subscriber` en los crates del loop agéntico (el modo
  de falla central — "la secuencia de tool-calls hizo algo inesperado" —
  es invisible sin trazas estructuradas, a diferencia de las librerías
  numéricas donde la corrección se valida con tests).

Todo lo demás sigue la convención habitual: `thiserror` v2, `clap` v4,
`serde`+`serde_json`, licencia dual `MIT OR Apache-2.0`, archivo-por-módulo.

## Estado del código (2026-08-16)

Los 15 crates tienen lógica real y verificada. `cargo build/test/clippy
--workspace` verdes: **1.236 tests** (medido 2026-08-14 al construir la
ruta SC), clippy `-D warnings` limpio. **P1.1 COMPLETO**: `engine.rs`
vive en `engine/` (mod.rs = struct + builders + los tests de clusters
sin módulo propio, más `context`, `turn`, `round`, `dispatch`,
`planner`, `fallback`, `hooks_dispatch`, `test_support`), la escalera
en `src/rescue.rs`, y el cluster `run_turn_*`/summary-round vive en
`turn.rs` y **v9 L-5 COMPLETO** (2026-08-18): el `mod tests` de
engine/mod.rs se repartió entero — escalera de parsers a
`rescue.rs`, hooks a `hooks_dispatch.rs`, explorador/task-list/
search_tools a `dispatch.rs`, skills a `turn.rs`, edit-fence/envelope/
best-of-n a `round.rs`, fallback y huérfanos a sus módulos; mod.rs
quedó como composition root puro (871 líneas, sin tests propios). **v9 L-4 COMPLETO** (`344e4e3`, 2026-08-09): `local.rs`
repartido en `local/` (mod 347 + decode 556 + fit 577 + sampling 379 +
cache 150 + family 118). **v9 Paquete 4 parcial HECHO** (`98b4a49`,
2026-08-10): interlock duro de `write_file` tras fallos de
`edit_file`, fail-fast de brazo en el bench, K-16 negative-cache MCP,
AGENTS.md interop; más el subagente editor SWE-Edit (`393748e`) y
AGENTS.md JIT por subdirectorio (`06e67bd`). **Grading con métrica
dual** funcional/estricta (`67ab6d5`, 2026-08-13: `passed` acepta
equivalencia funcional, `passed_strict`+`[RouteMiss]` preservan
adherencia de ruta, `metadata.grading` versiona). **Ruta SC durable**
(`ff81da5`, 2026-08-14): `SessionConstraintDeclared`,
`DurableState.constraints` verbatim, render pre-UserMessage,
kill-switch `+ablate:no-sc-route`, suite `sc-compaction.toml` (8
ítems) — pre-registro en
`docs/hypothesis-2026-08-13-sc-retention.md`. `keep_alive`
por-request (`a30d6d6`). Fixtures de chat template contra render de
referencia (`1d4e010`, patrón rabbit). Exportador SFT
rollout→JSONL (`e21a371`, línea experto-por-motor).
Arreglos del 2026-07-28 en main (`b1325fa`): `edit_file` reporta la
primera divergencia con codepoint en ambos lados; la guarda de
`write_file` depende del tamaño del archivo; `braze run` no se cuelga
en prompts de permiso sin TTY (deniega y lo dice); `search`→`grep` se
sugiere por tabla de sinónimos; canal Harmony desconocido trazado.
J-20 (symlinks): aceptación MVP **ratificada** por el autor el
2026-07-18. La
convención de verificación del proyecto: cada incremento se prueba
también **en vivo** (pty scripteado contra el binario real para la TUI,
sweeps de braze-bench contra modelos reales, smoke contra APIs reales) —
compilar ≠ funcionar. Técnica pty reusable: responder `ESC[6n`,
`wait_for` con offsets, asserts sobre celdas commiteadas al scrollback
(no sobre el render diffeado), y detectar salida con `waitpid` (no
`kill(pid, 0)` — el zombie responde como vivo).

## Benchmarking: en Nitro, no en la máquina de trabajo

Regla operativa (2026-07-06, evidencia en PLAN.md): los sweeps de
`braze-bench` corren contra el nodo LAN **Nitro**
(`BRAZE_OLLAMA_BASE_URL=http://<nitro>:11434`; la IP es DHCP —
fijarla en el router sigue pendiente). **Regla nueva (2026-08-10):
`--no-ollama-stop` SOLO para sweeps de un modelo único** — en un sweep
multi-modelo sobre los 14Gi de Nitro, apilar residentes terminó en
OOM-kill del servicio Ollama a mitad de sweep (20:03, `journalctl`;
el circuit breaker de braze clasificó el resto como HarnessError fuera
del denominador — la estadística sobrevivió, el sweep no). Sin el flag,
el bench para cada modelo al cerrar su brazo, que es lo correcto ahí.
Hardening preparado en `nitro:~/nitro-ollama-hardening.sh`
(KEEP_ALIVE=2m + MAX_LOADED_MODELS=2; aplicar con Nitro ocioso —
reinicia el servicio). Benchear en la
máquina de trabajo con builds/tests concurrentes contamina los números
(misma config+seed: 2/6 vs 0/6), y Nitro corre qwen2.5:3b ~50× más
rápido (~2s vs ~90-100s por tarea). `RUST_LOG=braze_engine=info` sobre
un sweep muestra las activaciones de palancas del engine (rescates,
compactación) — braze-bench instala subscriber de tracing.

## Palancas nuevas del 2026-07-18 (auditoría v8, ver su § por detalle)

- **Circuit breaker por destino+modelo** en braze-model: fallos de
  transporte consecutivos abren el breaker (4xx/429/Decode neutrales,
  stream-aware, probe 600s); kill-switch `BRAZE_CIRCUIT_BREAKER=off`;
  `CircuitOpen` clasifica `HarnessError` en el bench (fuera del
  denominador).
- **Reporte del bench**: pass^k de tau-bench (la métrica de
  confiabilidad de la tesis — reveló que gpt-oss:20b es pass^5=100% y
  los fallos de gemma4:e4b son sistemáticos, no flakiness) y
  comparación pareada McNemar exacto + Holm vs el primer brazo (K-19).
- **Grading semántico**: `expect_cargo_check = true` en la suite corre
  cargo check real post-run; needles fijados contra fixtures canónicos.
- **Prompt caching Anthropic directo** (3 breakpoints, como OpenRouter;
  `+ablate:no-caching` aplica).
- **Summary-por-lead** (`enable_lead_summary` / `+ablate:lead-summary`):
  la compactación le pide el summary al modelo del `--lead`, fallback
  al digest determinístico.
- **TTC local** (`+ablate:ttc=N`): N rollouts + selección por
  auto-consistencia sobre `outcome_fingerprint`, costos sumados.
- **`braze run --output-format json`** para CI/scripting; `ollama stop`
  del bench ahora apunta al nodo remoto (`OLLAMA_HOST`, K-11).
- Seguridad (v8 Paquete 2): `git diff/log/show` path-checked, `.braze/`
  Irreversible para escrituras del modelo, `ask_user` sanitizado,
  ProjectMemory sin `objective`/`notes` en el render y con campos
  sanitizados, reparación N-5 bajo el lock N-27.

## LocalBackend (2026-07-20/21) — quinto `ModelBackend`, Fases 1-3 completas

Inferencia **in-process** sobre llama.cpp (`llama-cpp-2`, feature
`local` / `local-cuda`), sin server — el harness dueño desde los tokens:
la clase de bug #1/#17 (parser server-side de Ollama) es imposible por
construcción. Detalle completo y recetas en
`docs/local-backend-design-2026-07-20.md`.

**Resultado cumbre (2026-07-21): gpt-oss:20b por el camino Harmony =
57/57 (100%), pass^3=100%** en `default.toml` — la primera corrida de
suite completa del LocalBackend Harmony, cero flakiness, `rescues=0`
por diseño (el parser del backend emite las calls directo), y el mejor
número que el proyecto ha producido en su suite (el mismo modelo vía
Ollama: 98.9%, n=95, 13-jul). CPU puro, 41s/tarea promedio.
Datos: `nitro:~/sweep-rank-oss.json`.

**Lectura estratégica de la independencia de Ollama** (2026-07-21):
importa en tres ejes — (1) elimina la clase de fallo server-side por
estructura (evidenciado por el 100% de arriba); (2) es la capacidad
experimental que ningún harness API-bound tiene (sampler access →
stencil, ablaciones por token); (3) el ecosistema se bifurcó: Ollama
convirtió gpt-oss y TODA la familia Gemma para su engine propio
(blobs incompatibles con llama.cpp), así que el LocalBackend alinea a
braze con el ecosistema GGUF abierto en vez de un runtime amurallado.
El precio: mantener plantillas por familia (3: ChatML, Harmony,
Gemma), bajar GGUFs canónicos, y la fragilidad del build FFI. Para
braze-como-herramienta es un seguro; para braze-como-laboratorio, el
activo central.

**Familias soportadas** (plantilla + detección por arch GGUF/label/
`BRAZE_LOCAL_FAMILY`): ChatML/qwen (reusa blobs de Ollama), Harmony/
gpt-oss y Gemma 2/3/4 (requieren GGUF canónico — en `~/models/` de
ambos nodos: `gpt-oss-20b-MXFP4`, `gemma-4-E4B-it-qat`,
`gemma-4-12B-it-qat`). El stencil y la escalera de rescate funcionan
para las tres (operan sobre la convención textual o el parser propio,
no sobre la plantilla).

- **Fase 1 (CPU + ChatML/qwen)**: paridad medida vs OllamaBackend
  (McNemar p=0.22 n.s.; schema en preámbulo dejó schema_fail 17→0).
- **Fase 2 (GPU)**: build CUDA en Nitro (receta en el design doc —
  libclang-18, `LLAMA_BUILD_SHARED_LIBS=1`); `BRAZE_LOCAL_GPU_LAYERS`.
  qwen2.5:3b entero en la RTX 3050 (37/37 capas).
- **Fase 2b (Harmony/gpt-oss, 2026-07-21)**: `harmony.rs` en braze-model
  (plantilla canónica + `HarmonyParser`; módulo puro, 17 tests corren
  sin el feature). Los marcadores Harmony son tokens especiales → el
  parsing vive en el backend (emite `ToolCallRequested` directo), la
  escalera del engine queda de red de seguridad. Familia autodetectada
  (arch GGUF/label/`BRAZE_LOCAL_FAMILY`); `BRAZE_LOCAL_REASONING`
  (default medium); `stop_reason` honesto (`tool_use`/`stop`/`length`).
  **Verificado en vivo** (2026-07-21): loop agéntico completo de
  gpt-oss:20b en Nitro, CPU (~15s/ronda) y GPU parcial 8/24 capas
  (~10s/ronda), canal analysis suprimido, stdout limpio.
- **Hallazgo**: el blob gpt-oss de Ollama NO es GGUF de llama.cpp (arch
  `gptoss`, tensores `attn_out` vs `attn_output` — es del engine propio
  de Ollama). Para gpt-oss el LocalBackend usa el GGUF canónico
  `ggml-org/gpt-oss-20b-GGUF` en `nitro:~/models/` por ruta directa
  (`--model ~/models/gpt-oss-20b-MXFP4.gguf`). "Reusar GGUF de Ollama"
  vale para qwen, no para gpt-oss.
- Logs de llama.cpp/ggml ruteados a `tracing` (sin eso la TUI se rompe —
  verificado y arreglado 2026-07-21).
- **Fase 3 (stencil GBNF, 2026-07-21)**: constrained decoding con
  laziness manual — `stencil.rs` (gramática envelope qwen con inventario
  de tools + args JSON harmony) y swap de sampler en el loop; kill-switch
  `BRAZE_LOCAL_GRAMMAR=off` (brazo de ablación). Verificado en vivo en
  ambas familias. Bug depurado: double-accept del sampler (latente desde
  Fase 1, fatal solo con gramática). Ver design doc § Fase 3.
- **A/B del stencil: 3 pasadas, veredicto estable** (2026-07-21,
  `docs/sweep-stencil-ab-2026-07-21.md`): pass rate empatado las tres
  veces (envelope y schema-derivada) — **sin ganancia, sin constraint
  tax**. Insight clave: el loop de reparación del engine (repair
  message + retry) ya absorbe los schema_fail (todas las corridas con
  schema_fail pasaron igual) — el stencil compite contra un harness que
  ya cubre la clase río abajo. Su A/B con señal esperable: modelos no
  saturados (gemma4:e4b) o suites adversariales. El proceso destapó 3
  bugs latentes de Fase 1, corregidos (double-accept, prompt>n_batch=
  abort, token de control espurio) + dispatch ahora traza fallos de
  validación con args.
- **Familia Gemma (2026-07-21)**: tercera plantilla del LocalBackend
  (`gemma.rs`: `<start_of_turn>`, system plegado al primer turno user,
  convención textual compartida → escalera de rescate y stencil
  funcionan gratis). **Ningún blob Gemma de Ollama carga en llama.cpp**
  (gemma3: metadata faltante; gemma4:e4b: layout de tensores del engine
  propio — 720 vs 2131) — regla: qwen reusa blobs de Ollama; gpt-oss y
  Gemma necesitan GGUF canónico (gemma4:e4b QAT de unsloth en
  `~/models/`, verificado en vivo con tool call estencilada).
- **gemma-4-12B por LocalBackend** (2026-07-21): capacidad
  prometedora, throughput limitante — primer sweep censurado por
  timeout (29/57 timeouts a 180s con 12 capas GPU; **93% condicional
  entre las corridas que terminaron**, 26/28, con schema_fail=0).
  Re-run con 14 capas + 360s en curso al cierre de esta nota. Mapa de
  la línea Gemma 4 en Nitro (16GB): 12B cabe cómodo (6.7GB QAT),
  26B-A4B (MoE 4B activos, rival directo de gpt-oss:20b) solo en
  IQ4_XS 13.6GB apretado — ES el argumento para subir Nitro a 32GB;
  31B fuera de alcance.
- Pendiente de la línea: veredicto del ranking 12B vs gpt-oss (re-run
  en curso), A/B stencil sobre gemma4:e4b (sus 3 fallos sistemáticos
  de single_tool son la clase donde el envelope muerde), instalar el
  binario CUDA estable en Nitro (dos tropiezos por binarios
  desincronizados el 21-jul — subió de prioridad), fail-fast de brazo
  en el bench (57 fallos instantáneos de carga no deben quemar un
  brazo en silencio), y paridad GPU vs Ollama sobre qwen2.5:3b.

## Próximos pasos al retomar

(Actualizado 2026-08-16. El roadmap v9 completo vive en
`docs/AUDITORIA-2026-07-v9.md` § 5; esto es el resumen operativo.
Paquetes 3 y 4 de v9: ver § "Estado del código" — el grueso ya está
hecho; lo abierto está listado acá.)

- **Paper 1: SOMETIDO A EMSE. Sin acciones pendientes.** Tag
  `emse-submission-2026-07-29`. Corregido el 2026-09-04: este ítem
  llevaba semanas diciendo que faltaban "los 2 registros OSF", y es
  FALSO — ese bloqueante **se resolvió eliminándolo**, no cumpliéndolo
  (commit `c53c7ae`): los registros nunca se presentaron, afirmar "we
  prepared OSF Registrations" se juzgó un riesgo de integridad (un
  reviewer lee "prepared" como "filed"), y el párrafo se reescribió a
  los hechos. Presentarlos ahora solo agregaría un timestamp que
  también postdata las corridas y habría que declararlo, así que se
  reporta la auditoría en vez de decorar el registro. **No re-proponer
  crear los registros OSF: es una decisión tomada, no una tarea
  olvidada.**
  El repo es PÚBLICO (verificado 2026-08-30). Consecuencia operativa
  vigente: **todo push publica**, incluidos los resultados negativos —
  coherente con la práctica del proyecto, pero ya no es reversible.
- **Paper 2 — DESK REJECT de IST** (informado por el autor el 2026-11-04;
  sin reviews: decisión del editor por encaje/alcance, no por calidad →
  reubicar en otra revista). **Nuevo venue: número especial PROMPT-SE de
  EMSE (Springer, plazo 2027-03-01)**; manuscrito migrado a `svjour3`. El
  review simulado del 2026-11-06 dio Reject → plan en
  `paper2/revision-plan-emse-prompt-se-2026-11-06.md`, reanálisis en
  `docs/paper2-reanalysis-2026-11-06.md` (`paper2/analysis/reanalysis.py`):
  la diferencia del Estudio 2 la explican los timeouts y en la réplica 9B
  el playbook alarga trayectorias, no baja la corrección. Sección B del
  plan aplicada en `main.tex` (21 págs.); quedan B12 (literatura nueva),
  B13 (fig. 1 con IC), tag + Zenodo + cover letter, y la sección C
  (Estudio 2 intercalado, requiere Nitro y pre-registro). Historia: sometido el 2026-09-13 (00:07;
  Information and Software Technology, Elsevier; Research paper; autor único). Venue
  decidido 2026-09-06 (`ad35de8`), migrado a `elsarticle` (`3611c89`);
  manuscrito **22 págs** en `paper2/`. Ciclo completo: review simulado
  IST → Tier 1-3 → **Issue 4 cerrado con dato** (sweep `default.toml`:
  flip same-prompt **0/190** → el piso de ruido de ~20% de la suite
  discriminante es **marginalidad-de-suite, no del stack**; pre-registro
  `69078b8`, datos `docs/sweep-noise-floor-*-2026-09-12.*`) →
  `/paper-prose` → `/tex-review` (verificación mecánica limpia + 2
  fixes). El **tag público `ist-paper2-submission` (`214f8ff`)** refleja
  exactamente el PDF sometido — NO confundir con `emse-paper2-submission`
  (`b2ff011`), commit histórico PREPARADO que **nunca se envió**.
  Decisiones de submission: data sharing = **Zenodo Dataset DOI
  `10.5281/zenodo.22547684`** (findable, verificado en DataCite);
  **preprint SSRN = NO** (opt-out; contenido ya público vía repo+Zenodo;
  arXiv opcional después, en la versión que el autor prefiera); 5
  clasificaciones (Artificial intelligence, Agents, Reliability,
  Performance, Empirical research); disclosure de IA presente en el PDF
  (antes de refs); self-cite del Paper 1 = "Under review" sin nombrar
  venue (`f1783f4`). (El pendiente de Editorial Manager quedó sin objeto con el desk reject.)
  Nota histórica (§ Related Work, `\paragraph{Concurrent work}`,
  2026-09-02): posiciona el paper frente a WikiSkill (arXiv 2608.27454,
  Google, 28-ago) — miden ejes ortogonales (ellos accuracy, nosotros el
  costo de contexto que no tarifan pese a inyectar 45-143 líneas por
  ronda), y **su propio gradiente predice nuestro régimen como el menos
  favorable**.
  Fig. 1 (B13, 2026-11-13): `paper2/R/fig1_frontera.R` es la ÚNICA
  fuente de la figura y de su caption (ya no hay caption editado a mano
  que `make` pise); lee los mismos lotes que `reanalysis.py` y aborta si
  no reproduce sus tablas. Regenerar con `make figs` es seguro.
- **SC-retention: CERRADA, RECHAZADA** (2026-10-17, `0487590`). La
  réplica pre-registrada en ornith:9b (80 pares, seeds 100-109) dio
  tratado 5/80 vs control 8/80, McNemar p=0,55, discordantes 4 vs 7, y
  +18 % de input tokens. Los 5/0 de agosto fueron azar. Matiz: la suite
  casi no discrimina en ese régimen (piso de 5-10 %, 4/8 ítems con
  r_pbis ≤ 0). La ruta queda como brazo de ablación. Contraste citable:
  en frontera el pinning verbatim baja las violaciones a 0 % (Governance
  Decay, arXiv 2606.22528).
- **v9 Paquete 4 resto**: Landlock write-only. **El par Viewer/Editor
  está COMPLETO** — corregido 2026-09-02: el mensaje de `393748e` dice
  "el Viewer ya existía (`explore`, read-only); esto es el Editor", así
  que este ítem y el #17 de la tabla de v9 (§5, "abierto") estaban
  desactualizados. Nota de alcance: ese par aísla *contexto* (mantiene
  el churn de ediciones fuera del padre), NO *autoría* — no es un
  aceptador independiente, que es lo que pide el pre-registro del
  2026-09-02 (ver abajo).
- **round-economics**: re-correr el piloto de contexto con
  `BRAZE_LOCAL_TEMP>0` y semillas (réplicas actuales son copias, v9
  L-9). Metaheurísticas BLOQUEADA hasta que decida. Piloto opcional
  fox-vs-Ollama vía `--ollama-url` (VERIFICAR SEED PRIMERO).
- **Línea Gemma**: A/B del dialecto nativo gemma-4 (`<|turn>`) vs
  `<start_of_turn>` (hallazgo D3 de los fixtures) — pre-registrar
  antes de correr.
- **Experto-por-motor**: QLoRA de qwen2.5:3b sobre las trayectorias
  exportadas por export-sft (16 del experto; evaluar engordar el set).
- **Memoria destilada V2 — BLOQUEADA esperando decisión del autor**
  (2026-08-30/31). El diseño (`docs/distilled-memory-design-2026-08-29.md`)
  esquiva la frontera de amortización con índice señalizado + detalle
  bajo demanda, pero el piloto 2
  (`docs/pilot2-recall-signposting-2026-08-30.md`) lo frena: con prompt
  neutro `ornith:9b` LEE la memoria solo el 36% de las veces (y 58% con
  el prompt señalizado, tampoco alcanza el umbral). Conducta modal:
  hace `glob` del directorio y no lo lee. Tres salidas documentadas sin
  elegir — aceptar la asimetría (≥20B), cambiar el vehículo de
  activación midiéndolo antes contra R1, o publicar el nulo.
- **Gradiente harness×escala: RETIRADO** (2026-08-31/09-02,
  `docs/harness-gradient-discriminating-2026-08-31.md`). El hallazgo 4
  de la descomposición de varianza (el harness mueve MÁS a los modelos
  chicos: 31,1/14,5/5,3 pp) NO se replica en la suite discriminante: ahí
  el rango CRECE con la escala (48,2 pp en qwen2.5:3b vs 67,9 en
  qwen2.5:7b). Corroboración externa independiente: WikiSkill (arXiv
  2608.27454) reporta ganancias crecientes con la capacidad
  (+12,3/+17,5/+23,9 a 4B/9B/27B). Era artefacto de la saturación de
  `default.toml`. **No citar en el Paper 1.** Sobrevive el hallazgo 2
  (la interacción harness×tarea domina a ambos efectos principales), que
  era el más robusto. Falta el brazo `qwen3.5-coder`: murió por OOM y
  espera los 32 GB de RAM.
- **Aceptación independiente (pre-registro nuevo, sin correr)**:
  `docs/hypothesis-2026-09-02-independent-acceptance.md`. Re-abre la
  palanca de verificación (H2, REJECT) con un mecanismo distinto que
  propone Harness-of-Harness (arXiv 2609.01481): lo que faltaba no sería
  la capacidad del verificador sino su INDEPENDENCIA — el aceptador ve
  objetivo y artefacto, no la traza de producción. HoH logra +52,25%
  relativo con el MISMO modelo en los tres roles, lo que aísla la
  independencia como factor.
- **Push: al día** (2026-09-02). El lote del 29-30 de agosto (failover,
  memoria destilada V2, datos de la sonda, piloto 2) más los del 31-08
  al 02-09 (gradiente, WikiSkill en el Paper 2, pre-registro de
  aceptación independiente) están pusheados.
- **Backlog que sobrevive de v8**: A/B Gemma4 de runtime con digest
  fijo (`c6eb396dbd59`); lead-summary y TTC en la cola de Nitro; TUI
  overlay `ask_user` en vivo; P0.2 (costo USD/walltime por turno).
- **Higiene**: untracked deliberados en `docs/` (decisión diferida);
  infra Nitro (IP fija; hardening `nitro-ollama-hardening.sh` listo —
  aplicar con Nitro ocioso; nota: `keep_alive` por-request `a30d6d6`
  ya independiza del env del servicio).

## Modelos locales recomendados

### Ranking vigente: suite discriminante (actualizado 2026-11-24)

`default.toml` ya **no rankea** a los mejores: gpt-oss:20b, Ornith 9B,
Spark-X2.5-4B e Inkling 2 Mini la saturan. El criterio vigente es
`discriminating.toml` (34 tareas × 3, oráculo `cargo check`). Lote comparable
del 20-21 de octubre (mismo commit `5084d4a`, `llama-server` en Nitro por el
backend `zen`, temp 0,2, seed 42, timeout 900 s; `docs/sweep-*-discriminating-2026-10-2*.json`,
commit `20d66db`):

| Modelo (por `llama-server`) | Pass | s/tarea |
|---|---|---|
| **Qwen3.5-9B Q3_K_M** | 100/102 (98 %) | 63 |
| Qwen3.5-9B Q4_K_M | 101/102 (99 %) | 114 |
| Spark-X2.6-4B | 92/102 (90 %) | 61 |
| Bonsai-2-9B | 84/102 (82 %) | 50 |
| gpt-oss-20b MXFP4 | 75/102 (74 %) | 355 |
| LFM2.5-24B-A2B | 59/102 (58 %) | 439 |

Agregados del 2026-11-24/26 (commit `0fe2725` y llama.cpp `0ce7f21`: misma
configuración de sweep, pero no el mismo build; comparar con esa reserva):

| Modelo | Servidor | Pass | s/tarea |
|---|---|---|---|
| Qwen3.6-35B-A3B UD-Q4_K_XL (22,9 GB, desde el SSD "Datos") | `llama-server` | 91/102 (89 %) | 330 |
| LFM3-1.7B QAD-Q4_0 (1 GB) | Magnitude 0.3.3 | 51/102 (50 %) | 77 |
| Inkling 2 Mini UD-Q3_K_XL | `llama-server` | 17/102 (84 timeouts: ver abajo) | 815 |

En `default.toml`: Qwen3.6 54/57 (42 s/tarea), LFM3 55/57 (17 s/tarea, el más
rápido medido), Inkling 57/57 (149 s/tarea). Lectura: Qwen3.6 rinde como
Spark-X2.6-4B pero 5× más lento; Qwen3.5-9B sigue arriba. LFM3 sirve para
tareas cortas (candidato para celular), no para ediciones de varios pasos.

**Magnitude (motor con streaming de expertos MoE desde el SSD, 0.3.3) — NO
viable en Nitro** (2026-11-25): Qwen 3.8 Flash Next no carga (le faltan 3,1 GB
según Magnitude mismo); con Qwen3.6-35B-A3B genera a 5,9-6,2 tok/s contra ~20
predichos y 14-15 de `llama-server` sobre el mismo archivo (mmap), lee del SSD
140 GB por 600 tokens (el doble que llama-server) y cae con HTTP 503 por falta
de memoria a la novena tarea, de forma reproducible (dos corridas). Solo gana
en prefill (~5×). Instalado en `nitro:~/.magnitude/` (sin sudo; agregó el PATH a
`~/.bashrc` y `~/.profile`); API en `127.0.0.1:10100/inference/v1`. Probable
que rinda en máquinas con más RAM; en Nitro, `llama-server` es mejor.

Agregados del 2026-12-18/21 (braze `f772f72`, llama.cpp `0e04b444` en
`nitro:~/llama.cpp-qwen4`; mismo sweep, otro build: comparar con esa reserva):

| Modelo | Config. del servidor | Pass | s/tarea |
|---|---|---|---|
| Qwen4-35B-A3B UD-Q3_K_XL, con palanca de llamadas repetidas | `-np 1 --cache-ram 0` | 98/102 (96 %) | 133 |
| Qwen4-35B-A3B UD-Q3_K_XL, `+ablate:no-repeat-nudge` | `-np 1 --cache-ram 0` | 94/102 (92 %) | 187 |
| Qwen4-35B-A3B UD-Q3_K_XL (braze `5c8fb3c`) | por defecto | 88/102 (86 %) | 336 |

En `default.toml`: Qwen4 55/57 a 15,8 s/tarea (el más rápido medido);
Nemotron Cascade-3-30B-A3B Q4_0 54/57 a 65,7 s/tarea. Datos:
`docs/sweep-qwen4-*`, `docs/ab-repeat-nudge-qwen4-*`, `docs/sweep-cascade3-*`.

- **Receta de `llama-server` para modelos que no caben enteros en Nitro:
  `-np 1 --cache-ram 0`.** La caché de prompts en RAM (tope por defecto
  8.192 MiB) y los 4 slots desalojan el modelo mapeado: con Qwen4 el prefill
  real cayó a 30 tok/s y el decode a 8,4; con la receta suben a 121 y 15.
  De 13 timeouts quedaron 8.
- **Qwen4-35B-A3B** (Apache 2.0, 2026-12-04): 35B/3B activos + tabla de
  n-gramas de 20B + MTP de 2B. Cada GGUF de Unsloth trae una segunda parte
  fija de 11,5 GB (la tabla, que puede quedar en SSD); a 3 bits son
  19,4 + 11,5 GB en `nitro:~/models/qwen4/`. Tool calling nativo limpio
  (0 schema_fail, 0 rescates). Sus fallas restantes son tres tareas de
  `localizacion` cuyo objetivo cae después de la primera página de 200
  líneas: repite `read_file` sin `offset`.
- **Palanca de llamadas repetidas** (`dispatch.rs`, `turn::RepeatState`,
  interruptor `+ablate:no-repeat-nudge`): la 1.ª repetición idéntica se sirve
  desde caché; desde la 2.ª, con el resultado aún en la ventana de
  observaciones completas, va una nota corta (para `read_file`, con el
  `offset` a usar); en la 3.ª, además, una `HarnessNote`
  `repeated_call_loop`. Qwen4 ignoró 11-14 notas seguidas en el resultado de
  la tool y solo reaccionó a la nota del harness. A/B pareado: 4 discordantes
  a favor, 0 en contra, McNemar p = 0,125 (no confirmado; sin daño en las 34
  tareas).
- **Nemotron Cascade-3-30B-A3B** (Nvidia, OpenMDW 1.1, 2026-12-18),
  cuantizado propio desde los pesos oficiales (`nitro:~/cascade3/preparar.sh`;
  queda `~/models/cascade3/…Q4_0.gguf`). Sus matrices miden 2.688 y 1.856
  columnas, no múltiplos de 256, así que los K-quants de 2-3 bits caen a
  q4_0/q5_0: **Q3_K_M pesa más (19,85 GB) que Q4_0 (17,98 GB), que es el
  piso**. Prefill real 34,6 tok/s en Nitro: no viable para la discriminante
  (no se corrió).
- **Muse Glimmer 1.5 30B** (Meta, Apache 2.0, 2026-12-10): DENSO, pensado
  para GPU de 24 GB. No se midió; en Nitro se espera 1-2 tok/s.
- Compilar llama.cpp reciente en Nitro (nvcc 12.4 + GCC 13) exige
  `-DCMAKE_CUDA_FLAGS` con `-D_AMX{TILE,INT8,BF16,FP16,COMPLEX}INTRIN_H_INCLUDED`.
- La IP de Nitro es DHCP y cambió el 2026-12-21: usar el alias SSH `nitro` o
  su nombre `.local`, nunca una IP fija.

**Mejor modelo local hoy (2026-12-22): empate en calidad entre Qwen3.5-9B
Q3_K_M y Qwen4-35B-A3B; Qwen3.5-9B sigue siendo el recomendado por velocidad.**
Medidos en el mismo build (braze `f772f72`, llama.cpp `0e04b444`, servidor
`-np 1 --cache-ram 0`, A/B intercalado de la palanca de llamadas repetidas):

| Modelo | Con palanca | `+ablate:no-repeat-nudge` | s/tarea (con palanca) |
|---|---|---|---|
| Qwen4-35B-A3B UD-Q3_K_XL | 98/102 | 94/102 | 133 |
| Qwen3.5-9B Q3_K_M (unsloth) | 97/102 | 90/102 | 78 |

El 100/102 de Qwen3.5-9B de octubre NO se replicó: el brazo de control, que es
el comportamiento de entonces, dio 90 (14 celdas distintas de las de octubre;
cambiaron el commit de braze, el llama.cpp y los flags del servidor, sin
aislar cuál pesa). La palanca: Qwen4 0 vs 4 discordantes (p = 0,125), con
mecanismo verificado en transcripciones. En Qwen3.5-9B el A/B dio 3 vs 10
(p = 0,092), pero **es ruido, no efecto**: al repetir con transcripciones las
tres tareas que cargaban la diferencia (18 corridas,
`docs/mecanismo-repeat-nudge-qwen35-9b-q3km-2026-12-22.*`), la palanca no se
activó ni una vez en el brazo tratado (0 notas cortas, 0 `repeated_call_loop`)
y los brazos quedaron 8/9 y 9/9. Consecuencia: dos brazos con el MISMO
comportamiento efectivo difirieron en 7 celdas (90 vs 97), así que ese es el
orden del ruido entre corridas de esta suite. No sumar los dos A/B. Datos:
`docs/ab-repeat-nudge-qwen4-*` y `docs/ab-repeat-nudge-qwen35-9b-q3km-*`.
Qwen3.5-9B cabe entero en los 6 GB de VRAM (prefill 580-745 tok/s) y es 1,7×
más rápido. El párrafo de más abajo que da a gpt-oss:20b como el mejor es de
julio y se basaba en `default.toml`; en la discriminante gpt-oss queda en
~74 %. Gotchas: el camino de servicio pesa tanto como el modelo (Ornith 9B dio
4/102 por Ollama el 7-oct); la discriminante se satura arriba y tiene un piso
de ruido alto entre corridas (hasta 7 celdas de 102 con la misma semilla), así
que diferencias de ese tamaño no separan modelos ni palancas.

**Uso diario desde otra máquina (2026-12-22):** el `llama-server` de
Qwen3.5-9B en Nitro puede servir a otras máquinas de la LAN, con clave; el
T430 tiene un comando propio para usarlo con braze. Los datos de conexión no
van en este repositorio (están en el estado de sesión del proyecto). Un solo
slot: una sesión interactiva y un sweep se estorban. En braze `shell_exec` es
argv sin shell (ni heredoc ni `~`): una receta de guardado de contexto pensada
para Claude Code hay que adaptarla a ruta absoluta y `--data`.

### Inkling 2 Mini (Thinking Machines, 2026-11-20) — en evaluación

MoE 26,2B / 3,4B activos (5,4B efectivos: 12 de 24 capas corren 3 veces),
arch `inkling2_loop`, Apache 2.0. **Corre solo por `llama-server` de llama.cpp
mainline** en `nitro:~/llama.cpp-inkling` (commit `0ce7f21`), puerto 8091,
GGUF `unsloth/Inkling-2-Mini-GGUF` **`Mainline_Support/`** UD-Q3_K_XL (13,6 GB,
sha256 `e2d03e8c…273639`, renombrar `.gguf_file` → `.gguf`). Gotchas:
- Ollama (0.40.17/18) lo soporta **solo en Apple silicon**; el LocalBackend
  (`llama-cpp-2` 0.1.152) es anterior a la arquitectura.
- Los GGUF de la raíz del repo de Unsloth son de su layout propio; mainline
  necesita los de `Mainline_Support/` y build ≥ b12611 (#32704) — antes da
  salida errónea sin avisar (PPL ~130 en vez de ~7,6).
- Con 6 GB de VRAM: `--no-op-offload` obligatorio (si no, cudaMalloc de ~7 GB
  en el búfer de cómputo). Prueba de cordura: PPL 2,90 sobre el README de llama.cpp.
- El `braze-bench` compilado con `local-cuda` necesita `LD_LIBRARY_PATH` aun
  con backend `zen`; `source ~/.cargo/env` en todo lanzamiento desacoplado.

Resultado: `default.toml` **57/57, pass^3 = 100 %** (strict 56/57), 0
schema_fail, 0 rescates (`docs/sweep-inkling2mini-default-2026-11-24.json`).
**Lento**: 149 s/tarea (gpt-oss: 13 s por Ollama, 41 s por LocalBackend),
~20 tok/s de prefill y ~10 de decode — expertos en CPU sin op offload.
Discriminante (2026-11-24/25, `docs/sweep-inkling2mini-discriminating-2026-11-24.json`):
**17/102, pero 84 de las 85 fallas son timeouts** de 900 s (mediana 900 s/tarea,
23 h de sweep); entre las 18 corridas que terminaron, 17 pasaron. Mide
velocidad, no capacidad: **inviable en Nitro** para esta suite, calidad real
sin medir; no comparar con el lote de octubre (ahí casi nadie tocó el tope).
Magnitude (0.3.3) no soporta la arquitectura.


### Bonsai 2 (ternario 1.58-bit, vía fork PrismML) — probado 2026-09-19, NO adoptado

Bonsai (PrismML) es la compresión ternaria de Qwen3.8 (Apache-2.0): 27B (5.6GB)
y 8B (2.1GB) en pesos ternarios {−1,0,+1}. **Gotcha crítico (clase de bug del
proyecto): requiere el fork `github.com/PrismML-Eng/llama.cpp` (kernels
ternarios + activation transform Hadamard). llama.cpp STOCK —lo que linkea el
`LocalBackend` in-process— CARGA el GGUF y produce BASURA sin warning.** Por eso
NO se corre por LocalBackend; se corre el `llama-server` del fork como endpoint
OpenAI-compatible y braze le habla por el backend `zen` (`--backends zen:<m>`,
`BRAZE_ZEN_BASE_URL`). Fork compilado y GGUFs en Nitro (`~/bonsai-llama`,
`~/models/Ternary-Bonsai-{2-27B-PTQ1_0,8B-PQ2_0}.gguf`).

- **Hardware**: el 27B es VRAM-bound — no cabe en los 6GB de la RTX 3050 → CPU a
  **~1.2 tok/s**, impráctico; necesita ≥24GB VRAM (PrismML cita 143 tok/s en RTX
  5090). El 8B (2.1GB) cabe entero → **~54 tok/s**, usable.
- **Bench 8B** (`default.toml`, 3 reps, zen→fork en Nitro,
  `docs/sweep-bonsai8b-default-2026-09-19.json`): **39/57 = 68,4%**. Tool calling
  nativo IMPECABLE (`schema_fail=0`, `rescues=0`), `single_tool` 21/21. Punto
  ciego: `error_recovery` **0/9** (no se recupera de un tool call fallido).
- **Veredicto: por detrás de los recomendados.** En la MISMA `default.toml`,
  **Spark-X2.5-4B satura (57/57=100%)** y **Ornith:9b también satura** — ambos
  superan al Bonsai 8B (68,4%) siendo Spark incluso más chico (4B). Único
  atractivo de Bonsai: Apache-2.0 + footprint ternario mínimo. No reemplaza a
  gpt-oss:20b / Ornith / Spark para este proyecto.

---

*(Histórico, julio 2026 — superado por el ranking discriminante de arriba.)*
**El mejor modelo local del proyecto es `gpt-oss:20b` corriendo en
Nitro** — y desde el 2026-07-21, **la mejor forma de correrlo es el
LocalBackend** (camino Harmony: 57/57 y pass^3=100% en `default.toml`,
vs 98.9% del mismo modelo vía Ollama; ver § LocalBackend). La
recomendación original vía Ollama (sweep de capacidad 2026-07-13,
`docs/sweep-capacity-hardware-2026-07-13.md` +
`docs/sweep-g10-weak-skills-gptoss20b-2026-07-13.json`) — reemplaza a
`qwen3.5-coder` en esta recomendación. MoE ~3.6B activos, corre en los
16GB RAM de Nitro sin offloading ni cambios de infraestructura.
**6/6 en `g10-weak-skills`** (satura error_recovery + distractor_selection,
igual que `qwen3.5-coder`), y en `default.toml` (n=95, sweep del mismo
día) **98.9% pass rate a 13.0s promedio por tarea** — supera a
`qwen3.5-coder` en pass rate (+6.3pp, IC Newcombe fuera de cero) y es
~1.9× más rápido (13.0s vs 24.7s), con mecanismo limpio
(`schema_validation_failures=0`). Detalle completo de la decisión —
incluye por qué se descartó construir un `LocalBackend` in-process para
conseguir esta mejora — en `docs/local-backend-stencil-design.md`.

Nota Gemma 4 (2026-07-18): Google publicó un *stealth refresh* el
15-jul (fixes de tool calling, τ²-Airline +8pp en E4B) pero los pesos
NO están en el registry de Ollama todavía (`gemma4:e4b` sigue en digest
`c6eb396dbd59`, el mismo del sweep del 13-jul — re-pullear es no-op).
La palanca accionable era **Ollama ≥0.32.1** (16-jul, fix propio de tool
calling Gemma 4), y Nitro **ya está en 0.32.1** (actualizado 2026-07-20).
**RESUELTO (2026-08-10, sin A/B formal)**: con digest fijo verificado y
95 corridas frescas (brazo A del sweep edit-fence), el "fallo
sistemático" resultó NO ser de tool calling — e4b responde bien
`read_file_basic` pero vía `shell_exec` (`wc -l`) en vez del
`read_file` que la aserción exige (5/5 con seed fijo; era preferencia
de política, no capacidad — arista MODEL—BENCH, lado banco). No había
nada que 0.32.1 pudiera reparar; gpt-oss:20b retiene el default. La
decisión de banco quedó **RESUELTA el 2026-08-12** tras el segundo caso
de la misma arista (ornith:9b logra `edit_file_basic` vía
read_file+write_file, archivo final correcto 5/5 —
`docs/ornith-9b-diagnostico-edit-file-basic-2026-08-12.md`): métrica
dual — `passed` oficial acepta equivalencia funcional (la ruta se exime
solo si otra aserción verifica el logro), `passed_strict` + columna
`strict` + marcador `[RouteMiss]` preservan la adherencia de ruta, y
`metadata.grading` versiona la semántica (DBV trata refs pre-duales
como drift). Bajo la métrica oficial ornith:9b (dense 9B, 5.6GB) queda
95/95 en default.toml — segundo modelo que satura la suite; ver
`docs/sweep-nuevos-locales-2026-08-12.json` (sweep pre-dual, graded
estricto). Ver también
`docs/gemma4-e4b-diagnostico-read-file-basic-2026-08-10.md`.

Nota infra (2026-07-20): Nitro corre **Ollama 0.32.1** (era 0.30.7). El
upgrade resolvió además la recurrencia del incidente #1 del testbed roam
(HTTP 500 "error parsing tool call": Ollama 0.30.7 parseaba el canal
harmony de gpt-oss server-side y reventaba cuando el razonamiento se
filtraba — aunque el request no declarara tools). A/B confirmatorio: el
mismo guion multi-turno a 8192 daba HTTP 500 en 0.30.7 y **cero** en
0.32.1, y con el 500 fuera la cadena de 3 turnos completó por primera
vez. Detalle en `docs/bitacora-harness-modelo.html`.

`qwen3.5-coder` sigue siendo un modelo local sólido (sweep 2026-07-06,
`docs/sweep-nitro-sampling-2026-07-06/`: 6/6 en `g10-weak-skills` a temp
0.2, ~20-27s por tarea) pero ya no es la primera recomendación. Caveat
vigente para `qwen3.5-coder`: es *thinking model* — Ollama devuelve el
razonamiento en un campo `thinking` separado y con `num_predict` chico
el content puede salir vacío; presupuestar tokens. Para la familia Qwen
**chica** (qwen2.5:3b), el sampling recomendado por Qwen (temp 0.7 /
top_p 0.8 / top_k 20 / repeat_penalty 1.05, flags de braze-bench) rinde
mejor que el 0.2 default del bench (0/6 → 2/6 en g10, direccional en dos
entornos).

El sweep del 2026-07-04 (`default.toml`, `--repetitions 5`, ver
`docs/AUDITORIA-2026-07.md`) dejó además dos hallazgos vigentes sobre qué
modelos priorizar:

- **No todo modelo instruct genérico soporta tool-calling en Ollama.**
  `gemma3:1b` falló 0/50 tareas instantáneamente (~185ms promedio) porque
  Ollama devuelve HTTP 400 "does not support tools" para ese modelo — no es
  un problema de capacidad de razonamiento, es incompatibilidad de API.
  Verificar `ollama show <modelo>` o probar una tarea trivial con tools
  antes de asumir que un modelo nuevo funciona con `braze`.
- **Modelos orientados a function-calling superan claramente a los
  genéricos del mismo tamaño.** `qwen2.5:3b` y `qwen2.5:7b` (ambos con
  soporte de tools nativo) alcanzaron 62-64% de pass rate en el sweep;
  `llama3.2:1b` (soporta tools, pero es un modelo pequeño genérico) quedó
  en 18%. Para evaluar `braze` con modelos locales, priorizar modelos ya
  fine-tuneados para tool-calling (p.ej. la familia Qwen2.5/3.5 orientada a
  function-calling, xLAM-2-3B, Hammer, Nemotron Nano) por sobre variantes
  instruct genéricas del mismo tamaño (Llama3.2, Gemma3) — técnica G6 del
  roadmap de la auditoría 2026-07.

## Modelo recomendado vía OpenRouter (`deepseek/deepseek-v4-flash`)

Sweep de `braze-bench` del 2026-07-05 (5 repeticiones, mismo suite
`default.toml`) contra `openrouter:deepseek/deepseek-v4-flash` — datos
crudos en `docs/sweep-deepseek-v4-flash.json`/`.log`:

- **49/50 pass rate** (±5pp), 2.4 rondas promedio, ~6.6s de latencia
  promedio por tarea, 0 fallos de validación de schema, 0 fallos de
  ejecución, 0 denegaciones de permiso. Perfecto en 4 de 5 skills
  (`no_tool`, `multi_step`, `error_recovery`, `distractor_selection`);
  29/30 en `single_tool`.
- **Verificado también en vivo con la TUI** (`braze chat --tui --backend
  openrouter --model deepseek/deepseek-v4-flash`, 2026-07-05): streaming
  fluido, tool calls reales (`write_file`) renderizando correctamente.
  Notablemente más rápido en la práctica que Ollama local en esta
  máquina — inferencia en la nube vs. CPU local, no una diferencia de
  arquitectura de `braze`.
- Buen default de bajo costo para probar `braze` sin la latencia CPU-bound
  de un modelo local ni el costo de un modelo de frontera — recomendado
  como primera opción al evaluar cambios rápidos o hacer demos.

Esto no cambia el default de `braze-config` (`ollama_model = "llama3.1"`,
`crates/braze-config/src/config.rs`) — queda como criterio para elegir qué
modelo configurar/tener disponible localmente, no como un cambio de código.

## Proveedor `zen` (OpenCode Zen y OpenCode Go) — 2026-09-27

`Provider::Zen` reusa `OpenRouterBackend` (API OpenAI-compatible) con
`BRAZE_ZEN_API_KEY` / `BRAZE_ZEN_MODEL` / `BRAZE_ZEN_BASE_URL` (default
`https://opencode.ai/zen/v1`). Sirve para tres cosas distintas — no confundir
la etiqueta `zen:` de un sweep con "OpenCode Zen" sin mirar `zen_base_url` en
la metadata (ver `docs/sweep-spark-x25-provenance-2026-09-06.md`):

- **OpenCode Zen** (pago por uso): base default, ids de modelo planos
  (`glm-5.3-flash`, `kimi-k2.5`, …). Los modelos Claude de Zen van por
  `/messages` (API Anthropic) y NO aplican a este backend.
- **OpenCode Go** (plan fijo, modelos abiertos): `BRAZE_ZEN_BASE_URL=
  https://opencode.ai/zen/go/v1`, misma key. **Exige el header
  `x-opencode-session`** (sin él: `400 Bad Request: Request is missing
  x-opencode-session`). Desde el 2026-09-27 `OpenRouterBackend` acepta
  headers extra (`with_header`) y el arm `zen` del CLI y del bench llaman
  `with_opencode_session()` SIEMPRE: un UUID v4 por instancia de backend
  (una sesión de braze = una sesión de Go; el bench crea un backend por
  brazo). Zen normal y OpenRouter ignoran el header, así no hace falta
  distinguir base URL. Verificado en vivo con `glm-5.3-flash`: texto y
  loop con `read_file` (`assistant_tool_call` + `usage` reales) por Go, y
  el mismo comando por Zen normal sigue respondiendo.
- **Endpoint local OpenAI-compatible** (`llama-server`, fork de Bonsai):
  `BRAZE_ZEN_BASE_URL=http://…/v1`, `BRAZE_ZEN_API_KEY=local`.

Receta Go:
```
BRAZE_ZEN_API_KEY=$(tr -d '\n' < ~/.config/braze/zen-key) \
BRAZE_ZEN_BASE_URL=https://opencode.ai/zen/go/v1 \
  braze run --backend zen --model glm-5.3-flash "…"
```
Argumento de RAM (medido 2026-09-27 en la máquina de trabajo): un proceso
`braze` ocupa 22-31 MB RSS con backend remoto, vs ~271 MB por sesión de
Claude Code (40 sesiones = 10,6 GB). Con Go, muchas sesiones de braze
simultáneas cuestan RAM despreciable. `braze chat --tui` residente: 23 MB
ociosa, 28 MB tras un turno (medido 2026-09-28).

## Perfil operador (braze de uso diario) y policy engine — 2026-09-28

**Decisión**: el braze de uso diario (en vez de OpenCode/Claude Code, para
ahorrar RAM) NO es un fork: es la config global `~/.config/braze/config.json`
más palancas genéricas gateadas por flags en este repo. Enclave sigue siendo
el único fork (premisa incompatible: sin red). Perfil vigente del autor:
`default_backend=zen` → OpenCode Go `glm-5.3-flash`; `skills.paths` a
`~/.claude/skills` (ruta ABSOLUTA — no se expande `~`) con `max_body_tokens`
4000 / `max_loaded_per_turn` 3; `enable_project_memory`; `references` a
`~/.claude/{skills,session_state,projects}` y `~/vault` (raíz extra del
allowlist: leer ahí no pide confirmación). Verificado en vivo: 113 skills
descubiertas, `AGENTS.md → CLAUDE.md` por symlink obedecido, `$destelegrafiar`
y `$memoria status` corren de punta a punta con glm-5.3-flash.

**Modelo de Go por default: `deepseek-v4.1-flash`** (sweep
`docs/sweep-go-fast-core-2026-09-28.json`, fast-core × 2 reps, seed 7:
26/26, pass^2 100 %, 11,0 s/tarea; qwen3.8-flash 25/26 a 19,0 s;
glm-5.3-flash 23/26 a 24,9 s; McNemar n.s. con n=26 — la latencia es la
diferencia grande). Gotchas de Go: `glm-5.3-flash` rechaza `seed`
(braze reintenta sin él, `c4d7f99`); `kimi-k2.7-code` solo acepta
`temperature = 1` → no medible con el 0,2 del bench (correrlo aparte con
`--temperature 1` si interesa). Guía de uso del perfil:
`docs/guia-perfil-operador-2026-09-28.{md,html}`.

**Policy engine (backport de enclave M3, `crates/braze-permissions/src/
policy.rs`)**: la allowlist PERSISTENTE que faltaba — la aprobación recordada
era por sesión (`seed_remembered`) y `braze permissions suggest` solo juntaba
evidencia. `Policy` TOML (`version=1`, `default = inherit|allow|confirm|deny`,
`[[rule]] id/action/match/verdict/reason`; primera regla que matchea gana;
`shell` matchea basename del programa o el comando completo si el patrón
tiene espacios; rutas glob relativas al workdir o absolutas; `*` no cruza
`/`, `**` sí). `PolicyClassifier` va POR ENCIMA del `DefaultClassifier`
(`Verdict::{Allow,Confirm,Deny}`, `decide()` con procedencia); `Deny` no
pregunta ni corre (`PermissionError::Forbidden` con la regla, el mensaje le
dice al modelo que NO se ejecutó); las decisiones por política se persisten
como `PermissionDecided` con `action = "[policy:<regla>] …"`. Resolución:
`BRAZE_POLICY_FILE` / `policy_file` → `<dir del config>/policy.toml` →
`<session_dir>/policy.toml`; inválida = no arranca; nunca se busca en el
workdir. `braze permissions policy [ruta]` valida y lista. Política del
autor en `~/.config/braze/policy.toml` (deny lectura/escritura de
`~/.config/braze/**` y secretos, deny `sudo`/`dd`/`mkfs`, allow toolchain
`python3`/`cargo`/`make`/`node`/…, allow `git add|commit|stash|checkout`;
`git push` y `rm -rf` siguen pidiendo confirmación). Verificado en vivo sin
TTY: `python3 --version` corre por `dev-toolchain`; leer `zen-key` devuelve
Forbidden por `protect-braze-config` y el modelo lo reporta sin inventar.
Gotcha vigente: sin TTY (`braze run`) todo `Confirm` es denegar — lo que no
esté en la política y no sea seguro para el base no corre.

**Modo automático (`--auto` / `permission_mode = "auto"`, 2026-11-27)**:
decide sin preguntar las acciones que el clasificador deja en `Confirm`
(`crates/braze-permissions/src/auto.rs` + `crates/braze-cli/src/auto_judge.rs`).
La política manda antes: un `allow` o `deny` de `policy.toml` no pasa por el
modo automático. Híbrido: (1) `AutoRules` deterministas — DENIEGAN `sudo`/
`su`/`doas`/`dd`/`mkfs`, `rm` fuera del proyecto, escribir/borrar fuera del
proyecto (salvo `/tmp`, que va al juez), `git push --force|+ref|:ref|-d`,
secretos (`.ssh/`, `.env`, `*.pem`, `id_rsa`, `.config/braze/`, en cualquier
argumento) y `curl|wget … | sh`; APRUEBAN herramientas de desarrollo y
utilidades de lectura (`cargo`, `python3 script`, `git` local, `ls`, `rm` no
recursivo…) cuando todas sus rutas quedan dentro del proyecto o de
`references`; (2) lo demás (push normal, `pip install`, red, MCP, `bash -c`,
`rm -r` interno, `git reset --hard`) lo decide un modelo juez (`auto_judge`
= `backend[:modelo]`, o el de la sesión) que ve el último `UserMessage`
(`AutoContextHook`) y la acción, y responde JSON `{decision, reason}`; (3) si
el juez falla o no contesta en 60 s: en chat/TUI se pregunta como siempre,
en `braze run` se deniega. Lo aprobado se recuerda en la sesión; cada
decisión queda como `PermissionDecided` con `[auto:rule:<nombre>]` o
`[auto:judge]` y la razón, y lo denegado vuelve al modelo como
`PermissionError::AutoDenied` ("no se ejecutó"). Las reglas ganan incluso
sobre una confirmación explícita del usuario en el pedido (un force-push
pedido se deniega igual): para permitirlo, una regla `allow` en la política.
Verificado en vivo con `braze run --auto` y OpenCode Go deepseek-v4.1-flash
(7 escenarios: regla aprueba `python3`, regla deniega `.ssh` / `rm` fuera /
force-push, juez aprueba un push pedido y deniega `web_fetch` de un script
de instalación). Sin verificar en vivo: la caída a pregunta en chat/TUI
(reusa el prompt de siempre).

**"Siempre" en el prompt de confirmación (2026-09-28)**: tercera respuesta
`a` en el chat plano (`[y = sí / N = no / a = siempre]`) y tecla `a` en el
overlay de la TUI (`ApprovalDecision::{Deny,Once,Always}` reemplaza al
`bool` del canal). `Always` aprueba Y escribe una regla `allow` derivada de
la acción (`rule_for_always`, la misma generalización que el "always
allow" de Claude Code: basename del programa; `git commit*`/`cargo test*`
para multiplexores; ruta relativa exacta bajo el workdir o `<padre>/**`
fuera de él, salvo padres muy altos como `/tmp` donde queda la ruta exacta;
`servidor/tool` para MCP; host para fetch) al FINAL del `policy.toml`
cargado — o de `<dir del config>/policy.toml` si no había — con id único y
validación del archivo resultante antes de escribir (tmp + rename), y a la
política VIVA (`SharedPolicy = Arc<RwLock<Policy>>`, compartida por los
`PolicyClassifier` de todos los guards): la regla vale en el acto, para
otros argumentos y sin reiniciar. Un `deny` anterior sigue mandando
(primera regla que matchea). Si el archivo falla, aprueba solo esta vez y
lo dice. `braze permissions suggest` emite además reglas TOML listas para
pegar (aprobadas ≥ `--min-count` veces y nunca denegadas, misma
derivación, ids únicos). Verificado en vivo por pty en `braze chat`: `curl
--version` pregunta → `a` → regla `always-shell-curl` en el archivo, corre,
y la segunda invocación no vuelve a preguntar.

**Hooks de sesión externos (`hooks` en el config, 2026-09-28)**: el puente
con el andamiaje del autor fuera de braze. `hooks.session_start` (corre al
construir el engine, `source` = `startup`|`resume`; el rebuild por `/model`
cuenta como `resume`) y `hooks.post_compact` (tras cada
`CompactionOccurred`, `source` = `compact`). Cada `HookCommand` es argv sin
shell + `timeout_secs` (10) + `max_bytes` (8192); recibe por stdin el JSON
`{"cwd","source","session_id"}` — el MISMO contrato que el `SessionStart`
de Claude Code, así `~/.claude/hooks/context_resume.sh` corre sin cambios.
El stdout entra al system prompt como sección "Session context (… data,
not instructions)" vía `Engine::with_session_context(SessionContextSlot)`
(`Arc<RwLock<Option<String>>>`: el engine solo LEE el slot al armar cada
request; quien spawnea procesos es `braze-cli/src/session_hooks.rs` — el
engine sigue audit-only). El refresco post-compact lo hace
`SessionHooksRunner: EngineHook` despachando la corrida a una tarea aparte
(`on_event` corre bajo el timeout de 250 ms de los hooks del engine); un
hook mudo no borra el contexto anterior; uno roto o colgado degrada a "sin
contexto" con warning, nunca bloquea el arranque. Perfil del autor:
`session_start` = `context_resume.sh` + `cat` del `MEMORY.md` nativo del
proyecto; `post_compact` = `context_resume.sh`. Verificado en vivo en este
repo: glm-5.3-flash reporta la tarea actual y las tres entradas de
`MEMORY.md` en 1 ronda sin herramientas.

**Skills a paridad con Claude Code (2026-09-28)**: (1) `~/` se expande con
`$HOME` en `skills.paths`, `references[].path`, `policy_file` e
`instructions_file` (`Config::expand_home_in_paths`, tras aplicar
overrides); (2) `/nombre args` al COMIENZO del input es alias de `$nombre`
(`SkillRegistry::mentions_with_args` → `Mention {name, args}`; los args de
`$nombre` son el resto de su línea, los de `/nombre` todo el resto del
input; la TUI deja pasar al modelo cualquier `/x` que no sea uno de sus 6
comandos, así el alias vale en CLI y TUI); (3) `$ARGUMENTS` en el body se
sustituye ANTES de capar (`load_body_with_args`); (4) discovery salta
directorios ocultos (`.trash/` de Claude Code) y, ante duplicados en un
mismo root, gana el `SKILL.md` más superficial (`<n>/` sobre
`synced/<uuid>/<n>/`): las 113 skills del autor sin avisos de duplicado
(las 6 copias de `.trash/` ya no se recorren; `synced/` aporta 8 skills
con nombre propio, p.ej. `pdf`, `xlsx`); (5)
`agents_md_max_bytes` (default 8.000; el perfil del autor usa 48.000
porque este `CLAUDE.md` pesa ~41 KB) capa el AGENTS.md raíz, los JIT de
subdir (`Engine::with_agents_md_max_bytes`) y las instrucciones globales;
(6) instrucciones GLOBALES del operador: `instructions_file` o `<dir del
config>/AGENTS.md` si existe (el autor enlaza ahí su `~/.claude/CLAUDE.md`),
inyectadas como sección "Operator instructions (global …)" ANTES de las del
proyecto (`default_system_prompt` ganó el parámetro; el bench pasa `None`).
NO se mapea `allowed-tools`: en Claude Code es permiso, y en braze los
permisos los decide el policy engine, no la skill. Sin router automático
por descripción (decisión D′ vigente).

**Tools web `web_fetch` / `web_search` (2026-09-28,
`crates/braze-tools-local/src/web.rs`, feature `web` on por default;
enclave la apaga y el crate no linkea reqwest)**: el mínimo de
WebFetch/WebSearch de Claude Code que 63/57 skills piden. Gate
`enable_web_tools` (default OFF: cambia el inventario de tools que el bench
mide — `schema::web_stubs` va aparte de las 6 base). **Red = default-deny**:
cada URL es un `ActionDescriptor::Fetch { url }` (→ `PermissionKey::Fetch`,
Irreversible en el base) y la política lo abre con `action = "fetch"` —
glob sobre el HOST (`*.wikipedia.org`, `docs.rs`) o sobre la URL completa
si el patrón lleva `://`; `web_search` pide permiso sobre la URL exacta del
buscador (`html.duckduckgo.com`), así una regla de host la habilita. Lo
que vuelve es DATO no confiable (cabecera explícita), HTML→texto a mano
(sin scripts/estilos/tags, entidades decodificadas), cap 200 KB
(`max_bytes`), timeout 30 s, ≤5 redirects. Búsqueda por el endpoint HTML
de DuckDuckGo sin API key — parser frágil por naturaleza: si el markup
cambia devuelve error, nunca inventa resultados. La política del autor
permite el buscador y una lista de hosts de documentación; el resto pide
confirmación (= denegado en `braze run`).
