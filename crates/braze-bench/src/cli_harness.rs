//! Adaptador de harness externo por subproceso (`--external cli:<spec.toml>`):
//! corre un agente de programación de línea de comandos (Codex CLI,
//! OpenCode, Claude Code, Antigravity, o el propio `braze run`) sobre la
//! tarea, en el sandbox de la tarea, y mide su huella con `resources.rs`.
//! Es la pieza que permite comparar harnesses con la misma suite, el mismo
//! oráculo y el mismo instrumento (`docs/design-legacy-hardware-study-2026-12-07.md`).
//!
//! La especificación es un TOML:
//!
//! ```toml
//! name = "codex"
//! command = ["~/opt/codex/codex", "exec", "--skip-git-repo-check", "-s", "workspace-write", "{prompt}"]
//! harness_executables = []            # opcional; el ejecutable de command[0] ya cuenta
//! aux_cmdline = ["opencode serve"]    # opcional: auxiliares que viven fuera del árbol
//! [env]
//! CODEX_HOME = "~/.codex-footprint"
//! [env_from_file]                      # el contenido del archivo, sin saltos de línea
//! OPENCODE_GO_API_KEY = "~/.config/braze/zen-key"
//! ```
//!
//! `{prompt}` se reemplaza por el prompt de la tarea. Los valores de
//! `env_from_file` nunca se imprimen ni se guardan en el resultado.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::external::{ExternalHarness, ExternalRunOutcome};
use crate::resources::{self, HarnessMatcher};
use crate::task::TaskDef;

/// Gracia entre SIGTERM y SIGKILL al cortar por timeout.
const KILL_GRACE: Duration = Duration::from_secs(5);
/// Cuánto de stderr se guarda en `run_error`.
const STDERR_TAIL_CHARS: usize = 400;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CliHarnessSpec {
    pub name: String,
    pub command: Vec<String>,
    #[serde(default)]
    pub harness_executables: Vec<String>,
    #[serde(default)]
    pub aux_cmdline: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub env_from_file: BTreeMap<String, String>,
}

impl CliHarnessSpec {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("no se pudo leer {}: {e}", path.display()))?;
        let spec: Self = toml::from_str(&text).map_err(|e| format!("{} inválido: {e}", path.display()))?;
        if spec.command.is_empty() {
            return Err(format!("{}: `command` vacío", path.display()));
        }
        if !spec.command.iter().any(|a| a.contains("{prompt}")) {
            return Err(format!("{}: `command` no contiene {{prompt}}", path.display()));
        }
        Ok(spec)
    }
}

pub struct CliHarness {
    spec: CliHarnessSpec,
    program: PathBuf,
    matcher: HarnessMatcher,
    /// Variables resueltas (incluye las leídas de archivos); nunca se
    /// muestran.
    env: Vec<(String, String)>,
}

impl CliHarness {
    pub fn new(spec: CliHarnessSpec) -> Result<Self, String> {
        let program = resolve_program(&expand_home(&spec.command[0]))
            .ok_or_else(|| format!("no se encontró el ejecutable `{}`", spec.command[0]))?;
        let mut executables: Vec<PathBuf> = spec.harness_executables.iter().map(|e| expand_home(e)).collect();
        executables.push(std::fs::canonicalize(&program).unwrap_or_else(|_| program.clone()));
        let mut env: Vec<(String, String)> =
            spec.env.iter().map(|(k, v)| (k.clone(), expand_home(v).to_string_lossy().into_owned())).collect();
        for (key, file) in &spec.env_from_file {
            let path = expand_home(file);
            let value = std::fs::read_to_string(&path)
                .map_err(|e| format!("no se pudo leer el archivo de `{key}` ({}): {e}", path.display()))?;
            env.push((key.clone(), value.trim().to_string()));
        }
        let matcher = HarnessMatcher { executables, aux_cmdline: spec.aux_cmdline.clone() };
        Ok(Self { spec, program, matcher, env })
    }

