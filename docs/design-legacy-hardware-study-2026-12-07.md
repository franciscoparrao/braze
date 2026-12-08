# Diseño: braze en computadores de distintas épocas

Fecha: 2026-12-07. Estado: **borrador de diseño, no es pre-registro**. Antes
de lanzar hay que cerrar las decisiones abiertas (§ 9) y convertir las
secciones 3 a 6 en un documento `hypothesis-…` con commit y push previos,
según la convención del proyecto.

## 1. Pregunta y motivación

braze en el T430 (2012, i5-3320M, 2 núcleos, sin AVX2, 7 GB) usó ~26 MB de
RAM y ~0,3 s de CPU por turno con inferencia remota, e hizo trabajo real en
synthpop (medido 2026-12-07 con `/usr/bin/time`). La impresión es que,
con el modelo fuera de la máquina, el hardware del cliente casi no importa.
Esa impresión viene de **una** máquina y no separa qué parte del tiempo es
del modelo, de las herramientas o del harness.

Preguntas:

- **RQ1.** Con el mismo modelo remoto, ¿la tasa de éxito de braze depende
  del hardware del cliente?
- **RQ2.** ¿Cuánto cuesta el harness mismo en cada máquina (memoria, CPU,
  tiempo), separado de la espera del modelo y de la ejecución de
  herramientas?
- **RQ3.** ¿Dónde está el piso? ¿Qué clase de tarea deja de ser práctica en
  hardware viejo, y por qué (harness, herramientas o red)?

Valor práctico: un argumento medido para reutilizar equipos viejos en
docencia y laboratorios, y la arquitectura "un nodo de inferencia, muchos
clientes viejos".

## 2. Máquinas (niveles por época)

| Nivel | Candidata | CPU | RAM | Estado |
|---|---|---|---|---|
| A, ~2008-2010 | **por conseguir** (p. ej. Core 2 Duo, 2-4 GB, disco mecánico) | — | — | decisión abierta |
| B, 2012 | T430 | i5-3320M, 2C/4T, AVX sin AVX2 | 7 GB | disponible |
| C, 2017 | nodo LIDIC `gf1080ti` | Ryzen 7 1700X, 8C/16T | 23 GB | compartido: pedir ventana |
| D, 2023 | Nitro | i5-13420H | 14 GB | disponible; **no** puede ser a la vez servidor del modelo |
| E, actual | máquina de trabajo | 16 núcleos | 38 GB | referencia |
| Gama baja, ~2020 | **Sentinel**: Lenovo 100e 2nd Gen (notebook educativo) | Celeron N4020, 2 núcleos, **sin AVX ni AVX2** | 3,6 GB (1,5 GB libres: corre un bot y dos sesiones de Claude Code de ~720 MB en total) | disponible; no interrumpir sus servicios |
| Gama baja, 2012 | **samsung**: Samsung 300E | Celeron B815, 2 núcleos | 7,5 GB, disco mecánico de 320 GB | no respondió el 2026-12-07 (apagada) |
| (opcional) ARM | Raspberry Pi 4/5 | Cortex-A72/A76 | 2-8 GB | idea a evaluar; requiere build aarch64 |

El eje no es solo la época: Sentinel es más nuevo que el T430 pero de
gama más baja (sin AVX, 4 GB, eMMC). El estudio describe **época y gama**;
los equipos educativos de bajo costo son justamente el caso de uso de
reutilización en docencia.

Regla: cada máquina se describe por completo en la metadata (modelo de CPU,
flags, RAM, tipo de disco, SO, kernel, versión de rustc), porque "la
época" no es una variable, es un conjunto de ellas.

## 3. Diseño

**Factor**: máquina cliente (4-5 niveles). **Constantes**: binario,
modelo, suite, semilla, temperatura, timeout.

- **Binario único**: el `braze-bench` estático (musl) de un mismo commit
  corre en todas; así el SO no cambia el harness. El mismo toolchain de
  Rust en todas (`rust-toolchain.toml` fijado), porque el oráculo
  `cargo check` y las tareas compilan en el cliente.
- **Modelo**: uno, remoto (ver decisión § 9.2). Temperatura 0,2, semillas
  fijas.
