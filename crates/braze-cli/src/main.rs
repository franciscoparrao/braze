//! braze terminal binary: `braze chat` (interactive) and `braze run <prompt>`
//! (one-shot).
//!
//! This is the only place in the workspace that installs the `tracing`
//! subscriber (per PLAN.md: libraries emit traces, only the binary decides
//! how they're rendered) and the only place that composes every crate in
//! the workspace into a running [`braze_engine::Engine`].

mod auto_judge;
mod cli_args;
mod error;
mod permissions_report;
mod session_hooks;
mod terminal_prompt;
mod terminal_question;

use std::process::ExitCode;

use clap::Parser;

use braze_events::{AgentEvent, ChannelTaskNotifier, TextDeltaObserver, TurnObserver};
use braze_types::SessionId;

/// `braze run --output-format json`'s observer: accumulates exactly the
/// text content `TextDeltaObserver` would have streamed to stdout (same
/// deltas, same order), plus every `Usage` event's tokens/stop_reason,
/// instead of printing anything until the turn finishes — a CI/scripting
/// caller gets one parseable object instead of a raw stream mixed with a
/// human-readable `session: <id>` line.
#[derive(Default)]
struct JsonSummaryObserver {
    text: String,
    input_tokens: u64,
    output_tokens: u64,
    rounds: u32,
    stop_reason: Option<String>,
}

impl TurnObserver for JsonSummaryObserver {
    fn on_text_delta(&mut self, delta: &str) {
        self.text.push_str(delta);
    }

    fn on_event(&mut self, event: &AgentEvent) {
        if let AgentEvent::Usage {
            input_tokens,
            output_tokens,
            stop_reason,
            ..
        } = event
        {
            self.input_tokens += u64::from(*input_tokens);
            self.output_tokens += u64::from(*output_tokens);
            self.rounds += 1;
            // Last-reported wins, same convention `braze-bench` uses when
            // summarizing a multi-round turn: the final round's stop
            // reason is the one that describes how the turn actually
            // ended, not how an earlier round happened to end.
            if stop_reason.is_some() {
                self.stop_reason = stop_reason.clone();
            }
        }
    }
}
use cli_args::{Cli, Command, PermissionsAction};
use error::CliError;
use terminal_prompt::TerminalConfirmationPrompt;

fn main() -> ExitCode {
    // Installed exactly once, here, never in any library crate — respects
    // `RUST_LOG`, writes to stderr so it never interleaves with the
    // conversation printed to stdout.
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();

    // Sandbox Landlock write-only (v9 Paquete 4), aplicado ANTES de
    // construir el runtime de tokio y a propósito: la restricción es
    // por-thread y se hereda solo por los threads creados DESPUÉS —
    // dentro del async main llegaría tarde, con los worker threads del
    // runtime (donde corren los tools) ya arrancados y sin restringir.
    // Por eso `main` dejó de ser `#[tokio::main]`.
    if let Some(exit) = maybe_apply_landlock_sandbox() {
        return exit;
    }

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("braze: error: no se pudo construir el runtime de tokio: {err}");
            return ExitCode::FAILURE;
        }
    };
    runtime.block_on(async_main())
}

/// Aplica el sandbox si la config lo pide. `Some(exit)` = abortar el
/// arranque (fail-closed): el usuario pidió explícitamente un sandbox y
/// correr sin él en silencio sería mentirle. `None` = seguir (sandbox
/// aplicado, o no pedido, o config ilegible — en ese último caso `run()`
/// reporta el error de config por el camino normal).
fn maybe_apply_landlock_sandbox() -> Option<ExitCode> {
    let config = braze_config::Config::load().ok()?;
    if !config.enable_landlock_write_sandbox {
        return None;
    }

    // Paquete de seguridad v9, en orden: (1) hardening de proceso —
    // setea PR_SET_NO_NEW_PRIVS, prerequisito del seccomp de abajo, y
    // limpia LD_PRELOAD antes de spawnear nada; (2) seccomp io_uring/
    // ptrace; (3) Landlock write-only. Las dos primeras son best-effort
    // (defensa en profundidad; un kernel viejo las degrada con warning),
    // el sandbox de escritura es la protección primaria y sigue
    // fail-closed más abajo.
    braze_permissions::harden_process();
    if let Err(err) = braze_permissions::apply_syscall_hardening() {
        eprintln!(
            "braze: aviso: el endurecimiento seccomp (io_uring/ptrace) no se pudo aplicar \
             ({err}); se continúa con el sandbox de escrituras como protección primaria."
        );
    }

    let mut roots: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    for reference in &config.references {
        roots.push(reference.path.clone());
    }
    roots.push(config.session_dir.clone());
    // Escrituras de infraestructura sin las que el flujo normal muere:
    // tempfiles (el guardrail post-edit y varios tools), la caché de
    // cargo (todo `cargo check/build` del modelo), y /dev/null (los
    // shells redirigen ahí constantemente).
    roots.push(std::env::temp_dir());
    if let Some(cargo_home) = std::env::var_os("CARGO_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::home_dir().map(|h| h.join(".cargo")))
    {
        roots.push(cargo_home);
    }
    roots.push(std::path::PathBuf::from("/dev/null"));

    match braze_permissions::apply_write_sandbox(&roots) {
        Ok(status) => {
            tracing::info!(?status, ?roots, "landlock write sandbox aplicado");
            if status == braze_permissions::WriteSandboxStatus::NotEnforced {
                eprintln!(
                    "braze: aviso: enable_landlock_write_sandbox está activo pero este \
                     kernel/SO no soporta Landlock — corriendo SIN sandbox de escrituras."
                );
            }
            None
        }
        Err(err) => {
            eprintln!(
                "braze: error: enable_landlock_write_sandbox está activo y el sandbox no \
                 se pudo aplicar ({err}). Abortando en vez de correr sin la protección \
                 pedida; desactiva la opción para correr sin sandbox."
            );
            Some(ExitCode::FAILURE)
        }
    }
}

async fn async_main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("braze: error: {err}");
            ExitCode::FAILURE
        }
    }
}

/// Builds a fresh `PermissionGuard` scoped to `cwd`: a `WorkdirAllowlist` +
/// `DefaultClassifier` pair (each needs its own `WorkdirAllowlist` instance
/// since it isn't `Clone`) plus a `ConfirmationPrompt`. Every `ToolProvider`
/// this binary constructs (the local tools provider, and one per connected
/// MCP server) gets its own guard from this same helper, each with an
/// independent in-memory "remembered" session cache — seeded from
/// `replayed_keys` so approvals confirmed earlier in this same session
/// (before a restart) aren't re-asked.
///
/// `tui_mode` selects which `ConfirmationPrompt` gets built: the plain
/// path's `TerminalConfirmationPrompt` reads y/n answers from stdin, which
/// carries `session`/`store` so it can persist
/// `PermissionRequested`/`PermissionDecided` events for later `--resume`
/// replay — but its stdin reads don't work correctly once the terminal is
/// in raw mode (`braze-tui`'s requirement). Under `--tui` this builds
/// `braze_tui::ChannelConfirmationPrompt` instead, which asks over
/// `approval_tx` (the sending half of the channel `braze_tui::run`'s
/// caller also holds the receiving half of) rather than blocking on
/// stdin — same session-store persistence, different question channel.
#[allow(clippy::too_many_arguments)] // composition-root helper: one param per collaborator
fn build_permission_guard(
    cwd: &std::path::Path,
    references: &[braze_config::ReferenceConfig],
    live_session: std::sync::Arc<std::sync::Mutex<braze_types::SessionId>>,
    store: std::sync::Arc<dyn braze_session::SessionStore>,
    replayed_keys: &[braze_types::PermissionKey],
    tui_mode: bool,
    supervised: bool,
    approval_tx: tokio::sync::mpsc::UnboundedSender<braze_tui::ApprovalRequest>,
    policy: &braze_permissions::SharedPolicy,
    // "Siempre" en el prompt: escribe la regla al policy.toml y a la
    // política viva compartida por todos los guards.
    policy_writer: Option<std::sync::Arc<braze_permissions::PolicyWriter>>,
    // Modo automático: decide lo que iría al prompt (ver `auto_judge`).
    auto: Option<std::sync::Arc<dyn braze_permissions::AutoApprover>>,
) -> braze_permissions::PermissionGuard {
    // opencode-10 (docs/opencode-a-braze.md § 10): every configured
    // reference directory is an extra allowlist root — OpenCode's
    // implicit `external_directory: "allow"` — so reading the docs the
    // system prompt just advertised doesn't cost a confirmation each.
    let with_references = |mut allowlist: braze_permissions::WorkdirAllowlist| {
        for reference in references {
            allowlist = allowlist.with_extra_root(reference.path.clone());
        }
        allowlist
    };
    let allowlist_for_classifier =
        with_references(braze_permissions::WorkdirAllowlist::new(cwd.to_path_buf()));
    let allowlist_for_guard =
        with_references(braze_permissions::WorkdirAllowlist::new(cwd.to_path_buf()));
    // `--supervised`: every action goes through the confirmation prompt
    // below, regardless of what `DefaultClassifier` would normally rate
    // it — see `AlwaysIrreversibleClassifier`'s doc comment.
    let base: Box<dyn braze_permissions::ActionClassifier> = if supervised {
        Box::new(braze_permissions::AlwaysIrreversibleClassifier)
    } else {
        Box::new(braze_permissions::DefaultClassifier::new(
            allowlist_for_classifier,
        ))
    };
    // Policy engine (backport enclave M3, 2026-09-28): la política
    // declarativa va POR ENCIMA del base — la regla que matchea manda
    // (`allow` no pregunta, `deny` no corre ni pregunta), sin regla
    // `default` decide (`inherit` = el base). Es la allowlist persistente
    // que la aprobación por sesión (`seed_remembered`) no daba: un
    // `python3` aprobado hoy volvía a preguntar mañana.
    let classifier: Box<dyn braze_permissions::ActionClassifier> =
        Box::new(braze_permissions::PolicyClassifier::new_shared(
            std::sync::Arc::clone(policy),
            base,
            cwd.to_path_buf(),
        ));
    // Las decisiones POR POLÍTICA se persisten como `PermissionDecided`
    // etiquetadas con la regla (las confirmaciones humanas ya las persiste
    // el prompt), así `braze permissions suggest` y el rollout ven qué
    // regla actuó. El hook es síncrono; el append es async → al runtime.
    let hook_store = std::sync::Arc::clone(&store);
    let hook_session = std::sync::Arc::clone(&live_session);
    let decision_hook: braze_permissions::DecisionHook =
        std::sync::Arc::new(move |action, decision, outcome| {
            let (allowed, label) = match outcome {
                braze_permissions::GuardOutcome::AllowedByPolicy => (
                    true,
                    format!("[policy:{}] {action}", decision.rule.as_deref().unwrap_or("-")),
                ),
                braze_permissions::GuardOutcome::DeniedByPolicy => (
                    false,
                    format!("[policy:{}] {action}", decision.rule.as_deref().unwrap_or("-")),
                ),
                // Modo automático: la regla o el juez, y su razón, quedan en
                // el rollout igual que una decisión por política.
                braze_permissions::GuardOutcome::AutoApproved
                | braze_permissions::GuardOutcome::AutoDenied => (
                    outcome == braze_permissions::GuardOutcome::AutoApproved,
                    format!(
                        "[{}] {action} — {}",
                        decision.rule.as_deref().unwrap_or("auto"),
                        decision.reason.as_deref().unwrap_or("")
                    ),
                ),
                _ => return,
            };
            let session = *hook_session.lock().unwrap_or_else(|p| p.into_inner());
            let event = braze_events::AgentEvent::PermissionDecided {
                action: label,
                allowed,
                key: braze_permissions::derive_permission_key(action),
            };
            let store = std::sync::Arc::clone(&hook_store);
            tokio::spawn(async move {
                if let Err(e) = store.append(&session, &event).await {
                    tracing::error!(error = %e, "no se pudo persistir la decisión de política");
                }
            });
        });
    let confirmation: Box<dyn braze_permissions::ConfirmationPrompt> = if tui_mode {
        // N-12 (docs/AUDITORIA-2026-07-v2.md): the TUI's confirmation
        // prompt reads the *current* session out of this shared handle
        // on every `confirm()` call — `App::backtrack_to` writes a fresh
        // id into the identical `Arc` once the user backtracks, so a
        // later permission decision lands in the right session's
        // rollout log instead of the one this guard was built for.
        let mut prompt = braze_tui::ChannelConfirmationPrompt::new(live_session, store, approval_tx);
        if let Some(writer) = policy_writer {
            prompt = prompt.with_policy_writer(writer);
        }
        Box::new(prompt)
    } else {
        // The plain chat/run loop has no backtrack (a TUI-only feature)
        // and never re-seeds this after startup, so a one-time read is
        // equivalent to holding a live handle.
        let session = *live_session
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut prompt = TerminalConfirmationPrompt::new(session, store);
        if let Some(writer) = policy_writer {
            prompt = prompt.with_policy_writer(writer);
        }
        Box::new(prompt)
    };
    let mut guard =
        braze_permissions::PermissionGuard::new(allowlist_for_guard, classifier, confirmation)
            .with_decision_hook(decision_hook);
    if let Some(auto) = auto {
        guard = guard.with_auto(auto);
    }
    guard.seed_remembered(replayed_keys.iter().cloned());
    guard
}