    fn args_for(&self, prompt: &str) -> Vec<String> {
        self.spec.command[1..].iter().map(|a| a.replace("{prompt}", prompt)).collect()
    }
}

#[async_trait::async_trait]
impl ExternalHarness for CliHarness {
    fn name(&self) -> String {
        format!("cli:{}", self.spec.name)
    }

    async fn run(&self, task: &TaskDef, sandbox_dir: &Path, timeout: Duration) -> ExternalRunOutcome {
        let started = Instant::now();
        let cpu_before = resources::children_cpu_ms();
        let mut command = tokio::process::Command::new(&self.program);
        command
            .args(self.args_for(&task.prompt))
            .current_dir(sandbox_dir)
            // `PWD` también: varios harnesses (OpenCode, en Bun) toman el
            // directorio del proyecto de esa variable y no del directorio
            // real del proceso. Heredado del bench, OpenCode buscaba los
            // archivos de la tarea en todo el home en vez del sandbox
            // (T430, 2026-12-07).
            .env("PWD", sandbox_dir)
            .envs(self.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Grupo propio: el timeout corta al harness y a todo lo que lanzó.
            .process_group(0)
            .kill_on_drop(true);
        let child = match command.spawn() {
            Ok(child) => child,
            Err(err) => {
                return ExternalRunOutcome {
                    final_text: String::new(),
                    wall_time: started.elapsed(),
                    run_error: Some(format!("no se pudo lanzar {}: {err}", self.spec.name)),
                    resources: None,
                };
            }
        };
        let pid = child.id().unwrap_or(0);
        let stop = Arc::new(AtomicBool::new(false));
        let sampler = tokio::spawn(resources::sample_until(pid, self.matcher.clone(), Arc::clone(&stop)));

        let waited = tokio::time::timeout(timeout, child.wait_with_output()).await;
        let (final_text, run_error) = match waited {
            Ok(Ok(output)) => {
                let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
                let error = (!output.status.success()).then(|| {
                    let stderr = String::from_utf8_lossy(&output.stderr);
                    let tail: String = stderr.chars().rev().take(STDERR_TAIL_CHARS).collect::<Vec<_>>().into_iter().rev().collect();
                    format!("{} terminó con {}: {}", self.spec.name, output.status, tail.trim())
                });
                (stdout, error)
            }
            Ok(Err(err)) => (String::new(), Some(format!("error esperando a {}: {err}", self.spec.name))),
            Err(_elapsed) => {
                terminate_group(pid).await;
                (String::new(), Some(format!("timeout tras {}s", timeout.as_secs())))
            }
        };
        stop.store(true, Ordering::Relaxed);
        let mut usage = sampler.await.ok().flatten();
        if let Some(usage) = usage.as_mut() {
            usage.process_cpu_ms = resources::children_cpu_ms().saturating_sub(cpu_before);
        }
        ExternalRunOutcome { final_text, wall_time: started.elapsed(), run_error, resources: usage }
    }
}

/// SIGTERM al grupo, gracia, y SIGKILL a lo que quede.
async fn terminate_group(pid: u32) {
    if pid == 0 {
        return;
    }
    let group = -(pid as libc::pid_t);
    // SAFETY: kill solo envía una señal; un grupo inexistente devuelve error.
    unsafe { libc::kill(group, libc::SIGTERM) };
    tokio::time::sleep(KILL_GRACE).await;
    unsafe { libc::kill(group, libc::SIGKILL) };
}

fn expand_home(path: &str) -> PathBuf {
    match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(path),
    }
}