- **Corridas simultáneas por bloques**: todas las máquinas corren la misma
  (repetición, tarea) en la misma ventana de tiempo, con orden de tareas
  aleatorio por bloque (semilla registrada). La deriva del proveedor (carga,
  latencia, versión del modelo detrás de la API) cae igual sobre todas las
  máquinas en vez de separarlas: la lección del Estudio 2 del Paper 2,
  donde correr los brazos en secuencia fabricó un efecto.
- **Control A/A dentro de cada máquina**: cada máquina corre la suite dos
  veces de forma intercalada (réplica a y b). La diferencia a-b mide el
  piso de ruido de esa máquina; las diferencias entre máquinas se leen
  contra ese piso, no contra cero.
- **Red controlada**: todas por cable en la misma LAN cuando sea posible;
  se mide el RTT al proveedor antes de cada bloque. Una máquina con peor
  red se reporta, no se descarta.

## 4. Tareas: dos suites con roles distintos

1. **Suite ligada al modelo**: la discriminante v2 (34 tareas de edición
   con oráculo `cargo check`). Las herramientas son livianas; el tiempo es
   sobre todo espera del modelo. Responde RQ1 y RQ2.
2. **Suite ligada a herramientas**: `crates/braze-bench/suites/legacy-tools.toml`
   (2026-12-07), 8 tareas donde el costo está en el cliente: 4 de datos
   (Python estándar sobre 20-32 MB generados con un LCG propio), 2 de
   compilación en release (criba de primos hasta 10⁸; workspace de dos
   crates con Collatz bajo 5·10⁶) y 2 de "arregla el bug hasta que pasen
   los tests" (Rust y Python). Respuestas exactas calculadas con awk/sort
   independientes del generador. Oráculos validados: un solucionador de
   referencia pasa 8/8 y un harness nulo falla 8/8. Responde RQ3. Congelada
   con su commit, antes del pre-registro y sin correrla en las máquinas del
   estudio con agentes reales.

## 5. Mediciones (requiere instrumentación nueva)

Hoy `braze-bench` registra por corrida solo `wall_time_ms`. Hay que agregar,
por corrida:

| Medida | Cómo | Para |
|---|---|---|
| Espera del modelo (ms) | suma de la duración de cada request al backend, en el engine | separar red y modelo |
| Ejecución de herramientas (ms) | suma de la duración de cada tool call | RQ3 |
| CPU del harness (ms) | Δ `getrusage(RUSAGE_SELF)` alrededor de la corrida | RQ2 |
| CPU de las herramientas (ms) | Δ `getrusage(RUSAGE_CHILDREN)` | RQ3 |
| RSS máximo del proceso | `ru_maxrss` al final del sweep, más un muestreo por corrida de `/proc/self/status` (VmHWM no se reinicia) | RQ2 |
| RTT al proveedor | ping o HEAD antes de cada bloque | covariable |

Más el éxito de siempre: `passed` funcional, `passed_strict`, timeouts,
rondas y tokens.

Comprobación de la instrumentación antes del pre-registro: en una corrida
de humo, espera del modelo + herramientas + harness debe explicar ≥ 95 %
del `wall_time_ms`.

## 6. Hipótesis y análisis (borrador del pre-registro)

- **H1 (equivalencia del éxito)**. Para cada máquina, la tasa de éxito no
  difiere de la de referencia (E) en más de ±10 pp. Prueba: TOST sobre
  diferencias pareadas por (tarea, repetición), α = 0,05, Holm entre
  máquinas. Solo si TOST pasa se afirma que "el hardware del cliente no
  importa"; un resultado no significativo sin TOST **no** lo permite (la
  lección del control A/A del Paper 2).
- **H2 (costo del harness)**. En todas las máquinas, la CPU del harness es
  < 5 % del tiempo de pared de la corrida y el RSS máximo de braze es
  < 100 MB. Descriptivo, con intervalos por máquina.
- **H3 (dónde está el piso)**. En la suite ligada a herramientas, la
  diferencia de tiempo entre máquinas se explica por la ejecución de
  herramientas, no por el harness ni por la espera del modelo.
  Descomposición por máquina y modelo de efectos mixtos con la tarea como
  efecto aleatorio.

**Tamaño**. Con el piso de discordancia de ~25 % medido en el Paper 2
(26 de 102 celdas entre prompts idénticos), el error estándar de una
diferencia pareada es √(0,25/n). Para que el intervalo al 90 % de TOST
quede dentro de ±10 pp hacen falta n ≥ 68 pares, es decir 34 tareas × 2
repeticiones. Se proponen **3 repeticiones** (n = 102) por margen, ya que el
piso de este estudio puede ser distinto.

