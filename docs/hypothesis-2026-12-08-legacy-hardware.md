# Pre-registro (BORRADOR): huella de harnesses de agentes de programación en computadores de distintas épocas

Fecha del borrador: 2026-12-08. **Estado: BORRADOR, no registrado.** El
registro es el commit + push de la versión final de este documento, antes
de lanzar la primera corrida confirmatoria (convención git-only del
proyecto; § 10 lista lo que falta). Diseño:
`docs/design-legacy-hardware-study-2026-12-07.md`. Venue previsto: Journal
of Systems and Software.

## 1. Preguntas

- **RQ1.** Con el mismo modelo remoto, ¿la tasa de éxito de un harness
  depende del hardware del cliente?
- **RQ2.** ¿Cuánta memoria y CPU paga el cliente por el harness mismo, y
  cuánto cambia entre harnesses?
- **RQ3.** En tareas cuyo costo está en las herramientas, ¿dónde está el
  piso del hardware viejo?

## 2. Harnesses

Especificaciones `cli:` congeladas en `docs/legacy-hardware/harnesses/`
(commits `ae0532a` y `c278d54`); configuración limpia en todos (sin hooks,
skills, memoria ni instrucciones del operador) y permisos acotados, nunca
`--dangerously-skip-permissions`.

| Harness | Modelo | Rol |
|---|---|---|
| braze | `deepseek-v4.1-flash` (OpenCode Go) | confirmatorio |
| Codex CLI | `deepseek-v4.1-flash` (OpenCode Go, API Responses) | confirmatorio |
| Claude Code | `deepseek-v4.1-flash` (OpenCode Go, API de Anthropic, `--bare`) | confirmatorio |
| OpenCode | `deepseek-v4.1-flash` (OpenCode Go, `--standalone --auto`) | confirmatorio |
| Antigravity | `gemini-4-carbon-low` (cuenta Google) | **descriptivo**: otro modelo |

Versiones fijadas (no se actualizan durante el estudio): braze del commit
del lanzamiento, Codex CLI 0.174.0, OpenCode 2.4.1 y Claude Code 2.1.328.
Los binarios de Codex, OpenCode y Claude Code son el mismo archivo en las
tres máquinas confirmatorias, copiado desde el T430 y verificado por
sha256 (`3ad531ae…`, `ec93043f…`, `a982d380…`). OpenCode corre con
`OPENCODE_DISABLE_AUTOUPDATE=1`.

**Antigravity no tiene versión fija** (declarado el 2026-12-16): se
actualiza solo y no se encontró cómo impedirlo. El T430 pasó de 1.5.18 a
1.5.25 entre el 7 y el 15 de diciembre, y la máquina de referencia pasó
de 1.5.29 a 1.5.31 durante la prueba de humo. La máquina de referencia usa
la instalación de uso diario del autor; el T430 y Sentinel, el binario
1.5.25. Se registra la versión antes y después de cada noche. Es una
razón más para que este harness sea solo descriptivo.

**Diferencias por máquina en las especificaciones** (variantes en
`docs/legacy-hardware/harnesses/referencia/`; cambian rutas y
aislamiento, nunca modelo, permisos ni argumentos):

| Harness | Máquina | Diferencia | Motivo |
|---|---|---|---|
| Claude Code | las tres | binario en `~/opt/legacy-hw/claude-2.1.328` en vez de `~/.local/bin/claude` | copia propia del estudio, fuera del alcance de la autoactualización: en la referencia y en el T430 esa ruta es el Claude Code de uso diario; en Sentinel el binario copiado a esa ruta desapareció a los 14 minutos (causa no confirmada) |
| OpenCode | referencia | binario en `~/opt/legacy-hw/opencode-2.4.1`, directorios XDG propios y key por `OPENCODE_API_KEY` | no compartir la base de datos con el OpenCode 1.18 de uso diario; en el T430 y Sentinel la credencial está guardada en `opencode.db` (misma cuenta) |
| Antigravity | referencia | instalación de uso diario | ver arriba |

braze y Codex usan la misma especificación en las tres.

Todas las corridas arrancan en frío: un proceso nuevo por (tarea,
repetición). El modo servicio de OpenCode (servidor residente compartido)
queda fuera del estudio.

## 3. Máquinas

| Nivel | Máquina | CPU | RAM | Rol |
|---|---|---|---|---|
| Referencia | máquina de trabajo | 16 núcleos | 38 GB | confirmatorio (referencia de H1) |
| 2012 | T430 | i5-3320M, sin AVX2 | 7 GB | confirmatorio |
| ~2020, gama baja | Sentinel (Lenovo 100e) | Celeron N4020, sin AVX | 3,6 GB, eMMC | confirmatorio |
| 2017 | nodo LIDIC `gf1080ti` | Ryzen 7 1700X | 23 GB | exploratorio, si hay ventana |
| 2023 | Nitro | i5-13420H | 14 GB | exploratorio |
| 2012, gama baja | samsung (Celeron B815) | — | 7,5 GB, disco mecánico | exploratorio, si se puede encender |

