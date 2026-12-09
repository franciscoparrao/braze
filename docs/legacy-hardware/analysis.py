#!/usr/bin/env python3
"""Análisis pre-registrado del estudio de hardware de distintas épocas.

Pre-registro: docs/hypothesis-2026-12-08-legacy-hardware.md (§ 6 y § 9).
Regenera H1-H3 y las tablas descriptivas desde los JSON de `braze-bench`
(uno o más por máquina; las dos suites pueden venir en archivos separados).

Uso:
    python3 docs/legacy-hardware/analysis.py \\
        --machine ref=resultados/ref-disc.json --machine ref=resultados/ref-tools.json \\
        --machine t430=resultados/t430-disc.json --machine t430=resultados/t430-tools.json \\
        --machine sentinel=resultados/sentinel-disc.json --machine sentinel=resultados/sentinel-tools.json
    python3 docs/legacy-hardware/analysis.py --self-test

Requiere numpy y scipy. Todo bootstrap usa una semilla fija (resultado
reproducible). Salida en Markdown por stdout.
"""

import argparse
import json
import math
import pathlib
import sys
import tomllib
from collections import defaultdict

import numpy as np
from scipy import stats

ROOT = pathlib.Path(__file__).resolve().parents[2]
SUITES = {
    "disc": ROOT / "crates/braze-bench/suites/discriminating.toml",
    "tools": ROOT / "crates/braze-bench/suites/legacy-tools.toml",
}
CONFIRMATORY = ["braze", "codex", "claude-code", "opencode"]
REFERENCE = "ref"
OLD = ["t430", "sentinel"]
MARGIN = 0.10          # H1: ±10 pp
ALPHA = 0.05
INFRA_LIMIT = 0.10     # § 9: más de 10 % de fallas de infraestructura invalida la celda
BOOT = 5000
SEED = 20261208


# ---------------------------------------------------------------- carga

def suite_of_tasks():
    out = {}
    for suite, path in SUITES.items():
        for task in tomllib.load(open(path, "rb"))["tasks"]:
            out[task["id"]] = suite
    return out


def harness_name(backend):
    return backend.split(":", 1)[1] if backend.startswith("cli:") else backend


def is_infra_failure(row):
    """§ 9: error de lanzamiento o HTTP 429/5xx del proveedor."""
    err = (row.get("run_error") or "").lower()
    if not err:
        return False
    return ("no se pudo lanzar" in err or "429" in err or "too many requests" in err
            or any(f" {code}" in err or f"http {code}" in err for code in ("500", "502", "503", "504")))


def load(machine_args, task_suite):
    """rows[(machine, harness, suite)] = {(task, rep): row}"""
    rows = defaultdict(dict)
    for spec in machine_args:
        machine, _, path = spec.partition("=")
        for r in json.load(open(path))["results"]:
            suite = task_suite.get(r["task_id"])
            if suite is None:
                continue
            rows[(machine, harness_name(r["backend"]), suite)][(r["task_id"], r["repetition"])] = r
    return rows


# --------------------------------------------------------- estadística

def holm(pvals):
    order = sorted(range(len(pvals)), key=lambda i: pvals[i])
    adj, running = [0.0] * len(pvals), 0.0
    for rank, i in enumerate(order):
        running = max(running, min(1.0, (len(pvals) - rank) * pvals[i]))
        adj[i] = running
    return adj


def tost_paired_binary(old, ref, margin=MARGIN):
    """TOST para la diferencia de proporciones pareadas (old − ref), con el
    error estándar de Wald de la diferencia pareada. Devuelve (n, delta,
    IC 90 %, p TOST)."""
    n = len(old)
    b = sum(1 for o, r in zip(old, ref) if o and not r)
    c = sum(1 for o, r in zip(old, ref) if r and not o)
    delta = (b - c) / n
    # Piso: la varianza de un par discordante. Sin él, cero discordancias
    # dan varianza 0 y una muestra mínima (4 pares) "probaba" equivalencia.
    var = max((b + c) / n**2 - (b - c) ** 2 / n**3, 1 / n**2)
    se = math.sqrt(var)
    p_low = 1 - stats.norm.cdf((delta + margin) / se)    # H0: delta <= -margin
    p_high = stats.norm.cdf((delta - margin) / se)       # H0: delta >= +margin
    z = stats.norm.ppf(0.95)
    return n, delta, (delta - z * se, delta + z * se), max(p_low, p_high), b, c