Volumen: 34 tareas × 3 repeticiones × 2 réplicas A/A × 4 máquinas ≈ 816
corridas de la suite discriminante, más ~80 de la suite de herramientas por
máquina. Con el modelo remoto, unos ~25.000 tokens de entrada por corrida
(Estudio 2) dan **~20 M tokens**, a confirmar contra los límites del plan.

## 7. Amenazas a la validez

- **Proveedor remoto**: versión del modelo y carga cambian sin aviso.
  Mitigación: bloques simultáneos y control A/A por máquina. Alternativa:
  nodo de inferencia propio en la LAN (§ 9.2).
- **"Época" mezcla variables**: CPU, RAM, disco, SO y red cambian juntos.
  El estudio describe máquinas, no atribuye causas a una sola variable;
  la descomposición del tiempo es lo que permite decir **dónde** está el
  costo.
- **Toolchain distinto**: se fija la versión de Rust y de Python; una
  incompatibilidad de hardware (p. ej. duckdb ≥ 2.0 sin AVX2 en el T430) es
  un resultado del estudio, no un error, y se registra como tal.
- **Una máquina por nivel**: no se generaliza a "todos los equipos de
  2012". Se dice "este T430", no "los notebooks de 2012".
- **Investigador único**: tareas, harness y análisis del mismo autor; el
  pre-registro y los datos públicos son la salvaguarda.

## 8. Plan de trabajo

1. Instrumentación en braze-bench y engine (§ 5) con tests; corrida de humo
   que valide la suma de tiempos.
2. Suite ligada a herramientas: escribir, commitear y congelar.
3. Binario estático y toolchain fijado en cada máquina; inventario de
   hardware por máquina.
4. Pre-registro (`docs/hypothesis-…`) con commit y push antes de lanzar.
5. Corridas por bloques simultáneos; script de orquestación con `ssh` y
   registro del orden.
6. Análisis con un script que regenere todo desde los JSON (como el
   reanálisis del Paper 2).
7. Informe; si da para más, un artículo corto (docencia o software
   sostenible).

## 9. Decisiones abiertas

1. **Máquina del nivel A**: ¿hay un equipo de ~2008-2010 disponible, o el
   estudio parte en 2012 (T430)?
