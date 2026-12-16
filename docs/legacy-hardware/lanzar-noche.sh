#!/bin/bash
# Una noche del estudio de hardware de distintas épocas, en UNA máquina.
# Pre-registro: docs/hypothesis-2026-12-08-legacy-hardware.md § 3 y § 4.
#
# Uso (lo instala desplegar.sh en ~/legacy-hw/ de cada máquina):
#   ~/legacy-hw/lanzar-noche.sh <referencia|t430|sentinel>
#
# Qué hace:
#   1. Se relanza con un entorno limpio (env -i) y hora de Chile.
#   2. Espera hasta INICIO (por defecto 23:00) si todavía no es la hora, para
#      que las tres máquinas partan a la vez aunque se lancen con minutos de
#      diferencia. No parte fuera de la ventana INICIO-FIN.
#   3. Detiene el servidor residente de OpenCode y anota el estado de la
#      máquina (memoria, RTT al proveedor, versiones).
#   4. Corre cada suite con `--stop-at FIN`; retoma con `--resume` si hay
#      checkpoint y salta las suites que ya tienen su JSON final.
#
# Es idempotente: se puede lanzar todas las noches; cuando todas las suites
# tienen su JSON no hace nada.
#
# Variables para pruebas (el estudio usa los valores por defecto):
#   INICIO=HH:MM  FIN=HH:MM  SUITES="a b"  REPS=N  ETIQUETA=x  VENTANA=no
set -u

MAQUINA=${1:?uso: lanzar-noche.sh <referencia|t430|sentinel>}
DIR=${LEGACY_HW_DIR:-$HOME/legacy-hw}

if [ -z "${LEGACY_HW_LIMPIO:-}" ]; then
    exec env -i HOME="$HOME" USER="${USER:-$(id -un)}" LANG=C.UTF-8 \
        TZ=America/Santiago RUSTUP_TOOLCHAIN=1.100.0 \
        PATH="$HOME/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" \
        LEGACY_HW_LIMPIO=1 LEGACY_HW_DIR="$DIR" \
        INICIO="${INICIO:-23:00}" FIN="${FIN:-07:00}" \
        SUITES="${SUITES:-discriminating legacy-tools}" REPS="${REPS:-3}" \
        ETIQUETA="${ETIQUETA:-}" VENTANA="${VENTANA:-si}" \
        /bin/bash "$0" "$@"
fi

SEMILLA=20261208
TIMEOUT=900
H=$DIR/harnesses
case "$MAQUINA" in
    t430)       SPECS="$H/braze.toml $H/codex.toml $H/opencode.toml $H/referencia/claude-code.toml" ;;
    sentinel)   SPECS="$H/braze.toml $H/codex.toml $H/opencode.toml $H/referencia/claude-code.toml" ;;
    referencia) SPECS="$H/braze.toml $H/codex.toml $H/referencia/opencode.toml $H/referencia/claude-code.toml" ;;
    *) echo "máquina desconocida: $MAQUINA" >&2; exit 2 ;;
esac

cd "$DIR" || exit 2
mkdir -p resultados
PREFIJO=resultados/$MAQUINA${ETIQUETA:+-$ETIQUETA}
LOG=$PREFIJO-noches.log
exec >>"$LOG" 2>&1

# Una sola instancia por máquina.
exec 9>"$DIR/.lanzar-noche.lock"
if ! flock -n 9; then
    echo "[$(date '+%F %T')] ya hay una noche en curso; no se lanza otra."
    exit 0
fi

nota() { echo "[$(date '+%F %T')] $*"; }

pendientes=""
for suite in $SUITES; do
    [ -e "$PREFIJO-$suite.json" ] || pendientes="$pendientes $suite"
done
if [ -z "$pendientes" ]; then
    nota "todas las suites ($SUITES) tienen su JSON final: nada que correr."
    exit 0
fi

