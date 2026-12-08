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