def cluster_bootstrap(groups, statistic, rng, boot=BOOT):
    """IC 95 % remuestreando tareas (cada grupo es la lista de valores de una
    tarea, con sus repeticiones)."""
    keys = list(groups)
    values = []
    for _ in range(boot):
        sample = rng.choice(len(keys), len(keys), replace=True)
        values.append(statistic([groups[keys[i]] for i in sample]))
    return float(np.percentile(values, 2.5)), float(np.percentile(values, 97.5))


# ---------------------------------------------------------------- análisis

def validity(rows):
    lines = ["## Validez (§ 9)", "", "| Máquina | Harness | Suite | Corridas | Fallas de infraestructura | Celda |", "|---|---|---|---|---|---|"]
    invalid = set()
    for (machine, harness, suite), cell in sorted(rows.items()):
        n = len(cell)
        infra = sum(is_infra_failure(r) for r in cell.values())
        bad = n and infra / n > INFRA_LIMIT
        if bad:
            invalid.add((machine, harness, suite))
        lines.append(f"| {machine} | {harness} | {suite} | {n} | {infra} | {'INVÁLIDA' if bad else 'válida'} |")
    return lines, invalid


def descriptive(rows):
    lines = ["## Descriptivo", "", "| Máquina | Harness | Suite | Éxito | Timeouts | Pared mediana s | PSS harness mediano MB | PSS herramientas mediano MB | CPU total mediana s |", "|---|---|---|---|---|---|---|---|---|"]
    for (machine, harness, suite), cell in sorted(rows.items()):
        rs = list(cell.values())
        res = [r["resources"] for r in rs if r.get("resources")]
        med = lambda xs: float(np.median(xs)) if xs else float("nan")
        lines.append(
            f"| {machine} | {harness} | {suite} | {sum(r['passed'] for r in rs)}/{len(rs)} | "
            f"{sum(1 for r in rs if 'timeout' in (r.get('run_error') or ''))} | "
            f"{med([r['wall_time_ms'] / 1000 for r in rs]):.1f} | "
            f"{med([u['peak_harness_pss_kb'] / 1024 for u in res]):.1f} | "
            f"{med([u['peak_tools_pss_kb'] / 1024 for u in res]):.1f} | "
            f"{med([u['process_cpu_ms'] / 1000 for u in res]):.2f} |"
        )
    return lines


def h1(rows, invalid):
    """H1 confirmatoria: por máquina vieja, los cuatro harnesses agrupados
    (408 pares), TOST ±10 pp, Holm sobre las 2 máquinas. Secundario y
    descriptivo: lo mismo por harness, sin corrección ni afirmación."""
    lines = ["## H1: equivalencia del éxito por máquina (TOST ±10 pp, harnesses agrupados, Holm sobre 2)", "",
             "| Máquina | Pares | Solo vieja | Solo ref. | Δ (vieja − ref.) | IC 90 % | p TOST | p Holm | Equivalente |", "|---|---|---|---|---|---|---|---|---|"]
    pooled, per_harness = [], []
    for machine in OLD:
        old_all, ref_all = [], []
        for harness in CONFIRMATORY:
            ref, old = rows.get((REFERENCE, harness, "disc")), rows.get((machine, harness, "disc"))
            if not ref or not old or (REFERENCE, harness, "disc") in invalid or (machine, harness, "disc") in invalid:
                continue
            keys = sorted(set(ref) & set(old))
            o, r = [old[k]["passed"] for k in keys], [ref[k]["passed"] for k in keys]
            old_all += o
            ref_all += r
            per_harness.append((harness, machine) + tost_paired_binary(o, r))
        if old_all:
            pooled.append((machine,) + tost_paired_binary(old_all, ref_all))
    adj = holm([t[4] for t in pooled])
    for (machine, n, delta, ci, p, b, c), pa in zip(pooled, adj):
        lines.append(f"| {machine} | {n} | {b} | {c} | {delta:+.3f} | [{ci[0]:+.3f}, {ci[1]:+.3f}] | {p:.4f} | {pa:.4f} | {'sí' if pa < ALPHA else 'no'} |")
    lines += ["", "Secundario, descriptivo (sin corrección; la potencia por harness es baja y no se afirma nada con esta tabla):", "",
              "| Harness | Máquina | Pares | Δ | IC 90 % | p TOST sin corregir |", "|---|---|---|---|---|---|"]
    for harness, machine, n, delta, ci, p, b, c in per_harness:
        lines.append(f"| {harness} | {machine} | {n} | {delta:+.3f} | [{ci[0]:+.3f}, {ci[1]:+.3f}] | {p:.4f} |")
    return lines, pooled, adj, per_harness