2. **Modelo**: OpenCode Go (`deepseek-v4.1-flash`, el uso real, sujeto a
   deriva del proveedor) o un `llama-server` propio en la LAN
   (reproducible y además prueba la arquitectura "un nodo, muchos
   clientes"; requiere una máquina servidor que no sea cliente). Opción
   intermedia: Go como brazo principal y el nodo LAN en un subconjunto.
3. **Nodo LIDIC**: ¿se pide una ventana de uso para el nivel C, o se
   reemplaza por otro equipo de 2015-2018?
4. **Raspberry Pi**: fuera de esta ronda salvo que aparezca una.
5. **Destino**: informe interno, o artículo.

### Decisiones tomadas (2026-12-07)

- **Sentinel entra** como nivel de gama baja (~2020, 4 GB, sin AVX). Durante
  las corridas se cierran las dos sesiones de Claude Code que tiene abiertas
  (~720 MB) para partir de una línea base limpia; el bot y los servicios del
  equipo siguen corriendo y su memoria se registra.
- **samsung** (Celeron B815, 2012, disco mecánico): pendiente hasta que se
  pueda encender; el estudio no la espera.
- Por confirmar: ventana en el nodo LIDIC, modelo (recomendado: OpenCode Go
  como brazo principal y nodo LAN en un subconjunto) y destino (recomendado:
  artículo en JSS, comparando harnesses).

## 10. Prueba de factibilidad en el T430 (2026-12-07)

Medido con un muestreador que suma PSS y RSS de todo el árbol de procesos
cada 100 ms (`treemem.py`, en la sesión; se versionará con la
instrumentación). Un prompt trivial ("Responde solo: ok"), una vez por
harness, en un directorio vacío. **Los modelos no son los mismos** (braze y
OpenCode: `deepseek-v4.1-flash` por OpenCode Go; Claude Code: el modelo
por defecto de Anthropic; Antigravity: el de Google), así que el tiempo de
pared no es comparable; la memoria y la CPU del cliente sí, en primera
aproximación.

| Harness (versión) | Binario | PSS pico | RSS pico | CPU del cliente | Procesos |
|---|---|---|---|---|---|
| braze (0.1.0, `00b86e8`+) | 17 MB | 22 MB | 45 MB | 0,45 s | 5 (con los hooks de sesión) |
| OpenCode (2.4.1), cliente | 275 MB | 67 MB | 94 MB | 0,4-0,5 s | 2 |
| OpenCode, servidor `opencode serve --service` que el cliente deja corriendo | — | 351 MB | 355 MB | no medida | 1 |
| Claude Code (2.1.328) | 373 MB | 203 MB | 303 MB | 5,5 s | 17 |
| Antigravity CLI `agy` (1.5.18) | 281 MB | 354 MB | 562 MB | 13,4 s | 4 |

**Segunda tanda con el mismo modelo** (2026-12-07, braze, OpenCode y Codex
CLI por OpenCode Go con `deepseek-v4.1-flash`, intercalados y dos veces):

| Harness | Binario | PSS pico | RSS pico | CPU del cliente | Procesos |
|---|---|---|---|---|---|
| braze | 17 MB | 27 MB (con hooks; el proceso solo, ~19-22) | 52 MB | 0,36-0,45 s | 6 |
| OpenCode, cliente | 275 MB | 73-74 MB | 93-94 MB | 0,37-0,61 s | 2 |
| OpenCode, servidor residente | — | 328 MB | — | — | 1 |
| Codex CLI 0.174.0 (Rust, musl estático) | 292 MB | 156-158 MB | 167-169 MB | 0,51-0,67 s | 4-8 |

Codex exige la API *Responses* (`wire_api = "chat"` ya no se admite);
OpenCode Go la expone para `deepseek-v4.1-flash`, con el header
`x-opencode-session`. Codex avisa que no tiene metadatos del modelo y usa
valores de respaldo. Lectura: con el mismo modelo, la CPU por invocación es
del mismo orden en los tres; la memoria no (Codex ~6× braze; OpenCode con su
servidor ~15×). Que Codex sea Rust no lo hace liviano: el binario de 292 MB y
sus procesos auxiliares pesan.

Sesiones interactivas largas ya abiertas en el T430 (solo lectura de
`/proc`): Claude Code 270 y 360 MB de PSS tras 10 días; Antigravity 280 MB
tras 10 días; `braze chat --tui` 19 MB de PSS tras una hora (el árbol llegó
a 165 MB en un instante por una herramienta que el agente estaba
ejecutando, lo que obliga a separar el proceso del harness de sus hijos).

Lectura (juicio): en memoria, braze ocupa ~10-20× menos que los demás; en
CPU por invocación, ~10-30× menos que Claude Code y Antigravity, cuyo
arranque solo ya cuesta segundos de CPU en esta máquina. La diferencia
existe y es grande, así que el estudio comparativo tiene un hallazgo que
medir. Cambios al diseño que salen de esta prueba:

- Medir el **proceso del harness** separado de las **herramientas** que
  lanza (el árbol mezcla ambos).
- Contar los **servidores auxiliares** que un harness deja vivos
  (OpenCode) como parte de su costo.
- Usar el **mismo modelo** donde el harness lo permita: OpenCode sí
  (OpenCode Go); Codex CLI por proveedor compatible con OpenAI; Claude Code
  y Antigravity quedan con su modelo propio, lo que limita la comparación
  de éxito a una descriptiva.

## 11. Instrumentación y primera corrida en vivo (2026-12-07)

Implementado en `braze-bench`:

- `resources.rs`: muestreador del árbol de procesos cada 100 ms (PSS y RSS
  por `smaps_rollup`, CPU por `/proc/<pid>/stat`), que separa **harness**
  (la raíz, los ejecutables declarados del harness y los procesos
  auxiliares fuera del árbol, como `opencode serve`) de **herramientas**
  (todo lo demás, incluidos los hijos de los auxiliares). CPU exacta del
  subproceso con `getrusage(RUSAGE_CHILDREN)`.
- `cli_harness.rs`: `--external cli:<spec.toml>` corre un agente de línea
  de comandos como subproceso en el sandbox de la tarea, con su grupo de
  procesos propio (el timeout corta el grupo entero) y las variables
  secretas leídas de archivo sin imprimirlas.
- El camino externo ahora califica con el mismo `cargo check` que las
  corridas de braze: antes, un harness externo pasaba con el texto esperado
  aunque el código no compilara.
- Tabla "Huella por harness" en el reporte; campo `resources` en el JSON.

Primera corrida real en el T430 (una tarea, `borrar_2_funciones`, una
repetición, los tres con `deepseek-v4.1-flash` por OpenCode Go):

| Harness | Pasó | Pared | PSS harness | PSS herramientas | CPU harness (muestreada) | CPU total |
|---|---|---|---|---|---|---|
| braze | sí | 18,5 s | 8,6 MB | 140 MB | 0,15 s | 1,0 s |
| Codex CLI | sí | 16,6 s | 160 MB | 148 MB | 0,94 s | 4,1 s |
| OpenCode | sí | 48,5 s | 591 MB (cliente + servidor) | 123 MB | 14,1 s | 14,5 s |

Decisiones de método que salen de esta corrida (a fijar en el
pre-registro):

1. **Arranque en frío y régimen estable**: OpenCode arrancó su servidor
   desde cero en esta corrida (se había detenido), lo que explica parte de
   sus 14 s de CPU. Medir la primera corrida de cada bloque en frío y las
   siguientes en caliente, y reportar ambas.
2. **Configuración limpia para todos**: braze corrió con los hooks de sesión
   del perfil del autor, cuyos `bash` cuentan como herramientas. El estudio
   usa una configuración sin hooks, skills ni memoria para cada harness,
   declarada en el pre-registro.
3. Los hijos de los procesos auxiliares cuentan como herramientas
   (corregido tras esta corrida; antes no se recorrían).

## 12. Cinco harnesses intercalados, mismo modelo en cuatro (2026-12-07)

Agregado: `--interleave <seed>` ahora también intercala los harnesses
externos (bloques repetición × tarea con permutación propia, `run_log` y
checkpoint compartidos con los brazos de braze), y especificaciones `cli:`
para los cinco en `docs/legacy-hardware/harnesses/` (ver su README):

- **Claude Code** corre con `deepseek-v4.1-flash` por OpenCode Go usando la
  API de Anthropic (`/messages`), en `--bare` (sin hooks, auto-memoria ni
  `CLAUDE.md`) y con permisos acotados (`acceptEdits` + `Bash(cargo:*)`):
  ya son **cuatro harnesses con el mismo modelo**. Antigravity sigue con
  modelos de Google (comparación descriptiva).
- **braze** con un perfil limpio (`~/.config-braze-bare`): sin hooks,
  skills, referencias ni memoria.
- **OpenCode** con `--standalone --auto` y `OPENCODE_DISABLE_CLAUDE_CODE=1`.

Dos defectos de método encontrados y corregidos en el camino:

1. `PWD` heredado: OpenCode toma el directorio del proyecto de `$PWD`, que
   heredaba del bench; buscaba los archivos de la tarea en todo el home
   (`grep -rl` sobre `/home`) y la corrida anterior terminó en timeout de
   900 s. El adaptador fija `PWD` al sandbox. Los resultados previos de
   OpenCode (secciones 10 y 11) quedan invalidados.
2. Sin `--auto`, `opencode run` espera para siempre ante una petición de
   permiso.

Corrida (T430, `borrar_2_funciones`, una repetición, semilla de intercalado
20261207; orden real: braze, Antigravity, Claude Code, Codex, OpenCode):

| Harness | Modelo | Pasó | Pared | PSS harness | PSS herramientas | CPU total |
|---|---|---|---|---|---|---|
| braze | deepseek-v4.1-flash | sí | 32,9 s | **12 MB** | 138 MB | **0,68 s** |
| Codex CLI | deepseek-v4.1-flash | sí | 33,3 s | 165 MB | 106 MB | 2,39 s |
| Claude Code | deepseek-v4.1-flash | sí | 36,0 s | 190 MB | 19 MB | 4,92 s |
| OpenCode | deepseek-v4.1-flash | sí | 30,3 s | 371 MB (cliente + servidor propio) | 121 MB | 10,59 s |
| Antigravity | gemini-4-carbon-low | sí | 63,7 s | 352 MB | 146 MB | 4,31 s |

Una tarea y una repetición: valida el instrumento, no es resultado. Con el
mismo modelo, los cuatro tardan lo mismo en pared (30-36 s, dominado por
el modelo), y la huella del cliente cambia en un orden de magnitud: memoria
del harness 12 vs 165-371 MB, CPU 0,7 vs 2,4-10,6 s.
