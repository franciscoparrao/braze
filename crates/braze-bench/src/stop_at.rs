//! Corte por hora en frontera de bloque (`--stop-at HH:MM`, 2026-12-11).
//!
//! Por qué existe: el estudio de hardware de distintas épocas corre solo en
//! una ventana nocturna (23:00 a 07:00), porque de día una de las máquinas
//! imprime y otra es la estación de trabajo del autor
//! (`docs/hypothesis-2026-12-08-legacy-hardware.md` § 4). El sweep dura
//! varias noches, así que tiene que detenerse solo y retomarse con
//! `--resume`.
//!
//! Diseño: la hora se resuelve UNA vez, al lanzar, a su próxima ocurrencia
//! en hora local. Pasado ese instante no se inicia ningún bloque
//! (repetición, tarea) nuevo; el bloque en curso termina, de modo que con
//! `--interleave` nunca queda un bloque con solo algunos de sus brazos
//! corridos por culpa del corte. Sin `--interleave` cada unidad (brazo,
//! tarea, repetición) es su propio bloque. Una corrida ya iniciada no se
//! interrumpe nunca: el corte puede pasarse de la hora por lo que dure el
//! bloque en curso.

use std::time::{SystemTime, UNIX_EPOCH};

/// Código de salida de un sweep pausado por `--stop-at`: distinto de 0
/// (terminado), 1 (error) y 4 (watchdog) para que quien lo lanza sepa que
/// debe relanzarlo con `--resume`.
pub const PAUSED_EXIT_CODE: i32 = 5;

/// Hora local del corte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StopAt {
    hour: u8,
    minute: u8,
}

/// Parser de clap: `HH:MM` o `H:MM`, de 00:00 a 23:59.
pub fn parse(raw: &str) -> Result<StopAt, String> {
    let err = || format!("'{raw}' no es una hora HH:MM (de 00:00 a 23:59)");
    let (h, m) = raw.split_once(':').ok_or_else(err)?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(h) || !digits(m) || h.len() > 2 || m.len() != 2 {
        return Err(err());
    }
    let hour: u8 = h.parse().map_err(|_| err())?;
    let minute: u8 = m.parse().map_err(|_| err())?;
    if hour > 23 || minute > 59 {
        return Err(err());
    }
    Ok(StopAt { hour, minute })
}

impl std::fmt::Display for StopAt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:02}:{:02}", self.hour, self.minute)
    }
}

impl StopAt {
    /// Próxima ocurrencia de esta hora local estrictamente posterior a
    /// `now` (segundos Unix). `None` si la libc no puede convertir la hora.
    pub fn next_deadline(self, now: i64) -> Option<i64> {
        let now_t = now as libc::time_t;
        // SAFETY: `tm` es un struct C plano; todo-ceros es un valor válido y
        // `localtime_r` lo rellena entero antes de que se lea.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        // SAFETY: ambos punteros apuntan a valores vivos de esta función.
        if unsafe { libc::localtime_r(&now_t, &mut tm) }.is_null() {
            return None;
        }
        let at = |tm: &mut libc::tm| {
            tm.tm_hour = i32::from(self.hour);
            tm.tm_min = i32::from(self.minute);
            tm.tm_sec = 0;
            // -1: que la libc decida si rige el horario de verano.
            tm.tm_isdst = -1;
            // SAFETY: `tm` es un `libc::tm` válido y exclusivo.
            unsafe { libc::mktime(tm) }
        };
        let mut deadline = at(&mut tm);
        if deadline != -1 && deadline <= now_t {
            // `mktime` normaliza un día fuera de rango (32 de enero).
            tm.tm_mday += 1;
            deadline = at(&mut tm);
        }
        (deadline != -1).then_some(deadline as i64)
    }
}

/// Segundos Unix actuales.
pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Decide, unidad por unidad de un plan, si el corte ya rige. Uno por plan
/// (brazos de braze, harnesses externos): cada plan tiene sus propios
/// bloques.
pub struct BlockGate {
    deadline: Option<i64>,
    last_block: Option<(usize, u32)>,
}

impl BlockGate {
    /// `deadline` en segundos Unix; `None` = sin corte.
    pub fn new(deadline: Option<i64>) -> Self {
        Self {
            deadline,
            last_block: None,
        }
    }