/// Modo automático (2026-11-27): `None` con `permission_mode = "default"`.
/// Con `"auto"`, arma el aprobador híbrido: reglas deterministas sobre el
/// mismo allowlist del guard (workdir + `references`) y un juez con modelo
/// (`auto_judge`, o el backend y modelo de la sesión). `interactive` decide
/// qué pasa con lo que ni reglas ni juez resuelven: preguntar o denegar.
fn build_auto_approver(
    config: &braze_config::Config,
    cwd: &std::path::Path,
    context: braze_permissions::AutoContextSlot,
    interactive: bool,
) -> Result<Option<std::sync::Arc<dyn braze_permissions::AutoApprover>>, CliError> {
    match config.permission_mode.as_str() {
        "default" => return Ok(None),
        "auto" => {}
        other => {
            return Err(CliError::Startup(format!(
                "unknown permission_mode '{other}' (expected 'default' or 'auto')"
            )));
        }
    }
    let mut allowlist = braze_permissions::WorkdirAllowlist::new(cwd.to_path_buf());
    for reference in &config.references {
        allowlist = allowlist.with_extra_root(reference.path.clone());
    }
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let rules = braze_permissions::AutoRules::new(allowlist, home);
    let (backend, model) = match config.auto_judge.as_deref() {
        Some(spec) => match spec.split_once(':') {
            Some((backend, model)) => (backend.to_string(), Some(model.to_string())),
            None => (spec.to_string(), None),
        },
        None => (config.default_backend.clone(), None),
    };
    let judge_backend = build_model_backend(config, &backend, model.as_deref())?;
    let judge: std::sync::Arc<dyn braze_permissions::AutoJudge> =
        std::sync::Arc::new(auto_judge::LlmJudge::new(judge_backend));
    let on_uncertain = if interactive {
        braze_permissions::Uncertain::Ask
    } else {
        braze_permissions::Uncertain::Deny
    };
    Ok(Some(std::sync::Arc::new(braze_permissions::HybridAutoApprover::new(
        rules,
        Some(judge),
        context,
        cwd.to_path_buf(),
        on_uncertain,
    ))))
}

/// Policy engine: resuelve y carga la política declarativa. Orden:
/// `config.policy_file` (`BRAZE_POLICY_FILE` / `policy_file`), si no
/// `<dir del config>/policy.toml` si existe (hermano de `config.json`), si
/// no `<session_dir>/policy.toml` si existe, si no política vacía (solo el
/// clasificador base). Devuelve la política y su origen. Una política
/// inválida es error de arranque: arrancar sin la política que el operador
/// escribió sería fingir una postura. Nunca se busca en el workdir.
fn load_policy(
    config: &braze_config::Config,
) -> Result<(braze_permissions::Policy, Option<std::path::PathBuf>), CliError> {
    let path = config.policy_file.clone().or_else(|| {
        let beside_config = braze_config::config_file_path()
            .and_then(|p| p.parent().map(|d| d.join("policy.toml")))
            .filter(|p| p.exists());
        beside_config.or_else(|| {
            let p = config.session_dir.join("policy.toml");
            p.exists().then_some(p)
        })
    });
    match path {
        Some(p) => {
            let policy = braze_permissions::Policy::load(&p)
                .map_err(|e| CliError::Startup(e.to_string()))?;
            tracing::info!(
                file = %p.display(),
                rules = policy.rules.len(),
                default = ?policy.default,
                "política de permisos cargada"
            );
            Ok((policy, Some(p)))
        }
        None => Ok((braze_permissions::Policy::empty(), None)),
    }
}

/// `braze permissions policy [ruta]`: valida y lista una política (la
/// dada, o la que cargaría el binario con esta config).
fn run_policy(
    file: Option<&std::path::Path>,
    config: &braze_config::Config,
) -> Result<(), CliError> {
    let (policy, source) = match file {
        Some(p) => (
            braze_permissions::Policy::load(p).map_err(|e| CliError::Startup(e.to_string()))?,
            Some(p.to_path_buf()),
        ),
        None => load_policy(config)?,
    };
    match &source {
        Some(p) => println!("Política: {} (válida)", p.display()),
        None => println!(
            "Sin archivo de política: solo el clasificador base (`inherit`). \
             Se busca en BRAZE_POLICY_FILE / policy_file, <dir del config>/policy.toml \
             y <session_dir>/policy.toml."
        ),
    }
    println!(
        "default = {}; {} regla(s):",
        format!("{:?}", policy.default).to_lowercase(),
        policy.rules.len()
    );
    for r in &policy.rules {
        println!(
            "  {:<8} {:<7} {:<28} {}{}",
            r.verdict.label(),
            format!("{:?}", r.action).to_lowercase(),
            r.id,
            r.patterns.join(", "),
            if r.reason.is_empty() {
                String::new()
            } else {
                format!("  — {}", r.reason)
            }
        );
    }
    Ok(())
}

/// E′ I.6: snapshot recortado del entorno para el system prompt —
/// fecha, OS, y (si `cwd` es un repo git) branch + `git status --short`
/// capado a 10 líneas. Todo best-effort: un `git` ausente o un
/// directorio sin repo simplemente omite esas líneas, nunca falla el
/// arranque. El cap existe porque el contexto es presupuesto: un
/// worktree con 300 archivos sucios no debe comerse el `num_ctx`.
fn build_environment_snapshot(cwd: &std::path::Path) -> String {
    const MAX_STATUS_LINES: usize = 10;

    let mut lines = Vec::new();
    lines.push(format!("- date: {}", chrono_free_date_string()));
    lines.push(format!("- os: {}", std::env::consts::OS));

    let git = |args: &[&str]| -> Option<String> {
        let output = std::process::Command::new("git")
            .args(args)
            .current_dir(cwd)
            .output()
            .ok()?;
        output.status.success().then(|| {
            String::from_utf8_lossy(&output.stdout)
                .trim_end()
                .to_string()
        })
    };

    if let Some(branch) = git(&["rev-parse", "--abbrev-ref", "HEAD"]) {
        lines.push(format!("- git branch: {branch}"));
        if let Some(status) = git(&["status", "--short"]) {
            if status.is_empty() {
                lines.push("- git status: clean".to_string());
            } else {
                let total = status.lines().count();
                let shown: Vec<&str> = status.lines().take(MAX_STATUS_LINES).collect();
                let mut rendered = format!("- git status ({total} changed):");
                for line in shown {
                    rendered.push_str(&format!("\n  {line}"));
                }
                if total > MAX_STATUS_LINES {
                    rendered.push_str(&format!("\n  ... and {} more", total - MAX_STATUS_LINES));
                }
                lines.push(rendered);
            }
        }
    }

    lines.join("\n")
}

/// Local date without a chrono dependency: `date +%F` via the shell is
/// overkill and non-portable; `SystemTime` gives an epoch — days since
/// epoch to a civil date is a small pure computation (Howard Hinnant's
/// algorithm), enough for a "what day is it" grounding line.
fn chrono_free_date_string() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    // Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