En Sentinel se cierran durante las corridas las sesiones interactivas de
Claude Code del autor; sus servicios propios (bot) siguen y su memoria se
registra. Cada máquina queda descrita por completo en la metadata (CPU y
flags, RAM, disco, SO, kernel, rustc, Python).

Preparación de las máquinas (hecha el 2026-12-15/16, antes de registrar):

- **Sandbox de Codex**: la máquina de referencia y Sentinel corren Ubuntu
  24.04, que no trae el perfil de AppArmor `bwrap-userns-restrict`; sin
  él, `bwrap` no puede crear namespaces y Codex en `workspace-write` no
  ejecuta ningún comando (falló 2/2 en el primer humo). Se instaló el
  perfil oficial del paquete `apparmor-profiles` de 24.04 (solo ese
  archivo). El T430 (Ubuntu 26.04) lo trae de fábrica.
- **Rust**: 1.100.0 en las tres. La máquina de referencia lo usa por
  `RUSTUP_TOOLCHAIN=1.100.0`, sin cambiar la versión por defecto del autor
  (1.99.1). Python no se iguala (3.12 en Ubuntu 24.04, 3.14 en 26.04) y
  queda en la metadata.
- **Servicio de OpenCode**: `opencode auth login` y `opencode auth list`
  dejan un servidor residente (`opencode serve --service`, ~315 MB). Se
  detiene con `opencode service stop` antes de cada noche; las corridas
  `--standalone` no lo vuelven a levantar (verificado).
- **Entorno**: cada noche se lanza con `env -i` y un `PATH` explícito,
  para que los harnesses no hereden variables del autor.
- **Zona horaria**: el T430 está en UTC; se lanza con
  `TZ=America/Santiago` para que `--stop-at 07:00` sea la misma hora en
  las tres.

## 4. Tareas, repeticiones y orden

- **Suite discriminante v2** (`crates/braze-bench/suites/discriminating.toml`,
  34 tareas, oráculo `cargo check`): RQ1 y RQ2.
- **Suite de herramientas** (`crates/braze-bench/suites/legacy-tools.toml`,
  8 tareas, congelada en `c278d54`, oráculos validados 8/8 y 0/8): RQ3.
- **3 repeticiones** por (harness, máquina, tarea).
- **Orden**: en cada máquina, `--interleave 20261208`: bloques
  (repetición, tarea) con los harnesses en permutación aleatoria. Las
  máquinas confirmatorias se lanzan a la vez con la misma semilla, así que
  recorren los bloques en el mismo orden y la deriva del proveedor cae de
  forma parecida sobre todas.
- `--task-timeout-secs 900`.
- **Ventana nocturna** (decidido el 2026-12-10): las corridas
  confirmatorias se ejecutan solo entre las **23:00 y las 07:00** (hora de
  Chile), en las tres máquinas a la vez. Motivo: Sentinel es el único nodo
  con impresión (CUPS) y un trabajo de impresión compite por sus 2 núcleos
  y ~1,5 GB libres; de noche no se imprime, y la máquina de referencia
  queda sin sesiones ni builds del autor. Reglas:
  - Cada máquina corre con `--stop-at 07:00`: no inicia un bloque
    (repetición, tarea) después de las 07:00 y termina el bloque en curso,
    así que el corte cae siempre en frontera de bloque y puede pasarse de
    la hora por lo que dure ese bloque. El proceso sale con código 5 sin
    escribir el JSON final.
  - Las tres máquinas se relanzan juntas a las 23:00 siguientes con el
    mismo comando más `--resume` (checkpoint `<output>.partial.jsonl`), de
    modo que siguen recorriendo los bloques en el mismo orden.
  - Cada máquina corta en su propia frontera de bloque: una máquina más
    lenta queda atrás en bloques. Las demás no la esperan; el desfase en
    bloques al cierre de cada noche se reporta.
  - Las pausas se leen del `run_log`, que conserva la hora de inicio y fin
    de cada corrida a través de las reanudaciones.

Volumen confirmatorio: 4 harnesses × 3 máquinas × (34 + 8) tareas × 3
repeticiones = **1.512 corridas**, ~48 M tokens de entrada estimados
(30-40 k por corrida). Antigravity y las máquinas exploratorias suman
aparte.

## 5. Mediciones

