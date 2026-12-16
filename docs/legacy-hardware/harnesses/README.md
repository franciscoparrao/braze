# Especificaciones de harnesses para `braze-bench --external cli:<spec>`

Estudio: `docs/design-legacy-hardware-study-2026-12-07.md`. Rutas con `~`
del perfil del autor en el T430; ajustar por máquina. Ninguna lleva
secretos: las keys se leen de archivo (`env_from_file`) en cada corrida.

| Spec | Modelo | Proveedor | Permisos | Configuración |
|---|---|---|---|---|
| `braze.toml` | `deepseek-v4.1-flash` | OpenCode Go | modo automático | perfil limpio en `~/.config-braze-bare`: sin hooks, skills, referencias ni memoria |
| `codex.toml` | `deepseek-v4.1-flash` | OpenCode Go por API Responses | sandbox `workspace-write` | `CODEX_HOME` aislado |
| `opencode.toml` | `deepseek-v4.1-flash` | OpenCode Go | `--auto` (aprueba lo no negado) | `--standalone` (servidor privado por corrida) y `OPENCODE_DISABLE_CLAUDE_CODE=1` |
| `claude-code.toml` | `deepseek-v4.1-flash` | OpenCode Go por API de Anthropic (`/messages`) | `acceptEdits` + `Bash(cargo:*)` y `Bash(python3:*)` | `--bare`: sin hooks, sin auto-memoria, sin `CLAUDE.md` |
| `antigravity.toml` | `gemini-4-carbon-low` (solo modelos de Google) | cuenta Google del autor | `accept-edits` | por defecto; comparación solo descriptiva |

Notas verificadas el 2026-12-07 en el T430:

- Codex 0.174 exige `wire_api = "responses"`; OpenCode Go lo expone.
- OpenCode Go acepta `deepseek-v4.1-flash` también por `/messages`
  (formato Anthropic), lo que permite correr Claude Code con el mismo
  modelo que los demás. Claude Code avisa `unrecognized_model` y sigue.
- `--bare` de Claude Code solo autentica con `ANTHROPIC_API_KEY`: no usa la
  suscripción del autor.
- OpenCode sin `--auto` se cuelga en `opencode run` ante cualquier
  petición de permiso (900 s con 2 s de CPU el 2026-12-07); por defecto
  además carga la configuración de Claude Code (`~/.claude/CLAUDE.md`,
  skills), que `OPENCODE_DISABLE_CLAUDE_CODE=1` apaga.
- Antigravity en `accept-edits` sí ejecuta comandos (`python3`), verificado
  con una tarea de datos de `legacy-tools.toml`.
- Antigravity no tiene un modo de configuración limpia documentado;
  limitación declarada.
- Ningún spec usa `--dangerously-skip-permissions`; los permisos son los
  acotados de cada harness, declarados en la tabla.

## Variantes por máquina (`referencia/`, 2026-12-16)

El T430 usa las especificaciones de esta carpeta salvo la de Claude Code. Las de
`referencia/` cambian solo rutas y aislamiento, nunca modelo, permisos ni
argumentos del harness:

- `referencia/claude-code.toml`: binario 2.1.328 en
  `~/opt/legacy-hw/claude-2.1.328`. Se usa en las tres máquinas: en la de referencia y el T430
  `~/.local/bin/claude` es el Claude Code de uso diario (que se actualiza solo), y en
  Sentinel el binario copiado a esa ruta desapareció.
- `referencia/opencode.toml`: binario 2.4.1 en `~/opt/legacy-hw/`,
  directorios XDG propios y key por `OPENCODE_API_KEY`. Solo en la máquina
  de referencia, para no compartir `opencode.db` con el OpenCode 1.18 de
  uso diario.

Notas verificadas el 2026-12-15/16:

- Codex en `workspace-write` necesita que `bwrap` pueda crear namespaces.
  En Ubuntu 24.04 falta el perfil de AppArmor `bwrap-userns-restrict`
  (26.04 lo trae); sin él todo comando falla con
  `bwrap: loopback: Failed RTM_NEWADDR: Operation not permitted`.
- OpenCode 2.x guarda la credencial en `opencode.db` (no hay `auth.json`)
  y acepta la key de OpenCode Go por `OPENCODE_API_KEY`.
- `opencode auth login|list` levanta un servidor residente
  (`opencode serve --service`); `opencode service stop` lo detiene y las
  corridas `--standalone` no lo reinician.
- Los binarios de Codex, OpenCode y Claude Code corren en un Celeron N4020
  sin AVX.
- Antigravity se actualiza solo (1.5.29 → 1.5.31 durante una corrida).