/// Builds one `ModelBackend` by name from the already-resolved config —
/// the primary (executor) backend and, when the planner/executor split is
/// enabled, the planner too (PLAN.md § "Split planificador/ejecutor") go
/// through this same constructor, so both get identical credential
/// resolution and error messages. `model_override` takes precedence over
/// the backend's configured model; the primary passes `None` because its
/// `--model` override was already folded into `config` via
/// `apply_overrides`.
fn build_model_backend(
    config: &braze_config::Config,
    backend: &str,
    model_override: Option<&str>,
) -> Result<Box<dyn braze_model::ModelBackend>, CliError> {
    match backend {
        "anthropic" => {
            let api_key = config.anthropic_api_key.clone().ok_or_else(|| {
                CliError::Startup(
                    "falta ANTHROPIC_API_KEY (config file, BRAZE_ANTHROPIC_API_KEY, o --backend anthropic sin key configurada)"
                        .to_string(),
                )
            })?;
            let model_name = model_override
                .map(str::to_string)
                .or_else(|| config.anthropic_model.clone())
                .ok_or_else(|| {
                    CliError::Startup(
                        "falta --model o BRAZE_ANTHROPIC_MODEL para el backend anthropic"
                            .to_string(),
                    )
                })?;
            Ok(Box::new(
                braze_model::AnthropicBackend::new(api_key.expose_secret().to_string(), model_name)
                    // v8 § 5: mismo knob que el brazo OpenRouter de abajo —
                    // el caching directo de Anthropic existe desde hoy.
                    .with_prompt_caching_enabled(config.enable_prompt_caching),
            ))
        }
        "ollama" => {
            let model_name = model_override
                .map(str::to_string)
                .unwrap_or_else(|| config.ollama_model.clone());
            let mut backend = braze_model::OllamaBackend::with_base_url(
                model_name,
                config.ollama_base_url.clone(),
            )
            .with_num_ctx(config.ollama_num_ctx)
            .with_prompt_tools(config.ollama_prompt_tools);
            // D2 (docs/AUDITORIA-2026-07-v3.md): these five knobs existed
            // on `OllamaBackend` and as `braze-bench` CLI flags, but were
            // never wired into a real invocation — a sampling regime found
            // better in a bench sweep (e.g. Qwen's own recommended temp
            // 0.7/top_p 0.8/top_k 20/repeat_penalty 1.05) could be
            // measured but never actually applied to `braze chat`/`braze
            // run`. `None` (the default for all five) leaves
            // `OllamaBackend`'s own defaults in place, unchanged.
            if let Some(temperature) = config.ollama_temperature {
                backend = backend.with_temperature(temperature);
            }
            if let Some(seed) = config.ollama_seed {
                backend = backend.with_seed(seed);
            }
            if let Some(top_p) = config.ollama_top_p {
                backend = backend.with_top_p(top_p);
            }
            if let Some(top_k) = config.ollama_top_k {
                backend = backend.with_top_k(top_k);
            }
            if let Some(repeat_penalty) = config.ollama_repeat_penalty {
                backend = backend.with_repeat_penalty(repeat_penalty);
            }
            if let Some(keep_alive) = &config.ollama_keep_alive {
                backend = backend.with_keep_alive(keep_alive.clone());
            }
            Ok(Box::new(backend))
        }
        "openrouter" => {
            let api_key = config.openrouter_api_key.clone().ok_or_else(|| {
                CliError::Startup(
                    "falta OPENROUTER_API_KEY (config file, BRAZE_OPENROUTER_API_KEY, o --backend openrouter sin key configurada)"
                        .to_string(),
                )
            })?;
            let model_name = model_override
                .map(str::to_string)
                .or_else(|| config.openrouter_model.clone())
                .ok_or_else(|| {
                    CliError::Startup(
                        "falta --model o BRAZE_OPENROUTER_MODEL para el backend openrouter"
                            .to_string(),
                    )
                })?;
            Ok(Box::new(
                braze_model::OpenRouterBackend::with_base_url(
                    api_key.expose_secret().to_string(),
                    model_name,
                    config.openrouter_base_url.clone(),
                )
                .with_prompt_caching_enabled(config.enable_prompt_caching),
            ))
        }
        "zen" => {
            // OpenCode Zen: gateway compatible con OpenAI. Reusa
            // OpenRouterBackend entero — mismo wire de chat completions,
            // y el request de braze no lleva headers propios de
            // OpenRouter. Verificado contra la API real (2026-08-29):
            // chunks SSE, tool_calls parciales y `usage` son estándar;
            // Zen agrega `reasoning_content` y un `cost` string que el
            // wire ignora sin romper. OpenCode Go (2026-09-27): misma key,
            // base `https://opencode.ai/zen/go/v1` (`BRAZE_ZEN_BASE_URL`), y
            // EXIGE `x-opencode-session` — `with_opencode_session` lo manda
            // siempre (Zen normal lo ignora).
            let api_key = config.zen_api_key.clone().ok_or_else(|| {
                CliError::Startup(
                    "falta ZEN_API_KEY (config file o BRAZE_ZEN_API_KEY) para el backend zen"
                        .to_string(),
                )
            })?;
            let model_name = model_override
                .map(str::to_string)
                .or_else(|| config.zen_model.clone())
                .ok_or_else(|| {
                    CliError::Startup(
                        "falta --model o BRAZE_ZEN_MODEL para el backend zen. Los ids se \
                         listan en GET /zen/v1/models — los gratuitos llevan sufijo `-free`"
                            .to_string(),
                    )
                })?;
            Ok(Box::new(
                braze_model::OpenRouterBackend::with_base_url(
                    api_key.expose_secret().to_string(),
                    model_name,
                    config.zen_base_url.clone(),
                )
                .with_provider_label("zen")
                .with_opencode_session()
                .with_prompt_caching_enabled(config.enable_prompt_caching),
            ))
        }
        #[cfg(feature = "local")]
        "local" => {
            // Inferencia in-process sobre llama.cpp, reusando los GGUF de
            // Ollama (docs/local-backend-design-2026-07-20.md). El "modelo"
            // es o bien una ref de Ollama (`qwen2.5:3b`, resuelta desde los
            // blobs) o una ruta directa a un `.gguf`.
            let model_ref = model_override
                .map(str::to_string)
                .unwrap_or_else(|| config.ollama_model.clone());
            let n_ctx = config.ollama_num_ctx;
            let backend = if model_ref.contains('/') || model_ref.ends_with(".gguf") {
                // `None`: el CLI no expone un override de capas GPU —
                // resuelve como siempre (BRAZE_LOCAL_GPU_LAYERS > auto-fit
                // > CPU). El override por instancia existe para los brazos
                // de un sweep, no para una sesión interactiva.
                braze_model::LocalBackend::from_gguf_path(&model_ref, &model_ref, n_ctx, None)
            } else {
                let root = std::env::var("BRAZE_OLLAMA_MODELS_ROOT")
                    .unwrap_or_else(|_| "/usr/share/ollama/.ollama".to_string());
                braze_model::LocalBackend::from_ollama_model(
                    &root, &model_ref, &model_ref, n_ctx, None,
                )
            }
            .map_err(|e| CliError::Startup(format!("backend local: {e}")))?;
            Ok(Box::new(backend))
        }
        #[cfg(not(feature = "local"))]
        "local" => Err(CliError::Startup(
            "el backend 'local' requiere compilar con `--features local` \
             (compila llama.cpp; ver docs/local-backend-design-2026-07-20.md)"
                .to_string(),
        )),
        other => Err(CliError::Startup(format!(
            "unknown backend '{other}' (expected 'anthropic', 'ollama', 'openrouter', or 'local')"
        ))),
    }
}

/// Maps a model-name override onto the config field belonging to
/// `backend` — shared by the startup `--model` flag and the TUI `/model`
/// factory, so both reject an unknown backend with the identical error.
fn model_override_for(
    backend: &str,
    model: &str,
) -> Result<braze_config::ConfigOverrides, CliError> {
    match backend {
        "anthropic" => Ok(braze_config::ConfigOverrides {
            anthropic_model: Some(model.to_string()),
            ..Default::default()
        }),
        "ollama" => Ok(braze_config::ConfigOverrides {
            ollama_model: Some(model.to_string()),
            ..Default::default()
        }),
        "openrouter" => Ok(braze_config::ConfigOverrides {
            openrouter_model: Some(model.to_string()),
            ..Default::default()
        }),
        "zen" => Ok(braze_config::ConfigOverrides {
            zen_model: Some(model.to_string()),
            ..Default::default()
        }),
        // El backend local reusa el campo `ollama_model` como ref del
        // modelo (resuelta desde los blobs de Ollama, o ruta a un .gguf).
        "local" => Ok(braze_config::ConfigOverrides {
            ollama_model: Some(model.to_string()),
            ..Default::default()
        }),
        other => Err(CliError::Startup(format!(
            "unknown backend '{other}' (expected 'anthropic', 'ollama', 'openrouter', or 'local')"
        ))),
    }
}

/// Composes a complete [`braze_engine::Engine`] (plus its short
/// "backend:model" status-bar label) from an already-resolved config:
/// permission guards seeded from the live session's prior approvals,
/// local + MCP tool providers, compactor, system prompt, context budget
/// and the optional planner backend. Extracted from `run` so the TUI's
/// `/model` switch (PLAN.md § "fase TUI 2") can rebuild the engine
/// mid-session with a different backend/model — same composition root,
/// same session id, fresh `ModelBackend`.
///
/// `planner_spec` is `(backend, model_override)` — resolved by the caller
/// (CLI `--planner` wins over config) and passed through verbatim so a
/// mid-session rebuild preserves exactly the planner the run started
/// with. Reads `live_session` fresh for the approval replay, so a rebuild
/// after a TUI backtrack seeds from the session the user is actually on.
#[allow(clippy::too_many_arguments)] // the composition root: one param per resolved collaborator
async fn build_engine(
    config: &braze_config::Config,
    planner_spec: Option<(String, Option<String>)>,
    lead_spec: Option<(String, Option<String>)>,
    live_session: std::sync::Arc<std::sync::Mutex<braze_types::SessionId>>,
    store: std::sync::Arc<dyn braze_session::SessionStore>,
    approval_tx: tokio::sync::mpsc::UnboundedSender<braze_tui::ApprovalRequest>,
    tui_mode: bool,
    supervised: bool,
    cwd: &std::path::Path,
    // E′ I.5: when `Some`, the `ask_user` tool is exposed (interactive
    // plain chat only) — `run`/the bench pass `None` (no human to ask).
    ask_user_prompt: Option<std::sync::Arc<dyn braze_permissions::QuestionPrompt>>,
    // Perfil operador: `source` que reciben los `hooks.session_start`
    // (`startup` | `resume`), mismo vocabulario que Claude Code.
    hook_source: &str,
) -> Result<
    (
        braze_engine::Engine,
        String,
        // v8 K-8: el handle del ProjectMemoryHook vuelve al caller para
        // poder `flush()` los saves en background antes de que el
        // proceso salga (`braze run` one-shot). `None` cuando
        // `enable_project_memory` está off.
        Option<std::sync::Arc<braze_engine::ProjectMemoryHook>>,
    ),
    CliError,