Por corrida, desde `braze-bench --external cli:` (`resources.rs`): éxito
funcional (oráculo de la suite, con `cargo check` donde aplica), causa de
falla, tiempo de pared, PSS y RSS pico del harness y de las herramientas,
CPU muestreada de cada grupo, CPU exacta del subproceso
(`getrusage(RUSAGE_CHILDREN)`), máximo de procesos, `run_log` con hora de
inicio y fin. Por máquina, antes de cada bloque de repetición: memoria
libre y RTT a `opencode.ai`.

## 6. Hipótesis y análisis

**H1 (equivalencia del éxito, RQ1).** Para cada máquina vieja (T430,
Sentinel), la tasa de éxito en la suite discriminante, con los cuatro
harnesses confirmatorios agrupados, no difiere de la de la máquina de
referencia en más de **±10 pp**.
Prueba: TOST sobre las 408 diferencias pareadas por (harness, tarea,
repetición), con el error estándar de Wald de la diferencia de
proporciones pareadas (con piso igual a un par discordante), α = 0,05 por
cola; Holm sobre las 2 máquinas. Se afirma equivalencia solo si TOST la
establece; un resultado no significativo sin TOST **no** permite decir
"el hardware no importa".
Potencia (corregida el 2026-12-09, antes de registrar): con discordancia
de 25 % (piso medido en el Paper 2), 408 pares y Holm sobre 2 dan 96 %, y
85 % con una discordancia de 35 %. El primer borrador planteaba H1 por
harness (102 pares, Holm sobre 8): su potencia real es ~0, porque el
cálculo usado ("n ≥ z²·d/m²") solo asegura que el intervalo quepa cuando
la estimación sale exactamente en 0. Lo detectó la autoprueba de
`analysis.py` con datos sintéticos sin efecto. El análisis por harness
queda como **secundario y descriptivo** (intervalos al 90 %, sin
corrección ni afirmaciones).

**H2 (huella del harness, RQ2).** En cada máquina, braze tiene menor PSS
pico del harness y menor CPU exacta por corrida que cada uno de los otros
tres harnesses confirmatorios.
Prueba: Wilcoxon de rangos con signo exacto sobre las diferencias pareadas
por (tarea, repetición), unilateral, Holm sobre 3 harnesses × 3 máquinas ×
2 métricas = 18 comparaciones. Se reportan las razones de medianas con IC
por bootstrap de tareas.

**H3 (piso de herramientas, RQ3).** En la suite de herramientas, la razón
de tiempo de pared (máquina vieja / referencia) es mayor que en la suite
discriminante, para cada harness confirmatorio y cada máquina vieja.
Prueba: razón de medianas por suite con IC bootstrap de tareas (95 %); se
sostiene si el IC de la diferencia de log-razones excluye 0. Descriptivo
adicional: CPU de herramientas frente a CPU del harness por máquina.

**Exploratorio, sin hipótesis**: Antigravity; LIDIC, Nitro y samsung;
fallas por memoria o timeouts en Sentinel por harness; subconjunto con un
nodo de inferencia en la LAN (`llama-server` en Nitro sirviendo a T430 y
Sentinel, solo harnesses OpenAI-compatibles), en una fase aparte en que
Nitro no es cliente.

## 7. Criterios de decisión (comprometidos)

- **H1**: si TOST establece equivalencia en ambas máquinas, el paper
  afirma que, con inferencia remota, estas dos máquinas viejas no cambian
  la tasa de éxito de estos cuatro harnesses tomados en conjunto
  (±10 pp). Si falla en una, se reporta cuál y con qué intervalo, sin
  afirmación general. Las filas por harness se muestran como descriptivas.
- **H2**: se sostiene por comparación; el paper reporta cuántas de las 18
  se sostienen tras Holm, sin agregarlas en una sola afirmación.
- **H3**: se sostiene por (harness, máquina); idem.
- **Sin iteración**: las especificaciones, suites y versiones no se tocan
  después del registro. Un cambio necesario es una desviación declarada.

## 8. Prior honesto

- H2: casi seguro para memoria (la factibilidad mostró 12 MB frente a
  165-371 MB) y muy probable para CPU (0,7 s frente a 2,4-10,6 s en una
  tarea).
- H1: probable en el T430; menos seguro en Sentinel, donde 1,5 GB libres y
  un Celeron sin AVX pueden producir timeouts o falta de memoria en los
  harnesses más pesados, sobre todo con las herramientas corriendo a la
  vez. Si H1 falla en Sentinel por esa vía, es un hallazgo, no un fracaso.
- H3: muy probable.

## 9. Reglas de validez

- **Fallas de infraestructura**: error de lanzamiento del harness, o
  errores HTTP 429/5xx del proveedor visibles en la salida. Se repiten una
  vez al final del bloque; si superan el **10 %** de una celda (harness ×
  máquina × suite), la celda se declara inválida y se reporta aparte.