# Instantes de la ventana de ESTA noche, en hora de Chile (TZ ya fijada).
ahora=$(date +%s)
inicio=$(date -d "today $INICIO" +%s)
fin=$(date -d "today $FIN" +%s)
if [ "$fin" -le "$inicio" ]; then
    # La ventana cruza la medianoche (23:00 a 07:00).
    if [ "$ahora" -lt "$fin" ]; then
        inicio=$(date -d "yesterday $INICIO" +%s)
    else
        fin=$(date -d "tomorrow $FIN" +%s)
    fi
fi
if [ "$VENTANA" = si ] && [ "$ahora" -ge "$fin" ]; then
    nota "fuera de la ventana $INICIO-$FIN: no se lanza."
    exit 0
fi
if [ "$ahora" -lt "$inicio" ]; then
    espera=$((inicio - ahora))
    if [ "$VENTANA" = si ] && [ "$espera" -gt 7200 ]; then
        nota "faltan más de 2 h para las $INICIO: no se lanza (lanzar más cerca de la hora)."
        exit 0
    fi
    nota "esperando ${espera}s hasta las $INICIO."
    sleep "$espera"
fi

nota "===== noche en $MAQUINA ($(hostname)); ventana $INICIO-$FIN; pendientes:$pendientes"

# El modo servicio de OpenCode queda fuera del estudio (y ocupa ~315 MB).
if [ -x "$HOME/.opencode/bin/opencode" ]; then
    OPENCODE_DISABLE_AUTOUPDATE=1 "$HOME/.opencode/bin/opencode" service stop >/dev/null 2>&1
fi

nota "memoria disponible: $(awk '/MemAvailable/{print int($2/1024)}' /proc/meminfo) MB;" \
    "swap libre: $(awk '/SwapFree/{print int($2/1024)}' /proc/meminfo) MB;" \
    "carga: $(cut -d' ' -f1-3 /proc/loadavg)"
nota "RTT a opencode.ai (conexión TCP, s): $(curl -o /dev/null -s -m 20 -w '%{time_connect}' https://opencode.ai/ || echo error)"
nota "procesos ajenos: claude=$(pgrep -c -x claude) opencode=$(pgrep -c -x opencode)"
nota "rustc: $(rustc --version 2>&1); python3: $(python3 --version 2>&1)"
nota "braze-bench sha256: $(sha256sum braze-bench | cut -c1-16); braze: $(sha256sum "$HOME/bin/braze" | cut -c1-16)"

externos=""
for spec in $SPECS; do
    [ -r "$spec" ] || { nota "ERROR: falta el spec $spec"; exit 3; }
    externos="$externos${externos:+,}cli:$spec"
done

for suite in $pendientes; do
    salida=$PREFIJO-$suite.json
    intentos=0
    while :; do
        if [ "$(date +%s)" -ge "$fin" ]; then
            nota "pasó la hora de corte ($FIN): no se lanza $suite."
            exit 0
        fi
        reanudar=""
        [ -e "$salida.partial.jsonl" ] && reanudar="--resume"
        nota "lanzando $suite ${reanudar:-desde cero}"
        ./braze-bench "suites/$suite.toml" --external "$externos" \
            --repetitions "$REPS" --interleave "$SEMILLA" \
            --task-timeout-secs "$TIMEOUT" --output "$salida" \
            --stop-at "$FIN" $reanudar
        codigo=$?
        case "$codigo" in
            0) nota "$suite TERMINADA."; break ;;
            5) nota "$suite PAUSADA por la hora de corte; se retoma la próxima noche."; exit 0 ;;
            4) intentos=$((intentos + 1))
               if [ "$intentos" -ge 3 ]; then
                   nota "ERROR: el watchdog cortó $suite $intentos veces; se detiene la noche."
                   exit 4
               fi
               nota "el watchdog cortó $suite (bloqueo); se retoma." ;;
            *) nota "ERROR: braze-bench salió con código $codigo en $suite; se detiene la noche."
               exit "$codigo" ;;
        esac
    done
done
nota "===== todas las suites terminadas en $MAQUINA."
