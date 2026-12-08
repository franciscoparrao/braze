# Validación de los oráculos de `legacy-tools.toml`

Desde la raíz del repo:

```
cargo run -p braze-bench -- crates/braze-bench/suites/legacy-tools.toml \
  --external cli:docs/legacy-hardware/oracle-check/solver.toml,cli:docs/legacy-hardware/oracle-check/null.toml \
  --repetitions 1 --task-timeout-secs 300
```

Esperado: `cli:solucionador` 8/8 y `cli:nulo` 0/8. Si el solucionador falla
una tarea, el oráculo o la respuesta esperada están mal; si el nulo pasa
una, el oráculo no exige el trabajo. Verificado el 2026-12-07: 8/8 y 0/8.
