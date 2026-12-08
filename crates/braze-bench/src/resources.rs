//! Huella de un harness corrido como subproceso (estudio de hardware de
//! distintas épocas, `docs/design-legacy-hardware-study-2026-12-07.md`).
//!
//! Muestrea cada [`SAMPLE_INTERVAL`] el árbol de procesos del harness (vía
//! `/proc`) y separa dos grupos, porque la prueba de factibilidad en el T430
//! mostró que mezclarlos engaña (`braze chat --tui` medía 19 MB, pero el
//! árbol llegó a 165 MB en un instante por una herramienta que el agente
//! ejecutaba):
//!
//! - **harness**: la raíz, los procesos cuyo ejecutable es uno de los
//!   declarados como propios del harness, y los procesos auxiliares que
//!   el harness deja vivos fuera de su árbol (el `opencode serve` que
//!   `opencode run` lanza y sobrevive, ~330 MB, invisible si solo se mira
//!   el árbol);
//! - **herramientas**: todo lo demás que cuelga del árbol (`bash`,
//!   `cargo`, `python3`…).
//!
//! Memoria en PSS (`smaps_rollup`), que reparte las páginas compartidas en
//! vez de contarlas dos veces, y RSS para comparar con otras mediciones.
//! CPU desde `utime + stime` de `/proc/<pid>/stat`: lo que un proceso gastó
//! después de su último muestreo antes de terminar se pierde, así que la CPU
//! es una cota inferior; la CPU total del subproceso y sus hijos esperados
//! sale exacta de `getrusage(RUSAGE_CHILDREN)` en quien lo lanza.
//!
//! Un proceso que dura menos que un intervalo de muestreo puede terminar
//! antes de la primera muestra y quedar con huella cero; los harnesses
//! reales duran segundos, pero un resultado con `samples` muy bajo debe
//! leerse con ese cuidado.
//!
//! Solo Linux: en otro sistema el muestreador devuelve `None`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Cada cuánto se muestrea. 100 ms alcanza para picos de procesos que viven
/// segundos y cuesta poco aun en un Celeron de dos núcleos.
pub const SAMPLE_INTERVAL: Duration = Duration::from_millis(100);

/// Los procesos auxiliares fuera del árbol se buscan recorriendo todo
/// `/proc`, que es más caro: una vez por segundo.
const AUX_SCAN_EVERY: u32 = 10;

/// Huella de una corrida. Todos los campos son picos o totales de la
/// corrida; `None` en `TaskResult` cuando no se midió.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ResourceUsage {
    /// Pico de la suma de PSS de todos los procesos vistos (harness +
    /// herramientas), en KiB.
    pub peak_pss_kb: u64,
    /// Pico de la suma de RSS, en KiB.
    pub peak_rss_kb: u64,
    /// Pico de la suma de PSS de los procesos del harness, en KiB.
    pub peak_harness_pss_kb: u64,
    /// Pico de la suma de PSS de las herramientas, en KiB.
    pub peak_tools_pss_kb: u64,
    /// CPU (usuario + sistema) de los procesos del harness, en ms; cota
    /// inferior (ver el doc del módulo).
    pub harness_cpu_ms: u64,
    /// CPU de las herramientas, en ms; cota inferior.
    pub tools_cpu_ms: u64,
    /// CPU exacta (usuario + sistema, ms) del subproceso del harness y de
    /// los hijos que él esperó, por `getrusage(RUSAGE_CHILDREN)` en quien lo
    /// lanza. No incluye procesos auxiliares que sobreviven a la corrida.
    pub process_cpu_ms: u64,
    /// Máximo de procesos vivos a la vez.
    pub max_processes: u32,
    /// Muestras tomadas.
    pub samples: u32,
}