/// Una ruta con `/` se resuelve a absoluta (relativa al directorio desde
/// el que corre el bench: el subproceso corre en el sandbox, donde una ruta
/// relativa ya no apuntaría al mismo archivo); un nombre se busca en el PATH.
fn resolve_program(program: &Path) -> Option<PathBuf> {
    if program.components().count() > 1 {
        return program.is_file().then(|| std::fs::canonicalize(program).unwrap_or_else(|_| program.to_path_buf()));
    }
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths).map(|dir| dir.join(program)).find(|candidate| candidate.is_file())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn task(prompt: &str) -> TaskDef {
        TaskDef {
            session_constraint: None,
            id: "t".to_string(),
            prompt: prompt.to_string(),
            setup_files: HashMap::new(),
            expect_tool_call: None,
            accept_tool_calls: Vec::new(),
            expect_no_tool_call: false,
            expect_text_contains: None,
            expect_file_contains: HashMap::new(),
            expect_cargo_check: false,
            sandbox_commands: Vec::new(),
            skill: None,
            expect_max_rounds: None,
            expect_max_tokens: None,
            expect_max_cost_usd: None,
            noise_tools: 0,
            synthetic_tools: Vec::new(),
            memory_condition: None,
            memory_file: None,
            memory_budget_tokens: None,
        }
    }

    fn spec(command: &[&str]) -> CliHarnessSpec {
        CliHarnessSpec {
            name: "fake".to_string(),
            command: command.iter().map(|s| s.to_string()).collect(),
            harness_executables: Vec::new(),
            aux_cmdline: Vec::new(),
            env: BTreeMap::new(),
            env_from_file: BTreeMap::new(),
        }
    }

    /// Un "harness" de juguete: escribe el archivo que la tarea pide y
    /// responde por stdout, con un hijo de por medio.
    #[tokio::test]
    async fn runs_in_the_sandbox_and_measures_the_footprint() {
        let dir = std::env::temp_dir().join(format!("braze-cli-harness-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let harness = CliHarness::new(spec(&["sh", "-c", "echo \"$0\" > out.txt; sleep 0.3; echo listo", "{prompt}"])).unwrap();
        let outcome = harness.run(&task("hola mundo"), &dir, Duration::from_secs(10)).await;
        assert_eq!(outcome.run_error, None);
        assert_eq!(outcome.final_text.trim(), "listo");
        assert_eq!(std::fs::read_to_string(dir.join("out.txt")).unwrap().trim(), "hola mundo");
        let usage = outcome.resources.expect("linux");
        assert!(usage.samples >= 2 && usage.peak_pss_kb > 0, "{usage:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn pwd_points_at_the_sandbox_not_at_the_bench() {
        let dir = std::env::temp_dir().join(format!("braze-cli-pwd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let harness = CliHarness::new(spec(&["sh", "-c", "printf %s \"$PWD\"", "{prompt}"])).unwrap();
        let outcome = harness.run(&task("x"), &dir, Duration::from_secs(10)).await;
        assert_eq!(std::path::Path::new(outcome.final_text.trim()), dir.as_path());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_timeout_kills_the_whole_process_group() {
        let dir = std::env::temp_dir().join(format!("braze-cli-timeout-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let marker = dir.join("survived");
        let script = format!("sleep 30 & sleep 3; touch {}; wait", marker.display());
        let harness = CliHarness::new(spec(&["sh", "-c", &script, "{prompt}"])).unwrap();
        let outcome = harness.run(&task("x"), &dir, Duration::from_millis(500)).await;
        assert!(outcome.run_error.as_deref().is_some_and(|e| e.contains("timeout")), "{outcome:?}");
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert!(!marker.exists(), "the group must be gone before the script could touch the marker");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_spec_without_the_prompt_placeholder_is_rejected() {
        let dir = std::env::temp_dir().join(format!("braze-cli-spec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("h.toml");
        std::fs::write(&path, "name = \"x\"\ncommand = [\"echo\", \"hola\"]\n").unwrap();
        assert!(CliHarnessSpec::load(&path).unwrap_err().contains("{prompt}"));
        std::fs::write(&path, "name = \"x\"\ncommand = [\"echo\", \"{prompt}\"]\n[env_from_file]\nK = \"/no/existe\"\n").unwrap();
        let spec = CliHarnessSpec::load(&path).unwrap();
        assert!(CliHarness::new(spec).err().unwrap().contains("`K`"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