- **Desviaciones a declarar**: cualquier hueco de más de 10 minutos entre
  corridas de una máquina dentro de la ventana nocturna (las pausas
  diurnas de 07:00 a 23:00 son parte del diseño, § 4, y no cuentan),
  cualquier corrida confirmatoria iniciada fuera de la ventana, cualquier
  trabajo de impresión en Sentinel que se solape con una corrida (se
  detecta con el log de CUPS; la corrida se marca y se repite una vez al
  final del bloque), una diferencia de más de 20 % en la latencia
  mediana del modelo entre máquinas en el mismo bloque, y cualquier
  reinicio o actualización de una máquina durante el estudio.
- **Ruido**: el piso se estima por máquina con la discordancia entre
  repeticiones. Desviación respecto del diseño: el diseño proponía dos
  réplicas A/A completas por máquina; se reemplazan por las 3
  repeticiones para no duplicar el costo.

## 10. Antes de registrar (pendiente)

1. Confirmar el cupo de OpenCode Go. Medido el 2026-12-09: Go informa el
   costo por request; `deepseek-v4.1-flash` cuesta ~USD 0,30 por millón de
   tokens de entrada y ~USD 1,20 por millón de salida a precio de lista, y
   el cupo descuenta el 60 % de eso. Estimado del estudio confirmatorio:
   ~USD 4 de cupo con la caché de ~80 % que se ve en braze, ~USD 10 sin
   caché. La cifra del plan de USD 10 no está en la documentación oficial
   (fuentes secundarias: USD 60 al mes, 50 % por semana, 20 % cada 5
   horas). Se mide el costo real en las pruebas de humo y se compara con
   el cupo de la consola antes de lanzar. Si no alcanza, se reparte el
   estudio en varias ventanas o semanas y se declara.
2. ~~Script de análisis~~: `docs/legacy-hardware/analysis.py` (H1-H3,
   validez y descriptivos desde los JSON; `--self-test` con datos
   sintéticos de resultado conocido). Hecho el 2026-12-09.
3. ~~Instalar y verificar las especificaciones en Sentinel y en la máquina
   de referencia~~: hecho el 2026-12-16 para los cuatro harnesses
   confirmatorios (humo 2/2 en cada máquina). Antigravity: probado en la
   referencia (2/2); en Sentinel falta iniciar la cuenta de Google.
4. ~~Versiones~~: fijadas y verificadas por sha256 (§ 2), salvo
   Antigravity, que no se puede fijar. Rust 1.100.0 instalado en las
   tres.
5. Decidir LIDIC (ventana pedida o no) y samsung.
6. ~~Prueba de humo de una tarea por suite en cada máquina
   confirmatoria~~, fuera de la muestra: hecha el 2026-12-15/16 (tareas
   `borrar_6_funciones` y `compilar_primos_release`). En Sentinel cada
   corrida tomó de 16 a 32 s; con 504 corridas, el estudio cabe en una o
   dos noches si ese rango se sostiene en las tareas más largas.
7. ~~Mecanismo de la ventana nocturna (§ 4)~~: `--stop-at HH:MM` en
   `braze-bench` (`stop_at.rs`) y `docs/legacy-hardware/lanzar-noche.sh`
   (entorno limpio, espera hasta las 23:00, detiene el servicio de
   OpenCode, anota el estado de la máquina, retoma con `--resume`);
   `desplegar.sh` instala el mismo `braze-bench` estático y el mismo
   `braze` en las tres. Ensayo coordinado del 2026-12-16 con las suites de
   humo: las tres máquinas partieron en el mismo segundo, recorrieron los
   harnesses en el mismo orden, respetaron la hora de corte y retomaron
   la suite pendiente al relanzar. Falta programar el lanzamiento de cada
   noche (cron) una vez registrado.
8. Asegurar que las tres máquinas confirmatorias no se suspendan ni se
   actualicen solas durante la ventana (suspensión, `unattended-upgrades`).

## 11. Amenazas a la validez

- **Proveedor remoto**: el modelo detrás de la API puede cambiar sin aviso;
  mitigado con lanzamiento simultáneo e intercalado, y declarado.
- **Una máquina por nivel**: se habla de "este T430" y "este Lenovo 100e",
  no de una época.
- **Comparar harnesses completos**: prompts, herramientas y permisos
  difieren por diseño; el estudio compara el harness tal como se usa, no
  componentes aislados. Codex y Claude Code avisan que no conocen los
  metadatos del modelo y usan valores por defecto.
- **Oráculo de las tareas de tests**: no corre los tests (solo
  `cargo check`); un agente podría escribir el resumen sin correrlos.
- **Investigador único y autor de uno de los harnesses** (braze): la
  medición de huella es mecánica (`/proc`) y la misma para todos; las
  especificaciones y datos son públicos; el pre-registro es la salvaguarda.