def h2(rows, invalid, rng):
    lines = ["## H2: huella del harness, braze contra cada uno (Wilcoxon unilateral, Holm)", "",
             "| Máquina | Harness | Métrica | Pares | Razón de medianas (otro / braze) | IC 95 % | p | p Holm | Se sostiene |", "|---|---|---|---|---|---|---|---|---|"]
    metrics = {"PSS del harness": lambda r: r["resources"]["peak_harness_pss_kb"], "CPU total": lambda r: r["resources"]["process_cpu_ms"]}
    tests = []
    for machine in [REFERENCE] + OLD:
        base = rows.get((machine, "braze", "disc"))
        if not base or (machine, "braze", "disc") in invalid:
            continue
        for harness in CONFIRMATORY[1:]:
            other = rows.get((machine, harness, "disc"))
            if not other or (machine, harness, "disc") in invalid:
                continue
            keys = [k for k in sorted(set(base) & set(other)) if base[k].get("resources") and other[k].get("resources")]
            for name, get in metrics.items():
                xs = np.array([get(other[k]) for k in keys], dtype=float)
                ys = np.array([get(base[k]) for k in keys], dtype=float)
                p = float(stats.wilcoxon(xs, ys, alternative="greater").pvalue) if len(keys) else 1.0
                groups = defaultdict(list)
                for k, x, y in zip(keys, xs, ys):
                    groups[k[0]].append((x, y))
                ratio = lambda gs: np.median([x for g in gs for x, _ in g]) / max(np.median([y for g in gs for _, y in g]), 1e-9)
                ci = cluster_bootstrap(groups, ratio, rng) if groups else (float("nan"),) * 2
                tests.append((machine, harness, name, len(keys), ratio(list(groups.values())) if groups else float("nan"), ci, p))
    adj = holm([t[-1] for t in tests])
    for (machine, harness, name, n, r, ci, p), pa in zip(tests, adj):
        lines.append(f"| {machine} | {harness} | {name} | {n} | {r:.1f} | [{ci[0]:.1f}, {ci[1]:.1f}] | {p:.2e} | {pa:.2e} | {'sí' if pa < ALPHA else 'no'} |")
    return lines, tests, adj


def h3(rows, invalid, rng):
    lines = ["## H3: el hardware viejo frena más las tareas de herramientas", "",
             "Diferencia de log-razones de la pared mediana (vieja / referencia), suite de herramientas menos suite discriminante; IC 95 % por bootstrap de tareas. Se sostiene si el IC excluye 0 por arriba.", "",
             "| Harness | Máquina | Razón disc. | Razón herram. | Δ log | IC 95 % | Se sostiene |", "|---|---|---|---|---|---|---|"]
    results = []
    for harness in CONFIRMATORY:
        for machine in OLD:
            cells = {s: (rows.get((REFERENCE, harness, s)), rows.get((machine, harness, s))) for s in ("disc", "tools")}
            if any(not a or not b for a, b in cells.values()) or any((m, harness, s) in invalid for s in ("disc", "tools") for m in (REFERENCE, machine)):
                continue
            groups = {}
            for s, (ref, old) in cells.items():
                g = defaultdict(lambda: ([], []))
                for (task, rep), r in ref.items():
                    g[task][0].append(r["wall_time_ms"])
                for (task, rep), r in old.items():
                    g[task][1].append(r["wall_time_ms"])
                groups[s] = dict(g)

            def log_ratio(gs):
                ref = [x for g in gs for x in g[0]]
                old = [x for g in gs for x in g[1]]
                return math.log(np.median(old) / np.median(ref))

            def diff_stat(_unused=None):
                return log_ratio(list(groups["tools"].values())) - log_ratio(list(groups["disc"].values()))

            boots = []
            kd, kt = list(groups["disc"]), list(groups["tools"])
            for _ in range(BOOT):
                sd = [groups["disc"][kd[i]] for i in rng.choice(len(kd), len(kd))]
                st = [groups["tools"][kt[i]] for i in rng.choice(len(kt), len(kt))]
                boots.append(log_ratio(st) - log_ratio(sd))
            ci = (float(np.percentile(boots, 2.5)), float(np.percentile(boots, 97.5)))
            rd, rt = math.exp(log_ratio(list(groups["disc"].values()))), math.exp(log_ratio(list(groups["tools"].values())))
            results.append((harness, machine, ci))
            lines.append(f"| {harness} | {machine} | {rd:.2f} | {rt:.2f} | {diff_stat():+.3f} | [{ci[0]:+.3f}, {ci[1]:+.3f}] | {'sí' if ci[0] > 0 else 'no'} |")
    return lines, results