    /// `true` si la unidad del bloque (tarea, repetición) NO debe iniciarse:
    /// abre un bloque nuevo y la hora de corte ya pasó. Una unidad del
    /// bloque en curso siempre corre.
    pub fn stop_before(&mut self, task: usize, repetition: u32, now: i64) -> bool {
        let block = (task, repetition);
        if self.last_block != Some(block) && self.deadline.is_some_and(|d| now >= d) {
            return true;
        }
        self.last_block = Some(block);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interleave;

    #[test]
    fn parses_valid_times_and_rejects_the_rest() {
        assert_eq!(parse("07:00").unwrap().to_string(), "07:00");
        assert_eq!(parse("7:05").unwrap().to_string(), "07:05");
        assert_eq!(parse("23:59").unwrap().to_string(), "23:59");
        for bad in ["24:00", "07:60", "7", "07:0", "a:00", "07:00:00", "", "+7:00", "007:00"] {
            assert!(parse(bad).is_err(), "debió rechazar {bad:?}");
        }
    }

    fn local_hm(t: i64) -> (i32, i32, i32) {
        let t = t as libc::time_t;
        // SAFETY: igual que en `next_deadline`.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        unsafe { libc::localtime_r(&t, &mut tm) };
        (tm.tm_hour, tm.tm_min, tm.tm_sec)
    }

    #[test]
    fn the_deadline_is_the_next_local_occurrence() {
        // Varios instantes a lo largo de dos días, cualquiera sea la zona
        // horaria de quien corre el test.
        let base = 1_797_000_000_i64;
        for step in 0..96 {
            let now = base + step * 1_800;
            for stop in ["07:00", "23:00", "00:00", "12:34"] {
                let deadline = parse(stop).unwrap().next_deadline(now).unwrap();
                assert!(deadline > now, "{stop} desde {now}");
                // A lo más un día, con holgura para un cambio de hora.
                assert!(deadline - now <= 25 * 3_600, "{stop} desde {now}");
                let (h, m, s) = local_hm(deadline);
                assert_eq!(format!("{h:02}:{m:02}:{s:02}"), format!("{stop}:00"));
            }
        }
    }

    #[test]
    fn launching_exactly_at_the_stop_time_waits_a_full_day() {
        let stop = parse("07:00").unwrap();
        let first = stop.next_deadline(1_797_000_000).unwrap();
        let second = stop.next_deadline(first).unwrap();
        assert!(second > first);
        assert!((23 * 3_600..=25 * 3_600).contains(&(second - first)));
    }

    #[test]
    fn without_a_deadline_the_gate_never_stops() {
        let mut gate = BlockGate::new(None);
        assert!(!gate.stop_before(0, 0, i64::MAX));
        assert!(!gate.stop_before(1, 0, i64::MAX));
    }

    #[test]
    fn the_block_in_progress_finishes_and_the_next_one_does_not_start() {
        // 3 brazos intercalados; la hora de corte llega en mitad del
        // segundo bloque.
        let plan = interleave::schedule(3, 4, 2, 7);
        let mut gate = BlockGate::new(Some(100));
        let mut ran = Vec::new();
        for (i, &(arm, task, rep)) in plan.iter().enumerate() {
            let now = if i < 4 { 50 } else { 150 };
            if gate.stop_before(task, rep, now) {
                break;
            }
            ran.push((arm, task, rep));
        }
        // Dos bloques completos: ni uno a medias, ni un tercero iniciado.
        assert_eq!(ran.len(), 6);
        assert_eq!(ran, plan[..6]);
    }

    #[test]
    fn a_deadline_already_passed_stops_before_the_first_unit() {
        let mut gate = BlockGate::new(Some(100));
        assert!(gate.stop_before(0, 0, 100));
    }

    #[test]
    fn without_interleave_every_unit_is_its_own_block() {
        let plan = interleave::arm_major(2, 2, 2);
        let mut gate = BlockGate::new(Some(100));
        let mut ran = 0;
        for (i, &(_, task, rep)) in plan.iter().enumerate() {
            let now = if i < 3 { 50 } else { 150 };
            if gate.stop_before(task, rep, now) {
                break;
            }
            ran += 1;
        }
        assert_eq!(ran, 3);
    }
}