/// Qué cuenta como harness además de la raíz.
#[derive(Debug, Clone, Default)]
pub struct HarnessMatcher {
    /// Ejecutables del harness (ruta resuelta de `/proc/<pid>/exe`): un
    /// proceso del árbol con uno de estos ejecutables es harness, no
    /// herramienta (p. ej. los procesos auxiliares de Codex o Claude Code).
    pub executables: Vec<PathBuf>,
    /// Subcadenas de la línea de comandos de procesos auxiliares que viven
    /// fuera del árbol (p. ej. `"opencode serve"`).
    pub aux_cmdline: Vec<String>,
}

/// Lleva la cuenta entre muestras.
#[derive(Debug, Default)]
struct Tally {
    usage: ResourceUsage,
    /// Último `utime + stime` visto por pid, y si es del harness.
    cpu_ticks: HashMap<u32, (u64, bool)>,
    /// Ticks que un proceso auxiliar ya tenía al verlo por primera vez:
    /// solo cuenta lo gastado durante la corrida.
    aux_baseline: HashMap<u32, u64>,
}

/// Muestrea hasta que `stop` se active. `root` es el pid del harness.
pub async fn sample_until(root: u32, matcher: HarnessMatcher, stop: Arc<AtomicBool>) -> Option<ResourceUsage> {
    if !Path::new("/proc/self/smaps_rollup").exists() {
        return None;
    }
    let mut tally = Tally::default();
    let mut aux: HashSet<u32> = HashSet::new();
    let mut tick: u32 = 0;
    // Siempre al menos una muestra, aunque el proceso termine enseguida.
    loop {
        if !matcher.aux_cmdline.is_empty() && tick.is_multiple_of(AUX_SCAN_EVERY) {
            aux = scan_aux(&matcher.aux_cmdline);
        }
        sample_once(root, &matcher, &aux, &mut tally);
        tick += 1;
        if stop.load(Ordering::Relaxed) {
            break;
        }
        tokio::time::sleep(SAMPLE_INTERVAL).await;
    }
    let ms_per_tick = 1000 / clock_ticks_per_second().max(1);
    let (mut harness, mut tools) = (0u64, 0u64);
    for (pid, (ticks, is_harness)) in &tally.cpu_ticks {
        let ticks = ticks.saturating_sub(tally.aux_baseline.get(pid).copied().unwrap_or(0));
        if *is_harness {
            harness += ticks;
        } else {
            tools += ticks;
        }
    }
    tally.usage.harness_cpu_ms = harness * ms_per_tick;
    tally.usage.tools_cpu_ms = tools * ms_per_tick;
    Some(tally.usage)
}

fn sample_once(root: u32, matcher: &HarnessMatcher, aux: &HashSet<u32>, tally: &mut Tally) {
    // El árbol de la raíz y el de cada auxiliar: OpenCode ejecuta las
    // herramientas como hijas de su `opencode serve`, que vive fuera del
    // árbol del cliente (corrida en vivo del T430, 2026-12-07).
    let root_tree: HashSet<u32> = process_tree(root).into_iter().collect();
    let mut tree: Vec<u32> = root_tree.iter().copied().collect();
    for &pid in aux {
        tree.extend(process_tree(pid));
    }
    tree.sort_unstable();
    tree.dedup();
    let mut total_pss = 0;
    let mut total_rss = 0;
    let mut harness_pss = 0;
    let mut tools_pss = 0;
    let mut seen = 0u32;
    for &pid in &tree {
        let Some((pss, rss)) = read_memory(pid) else {
            continue;
        };
        let is_harness = pid == root || aux.contains(&pid) || is_harness_exe(pid, &matcher.executables);
        total_pss += pss;
        total_rss += rss;
        if is_harness {
            harness_pss += pss;
        } else {
            tools_pss += pss;
        }
        seen += 1;
        if let Some(ticks) = read_cpu_ticks(pid) {
            // Un auxiliar que ya existía antes de la corrida solo suma lo que
            // gasta durante ella.
            if aux.contains(&pid) && !root_tree.contains(&pid) {
                tally.aux_baseline.entry(pid).or_insert(ticks);
            }
            tally.cpu_ticks.insert(pid, (ticks, is_harness));
        }
    }
    let u = &mut tally.usage;
    u.peak_pss_kb = u.peak_pss_kb.max(total_pss);
    u.peak_rss_kb = u.peak_rss_kb.max(total_rss);
    u.peak_harness_pss_kb = u.peak_harness_pss_kb.max(harness_pss);
    u.peak_tools_pss_kb = u.peak_tools_pss_kb.max(tools_pss);
    u.max_processes = u.max_processes.max(seen);
    u.samples += 1;
}