def report(rows):
    rng = np.random.default_rng(SEED)
    out = ["# Estudio de hardware de distintas épocas: análisis pre-registrado", ""]
    vlines, invalid = validity(rows)
    l1, t1, a1, ph = h1(rows, invalid)
    l2, t2, a2 = h2(rows, invalid, rng)
    l3, r3 = h3(rows, invalid, rng)
    for block in (vlines, descriptive(rows), l1, l2, l3):
        out += block + [""]
    return "\n".join(out), (t1, a1, t2, a2, r3, ph)


# ---------------------------------------------------------------- autoprueba

def self_test():
    """Datos sintéticos de resultado conocido: éxito igual en todas las
    máquinas, con ~18 % de discordancia por ruido (H1 agrupada debe
    sostenerse), braze 15× más liviano (H2 debe
    sostenerse) y herramientas 3× más lentas en las máquinas viejas contra
    1,1× en la suite discriminante (H3 debe sostenerse). Más una variante
    donde Sentinel pierde 30 pp con codex: su fila secundaria no puede
    salir equivalente. (Esta autoprueba detectó, el 2026-12-09, que la H1
    por harness del primer borrador no tenía potencia.)"""
    task_suite = suite_of_tasks()
    rng = np.random.default_rng(1)
    slow = {"ref": (1.0, 1.0), "t430": (1.1, 3.0), "sentinel": (1.15, 3.5)}
    pss = {"braze": 12_000, "codex": 165_000, "claude-code": 190_000, "opencode": 370_000}
    cpu = {"braze": 700, "codex": 2400, "claude-code": 4900, "opencode": 10600}

    def build(degrade_codex_on_sentinel):
        rows = defaultdict(dict)
        truth = {t: rng.random() < 0.7 for t in task_suite}
        for machine, (fd, ft) in slow.items():
            for harness in CONFIRMATORY:
                for task, suite in task_suite.items():
                    for rep in range(3):
                        passed = truth[task] if rng.random() > 0.1 else not truth[task]
                        if degrade_codex_on_sentinel and machine == "sentinel" and harness == "codex" and rng.random() < 0.3:
                            passed = False
                        factor = ft if suite == "tools" else fd
                        rows[(machine, harness, suite)][(task, rep)] = {
                            "passed": passed, "run_error": None,
                            "wall_time_ms": int(30_000 * factor * rng.uniform(0.8, 1.2)),
                            "resources": {"peak_harness_pss_kb": int(pss[harness] * rng.uniform(0.9, 1.1)),
                                          "peak_tools_pss_kb": 100_000, "process_cpu_ms": int(cpu[harness] * rng.uniform(0.8, 1.2))},
                        }
        return rows

    _, (t1, a1, t2, a2, r3, _ph) = report(build(False))
    assert all(p < ALPHA for p in a1), f"H1 debía sostenerse en ambas máquinas: {a1}"
    assert all(p < ALPHA for p in a2), f"H2 debía sostenerse en todo: {a2}"
    assert all(ci[0] > 0 for _, _, ci in r3), f"H3 debía sostenerse en todo: {r3}"
    _, (_t1, _a1, _t2, _a2, _r3, ph) = report(build(True))
    codex = next(t for t in ph if t[0] == "codex" and t[1] == "sentinel")
    assert codex[5] >= ALPHA and codex[4][0] < -MARGIN, f"una caída de 30 pp no puede pasar por equivalente: {codex}"
    *_, p_tiny, _b, _c = tost_paired_binary([True] * 4, [True] * 4)
    assert p_tiny >= ALPHA, f"4 pares sin discordancias no prueban equivalencia: p={p_tiny}"
    print("autoprueba OK: H1, H2 y H3 detectan lo sembrado; una caída de 30 pp no se declara equivalente")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--machine", action="append", default=[], help="nombre=ruta.json (repetible)")
    ap.add_argument("--self-test", action="store_true")
    a = ap.parse_args()
    if a.self_test:
        self_test()
        return
    if not a.machine:
        ap.error("se requiere al menos un --machine nombre=ruta.json, o --self-test")
    text, _ = report(load(a.machine, suite_of_tasks()))
    sys.stdout.write(text + "\n")


if __name__ == "__main__":
    main()