> {
    let mut model = build_model_backend(config, &config.default_backend, None)?;

    // Failover por rate limit (2026-08-29): la hoja principal pasa a ser
    // una cadena — si contesta 429 (o su breaker está abierto), la ronda
    // la sirve el siguiente backend en vez de morir el turno.
    //
    // Va ANTES del EscalatingBackend a propósito: envuelve la *hoja*, no
    // el conjunto, así que con `--lead` esto protege al worker y el lead
    // conserva su identidad de modelo. Un 429 del worker no arrastra al
    // rol que no estaba limitado.
    if !config.failover_backends.is_empty() {
        let mut rest: Vec<Box<dyn braze_model::ModelBackend>> = Vec::new();
        for spec in &config.failover_backends {
            let (backend, model_override) = match spec.split_once(':') {
                Some((backend, model)) => (backend, Some(model)),
                None => (spec.as_str(), None),
            };
            rest.push(build_model_backend(config, backend, model_override)?);
        }
        let mut chain = braze_model::FailoverBackend::new(model, rest);
        if let Some(secs) = config.failover_cooldown_secs {
            chain = chain.with_cooldown(std::time::Duration::from_secs(secs));
        }
        model = Box::new(chain);
    }

    // Reactive lead/worker escalation (estilo Goose, ítem 6 del backlog
    // 2026-07-06): the primary backend becomes the *worker*; the lead
    // opens the session and returns whenever the worker strings failed
    // observations together. A decorator around `ModelBackend`, invisible
    // to the engine — and composable with the planner below (proactive
    // model change by phase vs reactive by observed failure).
    if let Some((backend, model_override)) = &lead_spec {
        let lead = build_model_backend(config, backend, model_override.as_deref())?;
        // I-1 (docs/AUDITORIA-2026-07-v6.md): the three escalation knobs
        // from config/env (`lead_turns`/`lead_failure_threshold`/
        // `lead_escalation_turns`, `None` = decorator default) — before
        // this, `braze chat --lead` always ran the proactive 3-turn
        // opening with no way to request the purely-reactive mode
        // (`lead_turns = 0`).
        model = Box::new(
            braze_model::EscalatingBackend::new(lead, model).with_configured_knobs(
                config.lead_turns,
                config.lead_failure_threshold,
                config.lead_escalation_turns,
            ),
        );
    }

    let planner = planner_spec
        .map(|(backend, model_override)| {
            build_model_backend(config, &backend, model_override.as_deref())
        })
        .transpose()?;

    // v8 § 6 — summary-por-lead: una SEGUNDA instancia del backend del
    // `--lead` (el EscalatingBackend de arriba ya consumió la primera)
    // para que la compactación le pida el summary. Solo con la palanca
    // encendida Y un lead configurado; sin lead no hay modelo fuerte al
    // que preguntarle y el digest extractivo sigue solo.
    let summarizer = match (&lead_spec, config.enable_lead_summary) {
        (Some((backend, model_override)), true) => Some(build_model_backend(
            config,
            backend,
            model_override.as_deref(),
        )?),
        _ => None,
    };

    let session = *live_session
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    // Replays previously-*approved* permission decisions for this exact
    // session (a no-op for a brand-new session, since `load` finds
    // nothing) so `braze chat --resume` — and a mid-session engine
    // rebuild — doesn't re-ask for actions already confirmed earlier in
    // the same conversation. The "unknown --resume id" warning lives in
    // `run` (it needs the CLI args), not here.
    let replayed_keys: Vec<braze_types::PermissionKey> = match store.load(&session).await {
        Ok(events) => events
            .into_iter()
            .filter_map(|event| match event {
                braze_events::AgentEvent::PermissionDecided {
                    allowed: true,
                    key: Some(key),
                    ..
                } => Some(key),
                _ => None,
            })
            .collect(),
        Err(braze_session::SessionError::NotFound(_)) => Vec::new(),
        Err(err) => return Err(err.into()),
    };

    // Two-layer permission setup: a soft working-dir allowlist plus a
    // default-deny shell classifier + terminal y/n confirmation for
    // irreversible actions. Every `ToolProvider` (local tools, and now each
    // MCP server) gets its own freshly built `PermissionGuard` — see
    // `build_permission_guard` — since `PermissionGuard` isn't
    // shared/`Clone` across providers. All of them share the same
    // `replayed_keys`, seeded from the same session's own prior decisions.
    // Policy engine: una sola carga por arranque, compartida (viva) por
    // todos los guards (uno por provider). Inválida = no arranca. El
    // escritor de "siempre" apunta al archivo cargado, o al que se
    // crearía junto al config si no había ninguno.
    let (policy, policy_file) = load_policy(config)?;
    let policy: braze_permissions::SharedPolicy =
        std::sync::Arc::new(std::sync::RwLock::new(policy));
    let policy_path = policy_file.unwrap_or_else(|| {
        braze_config::config_file_path()
            .and_then(|p| p.parent().map(|d| d.join("policy.toml")))
            .unwrap_or_else(|| config.session_dir.join("policy.toml"))
    });
    let policy_writer = Some(std::sync::Arc::new(braze_permissions::PolicyWriter::new(
        policy_path,
        std::sync::Arc::clone(&policy),
        cwd.to_path_buf(),
    )));
    // Modo automático (2026-11-27): un solo aprobador para todos los
    // guards, con reglas deterministas y un modelo juez para lo ambiguo.
    // Con persona presente (chat con `ask_user`, TUI) lo incierto se
    // pregunta; en `braze run`, sin nadie, se deniega.
    let auto_context: braze_permissions::AutoContextSlot =
        std::sync::Arc::new(std::sync::RwLock::new(None));
    let auto_approver = build_auto_approver(
        config,
        cwd,
        std::sync::Arc::clone(&auto_context),
        tui_mode || ask_user_prompt.is_some(),
    )?;
    let local_guard = build_permission_guard(
        cwd,
        &config.references,
        std::sync::Arc::clone(&live_session),
        std::sync::Arc::clone(&store),
        &replayed_keys,
        tui_mode,
        supervised,
        approval_tx.clone(),
        &policy,
        policy_writer.clone(),
        auto_approver.clone(),
    );

    let local_provider = braze_tools_local::LocalToolsProvider::new(local_guard)
        .with_post_edit_check(!config.disable_post_edit_check)
        .with_syntactic_edit_gate(!config.disable_syntactic_edit_gate)
        .with_output_budget(config.tool_output_max_bytes as usize)
        .with_output_max_lines(config.tool_output_max_lines)
        .with_formatters(config.formatters.clone())
        .with_bwrap_sandbox(config.enable_bwrap_tool_sandbox)
        .with_bwrap_allow_network(config.bwrap_allow_network)
        .with_tool_output_spill(config.enable_tool_output_spill)
        // Perfil operador: tools web, off salvo config explícita.
        .with_web_tools(config.enable_web_tools);
    let mut providers: Vec<Box<dyn braze_tools_core::ToolProvider>> =
        vec![Box::new(local_provider)];

    // E′ I.5: the `ask_user` tool is its own provider, added only when an
    // interactive prompt was supplied — so it never shows up in the tool
    // inventory of `run` or the bench, where there's no one to answer.
    let ask_user_enabled = ask_user_prompt.is_some();
    if let Some(prompt) = ask_user_prompt {
        providers.push(Box::new(braze_tools_local::AskUserProvider::new(prompt)));
    }

    // D5 (auditoría 2026-07): two `mcp_servers` entries sharing a `name`
    // would produce identical `mcp__<name>__<tool>` advertised names,
    // reintroducing the exact collision namespacing exists to prevent.
    // `ToolRegistry::all_stubs` only catches this at runtime (a warning per
    // round) — this catches the common config-typo case once, at startup.
    {
        let mut seen_server_names = std::collections::HashSet::new();
        for server in &config.mcp_servers {
            if !seen_server_names.insert(server.name.as_str()) {
                tracing::warn!(
                    server = %server.name,
                    "two mcp_servers entries share the same name — their tools will \
                     collide under mcp__<name>__<tool> namespacing"
                );
            }
        }
    }

    // Best-effort: a dead/misconfigured MCP server never aborts startup,
    // it's just unavailable for this run (logged as a warning).
    for server in &config.mcp_servers {
        let mcp_guard = build_permission_guard(
            cwd,
            &config.references,
            std::sync::Arc::clone(&live_session),
            std::sync::Arc::clone(&store),
            &replayed_keys,
            tui_mode,
            supervised,
            approval_tx.clone(),
            &policy,
            policy_writer.clone(),
            auto_approver.clone(),
        );
        match braze_mcp_client::McpToolProvider::connect(
            server.name.clone(),
            server.command.clone(),
            server.args.clone(),
            mcp_guard,
        )
        .await
        {
            Ok(provider) => providers.push(Box::new(provider)),
            Err(err) => {
                tracing::warn!(
                    server = %server.name,
                    error = %err,
                    "failed to connect to MCP server; continuing without it"
                );
            }
        }
    }

    let tools = braze_tools_core::ToolRegistry::new(providers);
    let notifier = ChannelTaskNotifier::new();
    // C10 (docs/AUDITORIA-2026-07.md): tactical window/threshold come from
    // config instead of `SimpleContextCompactor::default()`'s hardcoded
    // constant, so they can be tuned per backend without recompiling.
    let compactor = braze_session::SimpleContextCompactor::new(config.tactical_window);

    // D1 + I-4 (docs/AUDITORIA-2026-07-v6.md): the family hint is
    // name-based, not backend-based — the GLM template leak (U-15/U-16)
    // was observed via OpenRouter, so gating the hint on `backend ==
    // "ollama"` withheld it exactly where it was needed. Every backend
    // passes its model name; `ModelFamily::from_model_name` yields no
    // hint for unrecognized names (Anthropic models included).
    let model_hint_for_prompt = match config.default_backend.as_str() {
        "ollama" => Some(config.ollama_model.clone()),
        "openrouter" => config.openrouter_model.clone(),
        "anthropic" => config.anthropic_model.clone(),
        // Perfil operador: el modelo de Zen/Go también va al prompt (línea
        // "you are running as the model …"); antes quedaba fuera y el
        // modelo salía a averiguar quién era por el entorno.
        "zen" => config.zen_model.clone(),
        _ => None,
    };
    // E′ I.6 (docs/harness-engineering-hooks-skills-2026-07-10.md): el
    // snapshot lo arma este composition root — la lib de config solo
    // formatea. Se computa una vez al construir el Engine (no por
    // turno): un snapshot al inicio de sesión, igual que el harness que
    // inspiró el diseño.
    let environment_snapshot = if config.environment_block {
        Some(build_environment_snapshot(cwd))
    } else {
        None
    };
    // docs/project-memory-design.md: construido ANTES del system prompt
    // (necesita el resumen ya renderizado) pero registrado como hook
    // DESPUÉS de construir el Engine, más abajo — mismo orden que
    // `environment_snapshot`. `ProjectMemoryHook::new` carga lo que ya
    // exista en `.braze/memory.json` (best-effort: un archivo roto no
    // bloquea el arranque de la sesión, ver su doc comment).
    let project_memory_hook = if config.enable_project_memory {
        let project_root = braze_memory::resolve_project_root(cwd);
        let memory_path = braze_memory::default_memory_path(&project_root);
        let store: std::sync::Arc<dyn braze_memory::ProjectMemoryStore> =
            std::sync::Arc::new(braze_memory::FileProjectMemoryStore::new(memory_path));
        let project_key = project_root.display().to_string();
        Some(std::sync::Arc::new(
            braze_engine::ProjectMemoryHook::new(store, project_key).await,
        ))
    } else {
        None
    };
    let project_memory_snapshot: Option<String> = project_memory_hook.as_ref().and_then(|hook| {
        braze_memory::render_project_memory_section(
            &hook.snapshot(),
            braze_memory::DEFAULT_PROJECT_MEMORY_BUDGET_TOKENS,
        )
    });
    // Interop AGENTS.md: el context file estándar del repo entra al
    // system prompt por default; `disable_agents_md` lo apaga. Se carga
    // acá (la composición root que conoce el cwd real) y no dentro de
    // `default_system_prompt`, que se mantiene puro — así el bench decide
    // por sí mismo no cargarlo.
    let agents_md_snapshot = if config.disable_agents_md {
        None
    } else {
        braze_config::load_agents_md_with_cap(cwd, config.agents_md_max_bytes)
    };
    // Perfil operador (2026-09-28): instrucciones globales del operador —
    // `instructions_file`, o `<dir del config>/AGENTS.md` si existe (el
    // equivalente de `~/.claude/CLAUDE.md`). Mismo tope que el AGENTS.md
    // del proyecto. Opt-out compartido con `disable_agents_md`.
    let global_instructions_snapshot = if config.disable_agents_md {
        None
    } else {
        config
            .instructions_file
            .clone()
            .or_else(|| {
                braze_config::config_file_path()
                    .and_then(|p| p.parent().map(|d| d.join("AGENTS.md")))
                    .filter(|p| p.is_file())
            })
            .and_then(|path| {
                braze_config::load_instructions_file(
                    &path,
                    config.agents_md_max_bytes,
                    "instrucciones globales",
                )
            })
    };
    // Carga JIT de AGENTS.md por subdirectorio
    // (docs/agents-md-jit-design-2026-08-11.md): salvo `disable_agents_md`,
    // el engine descubre los AGENTS.md de subdir cuando un tool los toca,
    // con techo en el git root. Se pasa el techo y el path del raíz (para
    // sembrar el dedup y no re-inyectarlo). Feature solo-CLI: el bench no
    // cablea el techo.
    let agents_md_jit_root = if config.disable_agents_md {
        None
    } else {
        Some((
            braze_memory::resolve_project_root(cwd),
            // `AGENTS.md`, o su respaldo `CLAUDE.md`: el que se inyectó.
            agents_md_snapshot
                .as_ref()
                .and_then(|_| braze_config::context_file_in(cwd)),
        ))
    };
    let system_prompt = config.system_prompt.clone().unwrap_or_else(|| {
        braze_config::default_system_prompt(
            cwd,
            model_hint_for_prompt.as_deref(),
            &config.references,
            environment_snapshot.as_deref(),
            project_memory_snapshot.as_deref(),
            agents_md_snapshot.as_deref(),
            global_instructions_snapshot.as_deref(),
        )
    });

    // Budget de contexto (hallazgo B4, docs/AUDITORIA-2026-07-v3.md):
    // computed here, before `tools`/`system_prompt` move into
    // `Engine::new` below — the margin needs the real system prompt length
    // plus the size of every currently-advertised tool stub (including MCP
    // ones), not a fixed constant. La ventana sale de `ollama_num_ctx` para
    // Ollama; para el resto, de `context_window`, y si falta y el backend
    // `zen` apunta a algo que no es OpenCode (un llama-server local), de
    // su `/props`. Sin ventana conocida no hay budget: Anthropic y los
    // gateways sirven modelos de contexto grande y el umbral por número de
    // eventos basta. La sesión Juego de la Vida (2026-10-22) es el caso
    // que esto cierra: zen → llama-server `-c 32768`, sin budget, HTTP 400
    // al pasar los 32k sin una sola compactación.
    let context_window = if config.default_backend == "ollama" {
        Some(config.ollama_num_ctx)
    } else if let Some(window) = config.context_window {
        Some(window)
    } else if config.default_backend == "zen" && !config.zen_base_url.contains("opencode.ai") {
        let probed = braze_model::llama_server_context_window(&config.zen_base_url).await;
        match probed {
            Some(n_ctx) => tracing::info!(
                n_ctx,
                base_url = %config.zen_base_url,
                "context window read from llama-server /props"
            ),
            None => tracing::warn!(
                base_url = %config.zen_base_url,
                "zen points at a non-OpenCode endpoint whose context window is unknown \
                 (no llama-server /props); set context_window / BRAZE_CONTEXT_WINDOW so \
                 compaction can budget for it"
            ),
        }
        probed
    } else {
        None
    };
    let context_budget = match context_window {
        Some(window) => {
            let tool_definitions_bytes =
                braze_tools_core::tool_stub_definition_bytes(&tools.all_stubs_lossy().await);
            Some(braze_config::ollama_context_budget_tokens(
                window,
                config.max_tokens,
                &system_prompt,
                tool_definitions_bytes,
            ))
        }
        None => None,
    };

    // Short "backend:model" label for the TUI's status bar — computed
    // here (not inside `braze-tui`) since `Engine` doesn't expose the
    // model name of the `ModelBackend` it was built with.
    let status_line = match config.default_backend.as_str() {
        "anthropic" => format!(
            "anthropic:{}",
            config.anthropic_model.as_deref().unwrap_or("?")
        ),
        "ollama" => format!("ollama:{}", config.ollama_model),
        "openrouter" => format!(
            "openrouter:{}",
            config.openrouter_model.as_deref().unwrap_or("?")
        ),
        other => other.to_string(),
    };

    // D6 (docs/AUDITORIA-2026-07-v3.md): `best_of_n` is a real model call
    // per candidate — fine for a cheap/parallel cloud backend, a footgun
    // against a local Ollama model already at 90-100s/task on CPU (N×
    // the latency, serialized). The default (1) is unaffected; this only
    // warns when a user has explicitly raised it while also running
    // Ollama.
    if config.default_backend == "ollama" && config.best_of_n > 1 {
        tracing::warn!(
            best_of_n = config.best_of_n,
            "best_of_n > 1 against the Ollama backend multiplies latency by best_of_n \
             (each candidate is a full sequential model call) — this technique pays off on \
             cheap/parallel cloud backends, not a local model already CPU-bound per turn"
        );
    }

    let mut engine = braze_engine::Engine::new(
        model,
        tools,
        std::sync::Arc::clone(&store),
        Box::new(compactor),
        Box::new(notifier),
        system_prompt,
        config.max_tokens,
    )
    .with_tactical_compaction_threshold(config.tactical_compaction_threshold)
    // Perfil operador: cuántos tool results recientes quedan completos
    // (los demás se colapsan a una línea). Default 5 = el histórico.
    .with_tactical_full_observations(config.tactical_full_observations)
    .with_best_of_n(config.best_of_n)
    .with_textual_rescue_enabled(!config.disable_textual_tool_call_rescue)
    .with_max_turn_iterations(config.max_turn_iterations as usize)
    // Nota de "anunciaste y no hiciste" — off salvo config explícita.
    .with_announcement_nudge(config.enable_announcement_nudge)
    .with_planner_max_tokens(config.planner_max_tokens)
    // C′.1: providers con más stubs que este umbral quedan detrás del
    // meta-tool search_tools (el caso objetivo: gateways MCP grandes).
    .with_tool_search_threshold(config.tool_search_threshold)
    // C′.2: task list tipada — off salvo config explícita.
    .with_task_list_enabled(config.enable_task_list)
    // Gate de evidencia para cerrar tareas — off salvo config explícita.
    .with_task_evidence_required(config.enable_task_evidence)
    // Recuris § 2.2.2: skills inyectadas al redactar la tool call.
    .with_call_time_skills(config.enable_call_time_skills)
    .with_exploration_enabled(config.enable_exploration)
    .with_editor_enabled(config.enable_editor)
    .with_edit_fence_enabled(config.enable_edit_fence)
    // v4 P0.2: circuit breaker por tokens acumulados por turno — None
    // (default) lo deshabilita.
    .with_max_turn_total_tokens(config.max_turn_total_tokens)
    // round-economics: presupuesto de wall-clock por turno. Espejo del de
    // arriba — sin esta línea, `max_turn_wall_clock_secs` sería un campo
    // de config que solo el bench honra, exactamente la clase de brecha
    // de mirror que `max_turn_iterations` ya tuvo (comentario C10 en
    // `braze-bench::runner`).
    .with_max_turn_wall_clock(
        config
            .max_turn_wall_clock_secs
            .map(std::time::Duration::from_secs),
    )
    // Deadline de streaming por RONDA — acota la ronda desbocada que el
    // presupuesto de arriba (corte en borde de ronda) no puede. Mismo
    // argumento de mirror que el de arriba.
    .with_max_round_wall_clock(
        config
            .max_round_wall_clock_secs
            .map(std::time::Duration::from_secs),
    );
    // Carga JIT de AGENTS.md por subdir — techo en el git root, dedup
    // sembrado con el raíz. Solo si `disable_agents_md` no lo apagó.
    if let Some((root, root_md)) = agents_md_jit_root {
        engine = engine
            .with_agents_md_jit(root, root_md)
            .with_agents_md_max_bytes(config.agents_md_max_bytes);
    }
    // J-13 (docs/AUDITORIA-2026-07-v7.md): ask_user espera a un HUMANO —
    // dispatch inline, exento del timeout de 120s de los background
    // tools (bajo ese reloj, una respuesta lenta se cancelaba y la línea
    // que el humano tecleaba después la consumía el chat loop como un
    // prompt nuevo).
    if ask_user_enabled {
        engine = engine.with_untimed_tool(braze_tools_local::ASK_USER_TOOL);
    }
    // D′: skills locales — discovery al arranque, solo si config lista
    // paths (allowlist vacía = apagado; el bench nunca los pasa).
    if !config.skills.paths.is_empty() {
        let registry =
            std::sync::Arc::new(braze_skills::SkillRegistry::discover(&config.skills.paths));
        if !registry.is_empty() {
            engine = engine.with_skills(
                registry,
                config.skills.max_body_tokens,
                config.skills.max_loaded_per_turn,
            );
        }
    }
    // docs/project-memory-design.md: registrado como hook audit-only
    // (Paquete B′) — observa `AgentEvent`s y persiste a
    // `.braze/memory.json` sin influir el turno. `None` si
    // `config.enable_project_memory` es `false` (el caso común).
    if let Some(hook) = &project_memory_hook {
        engine = engine.with_hook(hook.clone());
    }
    // Modo automático: el juez necesita el pedido vigente del usuario.
    if auto_approver.is_some() {
        engine = engine.with_hook(std::sync::Arc::new(auto_judge::AutoContextHook::new(
            std::sync::Arc::clone(&auto_context),
        )));
    }
    // Perfil operador (2026-09-28): hooks de sesión externos. Los
    // `session_start` corren acá, una vez, y su stdout queda en el slot
    // que el engine anexa al system prompt; los `post_compact` se
    // registran como EngineHook que refresca el slot tras cada
    // compactación. Un hook roto no bloquea el arranque (warning).
    if !config.hooks.is_empty() {
        let slot: braze_engine::SessionContextSlot =
            std::sync::Arc::new(std::sync::RwLock::new(None));
        let session_id = *live_session
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let input = session_hooks::HookInput {
            cwd,
            source: hook_source,
            session_id,
        };
        if let Some(text) = session_hooks::run_hooks(&config.hooks.session_start, &input).await {
            tracing::info!(
                bytes = text.len(),
                hooks = config.hooks.session_start.len(),
                source = hook_source,
                "session context cargado desde los hooks de sesión"
            );
            *slot.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(text);
        }
        engine = engine.with_session_context(std::sync::Arc::clone(&slot));
        if !config.hooks.post_compact.is_empty() {
            engine = engine.with_hook(std::sync::Arc::new(session_hooks::SessionHooksRunner::new(
                config.hooks.post_compact.clone(),
                slot,
                cwd.to_path_buf(),
                std::sync::Arc::clone(&live_session),
            )));
        }
    }

    if let Some(budget) = context_budget {
        engine = engine.with_context_budget(budget);
    }

    if let Some(planner) = planner {
        engine = engine.with_planner(planner);
    }

    if let Some(summarizer) = summarizer {
        engine = engine.with_compaction_summarizer(summarizer);
    }

    // Verification gate (H2, docs/verification-lever-design-2026-07-22.md):
    // `BRAZE_VERIFY_COMMAND` (space-separated argv, e.g. "cargo test")
    // turns it on for this session; `BRAZE_VERIFY_MAX_ROUNDS` (default 2)
    // bounds the fix loop. Env-driven on purpose — it composes with the
    // `braze-oss`/`braze-flash` wrappers and keeps the lever out of the
    // config contract while it is still an experiment.
    if let Ok(cmd) = std::env::var("BRAZE_VERIFY_COMMAND") {
        let command: Vec<String> = cmd.split_whitespace().map(str::to_string).collect();
        if !command.is_empty() {
            let max_rounds = std::env::var("BRAZE_VERIFY_MAX_ROUNDS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(2);
            engine = engine.with_verification(braze_engine::VerificationConfig {
                command,
                timeout: std::time::Duration::from_secs(300),
                max_rounds,
                working_dir: None,
            });
        }
    }

    Ok((engine, status_line, project_memory_hook))
}

/// `braze tune <modelo>` — corre el auto-fit y reporta el reparto de capas
/// sin cargar los pesos para inferencia. Ni engine ni backend: el probe del
/// fit usa `no_alloc`.
#[cfg(feature = "local")]
fn run_tune(model: &str, n_ctx: u32, emit_config: Option<&str>) -> Result<(), CliError> {
    let root = std::env::var("BRAZE_OLLAMA_MODELS_ROOT")
        .unwrap_or_else(|_| "/usr/share/ollama/.ollama".to_string());
    let gguf = braze_model::resolve_local_gguf(model, &root)
        .map_err(|e| CliError::Startup(format!("tune: {e}")))?;
    let report = braze_model::tune_model(&gguf, n_ctx)
        .map_err(|e| CliError::Startup(format!("tune: {e}")))?;

    println!("modelo       {}", report.gguf.display());
    println!("n_ctx        {}", report.n_ctx);
    println!(
        "capas a GPU  {} ({}, margen {} MiB)",
        report.n_gpu_layers, report.source, report.margin_mib
    );
    println!(
        "KV cache     {}",
        match report.kv_placement {
            "host" => "host (RAM) — libera VRAM para más capas, a costa de throughput",
            _ => "device (VRAM) — camino rápido",
        }
    );
    match report.n_gpu_layers {
        0 => println!(
            "\nCPU puro — o el binario no tiene soporte de GPU, o no entró \
             ninguna capa en la VRAM libre."
        ),
        // Convención de llama.cpp: negativo = todas las capas. No se puede
        // fijar tal cual porque BRAZE_LOCAL_GPU_LAYERS parsea un u32; un
        // valor grande produce el mismo efecto (llama.cpp lo capa al total).
        n if n < 0 => println!(
            "\nEl modelo entero entró en la GPU. Para fijarlo:\n  \
             export BRAZE_LOCAL_GPU_LAYERS=999"
        ),
        n => println!(
            "\nPara fijar este reparto y saltarte el fit en cada carga:\n  \
             export BRAZE_LOCAL_GPU_LAYERS={n}"
        ),
    }

    if let Some(path) = emit_config {
        let toml = report.to_toml();
        if path == "-" {
            println!("\n{toml}");
        } else {
            std::fs::write(path, &toml).map_err(|e| {
                CliError::Startup(format!("tune: no se pudo escribir '{path}': {e}"))
            })?;
            println!("\nconfig escrita en {path}");
        }
    }
    Ok(())
}

#[cfg(not(feature = "local"))]
#[allow(clippy::needless_pass_by_value)]
fn run_tune(_model: &str, _n_ctx: u32, _emit_config: Option<&str>) -> Result<(), CliError> {
    Err(CliError::Startup(
        "`braze tune` requiere compilar con `--features local` (compila \
         llama.cpp; ver docs/local-backend-design-2026-07-20.md)"
            .to_string(),
    ))
}

/// E′ I.8: `braze permissions suggest` — reads every session log under
/// `config.session_dir`, aggregates the permission decisions, and prints
/// the ranking. Read-only; no engine, no model.
async fn run_permissions(
    action: &PermissionsAction,
    config: &braze_config::Config,
) -> Result<(), CliError> {
    use braze_session::SessionStore;

    let args = match action {
        PermissionsAction::Suggest(args) => args,
        PermissionsAction::Policy { file } => return run_policy(file.as_deref(), config),
    };

    let store = braze_session::FileSessionStore::new(config.session_dir.clone());
    let session_ids = store
        .list_sessions()
        .await
        .map_err(|err| CliError::Startup(format!("no se pudieron listar las sesiones: {err}")))?;

    let mut sessions = Vec::with_capacity(session_ids.len());
    for id in &session_ids {
        // A single unreadable/corrupt session log shouldn't sink the whole
        // report — skip it with a warning, same posture as the rest of the
        // binary's best-effort diagnostics.
        match store.load(id).await {
            Ok(events) => sessions.push(events),
            Err(err) => {
                tracing::warn!(session = %id, error = %err, "skipping unreadable session log")
            }
        }
    }

    let stats = permissions_report::aggregate(&sessions);
    print!(
        "{}",
        permissions_report::render_report(&stats, args.top, args.min_count)
    );
    let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    print!(
        "{}",
        permissions_report::render_suggested_rules(&stats, args.min_count, &cwd)
    );
    println!(
        "\n({} sesiones leídas de {})",
        sessions.len(),
        config.session_dir.display()
    );
    Ok(())
}

/// Lo que conviene saber al arrancar: claves desconocidas del config y
/// una ventana de observaciones completas más chica que el default del
/// backend (`(efectiva, por_defecto)` de `Engine::full_observations_window`).
fn startup_notices(config: &braze_config::Config, window: (usize, usize)) -> Vec<String> {
    let mut notices = config.load_warnings.clone();
    let (effective, default) = window;
    if effective < default {
        notices.push(format!(
            "tactical_full_observations = {effective} deja {effective} observaciones completas; \
             el valor por defecto para este backend es {default}. Un valor explícito no se escala \
             con el contexto: quita la clave del config para usar el default."
        ));
    }
    notices
}

async fn run() -> Result<(), CliError> {
    let cli = Cli::parse();

    let mut config = braze_config::Config::load()?;

    // E′ I.8: `permissions suggest` needs neither a model nor an engine —
    // it only reads the on-disk session logs. Dispatched here, before any
    // backend/guard/tool construction, and returns.
    if let Command::Permissions { action } = &cli.command {
        return run_permissions(action, &config).await;
    }

    // `tune` tampoco necesita engine ni backend: solo corre el auto-fit
    // contra la VRAM y reporta. Se despacha acá, antes de construir nada.
    if let Command::Tune {
        model,
        n_ctx,
        emit_config,
    } = &cli.command
    {
        return run_tune(model, *n_ctx, emit_config.as_deref());
    }

    // Resolved early, before the model backend/guards/tools are built, so
    // both `build_permission_guard` (for `--resume` replay) and
    // `Engine::new` can share the exact same session id and `SessionStore`
    // handle from this point on.
    let session: SessionId = match &cli.command {
        Command::Run { .. } => SessionId::new(),
        Command::Chat {
            resume: Some(id_str),
            ..
        } => id_str
            .parse::<SessionId>()
            .map_err(|err| CliError::Startup(format!("invalid session id '{id_str}': {err}")))?,
        Command::Chat { resume: None, .. } => SessionId::new(),
        // `Permissions` is dispatched and returned above, before this.
        Command::Permissions { .. } => unreachable!("handled by run_permissions"),
        // Idem `Tune`: dispatched and returned above.
        Command::Tune { .. } => unreachable!("handled by run_tune"),
    };

    // `--backend` is applied first so that a bare `--model` (with no
    // `--backend`) is unambiguous: it overrides whichever model field
    // belongs to the backend actually in effect after this step.
    if let Some(backend) = cli.command.backend_override() {
        let overrides = braze_config::ConfigOverrides {
            default_backend: Some(backend.to_string()),
            ..Default::default()
        };
        config.apply_overrides(overrides);
    }
    if let Some(model) = cli.command.model_override() {
        let overrides = model_override_for(&config.default_backend, model)?;
        config.apply_overrides(overrides);
    }
    if let Some(url) = cli.command.ollama_url_override() {
        config.apply_overrides(braze_config::ConfigOverrides {
            ollama_base_url: Some(url.to_string()),
            ..Default::default()
        });
    }
    // `--prompt-tools` only ever turns the mode ON (a bare flag), so fold
    // it in only when present — never clobber a config/env `true` with the
    // flag's absent `false`.
    if cli.command.prompt_tools() {
        config.apply_overrides(braze_config::ConfigOverrides {
            ollama_prompt_tools: Some(true),
            ..Default::default()
        });
    }
    if let Some(theme) = cli.command.theme_override() {
        config.apply_overrides(braze_config::ConfigOverrides {
            tui_theme: Some(theme.to_string()),
            ..Default::default()
        });
    }
    // `--auto` gana sobre `permission_mode` de config/env; su ausencia no
    // apaga un `permission_mode = "auto"` configurado.
    if cli.command.auto() {
        config.apply_overrides(braze_config::ConfigOverrides {
            permission_mode: Some("auto".to_string()),
            ..Default::default()
        });
    }

    // Planner/executor split (PLAN.md § "Split planificador/ejecutor"):
    // `--planner` wins over `planner_backend`/`planner_model` from
    // config/env. Resolved here (not inside `build_engine`) so the TUI's
    // `/model` rebuild preserves exactly the planner this run started
    // with, and an invalid spec fails at startup with a clear error
    // (`build_engine` validates it eagerly), before anything else happens.
    let planner_spec: Option<(String, Option<String>)> = match cli.command.planner_override() {
        Some((backend, model_override)) => {
            Some((backend.to_string(), model_override.map(str::to_string)))
        }
        None => config
            .planner_backend
            .clone()
            .map(|backend| (backend, config.planner_model.clone())),
    };
    // Reactive lead/worker escalation — resolved exactly like the
    // planner: `--lead` wins over `lead_backend`/`lead_model` from
    // config/env, and an invalid spec fails at startup.
    let lead_spec: Option<(String, Option<String>)> = match cli.command.lead_override() {
        Some((backend, model_override)) => {
            Some((backend.to_string(), model_override.map(str::to_string)))
        }
        None => config
            .lead_backend
            .clone()
            .map(|backend| (backend, config.lead_model.clone())),
    };

    // `store` is built here, as an `Arc`, so it can be shared between the
    // permission guards (which persist `PermissionRequested`/
    // `PermissionDecided` events via `TerminalConfirmationPrompt`) and the
    // `Engine` itself, without constructing two independent
    // `FileSessionStore` instances pointed at the same directory.
    let store: std::sync::Arc<dyn braze_session::SessionStore> = std::sync::Arc::new(
        braze_session::FileSessionStore::new(config.session_dir.clone()),
    );

    // Bajo (docs/AUDITORIA-2026-07-v2.md, "--resume <uuid-inexistente>
    // arranca sesión vacía en silencio"): a brand-new session (no
    // `--resume` at all) hitting `NotFound` is completely expected and
    // must stay silent — only an *explicit* `--resume <id>` naming a
    // session this store has never heard of is worth a warning, since
    // that's almost certainly a typo the user would want to know about
    // instead of silently starting a fresh, empty session. Checked here
    // (where the CLI args live), not in `build_engine`, which treats
    // `NotFound` as an ordinary empty session.
    if matches!(
        cli.command,
        Command::Chat {
            resume: Some(_),
            ..
        }
    ) && matches!(
        store.load(&session).await,
        Err(braze_session::SessionError::NotFound(_))
    ) {
        eprintln!(
            "braze: aviso: no se encontró la sesión {session} — iniciando una nueva sesión vacía"
        );
    }

    // Only `chat --tui` drives the terminal in raw mode — see
    // `build_permission_guard`'s doc comment for why that changes which
    // `ConfirmationPrompt` gets built.
    let tui_mode = matches!(cli.command, Command::Chat { tui: true, .. });
    let supervised = cli.command.supervised();

    // Resolved eagerly (fails fast on an unrecognized name, before any
    // engine/session work) even though it's only ever consumed by the
    // `tui: true` arm below — mirrors how `default_backend`/model
    // resolution already fails at startup rather than partway through.
    let tui_theme = if tui_mode {
        braze_tui::Theme::from_name(&config.tui_theme).ok_or_else(|| {
            CliError::Startup(format!(
                "tema de TUI desconocido: '{}' (esperado 'dark', 'light', o 'high-contrast')",
                config.tui_theme
            ))
        })?
    } else {
        braze_tui::Theme::default()
    };

    // Constructed unconditionally (cheap) even for the plain path, where
    // it's simply never sent into a `ChannelConfirmationPrompt` and
    // `approval_rx` is never read — only `--tui` wires it up for real.
    let (approval_tx, approval_rx) =
        tokio::sync::mpsc::unbounded_channel::<braze_tui::ApprovalRequest>();

    let cwd = std::env::current_dir()?;
    // N-12 (docs/AUDITORIA-2026-07-v2.md): shared with every
    // `PermissionGuard` `build_engine` creates *and* with
    // `braze_tui::run` — a backtrack in the TUI writes the new session id
    // here, so a permission decision made afterward persists against it
    // instead of the session this process started with.
    let live_session = std::sync::Arc::new(std::sync::Mutex::new(session));

    // E′ I.5: `ask_user` is exposed in both interactive chat frontends —
    // the plain loop over stdin (sharing the loop's single reader, see
    // `terminal_question`, so a piped answer isn't swallowed by its
    // read-ahead buffer) and `--tui` over a channel to the app loop's
    // options overlay (`ChannelQuestionPrompt`, same shape as the
    // approval channel). Never in `run` — one-shot, no human at the
    // keyboard. `question_rx` is only consumed by the TUI arm below;
    // the channel simply goes unused in the other paths.
    let plain_chat = matches!(cli.command, Command::Chat { .. }) && !tui_mode;
    let stdin_lines = terminal_question::shared_stdin();
    let (question_tx, question_rx) =
        tokio::sync::mpsc::unbounded_channel::<braze_tui::QuestionRequest>();
    let ask_user_prompt: Option<std::sync::Arc<dyn braze_permissions::QuestionPrompt>> =
        if plain_chat {
            Some(std::sync::Arc::new(
                terminal_question::TerminalQuestionPrompt::new(std::sync::Arc::clone(&stdin_lines)),
            ))
        } else if tui_mode {
            Some(std::sync::Arc::new(braze_tui::ChannelQuestionPrompt::new(
                question_tx.clone(),
            )))
        } else {
            None
        };

    let hook_source = match &cli.command {
        Command::Chat {
            resume: Some(_), ..
        } => "resume",
        _ => "startup",
    };
    let (engine, status_line, project_memory_hook) = build_engine(
        &config,
        planner_spec.clone(),
        lead_spec.clone(),
        std::sync::Arc::clone(&live_session),
        std::sync::Arc::clone(&store),
        approval_tx.clone(),
        tui_mode,
        supervised,
        &cwd,
        ask_user_prompt,
        hook_source,
    )
    .await?;

    // Avisos de arranque, visibles: un `warn!` de tracing no aparece con el
    // nivel de log normal, y así pasaron inadvertidas una clave ignorada y
    // una ventana de observaciones achicada (T430, 2026-11/12).
    let notices = startup_notices(&config, engine.full_observations_window());
    if !tui_mode {
        for notice in &notices {
            eprintln!("braze: aviso: {notice}");
        }
    }

    match cli.command {
        Command::Run {
            prompt,
            output_format,
            ..
        } => match output_format {
            cli_args::OutputFormat::Plain => {
                println!("session: {session}");

                let mut stdout = std::io::stdout();
                engine
                    .run_turn(
                        &session,
                        &prompt,
                        &mut TextDeltaObserver(|text: &str| {
                            use std::io::Write;
                            print!("{text}");
                            let _ = stdout.flush();
                        }),
                    )
                    .await?;
                println!();
            }
            cli_args::OutputFormat::Json => {
                let mut summary = JsonSummaryObserver::default();
                engine.run_turn(&session, &prompt, &mut summary).await?;
                println!(
                    "{}",
                    serde_json::json!({
                        "text": summary.text,
                        "session_id": session.to_string(),
                        "input_tokens": summary.input_tokens,
                        "output_tokens": summary.output_tokens,
                        "rounds": summary.rounds,
                        "stop_reason": summary.stop_reason,
                    })
                );
            }
        },
        Command::Chat { tui: true, .. } => {
            // Candidates for the `/model` picker: every backend the
            // current config could actually build (credentials + model
            // name present), with the Ollama entry expanded to the
            // server's installed models — best-effort: a down Ollama
            // degrades to the single configured name (the server may
            // come back up mid-session), never blocks startup.
            let mut model_candidates: Vec<String> = Vec::new();
            if config.anthropic_api_key.is_some()
                && let Some(model) = config.anthropic_model.as_deref()
            {
                model_candidates.push(format!("anthropic:{model}"));
            }
            if config.openrouter_api_key.is_some()
                && let Some(model) = config.openrouter_model.as_deref()
            {
                model_candidates.push(format!("openrouter:{model}"));
            }
            match braze_model::list_ollama_models(&config.ollama_base_url).await {
                Ok(models) => model_candidates
                    .extend(models.into_iter().map(|model| format!("ollama:{model}"))),
                Err(err) => {
                    tracing::warn!(
                        error = %err,
                        "no se pudo listar los modelos de Ollama para el picker /model"
                    );
                    model_candidates.push(format!("ollama:{}", config.ollama_model));
                }
            }

            // `/skills` picker: the same discovery the engine's registry
            // ran inside `build_engine`, repeated here for the picker's
            // candidate list (discovery is cheap — frontmatter only, no
            // bodies) — the TUI crate takes plain data, not a
            // `SkillRegistry` (it doesn't depend on braze-skills).
            let skill_candidates: Vec<braze_tui::SkillCandidate> =
                braze_skills::SkillRegistry::discover(&config.skills.paths)
                    .stubs()
                    .iter()
                    .map(|stub| braze_tui::SkillCandidate {
                        name: stub.name.clone(),
                        description: stub.description.clone(),
                    })
                    .collect();

            // The `/model` factory: same `build_engine` composition as
            // startup, over a per-call clone of the resolved config with
            // the requested `backend[:modelo]` layered on top — split on
            // the *first* `:` only, same convention as `--planner`
            // (Ollama tags and OpenRouter ids carry their own `:`/`/`).
            let factory_config = config.clone();
            let factory_planner_spec = planner_spec.clone();
            let factory_lead_spec = lead_spec.clone();
            let factory_live_session = std::sync::Arc::clone(&live_session);
            let factory_store = std::sync::Arc::clone(&store);
            let factory_approval_tx = approval_tx.clone();
            let factory_question_tx = question_tx.clone();
            let factory_cwd = cwd.clone();
            let engine_factory: braze_tui::EngineFactory = Box::new(move |spec: String| {
                let mut config = factory_config.clone();
                let planner_spec = factory_planner_spec.clone();
                let lead_spec = factory_lead_spec.clone();
                let live_session = std::sync::Arc::clone(&factory_live_session);
                let store = std::sync::Arc::clone(&factory_store);
                let approval_tx = factory_approval_tx.clone();
                let question_tx = factory_question_tx.clone();
                let cwd = factory_cwd.clone();
                Box::pin(async move {
                    let (backend, model) = match spec.split_once(':') {
                        Some((backend, model)) => (backend, Some(model)),
                        None => (spec.as_str(), None),
                    };
                    config.apply_overrides(braze_config::ConfigOverrides {
                        default_backend: Some(backend.to_string()),
                        ..Default::default()
                    });
                    if let Some(model) = model {
                        let overrides =
                            model_override_for(backend, model).map_err(|err| err.to_string())?;
                        config.apply_overrides(overrides);
                    }
                    build_engine(
                        &config,
                        planner_spec,
                        lead_spec,
                        live_session,
                        store,
                        approval_tx,
                        true,
                        supervised,
                        &cwd,
                        // Same channel the startup engine's `ask_user`
                        // sends into — the rebuilt engine's questions
                        // land in the same overlay.
                        Some(std::sync::Arc::new(braze_tui::ChannelQuestionPrompt::new(
                            question_tx.clone(),
                        ))),
                        // El rebuild por `/model` continúa la misma
                        // sesión: para los hooks es un `resume`.
                        "resume",
                    )
                    .await
                    // El engine reconstruido registra su propio hook de
                    // memoria; soltar este handle es seguro mid-sesión —
                    // la task de saves drena sola mientras el runtime
                    // viva (el flush de salida cubre solo el hook
                    // original, suficiente: ambos escriben serializados
                    // al mismo store).
                    .map(|(engine, status_line, _memory_hook)| (engine, status_line))
                    .map_err(|err| err.to_string())
                })
            });

            braze_tui::run(
                engine,
                std::sync::Arc::clone(&live_session),
                std::sync::Arc::clone(&store),
                approval_rx,
                question_rx,
                status_line,
                tui_theme,
                engine_factory,
                model_candidates,
                skill_candidates,
                notices,
            )
            .await?;
        }
        Command::Chat { .. } => {
            println!("session: {session} (usa --resume {session} para continuarla luego)");
            println!("comandos: /clear (conversación nueva), /compact (resumir lo antiguo), exit");
            // `/clear` cambia de sesión y reconstruye el engine (estado en
            // memoria de la conversación, y el prompt de confirmación del
            // chat plano, que lee la sesión una sola vez al construirse).
            let mut session = session;
            let mut engine = engine;

            // The SAME reader `TerminalQuestionPrompt` reads through (E′
            // I.5) — one buffer over stdin, so an `ask_user` answer and
            // the next chat message can't be swallowed by each other's
            // read-ahead.
            loop {
                print!("> ");
                std::io::Write::flush(&mut std::io::stdout()).ok();

                let next = { stdin_lines.lock().await.next_line().await? };
                let Some(line) = next else {
                    break; // EOF (Ctrl-D)
                };
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if trimmed == "exit" || trimmed == "quit" {
                    break;
                }
                if trimmed == "/clear" {
                    let previous = session;
                    session = SessionId::new();
                    *live_session
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner()) = session;
                    let rebuilt = build_engine(
                        &config,
                        planner_spec.clone(),
                        lead_spec.clone(),
                        std::sync::Arc::clone(&live_session),
                        std::sync::Arc::clone(&store),
                        approval_tx.clone(),
                        false,
                        supervised,
                        &cwd,
                        Some(std::sync::Arc::new(
                            terminal_question::TerminalQuestionPrompt::new(std::sync::Arc::clone(
                                &stdin_lines,
                            )),
                        )),
                        "clear",
                    )
                    .await;
                    match rebuilt {
                        Ok((new_engine, _, _)) => {
                            engine = new_engine;
                            println!(
                                "conversación nueva (session: {session}); la anterior quedó guardada: braze chat --resume {previous}"
                            );
                        }
                        Err(err) => eprintln!(
                            "braze: conversación nueva, pero no se pudo reconstruir el engine ({err}); sigue el anterior"
                        ),
                    }
                    continue;
                }
                if trimmed == "/compact" {
                    match engine
                        .compact_now(&session, &mut braze_events::NoopObserver)
                        .await
                    {
                        Ok(Some(tokens)) => println!(
                            "contexto compactado: ~{tokens} tokens antiguos quedaron resumidos (lo reciente se conserva entero)"
                        ),
                        Ok(None) => println!(
                            "nada que compactar todavía: la conversación es corta (o la compactación está desactivada)"
                        ),
                        Err(err) => eprintln!("braze: no se pudo compactar: {err}"),
                    }
                    continue;
                }

                let mut stdout = std::io::stdout();
                let result = engine
                    .run_turn(
                        &session,
                        trimmed,
                        &mut TextDeltaObserver(|text: &str| {
                            use std::io::Write;
                            print!("{text}");
                            let _ = stdout.flush();
                        }),
                    )
                    .await;
                // A single failed turn (a transient backend error, the
                // model exhausting its iteration cap, ...) must not kill
                // the whole interactive session — print the error and let
                // the user try again, instead of propagating with `?` and
                // ending the process.
                if let Err(err) = result {
                    eprintln!("braze: turn failed: {err}");
                }
                println!();
            }
        }
        // Dispatched and returned at the top of `run()`.
        Command::Permissions { .. } => unreachable!("handled by run_permissions"),
        Command::Tune { .. } => unreachable!("handled by run_tune"),
    }

    // v8 K-8: los saves de la memoria de proyecto corren en una task en
    // background — drenarlos antes de retornar, o un `braze run`
    // one-shot podría salir con el último save aún en cola.
    if let Some(hook) = &project_memory_hook {
        hook.flush().await;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_notices_report_unknown_keys_and_a_shrunk_window() {
        let mut config = braze_config::Config::default();
        assert!(startup_notices(&config, (50, 50)).is_empty());
        config.load_warnings.push("clave desconocida en x: `foo` (se ignora)".to_string());
        let notices = startup_notices(&config, (8, 50));
        assert_eq!(notices.len(), 2);
        assert!(notices[0].contains("`foo`"));
        assert!(notices[1].contains("deja 8") && notices[1].contains("es 50"));
        // Una ventana más grande que el default es una decisión, no un aviso.
        assert_eq!(startup_notices(&braze_config::Config::default(), (80, 50)).len(), 0);
    }

    /// E′ I.6: outside a git repo the snapshot degrades to date + OS —
    /// best-effort by design, never a startup failure.
    #[test]
    fn the_environment_snapshot_degrades_gracefully_without_git() {
        let dir = std::env::temp_dir().join(format!("braze-cli-env-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        let snapshot = build_environment_snapshot(&dir);
        assert!(snapshot.contains("- date: "), "got: {snapshot}");
        assert!(snapshot.contains(&format!("- os: {}", std::env::consts::OS)));
        assert!(
            !snapshot.contains("git branch"),
            "no repo → no git lines: {snapshot}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The civil-date computation produces a plausible ISO date (the
    /// alternative was a chrono dependency for one grounding line).
    #[test]
    fn the_date_string_is_iso_shaped() {
        let date = chrono_free_date_string();
        assert_eq!(date.len(), 10, "got: {date}");
        assert_eq!(&date[4..5], "-");
        assert_eq!(&date[7..8], "-");
        let year: u32 = date[..4].parse().unwrap();
        assert!((2026..2100).contains(&year), "got: {date}");
    }

    /// `--output-format json`'s observer must collect exactly the text a
    /// plain-mode `TextDeltaObserver` would have streamed, plus summed
    /// usage across every round — the multi-round case is what a
    /// tool-calling turn (not just a one-shot text reply) actually looks
    /// like.
    #[test]
    fn json_summary_observer_accumulates_text_and_usage_across_rounds() {
        let mut observer = JsonSummaryObserver::default();

        observer.on_text_delta("hola ");
        observer.on_text_delta("mundo");
        observer.on_event(&AgentEvent::Usage {
            input_tokens: 100,
            output_tokens: 20,
            stop_reason: Some("tool_use".to_string()),
            cache_read_tokens: None,
            cache_write_tokens: None,
        });
        observer.on_event(&AgentEvent::ToolCallCompleted {
            id: "1".to_string(),
            result: braze_types::ToolResult {
                tool_call_id: "1".to_string(),
                content: "ok".to_string(),
                is_error: false,
            },
        });
        observer.on_event(&AgentEvent::Usage {
            input_tokens: 150,
            output_tokens: 5,
            stop_reason: Some("end_turn".to_string()),
            cache_read_tokens: None,
            cache_write_tokens: None,
        });

        assert_eq!(observer.text, "hola mundo");
        assert_eq!(observer.input_tokens, 250);
        assert_eq!(observer.output_tokens, 25);
        assert_eq!(observer.rounds, 2);
        // Last round's stop_reason wins, not the first's.
        assert_eq!(observer.stop_reason.as_deref(), Some("end_turn"));
        // A non-Usage event mirrored in between must not disturb the
        // accumulated usage — this is what proves `on_event` filters by
        // variant instead of just counting every call.
    }

    /// A turn with no tool calls at all (no `Usage` event ever reported —
    /// theoretically possible if a backend never emits one) must not
    /// panic or fabricate a stop reason; the JSON output should show
    /// `null`, not a guessed value.
    #[test]
    fn json_summary_observer_defaults_are_empty_not_fabricated() {
        let observer = JsonSummaryObserver::default();
        assert_eq!(observer.text, "");
        assert_eq!(observer.input_tokens, 0);
        assert_eq!(observer.rounds, 0);
        assert_eq!(observer.stop_reason, None);
    }
}