/// La raíz y todos sus descendientes vivos.
fn process_tree(root: u32) -> Vec<u32> {
    let mut out = vec![root];
    let mut i = 0;
    while i < out.len() {
        let pid = out[i];
        i += 1;
        let Ok(tasks) = std::fs::read_dir(format!("/proc/{pid}/task")) else {
            continue;
        };
        for task in tasks.flatten() {
            if let Ok(children) = std::fs::read_to_string(task.path().join("children")) {
                out.extend(children.split_whitespace().filter_map(|c| c.parse::<u32>().ok()));
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Procesos de todo el sistema cuya línea de comandos contiene alguno de
/// los patrones.
fn scan_aux(patterns: &[String]) -> HashSet<u32> {
    let mut out = HashSet::new();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return out;
    };
    for entry in entries.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else {
            continue;
        };
        if let Ok(raw) = std::fs::read(format!("/proc/{pid}/cmdline")) {
            let cmdline = String::from_utf8_lossy(&raw).replace('\0', " ");
            if patterns.iter().any(|p| cmdline.contains(p.as_str())) {
                out.insert(pid);
            }
        }
    }
    out
}

fn is_harness_exe(pid: u32, executables: &[PathBuf]) -> bool {
    if executables.is_empty() {
        return false;
    }
    std::fs::read_link(format!("/proc/{pid}/exe")).is_ok_and(|exe| executables.contains(&exe))
}

/// `(PSS, RSS)` en KiB, o `None` si el proceso ya no existe.
fn read_memory(pid: u32) -> Option<(u64, u64)> {
    parse_smaps_rollup(&std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).ok()?)
}

fn read_cpu_ticks(pid: u32) -> Option<u64> {
    parse_stat_cpu_ticks(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
}

/// `Pss:` y `Rss:` de un `smaps_rollup`, en KiB.
pub(crate) fn parse_smaps_rollup(text: &str) -> Option<(u64, u64)> {
    let field = |name: &str| {
        text.lines()
            .find(|l| l.starts_with(name))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse::<u64>().ok())
    };
    Some((field("Pss:")?, field("Rss:")?))
}

/// `utime + stime` (campos 14 y 15) de `/proc/<pid>/stat`. El nombre del
/// proceso (campo 2) va entre paréntesis y puede tener espacios, así que se
/// cuenta desde el último `)`.
pub(crate) fn parse_stat_cpu_ticks(text: &str) -> Option<u64> {
    let rest = &text[text.rfind(')')? + 1..];
    let fields: Vec<&str> = rest.split_whitespace().collect();
    // Tras el `)`: campo 3 en el índice 0, así que utime (14) es el 11.
    let utime: u64 = fields.get(11)?.parse().ok()?;
    let stime: u64 = fields.get(12)?.parse().ok()?;
    Some(utime + stime)
}

fn clock_ticks_per_second() -> u64 {
    // SAFETY: sysconf no tiene precondiciones; devuelve -1 si no aplica.
    let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if ticks > 0 { ticks as u64 } else { 100 }
}

/// CPU acumulada (usuario + sistema, ms) de los hijos ya esperados de este
/// proceso: la diferencia antes/después de una corrida es la CPU exacta del
/// subproceso del harness y de lo que él esperó.
pub fn children_cpu_ms() -> u64 {
    // SAFETY: getrusage escribe en la estructura que le pasamos.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    if unsafe { libc::getrusage(libc::RUSAGE_CHILDREN, &mut usage) } != 0 {
        return 0;
    }
    let ms = |t: libc::timeval| t.tv_sec as u64 * 1000 + t.tv_usec as u64 / 1000;
    ms(usage.ru_utime) + ms(usage.ru_stime)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_cpu_ticks_even_with_spaces_in_the_name() {
        let stat = "1234 (tokio runtime w) S 1 1234 1234 0 -1 4194560 100 0 0 0 250 50 0 0 20 0 8 0 100 0 0";
        assert_eq!(parse_stat_cpu_ticks(stat), Some(300));
        assert_eq!(parse_stat_cpu_ticks("garbage"), None);
    }

    #[test]
    fn parses_pss_and_rss_from_smaps_rollup() {
        let text = "00400000-7ffd [rollup]\nRss:               52100 kB\nPss:               27100 kB\nPss_Anon: 1 kB\n";
        assert_eq!(parse_smaps_rollup(text), Some((27100, 52100)));
        assert_eq!(parse_smaps_rollup("Rss: 1 kB\n"), None);
    }

    /// El caso de OpenCode: un servidor auxiliar fuera del árbol de la raíz
    /// que lanza sus propias herramientas. El auxiliar cuenta como harness y
    /// su hijo como herramienta.
    #[tokio::test]
    async fn an_auxiliary_server_and_its_children_are_measured() {
        let marker = format!("braze-aux-marker-{}", std::process::id());
        // El "servidor": un sh con el marcador en su línea de comandos que
        // lanza un sleep (su herramienta).
        let mut server = tokio::process::Command::new("sh")
            .args(["-c", "sleep 1.2; true", &marker])
            .spawn()
            .expect("spawn server");
        let mut client = tokio::process::Command::new("sleep").arg("1").spawn().expect("spawn client");
        let root = client.id().expect("pid");
        let stop = Arc::new(AtomicBool::new(false));
        let matcher = HarnessMatcher { executables: Vec::new(), aux_cmdline: vec![marker] };
        let sampler = tokio::spawn(sample_until(root, matcher, Arc::clone(&stop)));
        client.wait().await.expect("wait client");
        stop.store(true, Ordering::Relaxed);
        let usage = sampler.await.expect("join").expect("linux");
        server.wait().await.expect("wait server");
        // Raíz + servidor como harness; el sleep del servidor como herramienta.
        assert!(usage.max_processes >= 3, "{usage:?}");
        assert!(usage.peak_tools_pss_kb > 0, "the server's child is a tool: {usage:?}");
    }

    /// De punta a punta sobre procesos reales: un `sh` (la raíz, harness)
    /// que lanza un `sleep` (herramienta) y gasta algo de CPU.
    #[tokio::test]
    async fn samples_a_real_process_tree_and_separates_the_tools() {
        let mut child = tokio::process::Command::new("sh")
            .args(["-c", "i=0; while [ $i -lt 20000 ]; do i=$((i+1)); done; sleep 0.4"])
            .spawn()
            .expect("spawn sh");
        let root = child.id().expect("pid");
        let stop = Arc::new(AtomicBool::new(false));
        let sampler = tokio::spawn(sample_until(root, HarnessMatcher::default(), Arc::clone(&stop)));
        child.wait().await.expect("wait");
        stop.store(true, Ordering::Relaxed);
        let usage = sampler.await.expect("join").expect("linux");
        assert!(usage.samples >= 2, "{usage:?}");
        assert!(usage.peak_harness_pss_kb > 0, "{usage:?}");
        assert!(usage.peak_tools_pss_kb > 0, "the sleep child is a tool: {usage:?}");
        assert!(usage.max_processes >= 2, "{usage:?}");
        assert!(usage.peak_pss_kb >= usage.peak_harness_pss_kb);
    }
}
